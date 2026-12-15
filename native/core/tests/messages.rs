//! The message pipeline through the IPC surface: `/run/send_message_box` end to end to the
//! chatbox (a UDP socket on 127.0.0.2), the WebSocket clients and the conversation log, with
//! translation off and on, a failing provider, readings, and the recognised text the other
//! areas hand over (`Core::deliver_transcription`). The behaviours are those of
//! [`src-python/test/test_controller_message_pipeline.py`] and [`test_message_snapshot_and_sinks.py`].
//!
//! [`src-python/test/test_controller_message_pipeline.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_controller_message_pipeline.py
//! [`test_message_snapshot_and_sinks.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_snapshot_and_sinks.py

mod common;

use common::net::{eventually, free_port, read_text, websocket};
use common::{error_code, Setup, Ui};
use serde_json::{json, Value};
use std::net::UdpSocket;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use astarot_adapters::osc::{decode_packet, OscArg};
use astarot_core::controller::messages::{OverlayLog, OverlayMessage, Recognized, Source, SpeechStage, SpokenMessage};
use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};
use astarot_core::controller::Services;
use astarot_translation::fake::FakeProviders;
use astarot_translation::http;
use astarot_translation::providers::Endpoints;
use astarot_translation::transliteration::{Morpheme, Tokenizer, Unavailable};

const VRCHAT: &str = "127.0.0.2";

/// Readings for the few texts the tests send.
struct Dictionary;

impl Tokenizer for Dictionary {
    fn tokenize(&self, text: &str) -> Result<Vec<Morpheme>, Unavailable> {
        let m = |s: &str, r: &str, p: &str| Morpheme { surface: s.into(), reading: r.into(), part_of_speech: p.into() };
        Ok(match text {
            "日本語です" => vec![m("日本語", "ニホンゴ", "名詞"), m("です", "デス", "助動詞")],
            other => vec![m(other, other, "名詞")],
        })
    }
}

/// A local model that is never there.
struct NoModel;

impl LocalTranslation for NoModel {
    fn load(&self, _setup: &LocalSetup) -> Result<(), LocalError> {
        Err(LocalError::Missing)
    }
    fn loaded(&self) -> Option<LocalSetup> {
        None
    }
    fn translate(&self, _: &str, _: &str, _: &str) -> Result<String, LocalError> {
        Err(LocalError::Failed)
    }
}

struct Run {
    ui: Ui,
    fake: FakeProviders,
    osc: common::fake_osc::Opened,
    chatbox: UdpSocket,
    websocket_port: u16,
    clipboard: Arc<Mutex<Vec<String>>>,
}

fn deepl_key() -> String {
    format!("{}:fx", "d".repeat(36))
}

fn start(saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>) -> Run {
    start_in(saved, tokenizer, None)
}

/// `dir` holds the settings and the app's folder (`app/`); a fresh one when `None`.
fn start_in(saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>, dir: Option<std::path::PathBuf>) -> Run {
    start_route(saved, tokenizer, dir, None)
}

fn start_route(saved: Value, tokenizer: Option<Arc<dyn Tokenizer>>, dir: Option<std::path::PathBuf>, planned: Option<bool>) -> Run {
    let fake = FakeProviders::start();
    fake.key("/deepl-free", &deepl_key());
    let chatbox = UdpSocket::bind((VRCHAT, 0)).unwrap();
    let websocket_port = free_port();
    let mut saved = saved;
    let object = saved.as_object_mut().unwrap();
    object.insert("OSC_IP_ADDRESS".into(), json!(VRCHAT));
    object.insert("OSC_PORT".into(), json!(chatbox.local_addr().unwrap().port()));
    object.insert("WEBSOCKET_SERVER".into(), json!(true));
    object.insert("WEBSOCKET_PORT".into(), json!(websocket_port));
    object.entry("AUTH_KEYS").or_insert(json!({ "DeepL_API": deepl_key() }));
    let clipboard = Arc::new(Mutex::new(Vec::new()));
    let copied = Arc::clone(&clipboard);
    let (factory, osc) = common::fake_osc::factory(false);
    let mut services = Services::default().with(|s| {
        if let Some(planned) = planned { s.transcription.caption_plan = planned; }
        s.adapters.osc = factory;
        s.translation.transport = http::loopback_only();
        s.translation.endpoints = Endpoints::all_at(&fake.url());
        s.translation.local = Arc::new(|_| Arc::new(NoModel) as Arc<dyn LocalTranslation>);
        s.messages.clipboard = Arc::new(move |text| {
            copied.lock().unwrap().push(text.to_string());
            true
        });
        s.secret_store = common::shared_vault().system_source();
    });
    if let Some(tokenizer) = tokenizer {
        services.messages.transliteration = Arc::new(move |_| Arc::clone(&tokenizer));
    }
    let ui = Ui::with(Setup { saved: Some(saved), services, dir, ..Setup::default() });
    ui.ready();
    Run { ui, fake, osc, chatbox, websocket_port, clipboard }
}

impl Run {
    /// The next chatbox text VRChat receives.
    fn chatbox_text(&self, wait: Duration) -> Option<String> {
        self.chatbox.set_read_timeout(Some(wait)).unwrap();
        let mut buffer = [0u8; 4096];
        loop {
            let (size, _) = self.chatbox.recv_from(&mut buffer).ok()?;
            for message in decode_packet(&buffer[..size]).unwrap() {
                if let ("/chatbox/input", Some(OscArg::String(text))) = (message.address.as_str(), message.args.first()) {
                    return Some(text.clone());
                }
            }
        }
    }

    fn chat(&self, id: &str, text: &str) -> Value {
        self.ui.ok("/run/send_message_box", Some(json!({ "id": id, "message": text })))
    }

    /// Turns translation on through DeepL (the local model is not there).
    fn translate_with_deepl(&self) {
        let mut engines = self.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("DeepL_API");
        self.ui.ok("/set/data/selected_translation_engines", Some(engines));
        assert_eq!(self.ui.ok("/set/enable/translation", None), true);
    }

    fn logs(&self) -> Vec<(String, String)> {
        self.ui.flush_log();
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.ui.dir.join("logs")).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            found.push((name, std::fs::read_to_string(entry.path()).unwrap_or_default()));
        }
        found
    }

    fn conversation_log(&self) -> String {
        self.logs().into_iter().filter(|(name, _)| name.starts_with("20")).map(|(_, text)| text).collect()
    }

    fn process_log(&self) -> String {
        self.logs().into_iter().filter(|(name, _)| name == "process.log").map(|(_, text)| text).collect()
    }
}

#[test]
fn a_typed_message_reaches_the_chatbox_websocket_and_log_untranslated() {
    let run = start(json!({ "LOGGER_FEATURE": true }), None);
    let (status, stream) = websocket("127.0.0.1", run.websocket_port, Some("test-token"));
    assert_eq!(status, 101);
    let mut stream = stream.unwrap();

    let result = run.chat("m-1", "こんにちは");
    assert_eq!(
        result,
        json!({ "id": "m-1", "original": { "message": "こんにちは", "transliteration": [] }, "translations": [] })
    );
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    let frame: Value = serde_json::from_str(&read_text(&mut stream, Duration::from_secs(5)).unwrap()).unwrap();
    assert_eq!(frame["type"], "CHAT");
    assert_eq!(frame["message"], "こんにちは");
    assert_eq!(frame["translation"], json!([]));
    assert_eq!(frame["src_languages"]["1"]["language"], "Japanese");
    // No voices told apart (#1035): an empty list, and no names unless the user chose them.
    assert_eq!(frame["speakers"], json!([]));
    assert!(frame.get("speaker_names").is_none(), "{frame}");
    assert!(run.conversation_log().contains(" - log - INFO - [CHAT] こんにちは\n"), "{}", run.conversation_log());
    // The diagnostic log has neither the text nor anything of it.
    assert!(!run.process_log().contains("こんにちは"));

    // An empty message goes nowhere.
    let empty = run.chat("m-2", "");
    assert_eq!(empty["translations"], json!([]));
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // A request without the message answers 500, as Python's KeyError did.
    assert_eq!(run.ui.request("/run/send_message_box", Some(json!({ "id": "x" })))["status"], 500);
    run.ui.stop();
}

#[test]
fn a_translated_message_follows_the_format_and_the_only_translated_switch() {
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let result = run.chat("m-1", "こんにちは");
    assert_eq!(result["translations"], json!([{ "message": "deepl-free:EN-US:こんにちは", "transliteration": [] }]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは\ndeepl-free:EN-US:こんにちは"));
    let sent = run.fake.seen_under("/deepl-free/v2/translate").pop().unwrap();
    assert_eq!((sent.body["source_lang"].as_str(), sent.body["target_lang"].as_str()), (Some("JA"), Some("EN-US")));

    run.ui.ok("/set/enable/send_only_translated_messages", None);
    run.chat("m-2", "さようなら");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("deepl-free:EN-US:さようなら"));

    // VRChat off: no chatbox, and the result says why.
    run.ui.ok("/set/disable/send_message_to_vrc", None);
    let result = run.chat("m-3", "またね");
    assert_eq!(result["delivery_reason"], "vrchat_off");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    assert!(!run.process_log().contains("deepl-free:EN-US"), "a translation reached the log");
    run.ui.stop();
}

#[test]
fn the_official_apis_translate_a_message_with_the_users_keys() {
    let run = start(json!({}), None);
    let google = format!("AIza{}", "k".repeat(35));
    run.fake.key("/google-cloud", &google).key("/papago", "client-1:secret-1");
    let use_engine = |engine: &str| {
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!(engine);
        assert_eq!(run.ui.ok("/set/data/selected_translation_engines", Some(engines))["1"], engine);
    };

    assert_eq!(run.ui.ok("/set/data/google_cloud_auth_key", Some(json!(google))), json!(google));
    use_engine("Google_Cloud_API");
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let result = run.chat("m-1", "こんにちは");
    assert_eq!(result["translations"], json!([{ "message": "google-cloud:en:こんにちは", "transliteration": [] }]));
    let sent = run.fake.seen_under("/google-cloud/language/translate/v2").pop().unwrap();
    assert_eq!((sent.body["source"].as_str(), sent.body["format"].as_str()), (Some("ja"), Some("text")));

    assert_eq!(run.ui.ok("/set/data/papago_client_id", Some(json!("client-1"))), "client-1");
    assert_eq!(run.ui.ok("/set/data/papago_auth_key", Some(json!("secret-1"))), "secret-1");
    use_engine("Papago_API");
    let result = run.chat("m-2", "こんにちは");
    assert_eq!(result["translations"], json!([{ "message": "papago:en:こんにちは", "transliteration": [] }]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは\ngoogle-cloud:en:こんにちは"));

    // Decision 58: Papago does not translate Japanese to German directly and there is no local
    // model. The original goes out, and the log says so once with the engine's name.
    let mut targets = run.ui.ok("/get/data/selected_target_languages", None);
    targets["1"]["1"]["language"] = json!("German");
    targets["1"]["1"]["country"] = json!("Germany");
    assert_eq!(run.ui.ok("/set/data/selected_target_languages", Some(targets))["1"]["1"]["language"], "German");
    let result = run.chat("m-3", "こんにちは");
    assert_eq!(result["translations"][0]["message"], "こんにちは");
    let log = run.process_log();
    let lines: Vec<&str> = log.lines().filter(|l| l.contains("the engine lacks the language pair and the local model failed")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("\"provider\":\"Papago_API\""), "{}", lines[0]);
    assert!(!log.contains(&google) && !log.contains("secret-1") && !log.contains("こんにちは"), "the log has a key or text");
    run.ui.stop();
}

#[test]
fn a_failing_provider_falls_back_reports_and_sends_the_original() {
    let run = start(json!({}), None);
    run.translate_with_deepl();
    run.fake.fail("/deepl-free", 503);
    let before = run.fake.seen_under("/deepl-free/v2/translate").len();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"]["translations"][0]["message"], "こんにちは", "the original stands in");
    let engines = run.ui.wait_endpoint(mark, "/run/selected_translation_engines");
    assert_eq!(engines["result"]["1"], "CTranslate2");
    let error = run.ui.wait_endpoint(mark, "/run/error_translation_engine");
    assert_eq!((error["status"].as_u64(), error_code(&error)), (Some(400), "TRANSLATION_ENGINE_LIMIT"));
    // One retry, then the local model, which is not there.
    assert_eq!(run.fake.seen_under("/deepl-free/v2/translate").len() - before, 2);
    // Decision 58: the failure (its retry included) is logged once with the provider's name,
    // and never the text.
    let log = run.process_log();
    let failures: Vec<&str> = log.lines().filter(|l| l.contains("Translation: the provider failed")).collect();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures.iter().all(|l| l.contains("\"provider\":\"DeepL_API\"")), "{failures:?}");
    assert!(!log.contains("こんにちは"), "the text reached the log");
    run.ui.stop();
}

#[test]
fn readings_are_added_for_japanese_and_left_out_without_a_dictionary() {
    let run = start(
        json!({ "CONVERT_MESSAGE_TO_HIRAGANA": true, "CONVERT_MESSAGE_TO_ROMAJI": true }),
        Some(Arc::new(Dictionary)),
    );
    let result = run.chat("m-1", "日本語です");
    assert_eq!(
        result["original"]["transliteration"],
        json!([
            { "orig": "日本語", "hira": "にほんご", "hepburn": "nihongo" },
            { "orig": "です", "hira": "です", "hepburn": "desu" },
        ])
    );
    run.ui.stop();

    let run = start(json!({ "CONVERT_MESSAGE_TO_HIRAGANA": true }), None);
    let result = run.chat("m-1", "日本語です");
    assert_eq!(result["original"]["transliteration"], json!([]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("日本語です"), "the message still goes out");
    assert!(run.process_log().contains("Transliteration: no dictionary (no dictionary at "));
    run.ui.stop();
}

#[test]
fn a_damaged_dictionary_beside_the_app_leaves_the_readings_out() {
    let dir = tempfile::tempdir().unwrap();
    let shipped = dir.path().join("app/_internal").join(astarot_core::controller::messages::READINGS_DICTIONARY);
    std::fs::create_dir_all(shipped.parent().unwrap()).unwrap();
    std::fs::write(&shipped, b"cut off").unwrap();
    let run = start_in(json!({ "CONVERT_MESSAGE_TO_ROMAJI": true }), None, Some(dir.path().to_path_buf()));
    let result = run.chat("m-1", "日本語です");
    assert_eq!(result["original"]["transliteration"], json!([]));
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("日本語です"), "the message still goes out");
    let result = run.chat("m-2", "東京");
    assert_eq!(result["original"]["transliteration"], json!([]));
    let log = run.process_log();
    assert_eq!(log.matches("Transliteration: no dictionary (cannot read ").count(), 1, "noted once");
    assert!(!log.contains("日本語です") && !log.contains("東京"), "no text in the log");
    run.ui.stop();
}

#[test]
fn recognised_speech_is_filtered_deduplicated_and_pushed() {
    let run = start(json!({ "MIC_WORD_FILTER": ["spam"], "ENABLE_CLIPBOARD": true }), None);
    let core = run.ui.backend.core().clone();
    let heard =
        |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };

    // The microphone is off: nothing goes out.
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("こんにちは"), None);
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty());
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());

    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("おはよう"), None);
    let pushed = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message");
    assert_eq!(
        pushed["result"],
        json!({ "original": { "message": "おはよう", "transliteration": [] }, "translations": [] })
    );
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("おはよう"));
    assert_eq!(run.clipboard.lock().unwrap().as_slice(), ["おはよう"]);
    // The same text again is a repeat.
    core.deliver_transcription(Source::Mic, heard("おはよう"), None);
    assert_eq!(run.ui.on(mark, "/run/transcription_send_mic_message").len(), 1);
    // The word filter stops a message and says so.
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("this is SPAM"), None);
    assert_eq!(
        run.ui.wait_endpoint(mark, "/run/word_filter")["result"]["message"],
        "Detected by word filter: this is SPAM"
    );
    assert!(run.ui.on(mark, "/run/transcription_send_mic_message").is_empty());

    // OCR reads the other party: never to the chatbox, marked as OCR.
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    let read =
        Recognized { text: "hello".into(), language: None, id: Some("transcription-ocr-7".into()), asr_ms: None };
    assert!(core.deliver_transcription(Source::Ocr, read, None));
    let pushed = run.ui.wait_endpoint(mark, "/run/transcription_ocr_message");
    assert_eq!(pushed["result"]["id"], "transcription-ocr-7");
    assert_eq!(pushed["result"]["source"], "ocr");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());

    // Speech from the speaker reaches the chatbox only when the user asked for it.
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Speaker, heard("やあ"), None);
    run.ui.wait_endpoint(mark, "/run/transcription_receive_speaker_message");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // A guard that says no stops the publication.
    let mark = run.ui.lines().len();
    let stopped: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
    assert!(!core.deliver_transcription(Source::Speaker, heard("べつの"), Some(stopped)));
    assert!(run.ui.on(mark, "/run/transcription_receive_speaker_message").is_empty());
    run.ui.stop();
}

const TRANSLATE: &str = "/deepl-free/v2/translate";

/// What process.log says when the chatbox order skips a message (RR-10, #1999).
const SKIPPED_FOR_ORDER: &str = "Chatbox: not sent because a later message went out first";

/// Holds the translation of `text` until the returned sender sends or is dropped, for at most
/// 5 s: the message keeps its place in the chatbox order meanwhile.
fn hold_translation(fake: &FakeProviders, text: &'static str) -> Sender<()> {
    let (release, held) = channel::<()>();
    let held = Mutex::new(held);
    fake.reply(move |_, _, source| {
        if source == text {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(5));
        }
        None
    });
    release
}

fn heard(text: &str, language: &str) -> Recognized {
    Recognized { text: text.into(), language: Some(language.into()), ..Recognized::default() }
}

#[test]
fn a_microphone_line_that_loses_its_chatbox_turn_says_so_on_its_row_and_in_the_log() {
    // RR-10 (#1999): the inputs share one chatbox order. A recorder's microphone line takes its
    // number and waits for its translation; the other party's line, taken after it and sent on to
    // VRChat, goes out first. The microphone line is then not sent, so that it does not arrive
    // after the newer one (RO-18). Its row says why, and process.log says so without the text.
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let core = run.ui.backend.core().clone();
    for switch in ["ENABLE_TRANSCRIPTION_SEND", "ENABLE_TRANSCRIPTION_RECEIVE", "SEND_RECEIVED_MESSAGE_TO_VRC"] {
        core.config().set(switch, json!(true)).unwrap();
    }
    let release = hold_translation(&run.fake, "マイクの文");
    let mark = run.ui.lines().len();
    let before = run.fake.seen_under(TRANSLATE).len();
    let line = heard("マイクの文", "Japanese");
    let mic = {
        let core = Arc::clone(&core);
        std::thread::spawn(move || core.deliver_transcription(Source::Mic, line, None))
    };
    eventually("the microphone line is being translated", || run.fake.seen_under(TRANSLATE).len() > before);
    core.deliver_transcription(Source::Speaker, heard("Over here", "English"), None);
    let first = run.chatbox_text(Duration::from_secs(5)).expect("the other party's line went out");
    assert!(first.contains("Over here"), "{first}");
    release.send(()).unwrap();
    assert!(mic.join().unwrap(), "the microphone line stopped being current");

    let row = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"].clone();
    assert_eq!(row["original"]["message"], "マイクの文", "{row}");
    assert_eq!(row["delivery_reason"], "superseded", "{row}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the older line went out after the newer one");
    let log = run.process_log();
    let skipped: Vec<&str> = log.lines().filter(|line| line.contains(SKIPPED_FOR_ORDER)).collect();
    assert_eq!(skipped.len(), 1, "{log}");
    assert!(skipped[0].contains(r#""source":"mic""#), "{}", skipped[0]);
    assert!(!log.contains("マイクの文"), "the text reached process.log");
    run.ui.stop();
}

#[test]
fn a_typed_message_that_loses_its_chatbox_turn_says_so_in_its_answer_and_in_the_log() {
    // RR-10 (#1999): typed chat shares the order with the microphone. A typed message waits for
    // its translation while a microphone line taken after it goes out: the typed message is not
    // sent, and its answer says why.
    let run = start(json!({}), None);
    run.translate_with_deepl();
    let core = run.ui.backend.core().clone();
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let release = hold_translation(&run.fake, "打った文");
    let before = run.fake.seen_under(TRANSLATE).len();
    let asked = run.ui.send("/run/send_message_box", Some(json!({ "id": "c-1", "message": "打った文" })));
    eventually("the typed message is being translated", || run.fake.seen_under(TRANSLATE).len() > before);
    core.deliver_transcription(Source::Mic, heard("マイクの文", "Japanese"), None);
    let first = run.chatbox_text(Duration::from_secs(5)).expect("the microphone line went out");
    assert!(first.contains("マイクの文"), "{first}");
    release.send(()).unwrap();

    let answer = run.ui.wait_endpoint(asked, "/run/send_message_box");
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(answer["result"]["id"], "c-1", "{answer}");
    assert_eq!(answer["result"]["delivery_reason"], "superseded", "{answer}");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none(), "the older message went out after the newer one");
    // The flow panel's traces (`/run/io_trace`) say which of the two reached the chatbox.
    let chatbox = |input: &str| {
        run.ui.wait_from(asked, "a trace", |l| l["endpoint"] == "/run/io_trace" && l["result"]["input"] == input)["result"]
            ["outputs"]["chatbox"]["state"]
            .clone()
    };
    assert_eq!((chatbox("voice"), chatbox("chat")), (json!("sent"), json!("superseded")));
    let log = run.process_log();
    let skipped: Vec<&str> = log.lines().filter(|line| line.contains(SKIPPED_FOR_ORDER)).collect();
    assert_eq!(skipped.len(), 1, "{log}");
    assert!(skipped[0].contains(r#""source":"chat""#), "{}", skipped[0]);
    assert!(!log.contains("打った文"), "the text reached process.log");
    run.ui.stop();
}

/// #446: the realtime settings' vocabulary, applied outside realtime recognition too.
fn with_terms() -> Run {
    let vocabulary = json!({ "builtin": false, "terms": ["猫丸=ねこまる", "Midnight Rooftop"] });
    start(json!({ "REALTIME_ASR_SETTINGS": { "vocabulary": vocabulary } }), None)
}

#[test]
fn recognised_speech_gets_the_written_forms_of_the_term_dictionary() {
    let run = with_terms();
    let core = run.ui.backend.core().clone();
    let heard =
        |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };

    // A cloud engine's text gets the written forms and the registered letter case.
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("ねこまるとmidnight rooftopへ"), None);
    let pushed = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message");
    assert_eq!(pushed["result"]["original"]["message"], "猫丸とMidnight Rooftopへ");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("猫丸とMidnight Rooftopへ"));
    // OCR reads what others typed, as they typed it.
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Ocr, Recognized { text: "ねこまる".into(), ..Recognized::default() }, None);
    let read = run.ui.wait_endpoint(mark, "/run/transcription_ocr_message");
    assert_eq!(read["result"]["original"]["message"], "ねこまる");

    // The terms stay out of process.log, in the settings sent and answered.
    let settings = run.ui.ok("/get/data/realtime_asr_settings", None);
    run.ui.ok("/set/data/realtime_asr_settings", Some(settings));
    let log = run.process_log();
    assert!(log.contains("/set/data/realtime_asr_settings"));
    assert!(!log.contains("猫丸") && !log.contains("Midnight"), "a term reached process.log");
    run.ui.stop();
}

#[test]
fn an_ai_translator_is_told_the_users_terms_that_the_text_holds() {
    let run = with_terms();
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let system = |text: &str| {
        run.chat("m", text);
        let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
        sent.body["messages"][0]["content"].as_str().unwrap().to_string()
    };
    let with_term = system("猫丸と行く");
    assert!(with_term.contains("Treat each as a proper noun") && with_term.contains("\n- 猫丸\n"), "{with_term}");
    assert!(!with_term.contains("Midnight Rooftop"), "a term not in the text was sent");
    assert!(!system("こんにちは").contains("Treat each as a proper noun"));
    run.ui.stop();
}

/// The temperature and the instructions the user chose for the AI translators (#392): saved only
/// in their forms, sent with every translation, and the instructions never in process.log.
#[test]
fn an_ai_translator_is_sent_the_temperature_and_the_instructions_the_user_chose() {
    let run = start(json!({}), None);
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let sent = |text: &str| {
        run.chat("m", text);
        run.fake.seen_under("/groq/v1/chat").pop().unwrap().body
    };
    let first = sent("こんにちは");
    assert!(first.get("temperature").is_none(), "nothing chosen, nothing sent");
    assert!(!first["messages"][0]["content"].as_str().unwrap().contains("Additional instructions"));

    let instructions = "猫丸のことはねこまると書く";
    for value in ["0", "0.3", "1.25", "2", ""] {
        assert_eq!(run.ui.ok("/set/data/llm_translation_temperature", Some(json!(value))), json!(value));
    }
    for value in [json!("2.5"), json!("-1"), json!("0.333"), json!(".5"), json!("1."), json!("abc"), json!(0.3), json!(null)] {
        let answer = run.ui.request("/set/data/llm_translation_temperature", Some(value.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{value}");
    }
    for value in [json!("one\ntwo"), json!("x".repeat(501)), json!(null)] {
        let answer = run.ui.request("/set/data/llm_translation_instructions", Some(value));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    }
    assert_eq!(run.ui.ok("/set/data/llm_translation_instructions", Some(json!("x".repeat(500)))), json!("x".repeat(500)));
    run.ui.ok("/set/data/llm_translation_temperature", Some(json!("0.3")));
    run.ui.ok("/set/data/llm_translation_instructions", Some(json!(instructions)));
    assert_eq!(run.ui.ok("/get/data/llm_translation_temperature", None), json!("0.3"));
    assert_eq!(run.ui.ok("/get/data/llm_translation_instructions", None), json!(instructions));

    let chosen = sent("こんにちは");
    assert_eq!(chosen["temperature"], 0.3);
    let system = chosen["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains(&format!("\n{instructions}\n")), "{system}");
    assert!(!run.process_log().contains(instructions), "the instructions reached process.log");
    run.ui.stop();
}

#[test]
fn the_translated_speech_is_asked_for_before_the_vr_overlay_is_drawn() {
    // Drawing an overlay's picture takes tens of milliseconds, which the voice waited for (#556).
    let run = start(json!({ "OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true }), None);
    let order: Arc<Mutex<Vec<String>>> = Arc::default();
    let (o, s) = (Arc::clone(&order), Arc::clone(&order));
    run.ui.backend.core().set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            o.lock().unwrap().push(format!("overlay {:?}", event.log));
            Ok(())
        })),
        Some(Arc::new(move |event: &SpokenMessage| {
            s.lock().unwrap().push(format!("speech {:?}", event.stage));
            Ok(())
        })),
    );
    run.translate_with_deepl();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert!(answer["result"].get("output_failures").is_none(), "{}", answer["result"]["output_failures"]);
    // The chatbox still comes first.
    assert!(run.chatbox_text(Duration::from_secs(5)).is_some());
    // A typed message goes to the large log only.
    assert_eq!(*order.lock().unwrap(), ["speech Original", "speech Translated", "overlay Large"]);
    run.ui.stop();
}

#[test]
fn the_overlay_and_speech_hooks_get_each_message_and_a_failure_is_reported() {
    let run = start(json!({ "OVERLAY_LARGE_LOG": true }), None);
    let overlays: Arc<Mutex<Vec<OverlayMessage>>> = Arc::default();
    let spoken: Arc<Mutex<Vec<SpokenMessage>>> = Arc::default();
    let (o, s) = (Arc::clone(&overlays), Arc::clone(&spoken));
    run.ui.backend.core().set_message_hooks(
        Some(Arc::new(move |event: &OverlayMessage| {
            o.lock().unwrap().push(event.clone());
            Err(())
        })),
        Some(Arc::new(move |event: &SpokenMessage| {
            s.lock().unwrap().push(event.clone());
            Ok(())
        })),
    );
    run.translate_with_deepl();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(
        answer["result"]["output_failures"],
        json!([{ "output": "overlay_large", "error_code": "MESSAGE_OUTPUT_FAILED" }])
    );
    let failure = run.ui.wait_endpoint(mark, "/run/message_output_error");
    assert_eq!(
        failure["result"]["data"],
        json!({ "id": "m-1", "source": "chat", "output": "overlay_large", "error_code": "MESSAGE_OUTPUT_FAILED" })
    );
    // The chatbox still got it.
    assert!(run.chatbox_text(Duration::from_secs(5)).is_some());

    let overlay = overlays.lock().unwrap()[0].clone();
    assert_eq!((overlay.log, overlay.direction), (OverlayLog::Large, "send"));
    assert_eq!(overlay.translations, ["deepl-free:EN-US:こんにちは"]);
    let spoken = spoken.lock().unwrap().clone();
    assert_eq!(spoken.iter().map(|s| s.stage).collect::<Vec<_>>(), [SpeechStage::Original, SpeechStage::Translated]);
    assert_eq!(spoken[1].translations, ["deepl-free:EN-US:こんにちは"]);
    assert_eq!(spoken[1].provenance, ["translated"]);
    run.ui.stop();
}

/// #1077: the VR panel's route switches of the chatbox. Each of the voice and typed chat has its
/// own: off, its chatbox is not sent (said as sending to VRChat off); without its translation, the
/// original goes alone. The other route is not touched, and the switches are saved.
#[test]
fn each_chatbox_route_has_its_own_switch_and_translation() {
    let run = start(json!({}), None);
    let core = run.ui.backend.core().clone();
    run.translate_with_deepl();
    let defaults = run.ui.ok("/get/data/route_switches", None);
    for id in ["mic_chatbox", "chat_chatbox", "speaker_caption", "ocr_caption"] {
        assert_eq!(defaults[id], json!({ "on": true, "translate": true }), "{id} starts as before it had a switch");
    }

    // Typed chat without its translation: the original alone, while the voice keeps its own.
    let answer = run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "translate": false } })));
    assert_eq!(answer["chat_chatbox"], json!({ "on": true, "translate": false }));
    assert_eq!(answer["mic_chatbox"], json!({ "on": true, "translate": true }), "a route left out keeps its value");
    let result = run.chat("m-1", "こんにちは");
    assert_eq!(result["translations"][0]["message"], "deepl-free:EN-US:こんにちは", "the log still has the translation");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんにちは"));
    // "Only the translation" has nothing to send then, so it sends the original.
    run.ui.ok("/set/enable/send_only_translated_messages", None);
    run.chat("m-2", "さようなら");
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("さようなら"));
    run.ui.ok("/set/disable/send_only_translated_messages", None);

    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let heard = |text: &str| Recognized { text: text.into(), language: Some("Japanese".into()), ..Recognized::default() };
    core.deliver_transcription(Source::Mic, heard("おはよう"), None);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("おはよう\ndeepl-free:EN-US:おはよう"));

    // Typed chat off: nothing reaches the chatbox, and the row says it was not sent by a setting.
    run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "on": false } })));
    let result = run.chat("m-3", "またね");
    assert_eq!(result["delivery_reason"], "vrchat_off");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    // The voice still goes.
    core.deliver_transcription(Source::Mic, heard("こんばんは"), None);
    assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("こんばんは\ndeepl-free:EN-US:こんばんは"));
    // And the voice off too.
    run.ui.ok("/set/data/route_switches", Some(json!({ "mic_chatbox": { "on": false } })));
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("おやすみ"), None);
    run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message");
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());

    // The flow view says the same of the chatbox.
    let flow = run.ui.ok("/get/data/io_flow", None);
    let chatbox = |side: &str| flow[side]["outputs"].as_array().unwrap().iter().find(|o| o["id"] == "chatbox").cloned().unwrap();
    if !flow.is_null() {
        assert_eq!((chatbox("voice")["on"].clone(), chatbox("chat")["on"].clone()), (json!(false), json!(false)));
    }

    // A value of another shape is refused and changes nothing.
    for bad in [json!({ "chat_chatbox": { "on": "yes" } }), json!({ "chat_chatbox": true }), json!([]), json!(null)] {
        let answer = run.ui.request("/set/data/route_switches", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
    }
    // A route this version does not know is left out.
    let answer = run.ui.ok("/set/data/route_switches", Some(json!({ "a_later_route": { "on": false } })));
    assert!(answer.get("a_later_route").is_none());
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["ROUTE_SWITCHES"]["chat_chatbox"], json!({ "on": false, "translate": false }));
    run.ui.stop();
}

/// #1077: the other party's subtitles on the VR logs follow their route's switches: their voice
/// (both logs) and their chatbox read by OCR (the large log).
#[test]
fn the_subtitles_of_the_other_party_follow_their_routes() {
    let run = start(json!({ "OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true }), None);
    let core = run.ui.backend.core().clone();
    let overlays: Arc<Mutex<Vec<OverlayMessage>>> = Arc::default();
    let o = Arc::clone(&overlays);
    core.set_message_hooks(Some(Arc::new(move |event: &OverlayMessage| {
        o.lock().unwrap().push(event.clone());
        Ok(())
    })), None);
    run.translate_with_deepl();
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
    let heard = |text: &str| Recognized { text: text.into(), language: Some("English".into()), ..Recognized::default() };
    let shown = |source: Source, text: &str| {
        overlays.lock().unwrap().clear();
        let endpoint = if source == Source::Ocr { "/run/transcription_ocr_message" } else { "/run/transcription_receive_speaker_message" };
        let mark = run.ui.lines().len();
        core.deliver_transcription(source, heard(text), None);
        run.ui.wait_endpoint(mark, endpoint);
        overlays.lock().unwrap().iter().map(|o| (o.log, o.message.clone(), o.translations.len())).collect::<Vec<_>>()
    };

    // Translation off as a whole: "only the translations" still hides a message without one; the
    // route's own translation switch does not take its place.
    run.ui.ok("/set/disable/translation", None);
    run.ui.ok("/set/enable/overlay_show_only_translated_messages", None);
    assert_eq!(shown(Source::Speaker, "unseen"), []);
    run.ui.ok("/set/disable/overlay_show_only_translated_messages", None);
    run.ui.ok("/set/enable/translation", None);

    assert_eq!(shown(Source::Speaker, "hello"), [(OverlayLog::Small, Some("hello".into()), 1), (OverlayLog::Large, Some("hello".into()), 1)]);
    assert_eq!(shown(Source::Ocr, "hi"), [(OverlayLog::Large, Some("hi".into()), 1)]);

    // Their voice without its translation: the original alone, on both logs, also with "only the
    // translations" on; their chatbox keeps its translation.
    run.ui.ok("/set/data/route_switches", Some(json!({ "speaker_caption": { "translate": false } })));
    run.ui.ok("/set/enable/overlay_show_only_translated_messages", None);
    assert_eq!(shown(Source::Speaker, "good morning"), [(OverlayLog::Small, Some("good morning".into()), 0), (OverlayLog::Large, Some("good morning".into()), 0)]);
    assert_eq!(shown(Source::Ocr, "bye"), [(OverlayLog::Large, None, 1)]);
    run.ui.ok("/set/disable/overlay_show_only_translated_messages", None);

    // Off: neither log shows them; the main window's log still does (the push above waited for it).
    run.ui.ok("/set/data/route_switches", Some(json!({ "speaker_caption": { "on": false }, "ocr_caption": { "on": false } })));
    assert_eq!(shown(Source::Speaker, "good night"), []);
    assert_eq!(shown(Source::Ocr, "see you"), []);
    run.ui.stop();
}

#[test]
fn the_chat_providers_get_the_recent_conversation() {
    let run = start(json!({}), None);
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);

    run.chat("m-1", "最初の話");
    run.chat("m-2", "次の話");
    let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
    let system = sent.body["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("][chat] 最初の話\n"), "{system}");
    assert!(!system.contains("次の話"), "the message itself is not history");
    // A new destination starts a new history.
    run.ui.ok("/set/disable/translation", None);
    run.ui.ok("/set/enable/translation", None);
    run.chat("m-3", "三つ目");
    let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
    assert!(!sent.body["messages"][0]["content"].as_str().unwrap().contains("最初の話"));
    run.ui.stop();
}

#[test]
fn a_message_still_being_translated_at_shutdown_goes_nowhere() {
    // [`test_message_delivery_revocation.py`] (`shutdown_revokes_all_sources_before_cleanup`,
    // `shutdown_closes_new_message_admission`).
    //
    // [`test_message_delivery_revocation.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_message_delivery_revocation.py
    let run = start(json!({ "LOGGER_FEATURE": true }), None);
    let (status, stream) = websocket("127.0.0.1", run.websocket_port, Some("test-token"));
    assert_eq!(status, 101);
    let mut stream = stream.unwrap();
    run.translate_with_deepl();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    run.fake.reply(move |_, _, _| {
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
        None
    });
    let before = run.fake.seen_under("/deepl-free/v2/translate").len();
    let mark = run.ui.send("/run/send_message_box", Some(json!({ "id": "m-1", "message": "まだ訳している" })));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while run.fake.seen_under("/deepl-free/v2/translate").len() == before {
        assert!(std::time::Instant::now() < deadline, "the translation never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    run.ui.send("/run/shutdown", None);
    std::thread::sleep(Duration::from_millis(200));
    release.send(()).unwrap();

    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"], Value::Null, "{answer}");
    assert!(run.chatbox_text(Duration::from_millis(500)).is_none(), "the chatbox got it");
    assert!(read_text(&mut stream, Duration::from_millis(300)).is_none(), "WebSocket got it");
    assert!(!run.conversation_log().contains("まだ訳している"), "the conversation log got it");
    // A message after shutdown is not taken.
    assert_eq!(run.ui.request("/run/send_message_box", Some(json!({ "id": "m-2", "message": "後から" })))["result"], Value::Null);
    assert!(run.chatbox_text(Duration::from_millis(300)).is_none());
    run.ui.stop();
}

#[test]
fn the_conversation_history_starts_again_when_the_translation_goes_elsewhere() {
    // [`test_translation_history_destination.py`].
    //
    // [`test_translation_history_destination.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_translation_history_destination.py
    let run = start(json!({}), None);
    let key = format!("gsk{}", "q".repeat(40));
    run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    assert_eq!(run.ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let groq = |run: &Run| {
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("Groq_API");
        run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    };
    groq(&run);
    assert_eq!(run.ui.ok("/set/enable/translation", None), true);
    let history = |run: &Run| -> String {
        let sent = run.fake.seen_under("/groq/v1/chat").pop().unwrap();
        sent.body["messages"][0]["content"].as_str().unwrap().to_string()
    };

    run.chat("m-1", "一つ目");
    // Saving the same engine again keeps the history.
    groq(&run);
    run.chat("m-2", "二つ目");
    assert!(history(&run).contains("][chat] 一つ目\n"), "{}", history(&run));

    // Another engine and back: the history went with the other engine's turn.
    let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    run.ui.ok("/set/data/selected_translation_engines", Some(engines));
    groq(&run);
    run.chat("m-3", "三つ目");
    let after_switch = history(&run);
    assert!(!after_switch.contains("一つ目") && !after_switch.contains("二つ目"), "{after_switch}");

    // Another tab and back: the same.
    run.chat("m-4", "四つ目");
    assert!(history(&run).contains("][chat] 三つ目\n"), "{}", history(&run));
    run.ui.ok("/set/data/selected_tab_no", Some(json!("2")));
    run.ui.ok("/set/data/selected_tab_no", Some(json!("1")));
    run.chat("m-5", "五つ目");
    let after_tab = history(&run);
    assert!(!after_tab.contains("三つ目") && !after_tab.contains("四つ目"), "{after_tab}");
    // The history never reaches the diagnostic log.
    assert!(!run.process_log().contains("つ目"));
    run.ui.stop();
}

#[test]
fn the_conversation_log_is_written_only_while_it_is_on() {
    // [`test_conversation_logger.py`] through the endpoints.
    //
    // [`test_conversation_logger.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_conversation_logger.py
    let run = start(json!({}), None);
    run.chat("m-1", "記録しない");
    assert_eq!(run.ui.ok("/set/enable/logger_feature", None), true);
    run.chat("m-2", "記録する");
    assert_eq!(run.ui.ok("/set/disable/logger_feature", None), false);
    run.chat("m-3", "また記録しない");
    let log = run.conversation_log();
    assert!(log.contains("[CHAT] 記録する\n"), "{log}");
    assert!(!log.contains("記録しない"), "{log}");
    // On again: a new file of its own.
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(run.ui.ok("/set/enable/logger_feature", None), true);
    run.chat("m-4", "二度目");
    let files: Vec<String> =
        run.logs().into_iter().filter(|(name, _)| name.starts_with("20")).map(|(_, text)| text).collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files.iter().any(|text| text.contains("二度目") && !text.contains("記録する")), "{files:?}");
    run.ui.stop();
}

#[test]
fn the_conversation_log_moves_and_falls_back_when_the_destination_disappears() {
    let run = start(json!({ "LOGGER_FEATURE": true }), None);
    let initial = run.ui.ready();
    assert_eq!(initial["/get/data/path_config"], json!(run.ui.dir.join("config.json")));
    let default = run.ui.dir.join("logs");
    assert_eq!(initial["/get/data/path_logs"]["path"], json!(default));
    let custom = tempfile::tempdir().unwrap();
    assert_eq!(run.ui.ok("/set/data/path_logs", Some(json!(custom.path())))["path"], json!(custom.path()));
    run.chat("custom", "message in the custom directory");
    assert_eq!(std::fs::read_dir(custom.path()).unwrap().count(), 1);

    let response = run.ui.request("/set/data/path_logs", Some(json!("relative/logs")));
    assert_eq!(response["status"], 400);
    assert_eq!(response["result"], json!({ "path": default, "error_code": "log_directory_not_absolute" }));

    let gone = tempfile::tempdir().unwrap();
    run.ui.ok("/set/data/path_logs", Some(json!(gone.path())));
    gone.close().unwrap();
    run.chat("fallback", "message in the default directory");
    assert!(run.conversation_log().contains("message in the default directory"));
    assert_eq!(run.ui.ok("/get/data/path_logs", None), json!({ "path": default, "error_code": "log_directory_missing" }));
    run.ui.stop();
}

#[test]
fn the_chat_providers_hear_which_voice_said_what() {
    // #1034: a caption of the game audio whose voices were told apart carries their labels into
    // the AI translation's context, and its own voices; a name the user gave a voice is never sent.
    use astarot_transcription::capture::Source as Capture;
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "広場で会おう".into();
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    *asr.behaviour.speakers.lock().unwrap() = json!([
        { "speaker": "A", "start_ms": 0, "end_ms": 900 },
        { "speaker": "B", "start_ms": 1000, "end_ms": 1800 },
    ]);
    let capture = FakeCapture::new();
    capture.add_endpoint(Capture::Speaker, "alsa.out", "Speakers");
    capture.set_default(Capture::Speaker, Some("alsa.out"));
    let fake = FakeProviders::start();
    let key = format!("gsk{}", "q".repeat(40));
    fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
    let services = Services::default().with(|s| {
        s.translation.transport = http::loopback_only();
        s.translation.endpoints = Endpoints::all_at(&fake.url());
        s.translation.local = Arc::new(|_| Arc::new(NoModel) as Arc<dyn LocalTranslation>);
        s.transcription.capture = capture.factory();
        s.secret_store = common::shared_vault().system_source();
    });
    // The game audio is heard in Japanese and translated into the user's English.
    let language = |language: &str, country: &str, enable: bool| json!({ "language": language, "country": country, "enable": enable });
    let english = language("English", "United States", true);
    let targets = json!({
        "1": language("Japanese", "Japan", true),
        "2": language("Korean", "South Korea", false),
        "3": language("Chinese Simplified", "China", false),
    });
    // The voices are told apart by speech.cpp's realtime recognition, the local engine: chosen,
    // as the user chooses it, so that the switch reaches it on Windows as well as on Linux.
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "SELECTED_YOUR_LANGUAGES": { "1": { "1": english }, "2": { "1": english }, "3": { "1": english } },
        "SELECTED_TARGET_LANGUAGES": { "1": targets, "2": targets, "3": targets },
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    let ui = Ui::with(Setup { services, saved: Some(saved), ..Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/set/data/groq_auth_key", Some(json!(key))), json!(key));
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("Groq_API");
    ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(ui.ok("/set/enable/translation", None), true);

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the session is configured", &|| !asr.diarization.lock().unwrap().is_empty());
    let system = |count: usize| {
        wait("the translation asked", &|| fake.seen_under("/groq/v1/chat").len() >= count);
        let sent = fake.seen_under("/groq/v1/chat").pop().unwrap();
        sent.body["messages"][0]["content"].as_str().unwrap().to_string()
    };
    // The first caption: no history yet, but its own voices.
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Capture::Speaker, &[speech(2000)]);
    let first = system(1);
    assert!(first.contains("The text to translate was spoken by voice A, B.\n"), "{first}");
    assert!(first.contains("it is not a name"), "{first}");
    let namespace = ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final")
        ["result"]["namespace"].as_str().unwrap().to_string();
    // A name for voice A: the user's, never sent.
    ui.ok("/set/data/speaker_names", Some(json!({ "namespace": namespace, "names": { "A": "ミカ" } })));
    // The second caption has the first in its history, with the labels.
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Capture::Speaker, &[speech(2000)]);
    let second = system(2);
    assert!(second.contains("][speaker][voice A, B] 広場で会おう\n"), "{second}");
    assert!(!second.contains("ミカ"), "a name the user gave reached the provider");
    ui.ok("/set/disable/transcription_receive", None);
    ui.stop();
}

#[test]
fn a_diarized_caption_tells_the_websocket_who_spoke_and_the_names_only_when_chosen() {
    // #1035: the labels always, the names the user gave only when the setting is on (off by
    // default), added to the message's fields.
    use astarot_transcription::capture::Source as Capture;
    use common::fake_asr::{FakeAsr, diarization_model, recognition_model};
    use common::fake_capture::{FakeCapture, speech};
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [
        recognition_model("haas-ja", &["ja"], false, &["keywords"]),
        diarization_model("nemotron-3-diarization", "Vulkan0"),
    ] });
    *asr.behaviour.speakers.lock().unwrap() = json!([
        { "speaker": "A", "start_ms": 0, "end_ms": 900 },
        { "speaker": "B", "start_ms": 1000, "end_ms": 1800 },
    ]);
    let capture = FakeCapture::new();
    capture.add_endpoint(Capture::Speaker, "alsa.out", "Speakers");
    capture.set_default(Capture::Speaker, Some("alsa.out"));
    let services = Services::default().with(|s| s.transcription.capture = capture.factory());
    let port = free_port();
    let saved = json!({
        "WEBSOCKET_SERVER": true,
        "WEBSOCKET_PORT": port,
        "REALTIME_ASR_SETTINGS": {
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [] },
        },
    });
    // The realtime toggles are Linux's; on Windows they take the local engine chosen (vr_overlay.rs).
    let ui = Ui::with(Setup { services, saved: Some(saved), platform: astarot_core::config::Platform::Linux, ..Setup::default() });
    // The setting is off by default, and the UI gets it with the others at startup.
    assert_eq!(ui.ready()["/get/data/websocket_speaker_names"], false);
    let (status, stream) = websocket("127.0.0.1", port, Some("test-token"));
    assert_eq!(status, 101);
    let mut stream = stream.unwrap();

    let mark = ui.lines().len();
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    wait("the session is configured", &|| !asr.diarization.lock().unwrap().is_empty());
    let mut caption = || {
        asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
        capture.hear(Capture::Speaker, &[speech(2000)]);
        loop {
            let text = read_text(&mut stream, Duration::from_secs(10)).expect("a caption on the WebSocket");
            let frame: Value = serde_json::from_str(&text).unwrap();
            if frame["type"] == "REALTIME_SPEAKER" {
                return (text, frame);
            }
        }
    };
    let (_, first) = caption();
    assert_eq!(first["speakers"], json!(["A", "B"]));
    assert!(first.get("speaker_names").is_none(), "{first}");
    for field in ["src_languages", "dst_languages", "message", "translation", "transliteration"] {
        assert!(first.get(field).is_some(), "{field} is kept");
    }
    let namespace = ui.wait_from(mark, "the final", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "final")
        ["result"]["namespace"].as_str().unwrap().to_string();
    ui.ok("/set/data/speaker_names", Some(json!({ "namespace": namespace, "names": { "A": "ミカ" } })));

    // A name given, the setting off: the labels only.
    let (text, second) = caption();
    assert_eq!(second["speakers"], json!(["A", "B"]));
    assert!(!text.contains("ミカ"), "a name was sent with the setting off");
    // The setting on: the names of the message's voices that have one.
    assert_eq!(ui.ok("/set/enable/websocket_speaker_names", None), true);
    let (_, third) = caption();
    assert_eq!(third["speakers"], json!(["A", "B"]));
    assert_eq!(third["speaker_names"], json!({ "A": "ミカ" }));
    // Off again: no names.
    assert_eq!(ui.ok("/set/disable/websocket_speaker_names", None), false);
    let (text, _) = caption();
    assert!(!text.contains("ミカ"), "a name was sent after the setting was turned off");
    ui.ok("/set/disable/transcription_receive", None);

    ui.flush_log();
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("ミカ"), "a name reached process.log");
    ui.stop();
}

#[test]
fn planned_finals_match_the_fixed_route_through_history_and_storage() {
    use std::path::{Path, PathBuf};

    fn files(root: &Path, dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(root, &path, found);
            } else {
                found.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }

    fn exercise(planned: bool) -> (Value, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let run = start_route(json!({ "MIC_CONFIRM_BEFORE_SEND": true }), None, Some(dir.path().into()), Some(planned));
        let core = run.ui.backend.core();
        let speech = Arc::new(Mutex::new(Vec::new()));
        let spoken = speech.clone();
        core.set_message_hooks(None, Some(Arc::new(move |event: &SpokenMessage| {
            spoken.lock().unwrap().push(json!([format!("{:?}", event.stage), event.message, event.translations]));
            Ok(())
        })));
        let key = format!("gsk{}", "q".repeat(40));
        run.fake.key("/groq/v1", &key).models("/groq/v1", &["llama"]);
        run.ui.ok("/set/data/groq_auth_key", Some(json!(key)));
        let mut engines = run.ui.ok("/get/data/selected_translation_engines", None);
        engines["1"] = json!("Groq_API");
        run.ui.ok("/set/data/selected_translation_engines", Some(engines));
        run.ui.ok("/set/enable/translation", None);
        core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
        let mark = run.ui.lines().len();
        core.deliver_transcription(Source::Mic, heard("未確定", "Japanese"), None);
        let held = run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"].clone();
        assert_eq!(held["delivery_reason"], "held");
        assert!(speech.lock().unwrap().is_empty());
        assert!(run.fake.seen_under("/groq/v1/chat").is_empty());

        let first = run.chat("1", "確定");
        assert!(!first["translations"][0]["message"].as_str().unwrap().is_empty());
        let wait = Duration::from_secs(5);
        let first_sent = run.chatbox_text(wait).unwrap();
        assert!(first_sent.starts_with("確定"));
        assert!(!core.deliver_transcription(Source::Ocr, heard("disabled", "English"), None));
        core.config().set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
        let mark = run.ui.lines().len();
        assert!(core.deliver_transcription(Source::Ocr, heard("hello", "English"), None));
        let ocr = run.ui.wait_endpoint(mark, "/run/transcription_ocr_message")["result"].clone();
        assert_eq!(ocr["source"], "ocr");
        assert_eq!(speech.lock().unwrap().len(), 2);
        run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "on": false } })));
        let muted = run.chat("2", "非送信");
        assert_eq!(muted["delivery_reason"], "vrchat_off");
        let requests = run.fake.seen_under("/groq/v1/chat");
        assert_eq!(requests.len(), 3);
        let history = requests[2].body["messages"][0]["content"].as_str().unwrap();
        assert!(history.contains("][chat] 確定\n"));
        assert!(!history.contains("][ocr] hello\n"));
        assert!(!history.contains("未確定") && !history.contains("disabled"));
        run.ui.ok("/set/data/route_switches", Some(json!({ "chat_chatbox": { "on": true, "translate": false } })));
        let last = run.chat("3", "最後");
        assert_eq!(run.chatbox_text(wait).as_deref(), Some("最後"));
        let stages = speech.lock().unwrap().iter().map(|row| row[0].clone()).collect::<Vec<_>>();
        assert_eq!(stages, ["Original", "Translated", "Original", "Translated", "Original", "Translated"]);
        let requests = run.fake.seen_under("/groq/v1/chat");
        let last_history = requests[3].body["messages"][0]["content"].as_str().unwrap();
        assert!(last_history.find("][chat] 確定\n").unwrap() < last_history.find("][chat] 非送信\n").unwrap());
        let trace = json!([held, first, first_sent, ocr, muted, last, *speech.lock().unwrap()]);
        run.chatbox.set_nonblocking(true).unwrap();
        let mut packet = [0; 4096];
        while let Ok(size) = run.chatbox.recv(&mut packet) {
            assert!(decode_packet(&packet[..size]).unwrap().iter().all(|m| m.address != "/chatbox/input"));
        }
        run.ui.stop();
        let mut paths = Vec::new();
        files(dir.path(), dir.path(), &mut paths);
        paths.sort();
        (trace, paths)
    }

    assert_eq!(exercise(false), exercise(true));
}

#[test]
fn a_project_limits_typed_chat_on_both_paths_without_duplicating_delivery() {
    for planned in [true, false] {
        let run = start_route(json!({}), None, None, Some(planned));
        let core = run.ui.backend.core();
        let mut copy = core.default_project().duplicate("Local".into());
        copy.routes.get_mut("chat_chatbox").unwrap().on = false;
        let saved = core.save_project(copy).unwrap();
        run.chat("default", "first");
        assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("first"));
        assert!(core.select_project(saved, core.revoke_delivery()));
        assert_eq!(run.chat("local", "second")["delivery_reason"], "vrchat_off");
        assert!(core.select_project(core.default_project(), core.revoke_delivery()));
        run.chat("restored", "third");
        assert_eq!(run.chatbox_text(Duration::from_secs(5)).as_deref(), Some("third"));
        assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    }
}

#[test]
fn imported_outputs_do_not_grant_public_delivery_or_record_unconfirmed_lines() {
    use astarot_core::controller::messages::plan::files::TXT;
    let run = start(json!({"MIC_CONFIRM_BEFORE_SEND":true,"SEND_MESSAGE_TO_VRC":false}), None);
    let core = run.ui.backend.core();
    let folder = tempfile::tempdir().unwrap();
    let mut source = core.default_project().duplicate("private label".into());
    source.files = [TXT; 4];
    let json = core.shared_plan(&source).unwrap();
    for secret in [deepl_key(), run.fake.url(), source.name.clone(), folder.path().display().to_string()] {
        assert!(!json.contains(&secret));
    }
    let path = folder.path().join("share.json");
    core.export_plan(&source, &json, &path).unwrap();
    let before = core.active_features();
    let imported = core.import_plan(&path, "Local".into()).unwrap();
    assert_eq!(core.active_features(), before);
    assert!(core.active_project().is_none());
    assert!(!core.saving_files());
    assert!(core.select_project(imported.clone(), core.revoke_delivery()));
    core.start_files(&imported, folder.path(), core.delivery_epoch()).unwrap();
    core.config().set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
    let mark = run.ui.lines().len();
    core.deliver_transcription(Source::Mic, heard("pending", "English"), None);
    assert_eq!(run.ui.wait_endpoint(mark, "/run/transcription_send_mic_message")["result"]["delivery_reason"], "held");
    run.chat("typed", "local");
    core.stop_files();
    assert_eq!(run.chatbox_text(Duration::from_millis(100)), None);
    run.ui.stop();
    let mut names: Vec<_> =
        std::fs::read_dir(folder.path()).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_file()).collect();
    names.sort();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(std::fs::read_to_string(&names[0]).unwrap(), "local\n");
}

#[test]
fn output_routes_are_read_after_translation_and_between_logs() {
    for planned in [false, true] {
        let run = start_route(json!({"OVERLAY_SMALL_LOG": true, "OVERLAY_LARGE_LOG": true}), None, None, Some(planned));
        run.translate_with_deepl();
        let core = run.ui.backend.core().clone();
        let config = core.config();
        config.set("ENABLE_TRANSCRIPTION_SEND", json!(true)).unwrap();
        config.set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
        config.set("ENABLE_OCR_CAPTURE", json!(true)).unwrap();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let seen = logs.clone();
        let settings = config.clone();
        core.set_message_hooks(Some(Arc::new(move |event: &OverlayMessage| {
            if event.kind == "speaker" {
                settings.set("ROUTE_SWITCHES", json!({"speaker_caption":{"on":false}})).unwrap();
            }
            seen.lock().unwrap().push((event.kind, event.log));
            Ok(())
        })), None);
        for (source, text, route, on) in [(Source::Mic, "朝", "mic_chatbox", true), (Source::Ocr, "morning", "ocr_caption", false)] {
            config.set("ROUTE_SWITCHES", json!({(route):{"on":!on}})).unwrap();
            let before = run.fake.seen_under(TRANSLATE).len();
            let release = hold_translation(&run.fake, text);
            let worker = core.clone();
            let delivery = std::thread::spawn(move || worker.deliver_transcription(source, heard(text, if on { "Japanese" } else { "English" }), None));
            eventually("translating", || run.fake.seen_under(TRANSLATE).len() > before);
            config.set("ROUTE_SWITCHES", json!({(route):{"on":on}})).unwrap();
            release.send(()).unwrap();
            assert!(delivery.join().unwrap());
        }
        assert!(run.chatbox_text(Duration::from_secs(2)).unwrap().contains('朝'));
        core.deliver_transcription(Source::Speaker, heard("evening", "English"), None);
        assert_eq!(*logs.lock().unwrap(), [("mic", OverlayLog::Large), ("speaker", OverlayLog::Small)]);
        run.ui.stop();
    }
}

#[test]
fn disabling_only_translation_while_osc_waits_sends_the_original() {
    let run = start(json!({"SEND_ONLY_TRANSLATED_MESSAGES": true}), None);
    run.translate_with_deepl();
    let osc = run.osc.last();
    osc.hold_sends(true);
    let mark = run.ui.send("/run/send_message_box", Some(json!({"id": "held", "message": "朝"})));
    eventually("the translated chat waiting for OSC", || osc.sends_waiting.load(std::sync::atomic::Ordering::SeqCst) == 1);
    run.ui.backend.core().config().set("ROUTE_SWITCHES", json!({"chat_chatbox":{"translate":false}})).unwrap();
    osc.hold_sends(false);
    let answer = run.ui.wait_endpoint(mark, "/run/send_message_box");
    assert_eq!(answer["result"]["translations"][0]["message"], "deepl-free:EN-US:朝");
    assert_ne!(answer["result"]["delivery_reason"], "vrchat_off");
    assert_eq!(run.chatbox_text(Duration::from_secs(2)).as_deref(), Some("朝"));
    run.ui.stop();
}

#[test]
fn queued_small_log_uses_the_translation_switch_at_draw_time() {
    use astarot_core::controller::messages::REALTIME_SPEAKER;
    let run = start(json!({"OVERLAY_SMALL_LOG": true, "OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES": true}), None);
    let core = run.ui.backend.core();
    core.config().set("ENABLE_TRANSCRIPTION_RECEIVE", json!(true)).unwrap();
    run.translate_with_deepl();
    let route = |translate: bool| {
        run.ui.ok("/set/data/route_switches", Some(json!({"speaker_caption": {"translate": translate}})));
    };
    for translate in [false, true] {
        route(!translate);
        let (entered, waiting) = channel();
        let (resume, held) = channel();
        let held = Mutex::new(held);
        core.set_message_hooks(Some(Arc::new(move |_| {
            entered.send(()).unwrap();
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
            Ok(())
        })), None);
        core.process_message(&REALTIME_SPEAKER, "block", Some("English"), None, None, None).unwrap();
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        let (shown, pictures) = channel();
        core.set_message_hooks(Some(Arc::new(move |event| {
            shown.send(event.clone()).unwrap();
            Ok(())
        })), None);
        core.process_message(&REALTIME_SPEAKER, "hello", Some("English"), None, None, None).unwrap();
        route(translate);
        resume.send(()).unwrap();
        let queued = core.overlay_captions_queued();
        eventually("small log processed", || core.overlay_captions_drawn(queued));
        let event = pictures.try_recv().expect("the queued final was dropped");
        assert_eq!(event.message.as_deref(), (!translate).then_some("hello"));
        assert_eq!(event.translations.len(), usize::from(translate));
        assert_eq!(event.only_translated, translate);
    }
    run.ui.stop();
}
