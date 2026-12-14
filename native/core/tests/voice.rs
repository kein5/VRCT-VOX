//! TTS, direct voice, voice conversion and the voice route over the connection the UI uses:
//! the controller parts of `tests/voice/test_tts_toggle.py`, `test_tts_toggle_server.py`,
//! `test_spoken_controls.py`, `test_direct_voice_controller.py`, `test_io_flow_controller.py`,
//! `test_managed_controller.py`, `test_vc_runtime_setup.py` and
//! [`src-python/test/test_voice_settings_patches.py`], [`test_voice_route_monitor_mute.py`].
//!
//! Speech servers are fakes on loopback ports (`common::fake_tts`) or the speech.cpp stand-in
//! (`fake-speech-core`); outputs, microphones and the managed route's gate are in memory
//! (`common::fake_voice`); the RVC worker is the `fake-rvc-worker` stand-in. No model, GPU,
//! audio device or network outside this PC.
//!
//! [`src-python/test/test_voice_settings_patches.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_voice_settings_patches.py
//! [`test_voice_route_monitor_mute.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_voice_route_monitor_mute.py

mod common;

use common::fake_audio::FakeAudio;
use common::fake_tts::FakeTts;
use common::fake_voice::{source, wasapi, FakeVoice, MonitorFault, MANAGED_VC};
use common::net::{eventually, eventually_or};
use common::{error_code, rvc_files, Setup, Ui};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use astarot_core::config::Platform;
use astarot_core::controller::resource_budget::Machine;
use astarot_speech_server::server::Launch;
use astarot_test_fakes::archive::zip;
use astarot_voice_conversion::runtime::{Asset, Library, Runtime};

const OUTPUT: &str = "Windows WASAPI: CABLE Input (VB-Audio Virtual Cable)";

struct Run {
    ui: Ui,
    voice: FakeVoice,
}

fn start_with(saved: Value, platform: Platform, voice: FakeVoice, audio: FakeAudio, launch: bool) -> Run {
    start_route(saved, platform, voice, audio, launch, None)
}

fn start_route(saved: Value, platform: Platform, voice: FakeVoice, audio: FakeAudio, launch: bool, planned: Option<bool>) -> Run {
    let mut setup = Setup { saved: Some(saved), platform, ..Setup::default() };
    if let Some(planned) = planned { setup.services.transcription.caption_plan = planned; }
    setup.services.voice = voice.platform();
    setup.services.audio = audio.platform();
    if launch {
        setup.services.speech_server_launch = Arc::new(|_| {
            let mut launch = Launch::fixed(env!("CARGO_BIN_EXE_fake-speech-core"));
            launch.start_timeout = Duration::from_secs(10);
            launch
        });
    }
    let ui = Ui::with(setup);
    ui.ready();
    Run { ui, voice }
}

fn start(saved: Value, platform: Platform) -> Run {
    start_with(saved, platform, FakeVoice::new(), FakeAudio::new(), false)
}

impl Run {
    fn status(&self) -> Value {
        self.ui.ok("/get/data/voice_status", None)
    }

    fn generation(&self) -> Value {
        self.status()["tts_generation"].clone()
    }

    fn enable(&self) -> Value {
        let generation = self.generation();
        self.ui.request("/run/enable_tts", Some(json!({ "generation": generation })))
    }

    fn settings(&self, mut changes: Value) -> Value {
        // New settings start on the bundled server (#566). These runs speak through fake servers
        // at the URLs they give, so a URL also chooses the external server, as in the settings page.
        for role in ["japanese", "multilingual"] {
            if changes.get(format!("{role}_url")).is_some() && changes.get(format!("{role}_server")).is_none() {
                changes[format!("{role}_server")] = json!("external");
            }
        }
        self.ui.request("/set/data/voice_settings", Some(changes))
    }

    fn played_on(&self, device: &str) -> usize {
        self.voice.played().iter().filter(|p| p.device == device).map(|p| p.bytes.len()).sum()
    }

    fn process_log(&self) -> String {
        self.ui.flush_log();
        std::fs::read_to_string(self.ui.dir.join("logs").join("process.log")).unwrap_or_default()
    }
}

/// Speech of the original chat, to `OUTPUT`, from a fake speech.cpp server for Japanese.
fn speaking(run: &Run, server: &FakeTts) {
    let answer = run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": server.url }));
    assert_eq!(answer["status"], 200, "{answer}");
    let answer = run.enable();
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(answer["result"]["tts_enabled"], true);
}

#[test]
fn tts_starts_off_and_its_switch_names_each_blocking_condition() {
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(0.2);
    let status = run.status();
    assert_eq!((status["tts_enabled"].clone(), status["muted"].clone(), status["tts_server_starting"].clone()), (json!(false), json!(false), json!(false)));
    for bad in [json!(null), json!({}), json!({ "generation": -1 }), json!({ "generation": true }), json!({ "generation": 0, "x": 1 })] {
        let answer = run.ui.request("/run/enable_tts", Some(bad));
        assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "invalid_tts_toggle"));
    }
    assert_eq!(error_code(&run.enable()), "tts_source_not_selected");

    // A mode needs an output; a refusal answers what the UI shows and changes nothing.
    let refused = run.settings(json!({ "mode": "original" }));
    assert_eq!(refused, json!({ "status": 400, "endpoint": "/set/data/voice_settings", "result": { "error_code": "VOICE_SETTINGS_INVALID", "message": "Invalid voice settings; select an output and local server.", "data": null } }));
    assert_eq!(error_code(&run.settings(json!({ "routing": "managed", "output_device": OUTPUT }))), "VOICE_SETTINGS_INVALID", "no managed route on Windows");
    assert_eq!(error_code(&run.settings(json!({ "unknown": "x" }))), "VOICE_SETTINGS_INVALID");
    assert_eq!(run.ui.ok("/get/data/voice_settings", None)["mode"], "off");

    let old = run.generation();
    let saved = run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": server.url }));
    assert_eq!(saved["result"]["mode"], "original");
    // Saving starts a new epoch: an ON decided before it is refused.
    assert_eq!(error_code(&run.ui.request("/run/enable_tts", Some(json!({ "generation": old })))), "tts_state_changed");
    server.set_healthy(false);
    assert_eq!(error_code(&run.enable()), "speech_server_not_ready");
    server.set_healthy(true);
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    // Translated speech needs translation on.
    run.ui.ok("/run/disable_tts", None);
    run.settings(json!({ "mode": "translated" }));
    assert_eq!(error_code(&run.enable()), "tts_translation_not_ready");
    // The settings were saved, with the masked instructions never logged.
    eventually("the voice settings are saved", || run.ui.saved()["VOICE_SETTINGS"]["mode"] == "translated");
    assert!(!run.process_log().contains(&server.url), "the server address of the voice settings reached the log");
    run.ui.stop();
}

#[test]
fn typed_chat_is_spoken_once_to_the_chosen_output_and_never_logged() {
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(0.2);
    speaking(&run, &server);
    let mark = run.ui.lines().len();
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "spoken words" })));
    eventually("the speech is played", || run.voice.played().iter().any(|p| p.device == OUTPUT && p.closed && p.bytes.len() >= 4800 * 2));
    let request = server.requests().pop().unwrap();
    assert_eq!((request["input"].as_str(), request["language"].as_str(), request["response_format"].as_str()), (Some("spoken words"), Some("ja"), Some("pcm")));
    let played = run.voice.played().into_iter().find(|p| p.device == OUTPUT).unwrap();
    assert_eq!((played.rate, played.channels), (24000, 1));
    eventually("the bus counts it", || run.status()["completed"] == 1);
    // The monitor is off (the default): nothing is opened for it (`disabled_monitor_opens_no_stream`).
    assert!(run.voice.played().iter().all(|p| !p.device.starts_with("monitor:")), "a monitor was opened while it was off");
    // The flow panel's trace: queued, then playing, with the input's text only there.
    let traces = || run.ui.on(mark, "/run/io_trace");
    eventually("the trace says the speech played", || traces().iter().any(|t| t["result"]["outputs"]["speech"]["state"] == "playing"));
    assert_eq!(traces()[0]["result"]["input"], "chat");
    // The same message twice is spoken once (`duplicates`).
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "spoken words" })));
    eventually("the duplicate is counted", || run.status()["duplicates"] == 1);
    let log = run.process_log();
    assert!(!log.contains("spoken words"), "the text reached the log");
    assert!(!log.contains("/run/io_trace"));
    run.ui.stop();
}

#[test]
fn japanese_speech_reads_the_terms_with_their_readings() {
    // #446: the built-in "VRChat=ブイアールチャット,…" and a term of the user's.
    let saved = json!({ "REALTIME_ASR_SETTINGS": { "vocabulary": { "builtin": true, "terms": ["猫丸=ねこまる"] } } });
    let run = start(saved, Platform::Windows);
    let server = FakeTts::speechcpp(0.2);
    speaking(&run, &server);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "猫丸とVRChatで" })));
    eventually("the speech is asked for", || !server.requests().is_empty());
    assert_eq!(spoken_inputs(&server)[0], "ねこまるとブイアールチャットで");
    run.ui.stop();
}

#[test]
fn the_tags_typed_in_a_message_reach_speech_as_they_were_typed() {
    // #1998: Irodori-TTS v5 reads tags written in the text. The readings of the terms change the
    // words spoken, never the words of a tag, which the built-in "Public" would otherwise be.
    let saved = json!({ "REALTIME_ASR_SETTINGS": { "vocabulary": { "builtin": true, "terms": [] } } });
    let run = start(saved, Platform::Windows);
    let server = FakeTts::speechcpp(0.2);
    speaking(&run, &server);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "[public speech]VRChatで<whisper>Publicの</whisper>話" })));
    eventually("the speech is asked for", || !server.requests().is_empty());
    assert_eq!(spoken_inputs(&server)[0], "[public speech]ブイアールチャットで<whisper>パブリックの</whisper>話");
    run.ui.stop();
}

/// A typed message through the core to a real `speech serve` of Irodori-TTS v5 (#1998), with the
/// voice described in words, a tag before each text, tags typed in the message and a term: the
/// speech plays. Then a description of kanji, within the 500 characters the settings take but past
/// the 256 tokens v5 takes, fails by its field. Ignored by default: the model is a download under its
/// own terms, never part of the repository or CI.
///
/// ```text
/// speech serve irodori-tts-v5 --port 18531
/// ASTAROT_SPEECHCPP_V5_URL=http://127.0.0.1:18531 cargo test -p astarot-core --test voice -- --ignored irodori_tts_v5
/// ```
#[test]
#[ignore = "needs speech serve with Irodori-TTS v5"]
fn a_message_is_spoken_by_a_real_irodori_tts_v5_with_its_description_and_tags() {
    let url = std::env::var("ASTAROT_SPEECHCPP_V5_URL").expect("set ASTAROT_SPEECHCPP_V5_URL to run this test");
    // A model's first request can take longer than the fakes' 5 s.
    let wait = |what: &str, condition: &dyn Fn() -> bool, run: &Run| {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !condition() {
            assert!(std::time::Instant::now() < deadline, "{what} did not happen within 60 s; voice status {}", run.status());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let run = start(json!({ "REALTIME_ASR_SETTINGS": { "vocabulary": { "builtin": true, "terms": [] } } }), Platform::Windows);
    let answer = run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": url, "japanese_voice": "none", "japanese_seed": "1",
        "japanese_voice_caption": "落ち着いた低い声の中年男性", "japanese_style_tag": "calm, measured narration" }));
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "v5-1", "message": "[public speech]VRChatで<whisper>ここだけの話ですが、</whisper>午後は晴れます。" })));
    wait("the speech completes", &|| run.status()["completed"] == 1, &run);
    let played = run.voice.played().into_iter().find(|p| p.device == OUTPUT).unwrap();
    let seconds = played.bytes.len() as f64 / 2.0 / f64::from(played.channels) / f64::from(played.rate);
    eprintln!("{seconds:.2} s of speech at {} Hz", played.rate);
    assert!(seconds > 1.0, "at least a second of speech");

    let kanji: String = "低音域豊潤渋味深淵声質重厚感溢中年紳士穏和落着朗読調".chars().cycle().take(500).collect();
    let answer = run.settings(json!({ "japanese_voice_caption": kanji }));
    assert_eq!(answer["status"], 200, "{answer}");
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "v5-2", "message": "明日は晴れです。" })));
    wait("the speech fails by its field", &|| run.status()["last_error"] == "tts_voice_caption_refused", &run);
    run.ui.stop();
}

// #792: a built-in term the user took out is no longer read with its reading, and one whose readings
// they changed is read with theirs. The settings page lists the built-in terms it can change.
#[test]
fn speech_follows_the_users_changes_of_the_built_in_terms() {
    let saved = json!({ "REALTIME_ASR_SETTINGS": { "vocabulary": { "builtin": true, "terms": ["Friends+=ふれぷら"], "removed": ["VRChat"] } } });
    let run = start(saved, Platform::Windows);
    let builtin = run.ui.ok("/get/data/builtin_vocabulary", None);
    let terms = builtin["terms"].as_array().unwrap();
    assert!(terms.iter().any(|t| t == "VRChat=ブイアールチャット,ブイチャ"), "the list is the shipped one, without the user's changes");
    assert!(terms.iter().any(|t| t == "Friends+=フレンドプラス,フレプラ"));
    let settings = run.ui.ok("/get/data/realtime_asr_settings", None);
    assert_eq!(settings["vocabulary"]["removed"], json!(["VRChat"]));
    let server = FakeTts::speechcpp(0.2);
    speaking(&run, &server);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "VRChatでFriends+のQuest" })));
    eventually("the speech is asked for", || !server.requests().is_empty());
    assert_eq!(spoken_inputs(&server)[0], "VRChatでふれぷらのクエスト");
    run.ui.stop();
}

// #792: the dictionary the settings page shows is written out as the file the page reads back, in
// a folder of its own beside the settings. What is written is checked as a saved dictionary is,
// and none of it reaches the log.
#[test]
fn the_dictionary_is_written_out_to_a_file_the_settings_read_back() {
    let run = start(json!({}), Platform::Windows);
    let vocabulary = json!({ "builtin": true, "terms": ["猫丸 = ねこまる", "Quest=くえすと"], "removed": ["Vket"] });
    let answer = run.ui.ok("/run/export_vocabulary", Some(vocabulary));
    let file = answer["file"].as_str().unwrap();
    assert!(file.starts_with("vocabulary-") && file.ends_with(".txt"), "{file}");
    let text = std::fs::read_to_string(run.ui.dir.join("exports").join(file)).unwrap();
    // The dictionary in use (#792): the user's terms first, then the built-in terms; the one taken
    // out is not written.
    let lines: Vec<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
    assert_eq!(lines, astarot_transcription::speechcpp::merged_terms(&json!({ "builtin": true,
        "terms": ["猫丸=ねこまる", "Quest=くえすと"], "removed": ["Vket"] })));
    assert_eq!(lines[..2], ["猫丸=ねこまる", "Quest=くえすと"]);
    assert!(lines.iter().any(|line| line.starts_with("VRChat=")) && !lines.iter().any(|line| line.starts_with("Vket")));
    // #2134: a term that starts with `#` is written so that it reads back as a term, not a note.
    let hashed = run.ui.ok("/run/export_vocabulary", Some(json!({ "builtin": false, "terms": ["#tag=はっしゅたぐ", "猫丸"] })));
    let text = std::fs::read_to_string(run.ui.dir.join("exports").join(hashed["file"].as_str().unwrap())).unwrap();
    assert_eq!(astarot_transcription::speechcpp::terms_in(&text), ["#tag=はっしゅたぐ", "猫丸"]);
    let refused = run.ui.request("/run/export_vocabulary", Some(json!({ "terms": ["a,b"] })));
    assert_eq!((refused["status"].as_u64(), &refused["result"]["error_code"]), (Some(400), &json!("realtime_vocabulary_invalid")));
    let log = run.process_log();
    assert!(!log.contains("猫丸") && !log.contains("くえすと"), "a term reached process.log");
    run.ui.stop();
}

/// A server on this PC that answers every request with `answer`, a whole HTTP response.
fn answering(answer: &'static [u8]) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut head = [0u8; 2048];
            let _ = stream.read(&mut head);
            let _ = stream.write_all(answer);
        }
    });
    format!("http://127.0.0.1:{port}")
}

// #2049: a dictionary file read from a URL. The core fetches it and hands its text to the settings
// page, which reads it as a file it picked; neither the URL nor the terms reach the log.
#[test]
fn a_dictionary_is_read_from_a_url_for_the_settings_page() {
    let run = start(json!({}), Platform::Windows);
    let base = answering("HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 20\r\nConnection: close\r\n\r\n猫丸=ねこまる\n".as_bytes());
    let url = format!("{base}/secret-dictionary.txt");
    let answer = run.ui.ok("/run/fetch_vocabulary", Some(json!({ "url": format!("  {url} ") })));
    assert_eq!(answer, json!({ "text": "猫丸=ねこまる\n" }));
    let page = answering(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 6\r\nConnection: close\r\n\r\n<html>");
    // One byte over the 3 MB a picked file may have.
    let mut large = format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", 3 * 1024 * 1024 + 1).into_bytes();
    large.resize(large.len() + 3 * 1024 * 1024 + 1, b'a');
    let large = answering(Box::leak(large.into_boxed_slice()));
    for (data, code) in [
        (json!({ "url": format!("{page}/") }), "realtime_vocabulary_unreadable"),
        (json!({ "url": format!("{large}/") }), "realtime_vocabulary_too_large"),
        (json!({ "url": "http://example.com/terms.txt" }), "realtime_vocabulary_url_invalid"),
        (json!({}), "realtime_vocabulary_url_invalid"),
        // Nothing listens there (the test's network reaches only this PC).
        (json!({ "url": "https://example.com/terms.txt" }), "realtime_vocabulary_fetch_failed"),
    ] {
        let refused = run.ui.request("/run/fetch_vocabulary", Some(data.clone()));
        assert_eq!((refused["status"].as_u64(), &refused["result"]["error_code"]), (Some(400), &json!(code)), "{data}");
    }
    let log = run.process_log();
    assert!(!log.contains("猫丸") && !log.contains("secret-dictionary"), "the URL or a term reached process.log");
    run.ui.stop();
}

// CT-21 (docs/spec/contracts.md): speech queued before a stop does not play later.
#[test]
fn a_stop_or_mute_cancels_speech_and_a_stale_stamp_is_refused() {
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    speaking(&run, &server);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "long", "message": "a long one" })));
    eventually("speech plays", || run.played_on(OUTPUT) > 0);
    let before = run.generation();
    let stopped = run.ui.ok("/run/stop_voice", None);
    assert_ne!(stopped["tts_generation"], before, "a stop starts a new epoch");
    eventually("the speech is cancelled", || run.status()["cancelled"] == 1 && run.status()["active"] == false);
    assert_eq!(run.status()["tts_enabled"], true, "a stop is not OFF");

    // A message stamped before a stop is not spoken after it, though its text still goes out.
    let core = run.ui.backend.core().clone();
    let mut data = json!({ "id": "stale", "message": "too late" });
    core.stamp("/run/send_message_box", &mut data);
    run.ui.ok("/run/stop_voice", None);
    let accepted = run.status()["accepted"].clone();
    let answer = run.ui.backend.dispatcher().call(Some("/run/send_message_box"), &data);
    assert_eq!(answer.result["original"]["message"], "too late");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(run.status()["accepted"], accepted, "the stale speech was queued");

    // Mute: speech stops, the switch refuses ON, the mute is kept for the next start.
    let route = run.ui.ok("/run/mute_voice", None);
    assert_eq!((route["requested_muted"].clone(), route["covers_direct"].clone()), (json!(true), json!(true)));
    eventually("the bus is muted", || run.status()["muted"] == true);
    assert_eq!(error_code(&run.enable()), "voice_route_muted");
    eventually("the mute is saved", || std::fs::read_to_string(run.ui.dir.join("voice_mute_state.json")).is_ok_and(|t| t.contains("true")));
    // The virtual microphone check is refused while muted.
    assert_eq!(run.ui.request("/run/virtual_mic_test", Some(json!({ "output": "x", "input": "y" })))["status"], 409);
    // The route takes a resume only once the mute is confirmed, which can come after it is saved
    // (voice_route_not_ready before).
    eventually("the mute is confirmed", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    let resumed = run.ui.ok("/run/resume_voice", None);
    assert_eq!(resumed["requested_muted"], false);
    eventually("the bus is unmuted", || run.status()["muted"] == false);
    eventually("the resume is confirmed", || run.ui.ok("/get/data/voice_route", None)["phase"] == "open");
    // OFF.
    let off = run.ui.ok("/run/disable_tts", None);
    assert_eq!(off["tts_enabled"], false);
    run.ui.stop();
}

/// The inputs the server was asked to speak, in order.
fn spoken_inputs(server: &FakeTts) -> Vec<String> {
    server.requests().iter().map(|r| r["input"].as_str().unwrap_or_default().to_owned()).collect()
}

#[test]
fn speech_starts_while_the_server_still_streams_and_messages_follow_in_order() {
    // #279: the start delay and speech one after another (`test_scheduler.py`,
    // `test_tts.py::test_audio_arrives_before_response_completes` through the endpoints).
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(1.5);
    server.set_pace(Duration::from_millis(15));
    speaking(&run, &server);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "o-1", "message": "first" })));
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "o-2", "message": "second" })));
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "o-3", "message": "third" })));
    // The first audio plays before the server has sent the whole answer.
    eventually("the first speech is audible", || run.played_on(OUTPUT) > 0);
    eventually("the others wait", || run.status()["queued"] == 2);
    // The bus records the start delay right after the first write returns.
    eventually("the start delay is reported", || run.status()["last_first_write_ms"].is_number());
    let status = run.status();
    assert_eq!((status["active"].clone(), status["completed"].clone()), (json!(true), json!(0)), "{status}");
    assert_eq!(spoken_inputs(&server), ["first"], "a later message was asked for while the first one speaks");

    // Each message is spoken whole, once, in the order it came.
    server.set_pace(Duration::ZERO);
    eventually("all three are spoken", || run.status()["completed"] == 3);
    assert_eq!(spoken_inputs(&server), ["first", "second", "third"]);
    let whole = (24000.0 * 1.5) as usize * 2;
    assert_eq!(run.played_on(OUTPUT), whole * 3, "a message was cut or played twice");
    assert!(run.voice.played().iter().filter(|p| p.device == OUTPUT).all(|p| p.closed));
    let status = run.status();
    assert_eq!((status["dropped"].clone(), status["cancelled"].clone(), status["errors"].clone(), status["queued"].clone()), (json!(0), json!(0), json!(0), json!(0)), "{status}");
    run.ui.stop();
}

// CT-21 (docs/spec/contracts.md): a stop cuts speech and its queue and keeps TTS on.
#[test]
fn a_stop_cuts_the_speech_and_empties_the_queue_and_the_next_message_speaks() {
    // #279: an interruption (`test_scheduler.py::test_bounded_queue_cancel_and_old_generation`,
    // `test_stopping_speech_is_not_reported_as_expired` through `/run/stop_voice`).
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    speaking(&run, &server);
    for (id, message) in [("c-1", "cut"), ("c-2", "waiting one"), ("c-3", "waiting two")] {
        run.ui.ok("/run/send_message_box", Some(json!({ "id": id, "message": message })));
    }
    eventually("speech plays", || run.played_on(OUTPUT) > 0);
    eventually("the others wait", || run.status()["queued"] == 2);
    run.ui.ok("/run/stop_voice", None);
    eventually("the speech stops", || run.status()["active"] == false);
    let status = run.status();
    assert_eq!(
        (status["cancelled"].clone(), status["dropped"].clone(), status["expired"].clone(), status["queued"].clone(), status["completed"].clone(), status["errors"].clone()),
        (json!(1), json!(2), json!(0), json!(0), json!(0), json!(0)),
        "{status}"
    );
    assert!(run.played_on(OUTPUT) < (24000 * 3) * 2, "the speech played to its end");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(spoken_inputs(&server), ["cut"], "a message waiting at the stop was spoken");

    // The switch stays on, and a message sent after the stop speaks.
    assert_eq!(run.status()["tts_enabled"], true);
    server.set_pace(Duration::ZERO);
    server.set_seconds(0.1);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "c-4", "message": "after" })));
    eventually("the next message is spoken", || run.status()["completed"] == 1);
    assert_eq!(spoken_inputs(&server), ["cut", "after"]);
    run.ui.stop();
}

// CT-21 (docs/spec/contracts.md): a stop leaves the mute as it was, off or on, and TTS on.
#[test]
fn a_stop_of_the_speech_leaves_the_mute_as_it_was() {
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    speaking(&run, &server);
    let muted = |run: &Run| {
        let route = run.ui.ok("/get/data/voice_route", None);
        (route["requested_muted"].clone(), run.status()["muted"].clone(), run.status()["tts_enabled"].clone())
    };

    // Not muted: a stop cuts the speech and does not mute.
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "k-1", "message": "cut" })));
    eventually("speech plays", || run.played_on(OUTPUT) > 0);
    assert_eq!(muted(&run), (json!(false), json!(false), json!(true)));
    run.ui.ok("/run/stop_voice", None);
    eventually("the speech stops", || run.status()["active"] == false);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(muted(&run), (json!(false), json!(false), json!(true)), "a stop muted the voice or turned TTS off");

    // Muted: a stop does not resume, and the saved mute stays on.
    run.ui.ok("/run/mute_voice", None);
    eventually("the mute is confirmed", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    eventually("the mute is saved", || std::fs::read_to_string(run.ui.dir.join("voice_mute_state.json")).is_ok_and(|t| t.contains("true")));
    run.ui.ok("/run/stop_voice", None);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(muted(&run), (json!(true), json!(true), json!(true)), "a stop resumed the voice or turned TTS off");
    assert_eq!(run.ui.ok("/get/data/voice_route", None)["phase"], "muted");
    let saved = std::fs::read_to_string(run.ui.dir.join("voice_mute_state.json")).unwrap();
    assert!(saved.contains("true"), "the saved mute changed: {saved}");
    run.ui.stop();
}

#[test]
fn saving_the_voice_settings_cuts_the_speech_but_keeps_the_switch() {
    // The `configure` stop of `test_tts_playback_ownership.py`, through `/set/data/voice_settings`.
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    speaking(&run, &server);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "s-1", "message": "cut by a save" })));
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "s-2", "message": "waiting" })));
    eventually("speech plays", || run.played_on(OUTPUT) > 0);
    let before = run.generation();
    let saved = run.settings(json!({ "japanese_voice": "other" }));
    assert_eq!(saved["status"], 200, "{saved}");
    assert_ne!(run.generation(), before, "a save starts a new epoch");
    eventually("the speech stops", || run.status()["active"] == false);
    let status = run.status();
    assert_eq!((status["cancelled"].clone(), status["dropped"].clone(), status["tts_enabled"].clone()), (json!(1), json!(1), json!(true)), "{status}");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(spoken_inputs(&server), ["cut by a save"]);
    run.ui.stop();
}

// CT-23 (docs/spec/contracts.md): the mute stays on after a restart.
#[test]
fn the_mute_survives_a_restart_and_a_broken_record_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("voice_mute_state.json"), r#"{"version": 1, "muted": true}"#).unwrap();
    let mut setup = Setup { dir: Some(dir.path().to_path_buf()), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = FakeVoice::new().platform();
    let ui = Ui::with(setup);
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/voice_status"]["muted"], true);
    assert_eq!(snapshot["/get/data/voice_route"]["requested_muted"], true);
    ui.stop();

    std::fs::write(dir.path().join("voice_mute_state.json"), "not json").unwrap();
    let mut setup = Setup { dir: Some(dir.path().to_path_buf()), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = FakeVoice::new().platform();
    let ui = Ui::with(setup);
    let route = ui.ready()["/get/data/voice_route"].clone();
    assert_eq!((route["requested_muted"].clone(), route["ready"].clone(), route["error"].clone()), (json!(true), json!(false), json!("mute_state_unavailable")));
    assert_eq!(route["phase"], "unavailable");
    assert_eq!(error_code(&ui.request("/run/resume_voice", None)), "voice_route_not_ready");
    ui.stop();
}

#[test]
fn the_managed_route_follows_the_os_gate_on_linux() {
    let voice = FakeVoice::new();
    let gate = voice.gate();
    let run = start_with(json!({}), Platform::Linux, voice, FakeAudio::new(), false);
    // Choosing the managed route mutes until the gate confirms, and the gate is closed.
    let saved = run.settings(json!({ "routing": "managed" }));
    assert_eq!(saved["status"], 200, "{saved}");
    eventually("the managed route is ready", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    let route = run.ui.ok("/get/data/voice_route", None);
    assert_eq!((route["managed"].clone(), route["requested_muted"].clone(), route["covers_direct"].clone()), (json!(true), json!(true), json!(false)));
    assert!(*gate.source_muted.lock().unwrap());
    run.ui.ok("/run/resume_voice", None);
    eventually("the gate opens", || !*gate.source_muted.lock().unwrap() && run.ui.ok("/get/data/voice_route", None)["observed_muted"] == false);
    assert_eq!(run.ui.ok("/get/data/voice_route", None)["phase"], "open");
    // An unknown OS state is not success: the route mutes and waits for another resume.
    gate.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    run.ui.ok("/run/mute_voice", None);
    eventually("the failure is reported", || run.ui.ok("/get/data/voice_route", None)["error"] == "managed_endpoint_missing_or_invalid");
    // The worker keeps muting while the control fails: no resume is taken.
    assert_eq!(run.ui.ok("/get/data/voice_route", None)["phase"], "faulted");
    assert_eq!(run.status()["muted"], true);
    gate.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    // Linux direct voice goes into the managed route, never to a device; it needs the route.
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!(state["output_route"], "managed");
    let mic = source("Mic").id.to_json();
    assert_eq!(run.ui.request("/run/start_direct_voice", Some(json!({ "source": mic })))["status"], 200);
    assert_eq!(run.voice.passthrough_starts(), vec![None]);
    run.ui.ok("/run/stop_direct_voice", None);
    // Leaving the managed route while direct voice runs needs a stop first; then it is left.
    assert_eq!(run.settings(json!({ "routing": "external" }))["status"], 200);
    assert_eq!(error_code(&run.ui.request("/run/start_direct_voice", Some(json!({ "source": mic })))), "source_bridge_managed_required");
    run.ui.stop();
}

/// ADR-014, 2.8: the core's own managed route of an earlier version is made again under the
/// new names at the start, and the user is told once to choose the new microphone in VRChat,
/// until they close the notice. The new microphone starts muted.
#[test]
fn the_renamed_virtual_microphone_is_told_until_the_notice_is_closed() {
    let voice = FakeVoice::new();
    let gate = voice.gate();
    gate.retires.store(true, Ordering::SeqCst);
    let run = start_with(json!({ "VOICE_SETTINGS": { "routing": "managed" } }), Platform::Linux, voice, FakeAudio::new(), false);
    eventually("the route is ready", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    let route = run.ui.ok("/get/data/voice_route", None);
    assert_eq!(route["notice"], "managed_route_renamed", "{route}");
    assert_eq!(route["requested_muted"], true);
    assert!(*gate.source_muted.lock().unwrap());
    eventually("the notice is kept for the next start", || run.ui.saved()["MANAGED_ROUTE_RENAME_NOTICE_PENDING"] == true);
    assert!(run.process_log().contains("[voice] the managed route retired its legacy units"));
    // Closing it answers with the route, without the notice, and saves that.
    let closed = run.ui.ok("/set/disable/managed_route_rename_notice", None);
    assert!(closed.get("notice").is_none(), "{closed}");
    assert_eq!(closed["managed"], true);
    assert!(run.ui.ok("/get/data/voice_route", None).get("notice").is_none());
    eventually("the closed notice is saved", || run.ui.saved()["MANAGED_ROUTE_RENAME_NOTICE_PENDING"] == false);
    run.ui.stop();
}

#[test]
fn a_new_install_or_a_route_without_old_units_has_no_notice() {
    let run = start_with(json!({ "VOICE_SETTINGS": { "routing": "managed" } }), Platform::Linux, FakeVoice::new(), FakeAudio::new(), false);
    eventually("the route is ready", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    assert!(run.ui.ok("/get/data/voice_route", None).get("notice").is_none());
    run.ui.stop();
}

#[test]
fn speech_servers_the_switch_starts_are_its_own_and_go_with_it() {
    let models = tempfile::tempdir().unwrap();
    let model = models.path().join("tts.gguf");
    std::fs::write(&model, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
    let row = |model: &str| json!({ "model": model, "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let speech = json!({ "version": 1, "profiles": { "japanese": row(model.canonicalize().unwrap().to_str().unwrap()), "multilingual": row(""), "asr": row("") } });
    let saved = json!({ "SPEECH_SERVER_SETTINGS": speech, "VOICE_SETTINGS": { "mode": "original", "output_device": OUTPUT, "japanese_server": "bundled" } });
    let run = start_with(saved, Platform::Windows, FakeVoice::new(), FakeAudio::new(), true);
    let core = run.ui.backend.core().clone();
    assert!(core.voice_target_idle("japanese"));
    let on = run.enable();
    assert_eq!(on["status"], 200, "{on}");
    let state = run.ui.ok("/get/data/speech_server_state", None);
    assert_eq!(state["japanese"]["state"], "ready");
    // Requests to the server the app started end with it; its port is not probed.
    let port: u16 = state["japanese"]["base_url"].as_str().and_then(|url| url.rsplit(':').next()).and_then(|port| port.parse().ok()).expect("a ready server has an address");
    let address = ("127.0.0.1".to_owned(), port);
    assert!(astarot_tts::listener::listener_monitors().owned(&address).is_some(), "the started server is not owned");
    assert!(!core.voice_target_idle("japanese"), "a model download must not replace the model TTS uses");
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "b-1", "message": "bundled" })));
    eventually("the bundled server's speech plays", || run.played_on(OUTPUT) >= 9600);
    // OFF stops the server the switch started.
    run.ui.ok("/run/disable_tts", None);
    eventually("the server stops", || run.ui.ok("/get/data/speech_server_state", None)["japanese"]["state"] == "stopped");
    assert!(core.voice_target_idle("japanese"));
    assert!(astarot_tts::listener::listener_monitors().owned(&address).is_none(), "a stopped server is still owned");
    // A server started from Settings is not the switch's: OFF leaves it, and its stop turns
    // TTS off.
    let state = run.ui.ok("/get/data/speech_server_state", None);
    run.ui.ok("/run/start_speech_server", Some(json!({ "profile": "japanese", "generation": state["japanese"]["generation"] })));
    eventually("the server is ready", || run.ui.ok("/get/data/speech_server_state", None)["japanese"]["state"] == "ready");
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    run.ui.ok("/run/stop_speech_server", Some(json!({ "profile": "japanese" })));
    eventually("TTS follows the server's stop", || run.status()["tts_enabled"] == false);
    // A model that is not there is named, and nothing starts.
    run.ui.ok("/set/data/speech_server_settings", Some(json!({ "version": 1, "profiles": { "japanese": row(""), "multilingual": row(""), "asr": row("") } })));
    eventually("the server is stopped", || run.ui.ok("/get/data/speech_server_state", None)["japanese"]["state"] == "stopped");
    let answer = run.enable();
    assert_eq!(answer["status"], 409);
    assert!(["speech_server_model_invalid", "speech_server_start_failed"].contains(&error_code(&answer)), "{answer}");
    run.ui.stop();
}

// #1971 (decided on 2026-12-11): a server TTS reads with that ends turns TTS off, and in-app
// VOICEVOX's worker, which read Japanese beside it, ends with it, as at the switch's OFF.
#[test]
fn a_server_end_that_turns_tts_off_ends_in_app_voicevox_too() {
    let models = tempfile::tempdir().unwrap();
    let model = models.path().join("tts.gguf");
    std::fs::write(&model, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
    let row = |model: &str| json!({ "model": model, "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let speech = json!({ "version": 1, "profiles": { "japanese": row(""), "multilingual": row(model.canonicalize().unwrap().to_str().unwrap()), "asr": row("") } });
    // The microphone's speech is English, read by the bundled multilingual server; chat is read in
    // Japanese by in-app VOICEVOX.
    let saved = json!({ "SPEECH_SERVER_SETTINGS": speech, "REALTIME_ASR_SETTINGS": { "mic": { "language": "en-US" } } });
    let run = start_with(saved, Platform::Windows, FakeVoice::new(), FakeAudio::new(), true);
    place_voicevox(&run.ui.dir, true);
    let changed = run.settings(json!({ "mode": "original", "mic_mode": "original", "output_device": OUTPUT, "multilingual_server": "bundled", "japanese_engine": "voicevox_core",
        "engine_voice_id": "3", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "ノーマル" }));
    assert_eq!(changed["status"], 200, "{changed}");
    let voicevox = || run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "voicevox_core", "url": "", "request_id": "v-1" })))["voicevox"]["state"].clone();
    let on = run.enable();
    assert_eq!(on["status"], 200, "{on}");
    assert_eq!(voicevox(), "ready");
    assert_eq!(run.ui.ok("/get/data/speech_server_state", None)["multilingual"]["state"], "ready");
    run.ui.ok("/run/stop_speech_server", Some(json!({ "profile": "multilingual" })));
    eventually("TTS follows the server's stop", || run.status()["tts_enabled"] == false);
    eventually("the worker ends with it", || voicevox() == "stopped");
    run.ui.stop();
}

// #1971: an ON that fails after in-app VOICEVOX's worker started leaves it as it leaves the
// servers it started: not running. The next ON starts it again.
#[test]
fn a_failed_on_leaves_no_in_app_voicevox_worker() {
    let saved = json!({ "REALTIME_ASR_SETTINGS": { "mic": { "language": "en-US" } } });
    let run = start(saved, Platform::Windows);
    place_voicevox(&run.ui.dir, true);
    let english = FakeTts::speechcpp(0.1);
    let before_the_save = run.generation();
    let changed = run.settings(json!({ "mode": "original", "mic_mode": "original", "output_device": OUTPUT, "multilingual_url": english.url, "japanese_engine": "voicevox_core",
        "engine_voice_id": "3", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "ノーマル" }));
    assert_eq!(changed["status"], 200, "{changed}");
    let voicevox = || run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "voicevox_core", "url": "", "request_id": "v-1" })))["voicevox"]["state"].clone();
    // The English server is checked after the worker started.
    english.set_healthy(false);
    assert_eq!(error_code(&run.enable()), "speech_server_not_ready");
    assert_eq!(run.status()["tts_enabled"], false);
    assert_eq!(voicevox(), "stopped");
    english.set_healthy(true);
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    assert_eq!(voicevox(), "ready");
    // An ON refused while text to speech is on leaves the worker that reads.
    assert_eq!(error_code(&run.ui.request("/run/enable_tts", Some(json!({ "generation": before_the_save })))), "tts_state_changed");
    assert_eq!(voicevox(), "ready");
    run.ui.ok("/run/disable_tts", None);
    run.ui.stop();
}

// #2136: a process of in-app VOICEVOX's worker whose end a stop could not confirm still holds its
// voice model. Safe mode counts it in the memory in use until it ends, whatever the switches say,
// and the switches' answer follows its end with no request of its own.
#[test]
fn safe_mode_counts_a_worker_a_stop_left_running_until_it_ends() {
    // No separate GPU: each process of the worker, asked for the GPU as saved by default, holds
    // 304 MiB of the main memory, whose line (its size less the default 4 GiB) is 900 MiB.
    left_running_counts(Machine { gpu: None, ram: Some((4 << 30) + 900 * MIB) }, (0, 304 * MIB), ("ram", 900 * MIB));
}

// #2136: with a separate GPU, a process left running that computes on it counts there: 162 MiB of
// its memory, whose line is 400 MiB, and 142 MiB of the main memory.
#[test]
fn safe_mode_counts_a_worker_a_stop_left_running_on_the_gpu() {
    left_running_counts(Machine { gpu: Some((4 << 30) + 400 * MIB), ram: Some(32 << 30) }, (162 * MIB, 142 * MIB), ("vram", 400 * MIB));
}

const MIB: u64 = 1 << 20;

/// Turns in-app VOICEVOX on and off on `machine` with stops that cannot confirm the ends of its
/// processes, each of which holds `each` (VRAM, RAM), and finds text to speech held by `held`
/// (the memory and its line) while two of them are left running.
fn left_running_counts(machine: Machine, each: (u64, u64), held: (&str, u64)) {
    let voice = FakeVoice::new();
    let ends = voice.hold_voicevox_ends();
    let mut setup = Setup { saved: Some(json!({})), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.machine_memory = Arc::new(move || machine);
    let run = Run { ui: Ui::with(setup), voice };
    run.ui.ready();
    place_voicevox(&run.ui.dir, true);
    let changed = run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_engine": "voicevox_core",
        "engine_voice_id": "3", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "ノーマル" }));
    assert_eq!(changed["status"], 200, "{changed}");
    let tts = || run.ui.ok("/get/data/feature_readiness", None)["tts"].clone();
    let in_use = || {
        let in_use = run.ui.ok("/get/data/resource_forecast", None)["in_use"].clone();
        (in_use["vram"].as_u64().unwrap(), in_use["ram"].as_u64().unwrap())
    };
    let processes = |count: u64| (count * each.0, count * each.1);
    eventually("the memories' sizes are read", || run.ui.ok("/get/data/resource_forecast", None)["state"] == "ready");
    assert_ne!(tts()["reason"], "resource_budget", "one process fits");

    // The ON's measuring process is left running beside the worker that reads.
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    assert_eq!(ends.held(), 1);
    assert_eq!(in_use(), processes(2));
    // The OFF leaves the worker running too: both count with the switch off, and turning it on
    // again would pass the line.
    run.ui.ok("/run/disable_tts", None);
    assert_eq!(ends.held(), 2);
    assert_eq!(in_use(), processes(2));
    let (memory, line) = held;
    let one = if memory == "vram" { each.0 } else { each.1 };
    assert_eq!(tts()["budget"], json!({ "resource": memory, "predicted_bytes": 3 * one, "limit_bytes": line }));

    // They end: the answer is sent again as they do. The answer is read again at most every 100 ms
    // after a line, so the read the requests above left is waited out first: only the end sends
    // it then.
    std::thread::sleep(Duration::from_millis(300));
    let mark = run.ui.lines().len();
    ends.release();
    run.ui.wait_from(mark, "text to speech no longer held", |line| {
        line["endpoint"] == "/get/data/feature_readiness" && line["result"]["tts"]["reason"] != "resource_budget"
    });
    assert_eq!(in_use(), (0, 0));
    run.ui.stop();
}

// #2006: a TTS model file that a later speech.cpp reads, or of a kind this one does not run, is told
// by its own code when the switch starts its server, not as the general failure or as a damaged file.
// (The stand-in reads a file that begins with "GGUF NEWER" or "GGUF FOREIGN" as speech.cpp 0.15.0
// reads such files.)
#[test]
fn a_tts_model_file_for_another_speech_cpp_is_told_by_its_own_code() {
    for (content, code) in [(&b"GGUF NEWER"[..], "speech_server_model_too_new"), (b"GGUF FOREIGN", "speech_server_model_unsupported")] {
        let models = tempfile::tempdir().unwrap();
        let model = models.path().join("tts.gguf");
        std::fs::write(&model, content).unwrap();
        let row = |model: &str| json!({ "model": model, "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
        let speech = json!({ "version": 1, "profiles": { "japanese": row(model.canonicalize().unwrap().to_str().unwrap()), "multilingual": row(""), "asr": row("") } });
        let saved = json!({ "SPEECH_SERVER_SETTINGS": speech, "VOICE_SETTINGS": { "mode": "original", "output_device": OUTPUT, "japanese_server": "bundled" } });
        let run = start_with(saved, Platform::Windows, FakeVoice::new(), FakeAudio::new(), true);
        let answer = run.enable();
        assert_eq!(answer["status"], 409, "{answer}");
        assert_eq!(error_code(&answer), code, "{answer}");
        assert_eq!(run.ui.ok("/get/data/speech_server_state", None)["japanese"]["error_code"], code);
        run.ui.stop();
    }
}

// #1154 ("B" of the model decided on 2026-11-28): with the choice on, the launch starts the bundled
// server TTS would start and leaves TTS off. The switch takes that server over: ON uses it without a
// second start, and OFF stops it, as one the switch started. A server TTS would not use (another
// language's) is not started.
#[test]
fn the_launch_starts_the_tts_server_and_the_switch_takes_it_over() {
    let models = tempfile::tempdir().unwrap();
    let model = models.path().join("tts.gguf");
    std::fs::write(&model, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
    let path = model.canonicalize().unwrap().to_str().unwrap().to_owned();
    let row = |model: &str| json!({ "model": model, "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let speech = json!({ "version": 1, "profiles": { "japanese": row(&path), "multilingual": row(&path), "asr": row("") } });
    let saved = json!({
        "SPEECH_SERVER_SETTINGS": speech,
        "VOICE_SETTINGS": { "mode": "original", "output_device": OUTPUT, "japanese_server": "bundled", "multilingual_server": "bundled" },
        "START_SPEECH_SERVERS_AT_LAUNCH": true,
    });
    let run = start_with(saved, Platform::Windows, FakeVoice::new(), FakeAudio::new(), true);
    let state = || run.ui.ok("/get/data/speech_server_state", None);
    eventually("the launch's server is ready", || state()["japanese"]["state"] == "ready");
    assert_eq!(state()["multilingual"]["generation"], 0, "no server for a language TTS does not read");
    assert_eq!(run.status()["tts_enabled"], false, "TTS stays off");
    let on = run.enable();
    assert_eq!(on["status"], 200, "{on}");
    assert_eq!(state()["japanese"]["generation"], 1, "ON used the launch's server");
    run.ui.ok("/run/disable_tts", None);
    eventually("the server stops with the switch", || state()["japanese"]["state"] == "stopped");
    run.ui.stop();
}

// #1393: while ON waits for the bundled server it started, the status says how far the start has
// come (`tts_server_stage`), and nothing once the wait ends. OFF during the wait cancels the ON,
// which is answered as cancelled and leaves no stage behind; the next ON waits again and turns TTS
// on once the server is ready.
#[test]
fn an_on_that_waits_for_its_server_says_how_far_it_has_come_and_off_cancels_it() {
    let models = tempfile::tempdir().unwrap();
    // `gate`: the stand-in loads until `MODEL.go` exists.
    let model = models.path().join("tts_gate.gguf");
    std::fs::write(&model, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
    let model = model.canonicalize().unwrap();
    let row = |model: &str| json!({ "model": model, "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let speech = json!({ "version": 1, "profiles": { "japanese": row(model.to_str().unwrap()), "multilingual": row(""), "asr": row("") } });
    let saved = json!({ "SPEECH_SERVER_SETTINGS": speech, "VOICE_SETTINGS": { "mode": "original", "output_device": OUTPUT, "japanese_server": "bundled" } });
    let run = start_with(saved, Platform::Windows, FakeVoice::new(), FakeAudio::new(), true);
    let waits = |run: &Run| (run.status()["tts_server_starting"].clone(), run.status()["tts_server_stage"].clone());
    assert_eq!(waits(&run), (json!(false), Value::Null));
    let on = |run: &Run| run.ui.send("/run/enable_tts", Some(json!({ "generation": run.generation() })));
    let mark = on(&run);
    eventually("the wait says the model loads", || waits(&run) == (json!(true), json!("loading")));
    run.ui.ok("/run/disable_tts", None);
    let cancelled = run.ui.wait_from(mark, "the ON's answer", |line| line["endpoint"] == "/run/enable_tts");
    assert_eq!((cancelled["status"].clone(), error_code(&cancelled)), (json!(409), "tts_enable_cancelled"), "{cancelled}");
    assert_eq!(waits(&run), (json!(false), Value::Null));
    eventually("the cancelled ON's server stops", || run.ui.ok("/get/data/speech_server_state", None)["japanese"]["state"] == "stopped");
    let mark = on(&run);
    eventually("the next ON waits again", || waits(&run) == (json!(true), json!("loading")));
    let mut go = model.into_os_string();
    go.push(".go");
    std::fs::write(go, b"").unwrap();
    let answer = run.ui.wait_from(mark, "the ON's answer", |line| line["endpoint"] == "/run/enable_tts");
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!((answer["result"]["tts_enabled"].clone(), answer["result"]["tts_server_stage"].clone()), (json!(true), Value::Null));
    assert_eq!(waits(&run), (json!(false), Value::Null));
    run.ui.stop();
}

const MONITOR: &str = "Windows WASAPI: Headphones (Realtek Audio)";

/// A run whose Japanese bundled server serves `stem.gguf` (see the fixture), with `voice` saved.
fn auditioning(stem: &str, voice: Value, audio: FakeAudio) -> (Run, tempfile::TempDir, std::path::PathBuf) {
    let models = tempfile::tempdir().unwrap();
    let model = models.path().join(format!("{stem}.gguf"));
    std::fs::write(&model, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
    let model = model.canonicalize().unwrap();
    let row = |model: &str| json!({ "model": model, "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    let speech = json!({ "version": 1, "profiles": { "japanese": row(model.to_str().unwrap()), "multilingual": row(""), "asr": row("") } });
    let run = start_with(json!({ "SPEECH_SERVER_SETTINGS": speech, "VOICE_SETTINGS": voice }), Platform::Windows, FakeVoice::new(), audio, true);
    (run, models, model)
}

impl Run {
    fn start_japanese_server(&self) {
        let state = self.ui.ok("/get/data/speech_server_state", None);
        self.ui.ok("/run/start_speech_server", Some(json!({ "profile": "japanese", "generation": state["japanese"]["generation"] })));
        eventually("the server is ready", || self.ui.ok("/get/data/speech_server_state", None)["japanese"]["state"] == "ready");
    }

    fn audition(&self) -> Value {
        self.ui.request("/run/start_voice_audition", Some(json!({ "kind": "tts", "profile": "japanese", "sentence": "ja" })))
    }

    fn audition_state(&self) -> Value {
        self.ui.ok("/get/data/voice_audition_state", None)
    }

    /// Waits until audition `run` has ended, and gives its outcome.
    fn audition_outcome(&self, run: &Value) -> Value {
        let run = run.as_u64().expect("a run number");
        eventually("the audition ends", || self.audition_state()["last_run"].as_u64().is_some_and(|last| last >= run));
        let state = self.audition_state();
        assert_eq!(state["last_run"], run, "a later audition ended first: {state}");
        json!([state["outcome"], state["error_code"]])
    }
}

/// The 16-bit samples an output received.
fn samples(bytes: &[u8]) -> Vec<i16> {
    bytes.chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect()
}

#[test]
fn a_voice_audition_plays_on_the_monitor_only_and_never_logs_its_sentence() {
    // #415: the TTS catalog's audition. Only the monitor hears it, at the monitor's volume; the
    // speech output (the virtual cable) is never opened, and TTS itself stays off and untouched.
    let voice = json!({ "output_device": OUTPUT, "monitor": "on", "monitor_device": MONITOR, "monitor_volume": "50", "japanese_voice": "aoi" });
    let (run, _models, model) = auditioning("tts", voice, FakeAudio::new());
    for bad in [json!(null), json!({ "kind": "tts", "profile": "japanese", "sentence": "en" }), json!({ "kind": "tts", "profile": "japanese", "sentence": "ja", "text": "spoken" })] {
        let answer = run.ui.request("/run/start_voice_audition", Some(bad));
        assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "voice_audition_request_invalid"), "{answer}");
    }
    // #1398 ★2: the press starts the profile's bundled server, waits for it, reads, and stops the
    // server again, since nothing else uses it.
    let state = || run.ui.ok("/get/data/speech_server_state", None);
    assert_eq!(state()["japanese"]["state"], "stopped");
    let answer = run.audition();
    assert_eq!(answer["status"], 200, "{answer}");
    let result = &answer["result"];
    assert_eq!((result["state"].clone(), result["profile"].clone(), result["stage"].clone()), (json!("playing"), json!("japanese"), json!("starting")));
    assert_eq!(run.audition_outcome(&answer["result"]["run"]), json!(["completed", null]));
    eventually("the audition's server stops", || state()["japanese"]["state"] == "stopped");

    // A server that runs already is read with as it is, and keeps running.
    run.start_japanese_server();
    let answer = run.audition();
    assert_eq!((answer["status"].clone(), answer["result"]["stage"].clone()), (json!(200), json!("preparing")), "{answer}");
    assert_eq!(run.audition_outcome(&answer["result"]["run"]), json!(["completed", null]));
    assert_eq!(state()["japanese"]["state"], "ready");

    let monitor = format!("monitor:{MONITOR}");
    let played = run.voice.played();
    assert!(played.iter().all(|p| p.device == monitor), "the audition reached another output: {:?}", played.iter().map(|p| &p.device).collect::<Vec<_>>());
    let heard: Vec<i16> = played.iter().flat_map(|p| samples(&p.bytes)).collect();
    assert!(heard.len() >= 2400, "the sentence was not played: {} samples", heard.len());
    assert!(played.iter().all(|p| p.closed && (p.rate, p.channels) == (24000, 1)));
    // At half volume: the tone's peak of 6000 plays at 3000.
    assert_eq!(heard.iter().map(|s| s.unsigned_abs()).max(), Some(3000));

    // The server got the sentence with the profile's voice; the UI's request and the log never did.
    let sent: Value = serde_json::from_slice(&std::fs::read(model.with_extension("gguf.speech")).unwrap()).unwrap();
    let sentence = sent["input"].as_str().unwrap().to_owned();
    assert!(!sentence.trim().is_empty());
    assert_eq!((sent["language"].as_str(), sent["voice"].as_str()), (Some("ja"), Some("aoi")));
    let status = run.status();
    assert_eq!((status["tts_enabled"].clone(), status["accepted"].clone()), (json!(false), json!(0)), "the audition went through TTS: {status}");
    let log = run.process_log();
    assert!(log.contains("/run/start_voice_audition"));
    assert!(!log.contains(&sentence), "the sentence reached the log");
    assert!(!log.contains("/get/data/voice_audition_state"), "a polled state was logged, or the start-up snapshot has it");
    run.ui.stop();
}

// #1398 ★2 (decided on 2026-11-28): Settings has no start or stop of the TTS servers, and a press of
// the audition starts its profile's server. The press holds the server it started: its own stop lets
// it go, and the server stops. An ON while the press waits shares the server: the sample's end
// leaves it to TTS, and OFF stops it.
#[test]
fn an_audition_starts_its_server_holds_it_and_shares_it_with_the_switch() {
    let voice = json!({ "mode": "original", "output_device": OUTPUT, "japanese_server": "bundled", "monitor": "on", "monitor_device": MONITOR });
    // `gate`: the stand-in loads until `MODEL.go` exists.
    let (run, _models, model) = auditioning("tts_gate", voice, FakeAudio::new());
    let state = || run.ui.ok("/get/data/speech_server_state", None);
    let mut go = model.into_os_string();
    go.push(".go");

    // Its stop while the server loads: the server it started stops too.
    let first = run.audition();
    assert_eq!((first["status"].clone(), first["result"]["stage"].clone()), (json!(200), json!("starting")), "{first}");
    eventually("the press starts the server", || state()["japanese"]["state"] == "preparing");
    assert_eq!(run.audition_state()["stage"], "starting");
    run.ui.ok("/run/stop_voice_audition", None);
    assert_eq!(run.audition_outcome(&first["result"]["run"]), json!(["stopped", null]));
    eventually("its server stops", || state()["japanese"]["state"] == "stopped");

    // An ON while the next press waits takes the same server, without a second start.
    let second = run.audition();
    eventually("the press starts the server again", || state()["japanese"]["state"] == "preparing");
    let generation = state()["japanese"]["generation"].clone();
    let mark = run.ui.send("/run/enable_tts", Some(json!({ "generation": run.generation() })));
    eventually("the ON waits for that server", || run.status()["tts_server_starting"] == true);
    std::fs::write(&go, b"").unwrap();
    assert_eq!(run.audition_outcome(&second["result"]["run"]), json!(["completed", null]));
    let on = run.ui.wait_from(mark, "the ON's answer", |line| line["endpoint"] == "/run/enable_tts");
    assert_eq!(on["status"], 200, "{on}");
    let after = state();
    assert_eq!((after["japanese"]["state"].clone(), after["japanese"]["generation"].clone()), (json!("ready"), generation), "the sample's end stopped the server TTS uses");
    run.ui.ok("/run/disable_tts", None);
    eventually("OFF stops the shared server", || state()["japanese"]["state"] == "stopped");
    run.ui.stop();
}

// #1398 ★2: a press whose server cannot start says why, as the switch's ON does, and leaves nothing
// running. A model that is not there is refused before anything starts.
#[test]
fn an_audition_whose_server_cannot_start_says_why() {
    let voice = json!({ "output_device": OUTPUT, "monitor": "on", "monitor_device": MONITOR });
    // `oom`: the stand-in exits at once, as speech.cpp does when the model does not fit in memory.
    let (run, _models, _model) = auditioning("tts_oom", voice, FakeAudio::new());
    let state = || run.ui.ok("/get/data/speech_server_state", None);
    let answer = run.audition();
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(run.audition_outcome(&answer["result"]["run"]), json!(["failed", "speech_server_out_of_memory"]));
    assert_ne!(state()["japanese"]["state"], "ready");

    let row = json!({ "model": "", "vad_model": "", "diarization_model": "", "voice_file": "", "device": "auto", "low_latency": false });
    run.ui.ok("/set/data/speech_server_settings", Some(json!({ "version": 1, "profiles": { "japanese": row.clone(), "multilingual": row.clone(), "asr": row } })));
    let answer = run.audition();
    assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(409), "speech_server_model_invalid"), "{answer}");
    run.ui.stop();
}

#[test]
fn stop_mute_and_a_new_press_end_a_voice_audition_and_a_mute_refuses_one() {
    let audio = FakeAudio::new();
    let voice = json!({ "output_device": OUTPUT, "monitor": "on", "monitor_device": "" });
    let (run, _models, _model) = auditioning("tts-slow", voice, audio.clone());
    run.start_japanese_server();
    let monitor_bytes = || run.voice.played().iter().filter(|p| p.device == "monitor:").map(|p| p.bytes.len()).sum::<usize>();
    let whole = 72000 * 2;

    // Its own stop, which skips the queue.
    let first = run.audition();
    assert_eq!(first["status"], 200, "{first}");
    eventually("the audition plays on the OS default monitor", || monitor_bytes() > 0);
    run.ui.ok("/run/stop_voice_audition", None);
    assert_eq!(run.audition_outcome(&first["result"]["run"]), json!(["stopped", null]));
    assert!(monitor_bytes() < whole, "it played to its end");

    // Stop speech, from the top bar or a hotkey.
    let second = run.audition();
    eventually("it plays", || run.audition_state()["state"] == "playing");
    run.ui.ok("/run/stop_voice", None);
    assert_eq!(run.audition_outcome(&second["result"]["run"]), json!(["stopped", null]));

    // A new press replaces the one playing; one plays at a time.
    let third = run.audition();
    let fourth = run.audition();
    assert_eq!(run.audition_outcome(&third["result"]["run"]), json!(["stopped", null]));
    let state = run.audition_state();
    assert_eq!((state["state"].clone(), state["run"].clone()), (json!("playing"), fourth["result"]["run"].clone()));

    // Mute ends it, and refuses a new one until the voice is unmuted.
    run.ui.ok("/run/mute_voice", None);
    assert_eq!(run.audition_outcome(&fourth["result"]["run"]), json!(["stopped", null]));
    assert_eq!(error_code(&run.audition()), "voice_audition_muted");
    // The route takes a resume only once the mute is confirmed and saved (voice_route_not_ready before).
    eventually("the mute is confirmed", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    run.ui.ok("/run/resume_voice", None);
    eventually("the bus is unmuted", || run.status()["muted"] == false);
    assert!(run.played_on(OUTPUT) == 0, "the audition reached the speech output");

    // Without a monitor there is no output it may use: no fallback to any other.
    let cables = common::fake_audio::CableSetup { unreadable: true, ..Default::default() };
    audio.set_cables(Some(cables));
    assert_eq!(error_code(&run.audition()), "voice_audition_devices_unavailable");
    audio.set_cables(None);
    assert_eq!(run.settings(json!({ "monitor": "off" }))["status"], 200);
    assert_eq!(error_code(&run.audition()), "voice_audition_monitor_off");
    assert_eq!(run.played_on(OUTPUT), 0);
    // The end of the run ends an audition in progress.
    run.settings(json!({ "monitor": "on" }));
    let last = run.audition();
    assert_eq!(last["status"], 200, "{last}");
    run.ui.stop();
}

/// A run for the RVC audition (#415): an RVC runtime the fake worker accepts saved as the live
/// conversion's, a voice model of one's own registered, which the fake worker converts with, and
/// a microphone that gives a quiet tone, with the output a live conversion needs.
fn rvc_auditioning() -> (Run, tempfile::TempDir, String, Value) {
    let (files, options) = rvc_files("convert");
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)"]));
    voice.set_outputs(&[OUTPUT]);
    let monitor = json!({ "output_device": OUTPUT, "monitor": "on", "monitor_device": MONITOR, "monitor_volume": "100" });
    let direct = json!({ "rvc_runtime": options["runtime"], "rvc_device": "cpu", "rvc_threads": 2 });
    let run = start_with(json!({ "VOICE_SETTINGS": monitor, "DIRECT_VOICE_SETTINGS": direct }), Platform::Windows, voice, FakeAudio::new(), false);
    let registered = run.ui.ok("/run/register_user_model", Some(json!({ "target": "rvc", "name": "My voice", "paths": { "model": options["model"] } })));
    let id = registered["models"][0]["id"].as_str().expect("registered").to_owned();
    (run, files, id, options)
}

impl Run {
    /// An RVC audition of `entry` that records `seconds` of the microphone.
    fn rvc_audition(&self, entry: &str, seconds: u64, pitch: i64, index_rate: Value) -> Value {
        let input = source("Mic (Realtek)").id.to_json();
        let request = json!({ "kind": "rvc", "entry": entry, "source": "recording", "input": input, "seconds": seconds, "pitch": pitch, "index_rate": index_rate });
        self.ui.request("/run/start_voice_audition", Some(request))
    }
}

#[test]
fn an_rvc_audition_records_the_users_voice_and_plays_it_converted_on_the_monitor_only() {
    // #415: the RVC catalog's audition. The microphone opens only on the press, for the seconds
    // asked; the recording goes through an RVC worker of its own with the request's pitch, and
    // only the monitor hears the answers. No path reaches the UI or the log, and the live
    // conversion and TTS stay untouched.
    let (run, files, id, options) = rvc_auditioning();
    assert_eq!(run.voice.captures(), 0, "the microphone opened before the press");
    // What the audition writes to the log: the settings saved for this run name the runtime's
    // path before it, as the live conversion's settings do.
    let logged_before = run.process_log().len();
    let answer = run.rvc_audition(&id, 1, 3, json!(0.5));
    assert_eq!(answer["status"], 200, "{answer}");
    let result = &answer["result"];
    assert_eq!((result["state"].clone(), result["kind"].clone(), result["entry"].clone(), result["profile"].clone()), (json!("playing"), json!("rvc"), json!(id), Value::Null));
    assert_eq!(result["stage"], "recording", "nothing plays while the voice is recorded");
    assert!(!answer.to_string().contains("voice.pth"), "a path reached the UI: {answer}");
    assert_eq!(run.audition_outcome(&result["run"]), json!(["completed", null]));
    assert_eq!(run.voice.captures(), 1, "the microphone was opened once, for the recording");
    // The worker had the request's pitch; without an index file the rate is 0.
    assert_eq!(std::fs::read_to_string(files.path().join("rvc").join("asked-pitch")).unwrap(), "3 0");

    let monitor = format!("monitor:{MONITOR}");
    let played = run.voice.played();
    assert!(!played.is_empty() && played.iter().all(|p| p.device == monitor), "the audition reached another output: {:?}", played.iter().map(|p| &p.device).collect::<Vec<_>>());
    assert!(played.iter().all(|p| p.closed && (p.rate, p.channels) == (48000, 1)));
    let heard: Vec<i16> = played.iter().flat_map(|p| samples(&p.bytes)).collect();
    // A second of the tone and the silent tail. The fake worker turns each sample's sign and adds
    // one: every sample heard is its answer, never the microphone itself.
    assert!(heard.len() >= 48000, "the recording was not played whole: {} samples", heard.len());
    assert!(heard.iter().all(|s| (s - 1) % 100 == 0), "a sample that was not the worker's answer was heard");
    assert!(heard.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) > 1000, "the voice was not heard");
    assert!(heard[heard.len() - 480..].iter().all(|s| *s == 1), "the tail was not the worker's answer to silence");

    let status = run.status();
    assert_eq!((status["tts_enabled"].clone(), status["accepted"].clone()), (json!(false), json!(0)), "the audition went through TTS: {status}");
    assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["requested"], false);
    let log = run.process_log();
    let log = &log[logged_before..];
    assert!(log.contains("/run/start_voice_audition"));
    for private in [options["model"].as_str().unwrap(), options["runtime"].as_str().unwrap()] {
        // As written, and as a JSON string writes it (a Windows path's backslashes doubled).
        let escaped = serde_json::to_string(private).unwrap();
        assert!(!log.contains(private) && !log.contains(escaped.trim_matches('"')), "a path reached the log: {log}");
    }
    run.ui.stop();
}

#[test]
fn an_rvc_audition_needs_its_files_and_microphone_and_gives_way_to_a_conversion() {
    let (run, _files, id, _) = rvc_auditioning();
    // A model is named by its id: one that is not on this PC is refused, a catalog one before
    // its download too.
    for entry in ["rvc-saisho", "user-000000000000"] {
        let answer = run.rvc_audition(entry, 1, 0, json!(0));
        assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(409), "voice_audition_model_missing"), "{entry}");
    }
    let mic = source("Mic (Realtek)").id.to_json();
    let request = |input: Value, seconds: Value, source: &str| json!({ "kind": "rvc", "entry": id, "source": source, "input": input, "seconds": seconds, "pitch": 0, "index_rate": 0 });
    for bad in [request(mic.clone(), json!(0), "recording"), request(mic.clone(), json!(11), "recording"), request(mic.clone(), json!(1), "tts"), request(json!(null), json!(1), "recording")] {
        assert_eq!(error_code(&run.ui.request("/run/start_voice_audition", Some(bad))), "voice_audition_request_invalid");
    }
    assert_eq!(run.voice.captures(), 0, "a refused press opened the microphone");

    // Its own stop ends it while the voice is recorded.
    let first = run.rvc_audition(&id, 5, 0, json!(0));
    assert_eq!(first["status"], 200, "{first}");
    eventually("the microphone records", || run.voice.captures() == 1);
    run.ui.ok("/run/stop_voice_audition", None);
    assert_eq!(run.audition_outcome(&first["result"]["run"]), json!(["stopped", null]));

    // A microphone that cannot be opened ends it with the capture's own code.
    run.voice.fail_capture(Some("asr_capture_stream_create_failed"));
    let failed = run.rvc_audition(&id, 1, 0, json!(0));
    assert_eq!(run.audition_outcome(&failed["result"]["run"]), json!(["failed", "asr_capture_stream_create_failed"]));
    run.voice.fail_capture(None);

    // A live conversion takes the worker's place: the audition ends, and none starts beside it.
    let second = run.rvc_audition(&id, 5, 0, json!(0));
    assert_eq!(second["status"], 200, "{second}");
    let (_live, live) = rvc_files("convert");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": live }))["status"], 200);
    assert_eq!(run.audition_outcome(&second["result"]["run"]), json!(["stopped", null]));
    assert_eq!(error_code(&run.rvc_audition(&id, 1, 0, json!(0))), "voice_audition_conversion_running");
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion has stopped", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false && state["stopping"] == false
    });

    // Without a complete runtime there is no worker to start.
    assert_eq!(run.ui.request("/set/data/direct_voice_settings", Some(json!({ "rvc_runtime": "" })))["status"], 200);
    assert_eq!(error_code(&run.rvc_audition(&id, 1, 0, json!(0))), "vc_runtime_missing");
    run.ui.stop();
}

#[test]
fn model_options_and_installed_engines_are_asked_without_speaking() {
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(0.1);
    run.settings(json!({ "multilingual_url": server.url }));
    assert_eq!(error_code(&run.ui.request("/get/data/tts_model_options", Some(json!({ "role": "other" })))), "tts_role_invalid");
    let options = run.ui.ok("/get/data/tts_model_options", Some(json!({ "role": "multilingual", "request_id": "r-1" })));
    // The voices the model lists reach the UI, to choose from (#1266).
    assert_eq!(options["options"], json!({ "model": "qwen3-tts", "seed": { "minimum": 0, "maximum": 1000 }, "instructions": true, "voice_caption": false, "tags": false, "voices": [
        { "name": "ono_anna", "language": "ja", "gender": "female", "description": "Playful Japanese female voice." },
        { "name": "ryan", "language": "en", "gender": "male", "description": "Dynamic male voice with rhythm." }] }));
    assert_eq!((options["request_id"].as_str(), options["server"].as_str(), options["error_code"].clone()), (Some("r-1"), Some("external"), Value::Null));
    let bundled = run.settings(json!({ "multilingual_server": "bundled" }));
    assert_eq!(bundled["status"], 200);
    let options = run.ui.ok("/get/data/tts_model_options", Some(json!({ "role": "multilingual" })));
    assert_eq!((options["error_code"].as_str(), options["server_generation"].clone()), (Some("speech_server_not_ready"), json!(0)));
    assert!(server.requests().is_empty(), "nothing was synthesized");

    let engine = FakeTts::voicevox();
    let voices = run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "voicevox", "url": engine.url, "request_id": "e-1" })));
    assert_eq!(voices["connected"], true);
    assert_eq!(voices["version"], "0.26.1");
    assert_eq!(voices["voices"], json!([{ "id": "3", "speaker": "Speaker A", "style": "Normal" }]), "singing styles and names the settings cannot hold are left out");
    let elsewhere = run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "voicevox", "url": "http://192.0.2.1:50021", "request_id": "e-2" })));
    assert_eq!((elsewhere["error_code"].as_str(), elsewhere["url"].clone()), (Some("tts_engine_url_invalid"), Value::Null));
    let closed = common::net::free_port();
    let absent = run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "coeiroink", "url": format!("http://127.0.0.1:{closed}"), "request_id": "e-3" })));
    assert_eq!((absent["connected"].clone(), absent["error_code"].as_str()), (json!(false), Some("tts_engine_not_ready")));
    assert_eq!(error_code(&run.ui.request("/get/data/tts_engine_voices", Some(json!({ "engine": "speechcpp", "url": engine.url, "request_id": "x" })))), "tts_engine_request_invalid");

    // Japanese from an installed engine: ON needs a voice, then a running engine.
    run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_engine": "voicevox", "voicevox_url": engine.url }));
    assert_eq!(error_code(&run.enable()), "tts_engine_voice_unset");
    run.settings(json!({ "engine_voice_id": "3", "engine_voice_speaker": "Speaker A", "engine_voice_style": "Normal" }));
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    run.ui.stop();
}

/// An answer as its status and the text of its result, so that the order of the fields counts too.
fn answered(run: &Run, endpoint: &str, data: Option<Value>) -> (u64, String) {
    let answer = run.ui.request(endpoint, data);
    (answer["status"].as_u64().unwrap_or_default(), answer["result"].to_string())
}

fn refused_with(status: u64, code: &str) -> (u64, String) {
    (status, format!(r#"{{"error_code":"{code}"}}"#))
}

/// The objects TTS's switch, the voice settings' model options and the installed engines' check
/// take (#1476): what each is answered and refused with, compared as text. Nothing is spoken and
/// nothing outside this PC is asked: the bundled servers do not run, and the engines' URL is not
/// on this PC.
#[test]
fn the_speech_requests_are_answered_field_by_field() {
    let run = start(json!({}), Platform::Windows);
    let send = |endpoint: &str, data: Option<Value>| answered(&run, endpoint, data);

    // TTS's switch takes exactly the speech's generation the page saw, a whole number of zero or
    // more. One it passes is refused for what TTS lacks, or for a generation that moved on.
    assert_eq!(run.generation(), json!(0));
    assert_eq!(send("/run/enable_tts", Some(json!({ "generation": 0 }))), refused_with(409, "tts_source_not_selected"));
    assert_eq!(send("/run/enable_tts", Some(json!({ "generation": 99 }))), refused_with(409, "tts_state_changed"));
    for bad in [
        None,
        Some(json!(0)),
        Some(json!([0])),
        Some(json!({})),
        Some(json!({ "generation": -1 })),
        Some(json!({ "generation": 1.5 })),
        Some(json!({ "generation": "0" })),
        Some(json!({ "generation": true })),
        Some(json!({ "generation": null })),
        Some(json!({ "generation": 0, "reason": "x" })),
    ] {
        assert_eq!(send("/run/enable_tts", bad.clone()), refused_with(400, "invalid_tts_toggle"), "{bad:?}");
    }
    assert_eq!(run.status()["tts_enabled"], false);

    // The model options take a role and, when the page names its request, the request's id: 1 to
    // 64 letters, digits, hyphens and underscores, which the answer repeats.
    let options = "/get/data/tts_model_options";
    let not_ready = |role: &str, url: &str, id: Option<&str>| {
        let id = id.map_or(String::new(), |id| format!(r#","request_id":"{id}""#));
        (200, format!(r#"{{"role":"{role}","server":"bundled","configured_url":"{url}","server_generation":0,"base_url":null,"options":null,"error_code":"speech_server_not_ready"{id}}}"#))
    };
    let longest = "a".repeat(64);
    assert_eq!(send(options, Some(json!({ "role": "japanese" }))), not_ready("japanese", "http://127.0.0.1:8080", None));
    assert_eq!(send(options, Some(json!({ "role": "multilingual" }))), not_ready("multilingual", "", None));
    assert_eq!(send(options, Some(json!({ "role": "japanese", "request_id": "r-1_A" }))), not_ready("japanese", "http://127.0.0.1:8080", Some("r-1_A")));
    assert_eq!(send(options, Some(json!({ "role": "multilingual", "request_id": longest }))), not_ready("multilingual", "", Some(&longest)));
    for bad in [
        None,
        Some(json!("japanese")),
        Some(json!({})),
        Some(json!({ "role": "asr" })),
        Some(json!({ "role": 1 })),
        Some(json!({ "role": null })),
        Some(json!({ "request_id": "r" })),
        Some(json!({ "role": "japanese", "request_id": "" })),
        Some(json!({ "role": "japanese", "request_id": "a".repeat(65) })),
        Some(json!({ "role": "japanese", "request_id": "a b" })),
        Some(json!({ "role": "japanese", "request_id": 5 })),
        Some(json!({ "role": "japanese", "request_id": null })),
        Some(json!({ "role": "japanese", "other": 1 })),
        Some(json!({ "role": "japanese", "request_id": "r", "other": 1 })),
    ] {
        assert_eq!(send(options, bad.clone()), refused_with(400, "tts_role_invalid"), "{bad:?}");
    }

    // An installed engine's check takes exactly the engine, its URL and the request's id. In-app
    // VOICEVOX takes the engine and the id, and a URL it does not read.
    let voices = "/get/data/tts_engine_voices";
    let in_app = |id: &str| {
        let status = r#"{"state":"stopped","gpu":null,"synthesis":null,"speed":null,"error_code":null}"#;
        (200, format!(r#"{{"request_id":"{id}","engine":"voicevox_core","url":null,"connected":false,"version":null,"voices":[],"error_code":"voicevox_runtime_missing","voicevox":{status},"runtime_ready":false,"models":[],"gpu_route":true}}"#))
    };
    assert_eq!(send(voices, Some(json!({ "engine": "voicevox_core", "request_id": "v-1" }))), in_app("v-1"));
    assert_eq!(send(voices, Some(json!({ "engine": "voicevox_core", "url": 5, "request_id": "v-2" }))), in_app("v-2"));
    assert_eq!(send(voices, Some(json!({ "engine": "voicevox_core", "url": "", "request_id": "v-3" }))), in_app("v-3"));
    let elsewhere = "http://192.0.2.1:50021";
    let not_here = |engine: &str, id: &str| {
        (200, format!(r#"{{"request_id":"{id}","engine":"{engine}","url":null,"connected":false,"version":null,"voices":[],"error_code":"tts_engine_url_invalid"}}"#))
    };
    for (engine, id) in [("voicevox", "e-1"), ("coeiroink", "e-2"), ("aivis", "e-3"), ("sharevox", "e-4")] {
        assert_eq!(send(voices, Some(json!({ "engine": engine, "url": elsewhere, "request_id": id }))), not_here(engine, id));
    }
    assert_eq!(send(voices, Some(json!({ "engine": "voicevox", "url": "not a url", "request_id": "e-5" }))), not_here("voicevox", "e-5"));
    for bad in [
        None,
        Some(json!("voicevox_core")),
        Some(json!({})),
        Some(json!({ "engine": "voicevox_core" })),
        Some(json!({ "engine": "voicevox_core", "url": "" })),
        Some(json!({ "engine": "voicevox_core", "request_id": "" })),
        Some(json!({ "engine": "voicevox_core", "request_id": "v", "other": 1 })),
        Some(json!({ "engine": "voicevox_core", "url": "", "request_id": "v", "other": 1 })),
        Some(json!({ "engine": "speechcpp", "url": elsewhere, "request_id": "e" })),
        Some(json!({ "engine": "VOICEVOX", "url": elsewhere, "request_id": "e" })),
        Some(json!({ "engine": 1, "url": elsewhere, "request_id": "e" })),
        Some(json!({ "engine": "voicevox", "url": 5, "request_id": "e" })),
        Some(json!({ "engine": "voicevox", "url": null, "request_id": "e" })),
        Some(json!({ "engine": "voicevox", "url": elsewhere })),
        Some(json!({ "engine": "voicevox", "request_id": "e" })),
        Some(json!({ "engine": "voicevox", "url": elsewhere, "request_id": "" })),
        Some(json!({ "engine": "voicevox", "url": elsewhere, "request_id": "e", "other": 1 })),
        Some(json!({ "url": elsewhere, "request_id": "e", "other": 1 })),
    ] {
        assert_eq!(send(voices, bad.clone()), refused_with(400, "tts_engine_request_invalid"), "{bad:?}");
    }
    run.ui.stop();
}

/// A set-up VOICEVOX runtime for the fake platform (Windows) and the downloaded `0.vvm`, under the
/// core's state folder; the runtime folder, where the fake worker keeps its notes.
fn place_voicevox(state: &Path, model: bool) -> std::path::PathBuf {
    use astarot_voice_conversion::runtime::{version_of, voicevox_runtime, Target};
    let runtime = voicevox_runtime(Target::Windows);
    let folder = state.join("vc_runtimes").join("voicevox");
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    for (_, name) in runtime.libraries.iter().flat_map(|library| &library.members) {
        std::fs::write(folder.join("lib").join(name), b"library").unwrap();
    }
    std::fs::write(folder.join("receipt.json"), json!({ "version": version_of(&runtime), "id": runtime.id }).to_string()).unwrap();
    if model {
        place_voice_pack(state, "voicevox-vvm-0");
    }
    folder
}

/// The downloaded voice pack `id` under the core's state folder; the fake worker reads no model.
fn place_voice_pack(state: &Path, id: &str) {
    let pack = astarot_model_catalog::voicevox::find_pack(id).unwrap();
    let models = state.join("downloaded_models").join(pack.model.id).join(pack.model.revision);
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join(pack.model.artifacts[0].filename), b"vvm").unwrap();
}

/// The lines of a note the fake worker keeps in its runtime folder.
fn notes(runtime: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(runtime.join(name)).unwrap_or_default().lines().map(str::to_owned).collect()
}

/// A voice of a pack with restricted characters (Issue #1747) reads from that pack: the worker is
/// measured and started with it, and a voice of another pack starts it again with that one.
#[test]
fn in_app_voicevox_reads_with_the_pack_of_the_chosen_voice() {
    let run = start(json!({}), Platform::Windows);
    let runtime = place_voicevox(&run.ui.dir, true);
    place_voice_pack(&run.ui.dir, "voicevox-vvm-15");
    let answer = run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "voicevox_core", "url": "", "request_id": "v-1" })));
    assert_eq!(answer["models"], json!(["voicevox-vvm-0", "voicevox-vvm-15"]));
    let mochiko = answer["voices"].as_array().unwrap().iter().find(|voice| voice["id"] == "20").unwrap().clone();
    assert_eq!((mochiko["speaker"].as_str(), mochiko["restrictions"].clone()), (Some("もち子さん"), json!(["company_use_needs_permission", "no_audio_works"])));

    run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_engine": "voicevox_core", "engine_voice_id": "20", "engine_voice_speaker": "もち子さん", "engine_voice_style": "ノーマル" }));
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    eventually("the bus counts it", || run.status()["completed"] == 1);
    // Every worker so far, measured or reading, was started with 15.vvm. (ON prepares on the core's
    // platform, Windows here, and the message asks on the host's, so on another host the worker is
    // started again for the other device; that is why the starts are not counted.)
    let first = notes(&runtime, "models");
    assert!(first.contains(&"read 15.vvm".to_owned()) && first.iter().all(|line| line.ends_with(" 15.vvm")), "{first:?}");
    assert_eq!(notes(&runtime, "asked"), ["parts 20"]);

    // ずんだもん's normal style is in 0.vvm: the next message is read by a worker with that pack.
    run.settings(json!({ "engine_voice_id": "3", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "ノーマル" }));
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-2", "message": "こんばんは" })));
    eventually("the bus counts it", || run.status()["completed"] == 2);
    assert_eq!(notes(&runtime, "models")[first.len()..], ["measure 0.vvm", "read 0.vvm"]);
    assert_eq!(notes(&runtime, "asked"), ["parts 20", "parts 3"]);
    run.ui.ok("/run/disable_tts", None);
    run.ui.stop();
}

#[test]
fn in_app_voicevox_reads_japanese_after_measuring_apart() {
    let run = start(json!({}), Platform::Windows);
    let voices = || run.ui.ok("/get/data/tts_engine_voices", Some(json!({ "engine": "voicevox_core", "url": "", "request_id": "v-1" })));
    // Nothing set up: the answer says what is missing, and nothing is started.
    let answer = voices();
    assert_eq!((answer["connected"].clone(), answer["error_code"].clone(), answer["voices"].clone()), (json!(false), json!("voicevox_runtime_missing"), json!([])));
    assert_eq!(answer["voicevox"]["state"], "stopped");
    let runtime = place_voicevox(&run.ui.dir, false);
    assert_eq!(voices()["error_code"], "voicevox_model_missing");
    place_voicevox(&run.ui.dir, true);
    let answer = voices();
    assert_eq!((answer["connected"].clone(), answer["version"].clone(), answer["voices"].as_array().unwrap().len()), (json!(true), json!("0.17.1"), 10));

    run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_engine": "voicevox_core" }));
    assert_eq!(error_code(&run.enable()), "tts_engine_voice_unset");
    run.settings(json!({ "engine_voice_id": "3", "engine_voice_speaker": "ずんだもん", "engine_voice_style": "ノーマル" }));
    // ON measures parts in a process of its own, then starts the worker that reads in parts: the
    // GPU route, the default on Windows.
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    let state = voices()["voicevox"].clone();
    assert_eq!((state["state"].as_str(), state["synthesis"].as_str(), state["gpu"].as_bool()), (Some("ready"), Some("parts"), Some(true)));
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "こんにちは" })));
    eventually("the speech is played", || run.voice.played().iter().any(|p| p.device == OUTPUT && p.closed && !p.bytes.is_empty()));
    let played = run.voice.played().into_iter().find(|p| p.device == OUTPUT).unwrap();
    assert_eq!((played.rate, played.channels), (24000, 1));
    assert!(played.bytes.len() < 5 * 28 * 256 * 2 + 9 * 256 * 2, "the near-silence before the voice was dropped");
    eventually("the bus counts it", || run.status()["completed"] == 1);
    assert_eq!(std::fs::read_to_string(runtime.join("asked")).unwrap().lines().collect::<Vec<_>>(), ["parts 3"], "one request, never the text");
    assert!(!run.process_log().contains("こんにちは"));
    // OFF ends the worker.
    run.ui.ok("/run/disable_tts", None);
    assert_eq!(voices()["voicevox"]["state"], "stopped");

    // Parts too slow for playback: whole sentences, decided by the measurement alone.
    std::fs::write(runtime.join("speed"), "0.7").unwrap();
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    assert_eq!(voices()["voicevox"]["synthesis"], "whole");
    run.ui.ok("/run/disable_tts", None);
    // A measurement that fails says why, and TTS stays off.
    std::fs::write(runtime.join("fail"), "voicevox_gpu_unavailable").unwrap();
    assert_eq!(error_code(&run.enable()), "voicevox_gpu_unavailable");
    assert_eq!(run.status()["tts_enabled"], false);
    run.ui.stop();
}

#[test]
fn the_output_list_comes_from_the_audio_devices() {
    let audio = FakeAudio::new();
    audio.set_outputs(Some(&[(OUTPUT, "CABLE Input"), ("Windows WASAPI: Speakers", "Speakers")]));
    let run = start_with(json!({}), Platform::Windows, FakeVoice::new(), audio.clone(), false);
    let devices = run.ui.ok("/get/data/voice_output_devices", None);
    assert_eq!(devices, json!({ "devices": [{ "id": OUTPUT, "label": "CABLE Input" }, { "id": "Windows WASAPI: Speakers", "label": "Speakers" }], "error": null }));
    audio.set_outputs(None);
    assert_eq!(run.ui.ok("/get/data/voice_output_devices", None), json!({ "devices": [], "error": "audio_devices_unavailable" }));
    run.ui.stop();
}


/// Waits until the route has confirmed what it was last asked (`phase` muted or open): a resume
/// is refused before that (`voice_route_not_ready`).
fn route_settled(run: &Run) {
    eventually("the route confirms", || {
        let phase = run.ui.ok("/get/data/voice_route", None)["phase"].clone();
        phase == "muted" || phase == "open"
    });
}

fn start_direct(run: &Run, body: Value) -> Value {
    // The receiver stamps the generation; the UI never sends it.
    run.ui.request("/run/start_direct_voice", Some(body))
}

#[test]
fn direct_voice_passes_the_microphone_through_on_its_own_switch() {
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)", "CABLE Output (VB-Audio Virtual Cable)"]));
    voice.set_outputs(&[OUTPUT]);
    voice.set_default_mic(Some("Mic (Realtek)"));
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let sources = run.ui.ok("/get/data/direct_voice_sources", None);
    assert_eq!(sources["sources"][0], json!({ "id": source("Mic (Realtek)").id.to_json(), "label": "Mic (Realtek)" }));
    assert_eq!(sources["preferred"]["name"], wasapi("Mic (Realtek)"), "without a Device page choice among them, the OS default is the default input");
    run.voice.set_sources(None);
    assert_eq!(run.ui.ok("/get/data/direct_voice_sources", None), json!({ "sources": [], "error": "source_bridge_devices_unavailable", "preferred": null }));
    run.voice.set_sources(Some(&["Mic (Realtek)", "CABLE Output (VB-Audio Virtual Cable)"]));
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["mode"].as_str(), state["requested"].clone(), state["output_route"].as_str()), (Some("off"), json!(false), Some("device")));

    let mic = source("Mic (Realtek)").id.to_json();
    // A start needs the output device on Windows.
    assert_eq!(error_code(&start_direct(&run, json!({ "source": mic }))), "source_bridge_output_required");
    assert_eq!(error_code(&start_direct(&run, json!({ "source": { "name": "x" } }))), "source_bridge_source_invalid");
    assert_eq!(error_code(&start_direct(&run, json!({ "source": mic, "mode": "passthrough", "options": { "a": 1 } }))), "source_bridge_source_invalid");
    run.settings(json!({ "output_device": OUTPUT }));
    let started = start_direct(&run, json!({ "source": mic }));
    assert_eq!(started["status"], 200, "{started}");
    eventually("the bridge runs", || run.ui.ok("/get/data/direct_voice_state", None)["active"] == true);
    assert_eq!(run.voice.passthrough_starts(), vec![Some(OUTPUT.to_owned())]);
    // The route's mute holds the device silent (no OS gate behind it); resumed, the voice goes.
    eventually("the microphone reaches the device", || run.played_on(OUTPUT) > 0);
    // TTS controls never stop it.
    run.ui.ok("/run/stop_voice", None);
    run.ui.ok("/run/disable_tts", None);
    assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["requested"], true);
    // Changing the output device while it runs needs an explicit stop.
    assert_eq!(error_code(&run.settings(json!({ "output_device": "Windows WASAPI: Speakers" }))), "direct_voice_stop_required");
    let stopped = run.ui.ok("/run/stop_direct_voice", None);
    assert_eq!(stopped["requested"], false);
    // A start decided before that stop is refused.
    let stale = run.ui.backend.dispatcher().call(Some("/run/start_direct_voice"), &json!({ "source": mic, "_direct_generation": 0 }));
    assert_eq!(stale.result["error_code"], "source_bridge_stale_start");
    run.ui.stop();
}

/// The objects the direct voice's start and a voice audition take (#1476): what each is answered
/// and refused with, compared as text. On Windows without an output device and without a monitor,
/// a start the request passes is refused for those, so nothing opens or plays.
#[test]
fn the_direct_voice_and_audition_starts_are_answered_field_by_field() {
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)"]));
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let send = |endpoint: &str, data: Option<Value>| answered(&run, endpoint, data);
    let mic = source("Mic (Realtek)").id.to_json();

    // A direct voice start: the microphone, the mode (passthrough without one) and the options of
    // a conversion, with the generation the receiver stamps over any the request held. Its other
    // fields are not read. A passthrough takes no options; a conversion takes RVC's, or Seed-VC's
    // runtime and reference, which fail to start later.
    let direct = "/run/start_direct_voice";
    let (_files, rvc) = rvc_files("convert");
    for passed in [
        json!({ "source": mic }),
        json!({ "source": mic, "mode": "passthrough" }),
        json!({ "source": mic, "mode": "passthrough", "options": {} }),
        json!({ "source": mic, "mode": "passthrough", "options": null }),
        json!({ "source": mic, "options": null }),
        json!({ "source": mic, "other": 1 }),
        json!({ "source": mic, "_direct_generation": 99 }),
        json!({ "source": mic, "mode": "converted", "options": rvc }),
        json!({ "source": mic, "mode": "converted", "options": { "runtime": "/seed", "reference": "/voice.wav" } }),
    ] {
        assert_eq!(send(direct, Some(passed.clone())), refused_with(409, "source_bridge_output_required"), "{passed}");
    }
    for bad in [
        None,
        Some(json!("mic")),
        Some(json!({})),
        Some(json!({ "source": { "name": "x" } })),
        Some(json!({ "source": null })),
        Some(json!({ "mode": "passthrough" })),
        Some(json!({ "source": mic, "mode": "other" })),
        Some(json!({ "source": mic, "mode": null })),
        Some(json!({ "source": mic, "mode": 1 })),
        Some(json!({ "source": mic, "options": { "a": 1 } })),
        Some(json!({ "source": mic, "mode": "passthrough", "options": { "a": 1 } })),
        Some(json!({ "source": mic, "mode": "passthrough", "options": [] })),
        Some(json!({ "source": mic, "mode": "converted" })),
        Some(json!({ "source": mic, "mode": "converted", "options": {} })),
        Some(json!({ "source": mic, "mode": "converted", "options": { "engine": "rvc" } })),
        Some(json!({ "source": mic, "mode": "converted", "options": { "runtime": "/seed" } })),
        Some(json!({ "source": mic, "mode": "converted", "options": { "runtime": "", "reference": "/voice.wav" } })),
        Some(json!({ "source": mic, "mode": "converted", "options": { "runtime": "/seed", "reference": "/v", "x": 1 } })),
        Some(json!({ "source": mic, "mode": "converted", "options": { "runtime": "/seed", "reference": 5 } })),
    ] {
        assert_eq!(send(direct, bad.clone()), refused_with(400, "source_bridge_source_invalid"), "{bad:?}");
    }
    // Past the receiver, which stamps every request it queues, a start without a whole generation
    // of zero or more is refused.
    let call = |data: Value| {
        let answer = run.ui.backend.dispatcher().call(Some(direct), &data);
        (u64::from(answer.status), answer.result.to_string())
    };
    assert_eq!(call(json!({ "source": mic, "_direct_generation": 0 })), refused_with(409, "source_bridge_output_required"));
    for generation in [None, Some(json!("0")), Some(json!(-1)), Some(json!(null))] {
        let mut data = json!({ "source": mic });
        if let Some(generation) = generation.clone() {
            data["_direct_generation"] = generation;
        }
        assert_eq!(call(data), refused_with(400, "source_bridge_source_invalid"), "{generation:?}");
    }

    // A voice audition: a TTS profile's sentence by its id, in the profile's language, or a voice
    // model's id with a recording of the microphone, its length and the pitch and index rate to
    // hear.
    let audition = "/run/start_voice_audition";
    let rvc = json!({ "kind": "rvc", "entry": "rvc-saisho", "source": "recording", "input": mic, "seconds": 5, "pitch": -3, "index_rate": 0.5 });
    let with = |key: &str, value: Value| {
        let mut changed = rvc.clone();
        changed[key] = value;
        changed
    };
    let mut without_input = rvc.clone();
    without_input.as_object_mut().unwrap().remove("input");
    for passed in [
        json!({ "kind": "tts", "profile": "japanese", "sentence": "ja" }),
        json!({ "kind": "tts", "profile": "multilingual", "sentence": "en" }),
        rvc.clone(),
        with("entry", json!("user-0123456789ab")),
        with("entry", json!("a".repeat(128))),
        with("entry", json!("a.b:c_d-e")),
        with("index_rate", json!(1)),
        with("index_rate", json!(0)),
        with("pitch", json!(-24)),
        with("pitch", json!(24)),
        with("seconds", json!(1)),
        with("seconds", json!(10)),
    ] {
        assert_eq!(send(audition, Some(passed.clone())), refused_with(409, "voice_audition_monitor_off"), "{passed}");
    }
    for bad in [
        None,
        Some(json!("tts")),
        Some(json!({})),
        Some(json!({ "kind": "tts", "profile": "japanese", "sentence": "en" })),
        Some(json!({ "kind": "tts", "profile": "multilingual", "sentence": "ja" })),
        Some(json!({ "kind": "tts", "profile": "asr", "sentence": "ja" })),
        Some(json!({ "kind": "tts", "profile": "japanese", "sentence": "こんにちは" })),
        Some(json!({ "kind": "tts", "profile": "japanese", "sentence": "ja", "text": "x" })),
        Some(json!({ "kind": "tts", "profile": "japanese" })),
        Some(json!({ "kind": "TTS", "profile": "japanese", "sentence": "ja" })),
        Some(json!({ "kind": 1, "profile": "japanese", "sentence": "ja" })),
        Some(json!({ "profile": "japanese", "sentence": "ja" })),
        Some(with("kind", json!("tts"))),
        Some(with("entry", json!(""))),
        Some(with("entry", json!("a".repeat(129)))),
        Some(with("entry", json!("/voices/model.pth"))),
        Some(with("entry", json!(5))),
        Some(with("source", json!("file"))),
        Some(with("input", json!("Mic (Realtek)"))),
        Some(with("seconds", json!(0))),
        Some(with("seconds", json!(11))),
        Some(with("seconds", json!(2.5))),
        Some(with("pitch", json!(25))),
        Some(with("pitch", json!(1.5))),
        Some(with("pitch", json!("3"))),
        Some(with("index_rate", json!(1.5))),
        Some(with("index_rate", json!(-0.1))),
        Some(with("index_rate", json!("0.5"))),
        Some(with("model", json!("/voices/model.pth"))),
        Some(without_input),
    ] {
        assert_eq!(send(audition, bad.clone()), refused_with(400, "voice_audition_request_invalid"), "{bad:?}");
    }
    assert_eq!(run.voice.captures(), 0, "no microphone was opened");
    run.ui.stop();
}

fn converting_run() -> Run {
    conversion_route(None)
}

fn conversion_route(planned: Option<bool>) -> Run {
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)"]));
    voice.set_outputs(&[OUTPUT]);
    let run = start_route(json!({}), Platform::Windows, voice, FakeAudio::new(), false, planned);
    run.settings(json!({ "output_device": OUTPUT }));
    run
}

#[test]
fn a_conversion_runs_through_the_worker_and_never_passes_the_microphone_through() {
    let run = converting_run();
    let core = run.ui.backend.core().clone();
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    let started = start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }));
    assert_eq!(started["status"], 200, "{started}");
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["mode"].as_str(), state["conversion_device"].as_str(), state["conversion_latency_ms"].clone()), (Some("converted"), Some("gpu"), json!(52)));
    assert!(!core.voice_target_idle("rvc"), "a downloaded model must not replace the one converting");
    // Not muted (nothing saved), the device gets the converted voice.
    eventually("converted audio is written", || run.voice.played().iter().any(|p| p.device == OUTPUT && p.bytes.as_chunks::<2>().0.iter().any(|s| *s != [0, 0])));
    let played = run.voice.played().into_iter().find(|p| p.device == OUTPUT).unwrap();
    // The fake worker turns each sample's sign and adds one: never the microphone itself.
    let samples: Vec<i16> = played.bytes.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).filter(|s| *s != 0).collect();
    assert!(!samples.is_empty() && samples.iter().all(|s| (s - 1) % 100 == 0), "a block that was not the worker's answer reached the device");
    // The flow panel shows the converted voice.
    let flow = run.ui.ok("/get/data/io_flow", None);
    assert_eq!((flow["voice"]["outputs"][2]["carried"].as_str(), flow["voice"]["outputs"][2]["engine"].as_str()), (Some("converted"), Some("rvc")));
    // Muted, the device route writes silence: no OS gate is behind it.
    run.ui.ok("/run/mute_voice", None);
    eventually("the flow says muted", || run.ui.ok("/get/data/io_flow", None)["voice"]["outputs"][2]["carried"] == "muted");
    let written = run.played_on(OUTPUT);
    eventually("silence is written", || run.played_on(OUTPUT) > written + 7680);
    let played = run.voice.played().into_iter().find(|p| p.device == OUTPUT).unwrap();
    assert!(played.bytes[played.bytes.len() - 7680..].iter().all(|b| *b == 0), "the muted voice reached the device");
    // Saving direct voice settings needs a stop first.
    assert_eq!(error_code(&run.ui.request("/set/data/direct_voice_settings", Some(json!({ "mode": "converted" })))), "vc_stop_required");
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion stops", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false
    });
    assert!(core.voice_target_idle("rvc"));
    let saved = run.ui.ok("/set/data/direct_voice_settings", Some(json!({ "mode": "converted", "engine": "rvc", "rvc_pitch": 3 })));
    assert_eq!(saved["settings"]["rvc_pitch"], 3);
    assert_eq!(error_code(&run.ui.request("/set/data/direct_voice_settings", Some(json!({ "rvc_pitch": 99 })))), "vc_settings_invalid");
    eventually("the direct voice settings are saved", || run.ui.saved()["DIRECT_VOICE_SETTINGS"]["rvc_pitch"] == 3);
    run.ui.stop();
}

#[test]
fn a_linux_conversion_goes_into_the_managed_vc_input_and_leaves_mute_to_its_gate() {
    // Decision 11: on Linux the converted voice goes into the managed route's VC input, captured
    // from PipeWire (`_PipeWireRoute`). The route's OS gate mutes it; nothing is silenced here.
    // With the monitor off nothing is opened for it (`test_disabled_monitor_opens_nothing`).
    let voice = FakeVoice::new();
    let gate = voice.gate();
    let run = start_with(json!({}), Platform::Linux, voice, FakeAudio::new(), false);
    assert_eq!(run.settings(json!({ "routing": "managed", "monitor": "off" }))["status"], 200);
    eventually("the managed route is ready", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    let mic = source("Mic").id.to_json();
    let (_files, options) = rvc_files("convert");
    let started = start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }));
    assert_eq!(started["status"], 200, "{started}");
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["output_route"], "managed");
    let converted = |run: &Run| {
        run.voice.played().into_iter().find(|p| p.device == MANAGED_VC).map(|p| p.bytes).unwrap_or_default()
    };
    eventually("converted audio reaches the VC input", || converted(&run).as_chunks::<2>().0.iter().any(|s| *s != [0, 0]));
    let played = run.voice.played().into_iter().find(|p| p.device == MANAGED_VC).unwrap();
    assert_eq!((played.rate, played.channels), (48000, 1));
    assert!(!run.voice.played().iter().any(|p| p.device.starts_with("monitor:")), "a monitor was opened while it was off");
    // The fake worker turns each sample's sign and adds one: never the microphone itself.
    let samples: Vec<i16> = played.bytes.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).filter(|s| *s != 0).collect();
    assert!(samples.iter().all(|s| (s - 1) % 100 == 0), "a block that was not the worker's answer reached the VC input");
    // Muted, the OS gate holds the voice; the conversion keeps writing what it converts.
    run.ui.ok("/run/mute_voice", None);
    eventually("the gate is closed", || *gate.source_muted.lock().unwrap());
    let written = converted(&run).len();
    eventually("the conversion goes on", || converted(&run).len() > written + 7680);
    let bytes = converted(&run);
    assert!(bytes[bytes.len() - 7680..].iter().any(|b| *b != 0), "the conversion wrote silence in place of the gate");
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion stops", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false
    });
    // A Linux build without PipeWire cannot convert, as every Linux build could not before.
    run.voice.set_managed_vc(false);
    assert_eq!(error_code(&start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))), "vc_start_failed");
    run.ui.stop();
}

// CT-23 (docs/spec/contracts.md): on the managed route a mute stops the monitor; a resume waits for the gate.
#[test]
fn a_linux_conversion_is_monitored_and_its_gate_holds_the_monitor_but_not_the_conversion() {
    // The managed route's cases of `test_monitor_vc.py` and `test_vc_monitor_mute.py` (decision
    // 11): the monitor gets the converted blocks the VC input gets; a mute, or a gate that fails,
    // stops the monitor while the conversion goes on; a resume brings it back; and the external
    // route converts nothing and leaves the gate alone.
    let voice = FakeVoice::new();
    let gate = voice.gate();
    let run = start_with(json!({}), Platform::Linux, voice, FakeAudio::new(), false);
    const HEADPHONES: &str = "alsa_output.headphones";
    assert_eq!(run.settings(json!({ "routing": "managed", "monitor": "on", "monitor_device": HEADPHONES }))["status"], 200);
    route_settled(&run);
    run.ui.ok("/run/resume_voice", None);
    eventually("the gate opens", || !*gate.source_muted.lock().unwrap());
    let mic = source("Mic").id.to_json();
    let (_files, options) = rvc_files("convert");
    let monitor = format!("monitor:{HEADPHONES}");
    let monitor_bytes = || run.voice.played().iter().filter(|p| p.device == monitor).map(|p| p.bytes.len()).sum::<usize>();
    let converted = || run.voice.played().iter().filter(|p| p.device == MANAGED_VC).map(|p| p.bytes.len()).sum::<usize>();
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options.clone() }))["status"], 200);
    eventually("the monitor hears the converted voice", || {
        run.voice.played().iter().filter(|p| p.device == monitor).any(|p| p.bytes.as_chunks::<2>().0.iter().any(|s| *s != [0, 0]))
    });
    for played in run.voice.played().into_iter().filter(|p| p.device == monitor || p.device == MANAGED_VC) {
        let samples: Vec<i16> = played.bytes.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).filter(|s| *s != 0).collect();
        assert!(samples.iter().all(|s| (s - 1) % 100 == 0), "{} got audio that was not the worker's answer", played.device);
    }

    // Muted: the gate holds the VC input, the conversion goes on into it, the monitor stops.
    run.ui.ok("/run/mute_voice", None);
    eventually("the gate is closed", || *gate.source_muted.lock().unwrap());
    // What the monitor had taken before the mute may still play out (at most 500 ms).
    std::thread::sleep(Duration::from_millis(700));
    let (heard, written) = (monitor_bytes(), converted());
    eventually("the conversion goes on while muted", || converted() > written + 7680);
    assert_eq!(monitor_bytes(), heard, "the monitor went on while muted");
    route_settled(&run);
    run.ui.ok("/run/resume_voice", None);
    eventually("the monitor hears it again", || monitor_bytes() > heard);

    // A gate that fails mutes the monitor too; the conversion is not stopped, and a resume is
    // refused until the gate answers.
    gate.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    run.ui.ok("/run/mute_voice", None);
    eventually("the failure is reported", || run.ui.ok("/get/data/voice_route", None)["error"] == "managed_endpoint_missing_or_invalid");
    std::thread::sleep(Duration::from_millis(700));
    let (heard, written) = (monitor_bytes(), converted());
    eventually("the conversion goes on", || converted() > written + 7680);
    assert_eq!(monitor_bytes(), heard, "the monitor went on while the gate failed");
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["requested"].clone(), state["active"].clone()), (json!(true), json!(true)));
    assert_eq!(error_code(&run.ui.request("/run/resume_voice", None)), "voice_route_not_ready");
    gate.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion stops", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false
    });

    // The external route converts nothing and never touches the gate.
    assert_eq!(run.settings(json!({ "routing": "external" }))["status"], 200);
    let (source_muted, direct_muted) = (*gate.source_muted.lock().unwrap(), *gate.direct_muted.lock().unwrap());
    assert_eq!(error_code(&start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))), "source_bridge_managed_required");
    run.ui.ok("/run/mute_voice", None);
    route_settled(&run);
    run.ui.ok("/run/resume_voice", None);
    route_settled(&run);
    assert_eq!(run.status()["muted"], false);
    assert_eq!((*gate.source_muted.lock().unwrap(), *gate.direct_muted.lock().unwrap()), (source_muted, direct_muted), "the external route touched the gate");
    run.ui.stop();
}

#[test]
fn a_monitor_that_fails_or_stalls_never_stops_a_linux_conversion() {
    // `test_monitor_failure_never_affects_converted_output` (missing, unplugged, stalled): the VC
    // input gets every converted block, and a monitor that fails tells its own code. One that
    // stalls only holds itself up.
    for (fault, told) in [
        (MonitorFault::Missing, Some("monitor_output_missing")),
        (MonitorFault::Unplugged, Some("monitor_output_disconnected")),
        (MonitorFault::Stalled(Arc::new(AtomicBool::new(false))), None),
    ] {
        let voice = FakeVoice::new();
        voice.set_monitor_fault(fault.clone());
        let run = start_with(json!({}), Platform::Linux, voice, FakeAudio::new(), false);
        assert_eq!(run.settings(json!({ "routing": "managed", "monitor": "on", "monitor_device": "alsa_output.headphones" }))["status"], 200);
        route_settled(&run);
        run.ui.ok("/run/resume_voice", None);
        let mic = source("Mic").id.to_json();
        let (_files, options) = rvc_files("convert");
        assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
        if let Some(code) = told {
            eventually("the monitor's failure is told", || run.ui.ok("/get/data/direct_voice_state", None)["monitor_error"] == code);
        }
        let converted = || run.voice.played().iter().filter(|p| p.device == MANAGED_VC).map(|p| p.bytes.len()).sum::<usize>();
        eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
        let written = converted();
        // Four blocks more, as Python waited for.
        eventually("the conversion goes on", || converted() >= written + 4 * 3840);
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        assert_eq!((state["active"].clone(), state["error"].clone()), (json!(true), Value::Null), "{state}");
        if told.is_none() {
            assert_eq!(state["monitor_error"], Value::Null, "a monitor that only waits is not a failure");
        }
        run.ui.ok("/run/stop_direct_voice", None);
        if let MonitorFault::Stalled(release) = fault {
            release.store(true, Ordering::SeqCst);
        }
        run.ui.stop();
    }
}

// CT-22, CT-23 (docs/spec/contracts.md): a stop or a mute leaves the conversion and the TTS
// switch as they were, and a resume waits for the gate.
#[test]
fn a_resume_waits_for_the_gate_and_keeps_tts_and_the_conversion_on() {
    // `test_controller_waits_for_resume_confirmation_and_keeps_both_switches`: a conversion on
    // the managed route starts muted with its monitor; a resume opens the monitor only once the
    // gate has confirmed it; a mute closes it again and leaves TTS and the conversion on, and a
    // stop of the speech touches neither.
    let voice = FakeVoice::new();
    let gate = voice.gate();
    let run = start_with(json!({}), Platform::Linux, voice, FakeAudio::new(), false);
    const HEADPHONES: &str = "alsa_output.headphones";
    assert_eq!(run.settings(json!({ "routing": "managed", "monitor": "on", "monitor_device": HEADPHONES }))["status"], 200);
    route_settled(&run);
    let mic = source("Mic").id.to_json();
    let (_files, options) = rvc_files("convert");
    let monitor = format!("monitor:{HEADPHONES}");
    let monitor_bytes = || run.voice.played().iter().filter(|p| p.device == monitor).map(|p| p.bytes.len()).sum::<usize>();
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    let next_conversion = || {
        let bytes = run.played_on(MANAGED_VC);
        eventually("another converted block reaches the managed route", || run.played_on(MANAGED_VC) > bytes);
    };
    next_conversion();
    assert_eq!(monitor_bytes(), 0, "the monitor was heard while the route was muted");
    assert!(*gate.source_muted.lock().unwrap());
    let generation = run.ui.ok("/get/data/direct_voice_state", None)["generation"].clone();
    run.ui.ok("/run/resume_voice", None);
    route_settled(&run);
    eventually("the monitor hears the conversion", || monitor_bytes() > 0);

    // TTS on; a mute closes the gate and the monitor, and leaves both switches on.
    let server = FakeTts::speechcpp(0.1);
    assert_eq!(run.settings(json!({ "mode": "original", "japanese_url": server.url }))["status"], 200);
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    run.ui.ok("/run/mute_voice", None);
    route_settled(&run);
    assert!(*gate.source_muted.lock().unwrap());
    next_conversion();
    let heard = monitor_bytes();
    next_conversion();
    assert_eq!(monitor_bytes(), heard, "the monitor went on while muted");
    assert_eq!(run.status()["tts_enabled"], true, "a mute is not OFF");
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["generation"].clone(), state["requested"].clone(), state["active"].clone()), (generation.clone(), json!(true), json!(true)));

    // A resume the gate has not confirmed yet keeps everything muted.
    gate.hold_resume.store(true, Ordering::SeqCst);
    gate.resuming.store(false, Ordering::SeqCst);
    run.ui.ok("/run/resume_voice", None);
    eventually("the resume reaches the gate", || gate.resuming.load(Ordering::SeqCst));
    next_conversion();
    assert_eq!(monitor_bytes(), heard, "the monitor opened before the gate confirmed");
    assert_eq!(run.status()["muted"], true);
    gate.hold_resume.store(false, Ordering::SeqCst);
    route_settled(&run);
    eventually("the monitor hears it again", || monitor_bytes() > heard);
    assert_eq!(run.status()["muted"], false);
    assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["generation"], generation, "the conversion was restarted");

    // Stopping the speech leaves the monitor and the conversion as they are.
    run.ui.ok("/run/stop_voice", None);
    let heard = monitor_bytes();
    eventually("the monitor goes on", || monitor_bytes() > heard);
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["requested"].clone(), state["active"].clone()), (json!(true), json!(true)));
    run.ui.ok("/run/stop_direct_voice", None);
    run.ui.stop();
}

#[test]
fn a_capture_that_fails_ends_the_conversion_with_its_own_code() {
    // Decision 3 of #733 (`_capture_failed`): a capture's fixed code is shown as it is; the
    // settings explain some of them (`asr_capture_start_timeout`). Anything else is
    // `vc_capture_failed`.
    let run = converting_run();
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    for (code, shown) in [
        ("asr_capture_start_timeout", "asr_capture_start_timeout"),
        ("asr_capture_stream_create_failed", "asr_capture_stream_create_failed"),
        ("asr_capture_failed", "vc_capture_failed"),
        ("the device said something", "vc_capture_failed"),
    ] {
        run.voice.fail_capture(Some(code));
        assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options.clone() }))["status"], 200);
        eventually("the conversion fails", || run.ui.ok("/get/data/direct_voice_state", None)["error"] == shown);
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        assert_eq!((state["requested"].clone(), state["active"].clone()), (json!(false), json!(false)), "{code}: {state}");
        // The next start is refused while this one still cleans up.
        eventually("the conversion has stopped", || {
            let state = run.ui.ok("/get/data/direct_voice_state", None);
            state["pending"] == false && state["stopping"] == false
        });
    }
    run.ui.stop();
}

#[test]
fn a_conversion_converts_in_the_block_of_the_advanced_settings() {
    // #531: the worker chooses unless the user chose a block (0, "automatic", by default). The
    // worker is asked for the saved block when a conversion starts, and the state says which
    // one runs: the stand-in worker chooses 80 ms when asked to choose.
    let run = converting_run();
    let mic = source("Mic (Realtek)").id.to_json();
    let (files, options) = rvc_files("convert");
    let asked = || std::fs::read_to_string(files.path().join("rvc").join("asked-block-ms")).unwrap();
    let converts_in = |asked_for: &str, ms: i64| {
        assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
        eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
        assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["conversion_block_ms"], ms);
        assert_eq!(asked(), asked_for);
        run.ui.ok("/run/stop_direct_voice", None);
        eventually("the conversion stops", || {
            let state = run.ui.ok("/get/data/direct_voice_state", None);
            state["requested"] == false && state["pending"] == false
        });
        assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["conversion_block_ms"], Value::Null);
    };
    let asked_to_time = || run.ui.dir.join("vc_runtimes").join("rvc-block-lengths.remeasure").is_file();
    assert_eq!(run.ui.ok("/get/data/rvc_block_ms", None), 0);
    converts_in("auto", 80);
    assert!(!asked_to_time(), "the default asks for nothing");
    assert_eq!(run.ui.ok("/set/data/rvc_block_ms", Some(json!(120))), 120);
    converts_in("120", 120);
    assert!(!asked_to_time(), "a chosen length asks for nothing");
    // Choosing Automatic again asks the worker to time the GPU again at the next start (it
    // removes the request; the stand-in worker does not).
    assert_eq!(run.ui.ok("/set/data/rvc_block_ms", Some(json!(0))), 0);
    assert!(asked_to_time());
    converts_in("auto", 80);
    assert_eq!(run.ui.ok("/set/data/rvc_block_ms", Some(json!(120))), 120);
    // Anything but 0 or 20 to 200 ms in steps of 20 is refused, and the saved block stays.
    for bad in [json!(30), json!(10), json!(220), json!(-40), json!("forty"), json!("auto"), json!(null)] {
        let answer = run.ui.request("/set/data/rvc_block_ms", Some(bad.clone()));
        assert_eq!((error_code(&answer), answer["result"]["data"].clone()), ("VALIDATION_RVC_BLOCK_MS", json!(120)), "{bad}");
    }
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["RVC_BLOCK_MS"], 120);
    run.ui.stop();
}

#[test]
fn a_worker_that_would_use_another_block_is_refused_and_a_bad_saved_block_loads_as_the_default() {
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)"]));
    voice.set_outputs(&[OUTPUT]);
    // Edited by hand: not a block a conversion may use. It loads as the default: automatic.
    let run = start_with(json!({ "RVC_BLOCK_MS": 30 }), Platform::Windows, voice, FakeAudio::new(), false);
    run.settings(json!({ "output_device": OUTPUT }));
    assert_eq!(run.ui.ok("/get/data/rvc_block_ms", None), 0);
    assert_eq!(run.ui.ok("/set/data/rvc_block_ms", Some(json!(40))), 40);
    let mic = source("Mic (Realtek)").id.to_json();
    // The worker confirms 80 ms when it was asked for 40: its blocks would not be the owner's.
    let (_files, options) = rvc_files("block:80");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the mismatch is refused", || run.ui.ok("/get/data/direct_voice_state", None)["error"] == "vc_ready_invalid");
    assert_eq!(run.voice.captures(), 0, "the microphone was opened");
    eventually("the refused start has ended", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["pending"] == false && state["stopping"] == false
    });
    // Left to the worker, the block it says is the session's (#531).
    assert_eq!(run.ui.ok("/set/data/rvc_block_ms", Some(json!(0))), 0);
    let (_chosen, options) = rvc_files("block:120");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["conversion_block_ms"], 120);
    run.ui.stop();
}

/// The loudest sample of `bytes`.
fn loudest(bytes: &[u8]) -> u16 {
    samples(bytes).iter().map(|s| s.unsigned_abs()).max().unwrap_or(0)
}

#[test]
fn speech_plays_at_its_output_volume_and_its_monitor_hears_the_same() {
    // #1835, decision 2 (a) of 2026-12-04: the volume of the speech the TTS output plays, 50, 100
    // or 200 percent, saved on its own and read at each block: the next sentence plays at a new
    // volume without saving the voice settings again.
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(0.2);
    assert_eq!((run.ui.ok("/get/data/tts_output_volume", None), run.ui.ok("/get/data/rvc_output_volume", None)), (json!(100), json!(100)));
    let answer = run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": server.url, "monitor": "on", "monitor_device": MONITOR }));
    assert_eq!(answer["status"], 200, "{answer}");
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    let monitor = format!("monitor:{MONITOR}");
    let spoken = |id: &str, count: usize| {
        run.ui.ok("/run/send_message_box", Some(json!({ "id": id, "message": "spoken words" })));
        let done = |device: &str| run.voice.played().into_iter().filter(|p| p.device == device && p.closed).collect::<Vec<_>>();
        eventually("the sentence is played and heard", || done(OUTPUT).len() == count && done(&monitor).len() == count);
        (done(OUTPUT).pop().unwrap().bytes, done(&monitor).pop().unwrap().bytes)
    };
    // The fake server's tone peaks at 6000.
    let (output, heard) = spoken("m-1", 1);
    assert_eq!((loudest(&output), loudest(&heard)), (6000, 6000), "at 100 the speech plays as it is made");
    assert_eq!(run.ui.ok("/set/data/tts_output_volume", Some(json!(50))), 50);
    let (output, heard) = spoken("m-2", 2);
    assert_eq!((loudest(&output), loudest(&heard)), (3000, 3000), "the monitor hears what the output plays");
    assert_eq!(run.ui.ok("/set/data/tts_output_volume", Some(json!(200))), 200);
    let (output, heard) = spoken("m-3", 3);
    assert_eq!((loudest(&output), loudest(&heard)), (12000, 12000));
    assert_eq!(run.status()["tts_enabled"], true, "the switch stays on");
    // Anything but 50, 100 or 200 is refused, and the saved volume stays.
    for bad in [json!(75), json!(0), json!(150), json!(-50), json!(400), json!("loud"), json!(null), json!(true)] {
        let answer = run.ui.request("/set/data/tts_output_volume", Some(bad.clone()));
        assert_eq!((error_code(&answer), answer["result"]["data"].clone()), ("VALIDATION_CONFIG_VALUE_INVALID", json!(200)), "{bad}");
    }
    run.ui.ok("/run/shutdown", None);
    assert_eq!(run.ui.saved()["TTS_OUTPUT_VOLUME"], 200);
    run.ui.stop();
}

#[test]
fn an_output_volume_saved_off_its_steps_loads_as_100() {
    // Edited by hand: neither is one of the volumes the settings take.
    let run = start(json!({ "TTS_OUTPUT_VOLUME": 75, "RVC_OUTPUT_VOLUME": "200" }), Platform::Windows);
    assert_eq!((run.ui.ok("/get/data/tts_output_volume", None), run.ui.ok("/get/data/rvc_output_volume", None)), (json!(100), json!(100)));
    assert_eq!(run.ui.ok("/set/data/rvc_output_volume", Some(json!(50))), 50);
    assert_eq!(error_code(&run.ui.request("/set/data/rvc_output_volume", Some(json!(60)))), "VALIDATION_CONFIG_VALUE_INVALID");
    run.ui.ok("/run/shutdown", None);
    assert_eq!((run.ui.saved()["TTS_OUTPUT_VOLUME"].clone(), run.ui.saved()["RVC_OUTPUT_VOLUME"].clone()), (json!(100), json!(50)));
    run.ui.stop();
}

#[test]
fn the_converted_voice_plays_at_its_output_volume_and_follows_a_change_while_it_runs() {
    // #1835, decision 2 (a) of 2026-12-04: the volume of the voice the conversion plays, read at
    // each block: a change is heard without starting the conversion again.
    let run = converting_run();
    assert_eq!(run.ui.ok("/set/data/rvc_output_volume", Some(json!(200))), 200);
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    let written = || run.voice.played().into_iter().find(|p| p.device == OUTPUT).map(|p| p.bytes).unwrap_or_default();
    eventually("converted audio is written", || written().as_chunks::<2>().0.iter().any(|s| *s != [0, 0]));
    // The microphone's tone peaks at 2400; the fake worker turns each sample's sign and adds one,
    // so the converted voice peaks at 2401, and at 200 percent at twice that. Every sample is twice
    // the worker's answer.
    let louder: Vec<i16> = samples(&written()).into_iter().filter(|s| *s != 0).collect();
    assert!(louder.iter().all(|s| s % 2 == 0 && (s / 2 - 1) % 100 == 0), "a sample that was not twice the worker's answer was played");
    assert_eq!(louder.iter().map(|s| s.unsigned_abs()).max(), Some(4802));
    // Turned down while it runs: the blocks after the change play at half the worker's answer.
    assert_eq!(run.ui.ok("/set/data/rvc_output_volume", Some(json!(50))), 50);
    let before = written().len();
    // A block is at most 200 ms (19200 bytes): four blocks later, the ramp is over.
    eventually("blocks after the change are written", || written().len() >= before + 4 * 19200);
    let bytes = written();
    assert!(loudest(&bytes[bytes.len() - 3840..]) <= 1201, "the last 40 ms were louder than half the worker's answer");
    assert!(loudest(&bytes[bytes.len() - 3840..]) > 0, "the voice was not heard");
    assert_eq!(run.voice.captures(), 1, "the conversion started again");
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion stops", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false
    });
    run.ui.stop();
}

#[test]
fn a_conversion_that_cannot_start_says_why_and_opens_nothing() {
    let run = converting_run();
    let mic = source("Mic (Realtek)").id.to_json();
    // The worker refuses to start: its code, and no capture.
    let (_files, options) = rvc_files("fail:vc_gpu_unavailable");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the worker's refusal is shown", || run.ui.ok("/get/data/direct_voice_state", None)["error"] == "vc_gpu_unavailable");
    assert_eq!(run.ui.ok("/get/data/direct_voice_state", None)["requested"], false);
    assert_eq!(run.voice.captures(), 0, "the microphone was opened");
    // A runtime that is not set up: refused before anything starts.
    let (files, mut options) = rvc_files("convert");
    std::fs::remove_file(files.path().join("rvc").join("lib").join(astarot_voice_conversion::worker::ort_library())).unwrap();
    options["model"] = json!(files.path().join("voice.pth").to_str().unwrap());
    eventually("the failed run is reaped", || run.ui.ok("/get/data/direct_voice_state", None)["pending"] == false);
    assert_eq!(error_code(&start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))), "vc_start_failed");
    // Seed-VC ran on Python: its start fails as a missing runtime did.
    let seed = json!({ "source": mic, "mode": "converted", "options": { "runtime": "x", "reference": "y" } });
    assert_eq!(error_code(&start_direct(&run, seed)), "vc_start_failed");
    // A payload the contract refuses never opens the original.
    let bad = json!({ "source": mic, "mode": "converted", "options": { "engine": "rvc", "runtime": "x", "model": "voice.txt", "index": "", "pitch": 0, "index_rate": 0 } });
    assert_eq!(error_code(&start_direct(&run, bad)), "source_bridge_source_invalid");
    assert!(run.voice.passthrough_starts().is_empty(), "a failed conversion fell back to the microphone");
    run.ui.stop();
}

// CT-23 (docs/spec/contracts.md): a mute stops the monitor while the conversion goes on.
#[test]
fn a_conversion_is_heard_on_the_monitor_only_while_it_is_on_and_not_muted() {
    // `test_monitor_vc.py`: the monitor gets the same converted blocks as the voice, nothing
    // is opened for it while it is off, a mute stops it while the conversion goes on, and a
    // resume brings it back. The monitor never gets the microphone itself.
    let run = converting_run();
    run.settings(json!({ "monitor": "on", "monitor_device": MONITOR }));
    route_settled(&run);
    run.ui.ok("/run/resume_voice", None);
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    let monitor = format!("monitor:{MONITOR}");
    let monitor_bytes = || run.voice.played().iter().filter(|p| p.device == monitor).map(|p| p.bytes.len()).sum::<usize>();
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options.clone() }))["status"], 200);
    eventually("the monitor hears the converted voice", || {
        run.voice.played().iter().filter(|p| p.device == monitor).any(|p| p.bytes.as_chunks::<2>().0.iter().any(|s| *s != [0, 0]))
    });
    for played in run.voice.played().into_iter().filter(|p| p.device == monitor) {
        assert_eq!((played.rate, played.channels), (48000, 1));
        let samples: Vec<i16> = played.bytes.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).filter(|s| *s != 0).collect();
        assert!(samples.iter().all(|s| (s - 1) % 100 == 0), "the monitor got audio that was not the worker's answer");
    }

    // Muted: the conversion goes on to the device (as silence there), the monitor stops.
    run.ui.ok("/run/mute_voice", None);
    eventually("the flow says muted", || run.ui.ok("/get/data/io_flow", None)["voice"]["outputs"][2]["carried"] == "muted");
    // What the monitor had taken before the mute may still play out (at most 500 ms).
    std::thread::sleep(Duration::from_millis(700));
    let (heard, written) = (monitor_bytes(), run.played_on(OUTPUT));
    eventually("the conversion goes on while muted", || run.played_on(OUTPUT) > written + 7680);
    assert_eq!(monitor_bytes(), heard, "the monitor went on while muted");

    // Resumed: the monitor hears it again.
    route_settled(&run);
    run.ui.ok("/run/resume_voice", None);
    eventually("the monitor hears it again", || monitor_bytes() > heard);
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion stops", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false
    });

    // Monitor off: a conversion opens nothing for it.
    run.settings(json!({ "monitor": "off" }));
    let before = run.voice.played().iter().filter(|p| p.device.starts_with("monitor:")).count();
    let written = run.played_on(OUTPUT);
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion is written", || run.played_on(OUTPUT) > written + 7680);
    assert_eq!(run.voice.played().iter().filter(|p| p.device.starts_with("monitor:")).count(), before, "a monitor was opened while it was off");
    run.ui.stop();
}

// CT-23 (docs/spec/contracts.md): on the Windows output device a mute cuts the speech and its
// speaker monitor, drops what waits for them, and the resume plays nothing from before the mute.
#[test]
fn a_mute_cuts_the_speech_and_its_monitor_on_the_windows_output_and_nothing_old_plays_after() {
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    assert_eq!(run.settings(json!({ "monitor": "on", "monitor_device": MONITOR }))["status"], 200);
    eventually("the voice is not muted", || run.status()["muted"] == false && run.ui.ok("/get/data/voice_route", None)["phase"] == "open");
    speaking(&run, &server);
    let monitor = format!("monitor:{MONITOR}");
    let monitor_bytes = || run.voice.played().iter().filter(|p| p.device == monitor).map(|p| p.bytes.len()).sum::<usize>();
    for (id, message) in [("w-1", "cut by the mute"), ("w-2", "waiting one"), ("w-3", "waiting two")] {
        run.ui.ok("/run/send_message_box", Some(json!({ "id": id, "message": message })));
    }
    eventually("the speech plays on the output and its monitor", || run.played_on(OUTPUT) > 0 && monitor_bytes() > 0);
    eventually("the others wait", || run.status()["queued"] == 2);

    run.ui.ok("/run/mute_voice", None);
    eventually("the speech stops", || run.status()["muted"] == true && run.status()["active"] == false);
    let status = run.status();
    assert_eq!((status["cancelled"].clone(), status["dropped"].clone(), status["queued"].clone()), (json!(1), json!(2), json!(0)), "{status}");
    assert_eq!(status["tts_enabled"], true, "a mute is not OFF");
    std::thread::sleep(Duration::from_millis(300));
    let (heard, written) = (monitor_bytes(), run.played_on(OUTPUT));
    let whole = (24000 * 3) * 2;
    assert!(written < whole && heard < whole, "the speech played to its end: {written} and {heard} of {whole} bytes");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((run.played_on(OUTPUT), monitor_bytes()), (written, heard), "the output or the monitor went on while muted");

    // The resume plays nothing from before the mute; a message sent after it speaks.
    eventually("the mute is confirmed", || run.ui.ok("/get/data/voice_route", None)["phase"] == "muted");
    run.ui.ok("/run/resume_voice", None);
    eventually("the resume is confirmed", || run.status()["muted"] == false && run.ui.ok("/get/data/voice_route", None)["phase"] == "open");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((run.played_on(OUTPUT), monitor_bytes()), (written, heard), "old speech played after the resume");
    assert_eq!(spoken_inputs(&server), ["cut by the mute"], "a message waiting at the mute was spoken");
    server.set_pace(Duration::ZERO);
    server.set_seconds(0.1);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "w-4", "message": "after" })));
    eventually("the next message is spoken", || run.status()["completed"] == 1);
    assert_eq!(spoken_inputs(&server), ["cut by the mute", "after"]);
    eventually("it plays on the output", || run.played_on(OUTPUT) > written);
    run.ui.stop();
}

#[test]
fn a_worker_that_stalls_or_only_finds_silence_is_never_taken_for_a_conversion() {
    // `test_seedvc_live.py` and `test_rvc_integration.py` (the generic parts): a worker that
    // answers nothing is stopped as stalled, and one that answers only silence is not
    // confirmed as converting. Neither passes the microphone through.
    let run = converting_run();
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("stall");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    // The block it holds grows too old (`vc_block_expired`) before the 1 s read ends (`vc_worker_stalled`).
    eventually("the stalled worker is stopped", || {
        let error = run.ui.ok("/get/data/direct_voice_state", None)["error"].clone();
        error == "vc_worker_stalled" || error == "vc_block_expired"
    });
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["requested"].clone(), state["conversion_verified"].clone()), (json!(false), json!(false)));
    assert!(run.voice.played().iter().filter(|p| p.device == OUTPUT).all(|p| p.bytes.iter().all(|b| *b == 0)), "a stalled worker's microphone reached the device");
    eventually("the failed run is reaped", || run.ui.ok("/get/data/direct_voice_state", None)["pending"] == false);

    let (_files, options) = rvc_files("silence");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion runs", || run.ui.ok("/get/data/direct_voice_state", None)["active"] == true);
    let written = run.played_on(OUTPUT);
    eventually("its answers are written", || run.played_on(OUTPUT) > written + 7680);
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!(state["conversion_verified"], false, "silence alone does not show that the worker converts");
    assert!(run.voice.played().iter().filter(|p| p.device == OUTPUT).all(|p| p.bytes.iter().all(|b| *b == 0)), "the microphone reached the device");
    run.ui.ok("/run/stop_direct_voice", None);

    // On the CPU, the state says so with its delay.
    eventually("the silent run stops", || run.ui.ok("/get/data/direct_voice_state", None)["pending"] == false);
    let (_files, options) = rvc_files("cpu");
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    let state = run.ui.ok("/get/data/direct_voice_state", None);
    assert_eq!((state["conversion_device"].as_str(), state["conversion_latency_ms"].clone()), (Some("cpu"), json!(1182)));
    run.ui.stop();
}

#[test]
fn speech_goes_through_a_running_conversion_when_chosen() {
    let run = converting_run();
    let server = FakeTts::speechcpp(0.5);
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    run.settings(json!({ "mode": "original", "japanese_url": server.url, "conversion": "on" }));
    run.ui.ok("/run/resume_voice", None);
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion runs", || run.ui.ok("/get/data/direct_voice_state", None)["active"] == true);
    // Starting the conversion moves the speech generation; an enable stamped with the
    // generation read just before is refused as stale, so it is asked again until it holds.
    eventually("TTS turns on", || run.enable()["result"]["tts_enabled"] == true);
    let mark = run.ui.lines().len();
    // #861: this failed on Windows a few times without saying whether the speech was late, failed
    // or was cancelled; the status (with `last_error_detail`, #1042) and the speech's trace say it.
    // Both waits say it, so a speech that fails before it reaches the conversion says how too.
    let explain = || {
        let traces: Vec<Value> = run.ui.on(mark, "/run/io_trace").into_iter().map(|t| t["result"]["outputs"]["speech"].clone()).collect();
        format!("voice status {}; speech traces {traces:?}; direct voice {}", run.status(), run.ui.ok("/get/data/direct_voice_state", None))
    };
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "c-1", "message": "through" })));
    eventually_or("the speech is converted", || run.ui.on(mark, "/run/io_trace").iter().any(|t| t["result"]["outputs"]["speech"]["converted"] == true), explain);
    // No output of its own was opened for the speech: it went into the conversion.
    assert!(run.voice.played().iter().all(|p| p.rate == 48000), "speech opened a device of its own");
    eventually_or("the speech completes", || run.status()["completed"] == 1, explain);
    run.ui.stop();
}

// CT-22 (docs/spec/contracts.md): the TTS and conversion switches are apart. Turning TTS off
// leaves the conversion running; turning the conversion off leaves TTS on, and the speech it is
// reading goes on to its end.
#[test]
fn turning_the_conversion_off_leaves_tts_on_and_its_speech_playing() {
    let run = converting_run();
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    assert_eq!(run.settings(json!({ "mode": "original", "japanese_url": server.url }))["status"], 200);
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion is verified", || run.ui.ok("/get/data/direct_voice_state", None)["conversion_verified"] == true);
    let converting = || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        (state["requested"].clone(), state["active"].clone(), state["generation"].clone())
    };
    let before = converting();
    assert_eq!((before.0.clone(), before.1.clone()), (json!(true), json!(true)));

    // TTS on and off leaves the conversion as it was.
    eventually("TTS turns on", || run.enable()["result"]["tts_enabled"] == true);
    assert_eq!(run.ui.ok("/run/disable_tts", None)["tts_enabled"], false);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(converting(), before, "turning TTS off touched the conversion");

    // The conversion off while TTS reads: TTS stays on and the speech is not cut. The speech has
    // an output of its own at the server's 24 kHz, apart from the conversion's 48 kHz on the same
    // device, and the conversion is turned off once that output has audio and the speech is not
    // over (`active` is set before the speech is made).
    eventually("TTS turns on", || run.enable()["result"]["tts_enabled"] == true);
    let generation = run.generation();
    let speech_played = || run.voice.played().iter().filter(|p| p.device == OUTPUT && p.rate != 48000).map(|p| p.bytes.len()).sum::<usize>();
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "v-1", "message": "goes on" })));
    eventually("the speech is audible", || speech_played() > 0);
    let status = run.status();
    assert_eq!((status["active"].clone(), status["completed"].clone()), (json!(true), json!(0)), "the speech was over before the conversion was turned off: {status}");
    run.ui.ok("/run/stop_direct_voice", None);
    eventually("the conversion stops", || {
        let state = run.ui.ok("/get/data/direct_voice_state", None);
        state["requested"] == false && state["pending"] == false && state["stopping"] == false
    });
    let status = run.status();
    assert_eq!((status["tts_enabled"].clone(), status["tts_generation"].clone(), status["cancelled"].clone()), (json!(true), generation, json!(0)), "{status}");
    server.set_pace(Duration::ZERO);
    eventually("the speech plays to its end", || run.status()["completed"] == 1);
    assert_eq!((run.status()["cancelled"].clone(), run.status()["dropped"].clone()), (json!(0), json!(0)));
    assert_eq!(speech_played(), (24000.0 * 3.0) as usize * 2, "the speech was cut or played twice");
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "v-2", "message": "next" })));
    eventually("the next message is spoken", || run.status()["completed"] == 2);
    assert_eq!(spoken_inputs(&server), ["goes on", "next"]);
    run.ui.stop();
}

fn sha(data: &[u8]) -> String {
    astarot_voice_conversion::runtime::sha256_hex(data)
}

/// A small runtime of the same shape as the pinned one, served by the fake transport.
fn small_runtime(voice: &FakeVoice, asset_data: &[u8]) -> Runtime {
    let library = zip(&[("ort/lib/onnxruntime.dll", b"onnx runtime")]);
    voice.serve("https://github.com/ort.zip", library.clone());
    voice.serve("https://huggingface.co/rmvpe.onnx", b"the asset".to_vec());
    Runtime {
        id: "rvc",
        name: "RVC",
        assets: vec![Asset { url: "https://huggingface.co/rmvpe.onnx".into(), path: "rmvpe/rmvpe.onnx".into(), size: asset_data.len() as u64, sha256: sha(asset_data) }],
        license: "MIT",
        licenses: vec!["https://example.invalid/LICENSE".into()],
        notice: "rvc_cpu",
        download_bytes: library.len() as u64 + asset_data.len() as u64,
        disk_bytes: 1,
        libraries: vec![Library { url: "https://github.com/ort.zip".into(), size: library.len() as u64, sha256: sha(&library), members: vec![("ort/lib/onnxruntime.dll".into(), "onnxruntime.dll".into())] }],
        device: "cpu",
    }
}

fn wait_phase(run: &Run, phase: &str) -> Value {
    let mut last = Value::Null;
    eventually(&format!("the setup reaches {phase}"), || {
        last = run.ui.ok("/get/data/vc_runtime_state", None);
        last["jobs"]["rvc"]["phase"] == phase
    });
    last
}

#[test]
fn the_rvc_runtime_is_set_up_only_after_consent_and_checked_by_the_worker() {
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let catalog = run.ui.ok("/get/data/vc_runtime_catalog", None);
    let row = &catalog["runtimes"][0];
    let version = astarot_voice_conversion::runtime::version_of(&runtime);
    assert_eq!((row["id"].as_str(), row["version"].as_str(), row["device"].as_str(), row["requires_gpu"].clone()), (Some("rvc"), Some(version.as_str()), Some("cpu"), json!(false)));
    assert_eq!(catalog["runtimes"].as_array().unwrap().len(), 1, "Seed-VC is not offered");
    let destination = row["destination"].as_str().unwrap().to_owned();
    assert!(Path::new(&destination).starts_with(&run.ui.dir), "{destination}");

    // A refusal is 400, or 409 when the request may pass once the state changes (#1350: read
    // from the core's table of codes instead of a list of the voice controller's own).
    let refusal = |answer: Value| (answer["status"].as_u64().unwrap_or_default(), error_code(&answer).to_owned());
    assert_eq!(refusal(run.ui.request("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": false, "version": version })))), (400, "consent_required".into()));
    assert_eq!(refusal(run.ui.request("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": "0" })))), (400, "vc_runtime_changed".into()));
    assert_eq!(refusal(run.ui.request("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc" })))), (400, "vc_runtime_request_invalid".into()));
    assert!(run.voice.fetched().is_empty(), "something was fetched without consent");

    run.ui.ok("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": version })));
    let state = wait_phase(&run, "ready");
    assert_eq!(state["installed"]["rvc"], destination);
    assert_eq!(std::fs::read(Path::new(&destination).join("lib/onnxruntime.dll")).unwrap(), b"onnx runtime");
    assert!(Path::new(&destination).join("assets/rmvpe/rmvpe.onnx").is_file());
    assert!(!Path::new(&destination).join("downloads").exists());
    assert_eq!(refusal(run.ui.request("/run/cancel_vc_runtime_setup", Some(json!({ "id": "rvc", "job_id": "other" })))), (409, "stale_job".into()));
    assert_eq!(refusal(run.ui.request("/run/cancel_vc_runtime_setup", Some(json!({ "id": "rvc" })))), (400, "download_request_invalid".into()));
    run.ui.stop();
}

/// The objects a runtime's setup and its cancel take (#1476): what each is answered and refused
/// with, compared as text. A setup takes exactly the runtime's id, the consent and the version; the
/// consent is read first, and an id or a version that is not the catalog's, or not text, is a
/// changed runtime. A cancel takes exactly the runtime's id and the setup's job, both text that is
/// not empty.
#[test]
fn the_runtime_setup_requests_are_answered_field_by_field() {
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let send = |endpoint: &str, data: Option<Value>| answered(&run, endpoint, data);
    let version = astarot_voice_conversion::runtime::version_of(&runtime);

    let setup = "/run/start_vc_runtime_setup";
    for (request, code) in [
        (None, "vc_runtime_request_invalid"),
        (Some(json!({})), "vc_runtime_request_invalid"),
        (Some(json!(["rvc", true, version])), "vc_runtime_request_invalid"),
        (Some(json!({ "id": "rvc", "consent": true })), "vc_runtime_request_invalid"),
        (Some(json!({ "id": "rvc", "consent": true, "version": version, "more": 1 })), "vc_runtime_request_invalid"),
        (Some(json!({ "id": "rvc", "consent": false, "version": version })), "consent_required"),
        (Some(json!({ "id": "rvc", "consent": "yes", "version": version })), "consent_required"),
        (Some(json!({ "id": "rvc", "consent": null, "version": version })), "consent_required"),
        (Some(json!({ "id": 5, "consent": false, "version": 5 })), "consent_required"),
        (Some(json!({ "id": "rvc", "consent": true, "version": "0" })), "vc_runtime_changed"),
        (Some(json!({ "id": "rvc", "consent": true, "version": null })), "vc_runtime_changed"),
        (Some(json!({ "id": "seed-vc", "consent": true, "version": version })), "vc_runtime_changed"),
        (Some(json!({ "id": 5, "consent": true, "version": version })), "vc_runtime_changed"),
    ] {
        assert_eq!(send(setup, request.clone()), refused_with(400, code), "{request:?}");
    }
    assert!(run.voice.fetched().is_empty(), "something was fetched without consent");

    let cancel = "/run/cancel_vc_runtime_setup";
    assert_eq!(send(cancel, Some(json!({ "id": "rvc", "job_id": "job" }))), refused_with(409, "stale_job"));
    assert_eq!(send(cancel, Some(json!({ "id": "seed-vc", "job_id": "job" }))), refused_with(409, "stale_job"));
    for bad in [
        None,
        Some(json!({})),
        Some(json!(["rvc", "job"])),
        Some(json!({ "id": "rvc" })),
        Some(json!({ "job_id": "job" })),
        Some(json!({ "id": "", "job_id": "job" })),
        Some(json!({ "id": "rvc", "job_id": "" })),
        Some(json!({ "id": 5, "job_id": "job" })),
        Some(json!({ "id": "rvc", "job_id": null })),
        Some(json!({ "id": "rvc", "job_id": "job", "more": 1 })),
    ] {
        assert_eq!(send(cancel, bad.clone()), refused_with(400, "download_request_invalid"), "{bad:?}");
    }

    // The request the settings page sends sets the runtime up.
    let (status, _) = send(setup, Some(json!({ "id": "rvc", "consent": true, "version": version })));
    assert_eq!(status, 200);
    let state = wait_phase(&run, "ready");
    let job = state["jobs"]["rvc"]["job_id"].as_str().expect("a job").to_owned();
    assert_eq!(send(cancel, Some(json!({ "id": "rvc", "job_id": job }))).0, 200, "a cancel of an ended setup changes nothing");
    assert_eq!(run.ui.ok("/get/data/vc_runtime_state", None)["jobs"]["rvc"]["phase"], "ready");
    run.ui.stop();
}

#[test]
fn a_failed_runtime_setup_names_its_step() {
    // An asset that is not the pinned file is refused and not kept.
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the pinned asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let version = astarot_voice_conversion::runtime::version_of(&runtime);
    run.ui.ok("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": version })));
    let state = wait_phase(&run, "failed");
    assert_eq!(state["jobs"]["rvc"]["error_code"], "vc_runtime_assets_failed");
    assert_eq!(state["installed"], json!({}));
    let destination = run.ui.ok("/get/data/vc_runtime_catalog", None)["runtimes"][0]["destination"].as_str().unwrap().to_owned();
    assert!(!Path::new(&destination).join("assets/rmvpe/rmvpe.onnx").exists());
    assert!(Path::new(&destination).join("lib/onnxruntime.dll").is_file(), "the finished step is kept");
    run.ui.stop();

    // The worker's check refuses the runtime.
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let destination = run.ui.ok("/get/data/vc_runtime_catalog", None)["runtimes"][0]["destination"].as_str().unwrap().to_owned();
    std::fs::create_dir_all(&destination).unwrap();
    std::fs::write(Path::new(&destination).join("probe-exit"), "4").unwrap();
    run.ui.ok("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": astarot_voice_conversion::runtime::version_of(&runtime) })));
    assert_eq!(wait_phase(&run, "failed")["jobs"]["rvc"]["error_code"], "vc_runtime_check_failed");
    run.ui.stop();
}

/// A run of the core on the settings folder `dir`, with `voice`'s runtime setup (#517).
fn start_in(dir: &Path, voice: FakeVoice) -> Run {
    let mut setup = Setup { saved: Some(json!({})), platform: Platform::Windows, dir: Some(dir.to_path_buf()), ..Setup::default() };
    setup.services.voice = voice.platform();
    let ui = Ui::with(setup);
    ui.ready();
    Run { ui, voice }
}

fn set_up_rvc(run: &Run, runtime: &Runtime) -> std::path::PathBuf {
    run.ui.ok("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": astarot_voice_conversion::runtime::version_of(runtime) })));
    let state = wait_phase(run, "ready");
    std::path::PathBuf::from(state["installed"]["rvc"].as_str().unwrap())
}

#[test]
fn a_repair_puts_the_new_libraries_in_place_of_the_old_ones() {
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let folder = set_up_rvc(&run, &runtime);
    // Something only the earlier libraries hold: the repair's own folder replaces it.
    std::fs::write(folder.join("lib/earlier-only"), b"x").unwrap();
    let again = set_up_rvc(&run, &runtime);
    assert_eq!(again, folder);
    assert_eq!(std::fs::read(folder.join("lib/onnxruntime.dll")).unwrap(), b"onnx runtime");
    assert!(!folder.join("lib/earlier-only").exists(), "the earlier libraries were kept in lib");
    for leftover in ["lib.previous", "lib.part", "downloads", "receipt.json.part"] {
        assert!(!folder.join(leftover).exists(), "{leftover} was left");
    }
    run.ui.stop();
}

#[test]
fn libraries_a_stopped_repair_moved_aside_come_back_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_in(dir.path(), voice);
    let folder = set_up_rvc(&run, &runtime);
    run.ui.stop();

    // A repair stopped between its two renames: the earlier libraries aside, the new ones
    // half unpacked, no lib.
    std::fs::rename(folder.join("lib"), folder.join("lib.previous")).unwrap();
    std::fs::create_dir_all(folder.join("lib.part")).unwrap();
    std::fs::write(folder.join("lib.part/onnxruntime.dll"), b"half").unwrap();
    let voice = FakeVoice::new();
    voice.set_runtime(runtime.clone());
    let run = start_in(dir.path(), voice);
    assert_eq!(run.ui.ok("/get/data/vc_runtime_state", None)["installed"]["rvc"], folder.to_str().unwrap(), "the runtime set up before is not usable");
    assert_eq!(std::fs::read(folder.join("lib/onnxruntime.dll")).unwrap(), b"onnx runtime");
    assert!(!folder.join("lib.previous").exists());
    assert!(run.voice.fetched().is_empty(), "something was fetched to get it back");

    // A receipt cut short by a stop is no receipt: the runtime is not offered as set up.
    std::fs::write(folder.join("receipt.json"), b"{\"version\": \"").unwrap();
    assert_eq!(run.ui.ok("/get/data/vc_runtime_state", None)["installed"], json!({}));
    run.ui.stop();
}

fn repair_rvc(run: &Run, runtime: &Runtime) -> Value {
    run.ui.ok("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": astarot_voice_conversion::runtime::version_of(runtime) })));
    wait_phase(run, "failed")
}

/// Repairs the RVC runtime the app is taken to have loaded: it ends waiting for the next start.
fn repair_held_rvc(run: &Run, runtime: &Runtime, folder: &Path) -> Value {
    run.voice.set_loaded(vec![folder.join("lib/onnxruntime.dll")]);
    run.ui.ok("/run/start_vc_runtime_setup", Some(json!({ "id": "rvc", "consent": true, "version": astarot_voice_conversion::runtime::version_of(runtime) })));
    wait_phase(run, "restart_required")
}

/// On Windows the app's own ONNX Runtime keeps its folder until the app exits. A repair of the
/// runtime that holds it fetches the new libraries and leaves them for the next start, which puts
/// them in place before anything loads them (#900).
#[test]
fn a_repair_of_libraries_the_app_has_loaded_puts_them_in_place_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_in(dir.path(), voice);
    let folder = set_up_rvc(&run, &runtime);
    // Something only the earlier libraries hold.
    std::fs::write(folder.join("lib/earlier-only"), b"x").unwrap();
    let fetched = run.voice.fetched().len();

    let state = repair_held_rvc(&run, &runtime, &folder);
    assert_eq!(state["jobs"]["rvc"]["error_code"], Value::Null);
    assert!(run.voice.fetched().len() > fetched, "nothing was fetched");
    assert_eq!(state["installed"]["rvc"], folder.to_str().unwrap(), "the runtime set up before is not usable");
    assert!(folder.join("lib/earlier-only").exists(), "the libraries in use were touched");
    assert_eq!(std::fs::read(folder.join("lib.part/onnxruntime.dll")).unwrap(), b"onnx runtime");
    assert!(folder.join("lib.at-next-start.json").is_file());
    // Started again before the next start: nothing is fetched twice, and it waits again.
    let fetched = run.voice.fetched().len();
    assert_eq!(repair_held_rvc(&run, &runtime, &folder)["jobs"]["rvc"]["error_code"], Value::Null);
    assert_eq!(run.voice.fetched().len(), fetched, "something was fetched again");
    run.ui.stop();

    let voice = FakeVoice::new();
    voice.set_runtime(runtime.clone());
    let run = start_in(dir.path(), voice);
    assert!(!folder.join("lib/earlier-only").exists(), "the new libraries were not put in place");
    assert_eq!(std::fs::read(folder.join("lib/onnxruntime.dll")).unwrap(), b"onnx runtime");
    for leftover in ["lib.part", "lib.previous", "lib.at-next-start.json", ".steps.json", "lib/.archives.json", "downloads"] {
        assert!(!folder.join(leftover).exists(), "{leftover} was left");
    }
    assert_eq!(run.ui.ok("/get/data/vc_runtime_state", None)["installed"]["rvc"], folder.to_str().unwrap());
    assert!(run.voice.fetched().is_empty());
    run.ui.stop();
}

/// The runtime a repair is asked for is one that is no longer whole (here its receipt is gone).
/// Its libraries put in place at the next start, a start of the setup only checks it, without
/// fetching anything again (#900).
#[test]
fn a_held_repair_of_a_runtime_without_its_receipt_is_only_checked_after_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_in(dir.path(), voice);
    let folder = set_up_rvc(&run, &runtime);
    std::fs::remove_file(folder.join("receipt.json")).unwrap();
    let state = repair_held_rvc(&run, &runtime, &folder);
    assert_eq!(state["installed"], json!({}));
    run.ui.stop();

    let voice = FakeVoice::new();
    voice.set_runtime(runtime.clone());
    let run = start_in(dir.path(), voice);
    assert_eq!(run.ui.ok("/get/data/vc_runtime_state", None)["installed"], json!({}), "set up without its check");
    assert!(!folder.join("lib.part").exists());
    assert_eq!(set_up_rvc(&run, &runtime), folder);
    assert!(run.voice.fetched().is_empty(), "something was fetched again: {:?}", run.voice.fetched());
    assert!(folder.join("receipt.json").is_file());
    run.ui.stop();
}

/// A repair whose new libraries could not take the old ones' place keeps what it unpacked: the
/// next start puts them in place without fetching them again (#880). Here the folder the old
/// libraries are moved to cannot be emptied.
#[cfg(unix)]
#[test]
fn a_repair_that_could_not_swap_the_libraries_resumes_without_fetching_them_again() {
    use std::os::unix::fs::PermissionsExt;
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let folder = set_up_rvc(&run, &runtime);
    let stuck = folder.join("lib.previous");
    std::fs::create_dir_all(stuck.join("inner")).unwrap();
    std::fs::write(stuck.join("inner/file"), b"x").unwrap();
    std::fs::set_permissions(stuck.join("inner"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let fetched = run.voice.fetched().len();

    let state = repair_rvc(&run, &runtime);
    assert_eq!(state["jobs"]["rvc"]["error_code"], "vc_runtime_libraries_failed");
    assert_eq!(std::fs::read(folder.join("lib/onnxruntime.dll")).unwrap(), b"onnx runtime");
    let fetched_by_the_repair = run.voice.fetched().len() - fetched;
    assert!(fetched_by_the_repair > 0, "the repair fetched nothing");

    std::fs::set_permissions(stuck.join("inner"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(set_up_rvc(&run, &runtime), folder);
    let libraries = runtime.libraries.iter().map(|library| library.url.as_str()).collect::<Vec<_>>();
    let fetched_again = run.voice.fetched()[fetched + fetched_by_the_repair..].to_vec();
    assert!(fetched_again.iter().all(|url| !libraries.contains(&url.as_str())), "the libraries were fetched again: {fetched_again:?}");
    assert!(!folder.join("lib/.archives.json").exists(), "the record was left in lib");
    run.ui.stop();
}

/// On Windows a folder that holds an open file cannot be moved: the old libraries stay where
/// they are, the setup says they are in use, and the next start resumes (#880).
#[cfg(windows)]
#[test]
fn a_repair_the_old_libraries_hold_up_says_they_are_in_use_and_keeps_them() {
    use std::os::windows::fs::OpenOptionsExt;
    let voice = FakeVoice::new();
    let runtime = small_runtime(&voice, b"the asset");
    voice.set_runtime(runtime.clone());
    let run = start_with(json!({}), Platform::Windows, voice, FakeAudio::new(), false);
    let folder = set_up_rvc(&run, &runtime);
    // Opened as a loaded library is: others may read it, nobody may move or delete it.
    const FILE_SHARE_READ: u32 = 1;
    let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(folder.join("lib/onnxruntime.dll")).unwrap();

    let state = repair_rvc(&run, &runtime);
    assert_eq!(state["jobs"]["rvc"]["error_code"], "vc_runtime_in_use");
    assert_eq!(state["installed"]["rvc"], folder.to_str().unwrap(), "the runtime set up before is not usable");
    assert_eq!(std::fs::read(folder.join("lib/onnxruntime.dll")).unwrap(), b"onnx runtime");

    drop(held);
    assert_eq!(set_up_rvc(&run, &runtime), folder);
    run.ui.stop();
}

/// Translation through DeepL at a fake provider: Japanese to English (`deepl-free:EN-US:<text>`).
fn translating(voice: FakeVoice) -> (Run, astarot_translation::fake::FakeProviders) {
    let fake = astarot_translation::fake::FakeProviders::start();
    let key = format!("{}:fx", "d".repeat(36));
    fake.key("/deepl-free", &key);
    let mut setup = Setup { saved: Some(json!({ "AUTH_KEYS": { "DeepL_API": key } })), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&fake.url());
    let ui = Ui::with(setup);
    ui.ready();
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    (Run { ui, voice }, fake)
}

/// A request that readies the speech server (#556): it asks for at most half a second.
fn is_warm_up(request: &Value) -> bool {
    request.get("max_seconds").is_some()
}

/// The requests that speak a message, without the warm-ups.
fn spoken(requests: &[Value]) -> Vec<Value> {
    requests.iter().filter(|request| !is_warm_up(request)).cloned().collect()
}

#[test]
fn translated_chat_and_microphone_finals_speak_the_selected_translation() {
    let (run, fake) = translating(FakeVoice::new());
    let japanese = FakeTts::speechcpp(0.1);
    let english = FakeTts::speechcpp(0.1);
    let saved = run.settings(json!({ "mode": "translated", "mic_mode": "translated", "direct_policy": "mix", "output_device": OUTPUT, "japanese_url": japanese.url, "multilingual_url": english.url }));
    assert_eq!(saved["status"], 200, "{saved}");
    assert_eq!(run.enable()["result"]["tts_enabled"], true);

    // #556: give the warm-up worker the translation window it uses in the app. Once speech
    // starts, it can cancel the warm-up before the server even receives the request.
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    fake.reply(move |_, _, _| {
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
        None
    });
    let endpoint = "/run/send_message_box";
    let mark = run.ui.send(endpoint, Some(json!({ "id": "t-1", "message": "konnichiwa" })));
    eventually("an English warm-up before the translation reply", || {
        english.requests().first().is_some_and(|request| is_warm_up(request) && request["language"] == "en")
    });
    release.send(()).unwrap();
    assert_eq!(run.ui.wait_endpoint(mark, endpoint)["status"], 200);
    eventually("the translation is spoken", || spoken(&english.requests()).len() == 1);
    let request = spoken(&english.requests()).pop().unwrap();
    assert_eq!((request["input"].as_str(), request["language"].as_str()), (Some("deepl-free:EN-US:konnichiwa"), Some("en")));
    assert!(japanese.requests().is_empty(), "the original was spoken in translated mode");

    // A realtime microphone final (the recognition area hands it over): only a successful
    // translation of the selected target speaks.
    let core = run.ui.backend.core().clone();
    let config = core.config();
    let tab = config.read(astarot_core::config::keys::SELECTED_TAB_NO);
    let targets = config.read(astarot_core::config::keys::SELECTED_TARGET_LANGUAGES).tab(&tab).clone();
    let update = |item: &str| astarot_tts::message_hook::TranscriptUpdate {
        source: "mic".into(), is_final: true, state: "final".into(), namespace: "session".into(), item_id: item.into(), text: "ohayou".into(), revision: 1, received_ns: astarot_tts::clock::monotonic_ns(),
    };
    let snapshot = core.mic_voice_snapshot().unwrap();
    let translated = vec!["good morning".to_owned()];
    assert!(!core.publish_mic_voice(&snapshot, &update("a"), &tab, Some("Japanese"), &targets, &translated, &[true], &["failed"], &|| true), "a failed translation spoke");
    assert!(core.publish_mic_voice(&snapshot, &update("b"), &tab, Some("Japanese"), &targets, &translated, &[true], &["translated"], &|| true));
    eventually("the final is spoken", || english.requests().iter().any(|r| r["input"] == "good morning"));
    // A change of the languages cancels the microphone's speech: an older final is refused.
    let snapshot = core.mic_voice_snapshot().unwrap();
    let target = run.ui.ok("/get/data/selected_target_languages", None);
    run.ui.ok("/set/data/selected_target_languages", Some(target));
    assert!(!core.publish_mic_voice(&snapshot, &update("c"), &tab, Some("Japanese"), &targets, &translated, &[true], &["translated"], &|| true));
    // So does turning translation off, and a final that arrives then takes no voice at all.
    let snapshot = core.mic_voice_snapshot().unwrap();
    run.ui.ok("/set/disable/translation", None);
    assert!(!core.publish_mic_voice(&snapshot, &update("d"), &tab, Some("Japanese"), &targets, &translated, &[true], &["translated"], &|| true), "spoken without translation");
    assert!(core.mic_voice_snapshot().is_none(), "a final without translation has no voice");
    run.ui.stop();
}

#[test]
fn the_flow_panel_describes_where_voice_and_chat_go() {
    let run = start(json!({}), Platform::Windows);
    let flow = run.ui.ok("/get/data/io_flow", None);
    assert_eq!(flow["chat"]["outputs"][1], json!({ "id": "speech", "on": false, "reason": "chat_speech_off", "path": null, "content": null, "language": null }));
    assert_eq!(flow["voice"]["outputs"][1]["reason"], "mic_speech_off");
    assert_eq!(flow["voice"]["outputs"][2]["carried"], "vrchat_mic");
    assert_eq!(flow["chat"]["outputs"][0], json!({ "id": "chatbox", "on": true, "reason": null, "content": "original" }));
    let server = FakeTts::speechcpp(0.1);
    speaking(&run, &server);
    let flow = run.ui.ok("/get/data/io_flow", None);
    assert_eq!(flow["chat"]["outputs"][1], json!({ "id": "speech", "on": true, "reason": null, "path": "device", "content": "original", "language": "Japanese" }));
    run.ui.ok("/run/mute_voice", None);
    eventually("the flow says muted", || run.ui.ok("/get/data/io_flow", None)["chat"]["outputs"][1]["reason"] == "muted");
    run.ui.stop();
}

#[test]
fn shutdown_stops_speech_direct_voice_and_the_route() {
    let run = converting_run();
    let server = FakeTts::speechcpp(5.0);
    server.set_pace(Duration::from_millis(15));
    let mic = source("Mic (Realtek)").id.to_json();
    let (_files, options) = rvc_files("convert");
    run.settings(json!({ "mode": "original", "japanese_url": server.url }));
    assert_eq!(start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }))["status"], 200);
    eventually("the conversion runs", || run.ui.ok("/get/data/direct_voice_state", None)["active"] == true);
    assert_eq!(run.enable()["status"], 200);
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "s-1", "message": "to be cut" })));
    eventually("speech plays", || run.status()["active"] == true);
    run.ui.ok("/run/shutdown", None);
    let core = run.ui.backend.core().clone();
    assert!(!core.voice_target_idle("rvc"), "after the end no model may be put in place");
    eventually("the conversion is gone", || run.ui.backend.dispatcher().call(Some("/get/data/direct_voice_state"), &Value::Null).result["pending"] == false);
    // After the end a start is refused.
    let after = run.ui.backend.dispatcher().call(Some("/run/start_direct_voice"), &json!({ "source": mic, "_direct_generation": 0 }));
    assert_eq!(after.result["error_code"], "source_bridge_closed");
    assert_eq!(run.ui.backend.dispatcher().call(Some("/get/data/voice_status"), &Value::Null).result["closed"], true);
    run.ui.stop();
}

/// A run that recognises the microphone in realtime, translates to English and speaks.
fn realtime_speaking(mic_name: &str) -> (Run, common::fake_asr::FakeAsr, common::fake_capture::FakeCapture, astarot_translation::fake::FakeProviders) {
    use astarot_transcription::capture::Source;
    let fake = astarot_translation::fake::FakeProviders::start();
    let key = format!("{}:fx", "d".repeat(36));
    fake.key("/deepl-free", &key);
    let asr = common::fake_asr::FakeAsr::start();
    let capture = common::fake_capture::FakeCapture::new();
    capture.add_endpoint(Source::Mic, mic_name, "Microphone");
    capture.set_default(Source::Mic, Some(mic_name));
    let realtime = json!({
        "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
        "mic": { "language": "ja", "endpoint": null, "follow_default": true },
        "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        "vocabulary": { "builtin": true, "terms": [] },
    });
    let saved = json!({ "AUTH_KEYS": { "DeepL_API": key }, "REALTIME_ASR_SETTINGS": realtime, "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp", "SEND_MESSAGE_TO_VRC": false });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    let voice = FakeVoice::new();
    setup.services.voice = voice.platform();
    setup.services.translation.endpoints = astarot_translation::providers::Endpoints::all_at(&fake.url());
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    let mut engines = ui.ok("/get/data/selected_translation_engines", None);
    engines["1"] = json!("DeepL_API");
    ui.ok("/set/data/selected_translation_engines", Some(engines));
    assert_eq!(ui.ok("/set/enable/translation", None), true);
    (Run { ui, voice }, asr, capture, fake)
}

#[test]
fn a_realtime_microphone_final_speaks_its_translation() {
    use astarot_transcription::capture::Source;
    let (run, _asr, capture, _fake) = realtime_speaking("usb.mic");
    let english = FakeTts::speechcpp(0.1);
    let japanese = FakeTts::speechcpp(0.1);
    let saved = run.settings(json!({ "mode": "off", "mic_mode": "translated", "direct_policy": "mix", "output_device": OUTPUT, "japanese_url": japanese.url, "multilingual_url": english.url }));
    assert_eq!(saved["status"], 200, "{saved}");
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(state["mic"]["requested"], true);
    eventually("the capture opened", || !capture.opened().is_empty());
    capture.hear(Source::Mic, &[common::fake_capture::speech(2000)]);
    eventually("the final's translation is spoken", || spoken(&english.requests()).iter().any(|r| r["language"] == "en"));
    let request = spoken(&english.requests()).into_iter().find(|r| r["language"] == "en").unwrap();
    assert!(request["input"].as_str().unwrap().starts_with("deepl-free:EN-US:"), "the translation was spoken");
    assert!(japanese.requests().is_empty(), "the original was spoken");
    run.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    run.ui.stop();
}

#[test]
fn a_realtime_microphone_final_speaks_its_original_without_translation() {
    assert_realtime_mic_original(false, "off");
}

#[test]
fn a_realtime_microphone_final_speaks_its_original_while_translation_waits() {
    assert_realtime_mic_original(true, "off");
}

#[test]
fn original_mic_speech_can_start_while_chat_translation_is_off() {
    assert_realtime_mic_original(false, "translated");
}

fn assert_realtime_mic_original(translation_on: bool, chat_mode: &str) {
    use astarot_transcription::capture::Source;
    let (run, asr, capture, fake) = realtime_speaking("usb.mic");
    let japanese = FakeTts::speechcpp(0.1);
    let text = asr.behaviour.text.lock().unwrap().clone();
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    fake.reply(move |_, _, _| {
        let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
        None
    });
    if !translation_on {
        assert_eq!(run.ui.ok("/set/disable/translation", None), false);
        // The recognizer is set to Japanese even when the selected tab says English.
        let mut your = run.ui.ok("/get/data/selected_your_languages", None);
        your["1"]["1"] = json!({ "language": "English", "country": "United States", "enable": true });
        assert_eq!(run.ui.ok("/set/data/selected_your_languages", Some(your))["1"]["1"]["language"], "English");
    }
    let translations_before = fake.seen_under("/deepl-free/v2/translate").len();
    let saved = run.settings(json!({ "mode": chat_mode, "mic_mode": "original", "direct_policy": "mix", "output_device": OUTPUT, "japanese_url": japanese.url }));
    assert_eq!(saved["status"], 200, "{saved}");
    assert_eq!(run.enable()["result"]["tts_enabled"], true);
    let state = run.ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!(state["mic"]["requested"], true);
    eventually("the capture opened", || !capture.opened().is_empty());
    capture.hear(Source::Mic, &[common::fake_capture::speech(2000)]);
    if translation_on {
        eventually("the translation is requested", || fake.seen_under("/deepl-free/v2/translate").len() > translations_before);
    }
    eventually("the original is requested for speech", || !spoken(&japanese.requests()).is_empty());
    let requests = spoken(&japanese.requests());
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["language"], "ja");
    assert!(requests[0]["input"] == text, "the speech request uses the original text");
    if translation_on {
        release.send(()).unwrap();
    } else {
        assert_eq!(fake.seen_under("/deepl-free/v2/translate").len(), translations_before);
        let flow = run.ui.ok("/get/data/io_flow", None);
        assert_eq!(flow["voice"]["outputs"][1], json!({ "id": "speech", "on": true, "reason": null, "path": "device", "language": "Japanese" }));
    }
    run.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    run.ui.stop();
}

/// A process that waits about 10 seconds, started the way the app starts its helpers. A child
/// process on Windows takes every handle of ours that can be inherited.
fn waiting_child() -> std::process::Child {
    let mut command = if cfg!(windows) {
        let mut ping = std::process::Command::new("ping");
        ping.args(["-n", "11", "127.0.0.1"]);
        ping
    } else {
        let mut sleep = std::process::Command::new("sleep");
        sleep.arg("10");
        sleep
    };
    use std::process::Stdio;
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
}

// #1663: a speech the fake server cuts off as a crashed server does ends its connection, although
// a child process started while the speech was being sent still runs. The tests here start child
// processes (the RVC worker's stand-in, `fake-speech-core`) while the fake servers answer, and on
// Windows a child takes every handle that can be inherited. The server used to read each request
// through a second handle made by `try_clone`, and such a copy can be inherited
// (rust-lang/rust#70719): the connection would then stay open in the child after the server had
// dropped it, and the client would wait for its read timeout.
#[test]
fn a_child_process_started_during_speech_does_not_keep_a_cut_connection_open() {
    use std::io::{ErrorKind, Read, Write};
    let server = FakeTts::speechcpp(3.0);
    server.set_pace(Duration::from_millis(15));
    let address = server.url.trim_start_matches("http://").to_owned();
    let mut client = std::net::TcpStream::connect(&address).unwrap();
    let body = br#"{"input":"cut"}"#;
    write!(client, "POST /v1/audio/speech HTTP/1.1\r\nHost: {address}\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
    client.write_all(body).unwrap();
    // The head has come: the server is sending the speech.
    let mut head = [0u8; 512];
    assert!(client.read(&mut head).unwrap() > 0);
    let mut child = waiting_child();
    server.kill();
    let cut = std::time::Instant::now();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // The rest until the connection ends: a close, or a reset, both end it.
    let end = client.read_to_end(&mut Vec::new()).map(|_| ()).map_err(|error| error.kind());
    let waited = cut.elapsed();
    let child_running = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert!(!matches!(end, Err(ErrorKind::WouldBlock | ErrorKind::TimedOut)), "the connection did not end after {waited:?}");
    assert!(child_running, "the child exited before the connection ended, so nothing was checked");
}

#[cfg(windows)]
#[test]
fn realtime_recognition_refuses_the_cable_the_voice_plays_into() {
    let (run, _asr, _capture, _fake) = realtime_speaking("Windows WASAPI: CABLE Output (VB-Audio Virtual Cable)");
    let saved = run.settings(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": "http://127.0.0.1:9", "multilingual_url": "http://127.0.0.1:9" }));
    assert_eq!(saved["status"], 200, "{saved}");
    let answer = run.ui.request("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    assert_eq!((answer["status"].clone(), answer["result"]["error_code"].clone()), (json!(400), json!("realtime_endpoint_feedback")));
    run.ui.stop();
}

#[test]
fn the_avatar_hears_speech_while_it_is_heard() {
    // #382: while text to speech is heard, the avatar's `speaking` is on; it goes back once the
    // speech ends.
    let vrchat = std::net::UdpSocket::bind(("127.0.0.2", 0)).unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let port = vrchat.local_addr().unwrap().port();
    let saved = json!({ "OSC_IP_ADDRESS": "127.0.0.2", "OSC_PORT": port, "EXPERIMENTAL_FEATURES": { "avatar_parameters": true }, "AVATAR_PARAMETERS": { "names": { "translating": "", "rvc": "", "proxy": "" } } });
    let run = start(saved, Platform::Windows);
    let server = FakeTts::speechcpp(8.0);
    speaking(&run, &server);
    let heard = Arc::new(Mutex::new(Vec::<(String, astarot_adapters::osc::OscArg)>::new()));
    let listening = Arc::new(AtomicBool::new(true));
    let reader = {
        let (heard, listening) = (Arc::clone(&heard), Arc::clone(&listening));
        std::thread::spawn(move || {
            let mut buffer = [0u8; 2048];
            while listening.load(Ordering::SeqCst) {
                let Ok((size, _)) = vrchat.recv_from(&mut buffer) else { continue };
                for message in astarot_adapters::osc::decode_packet(&buffer[..size]).unwrap() {
                    if let Some(name) = message.address.strip_prefix("/avatar/parameters/") {
                        heard.lock().unwrap().push((name.to_string(), message.args[0].clone()));
                    }
                }
            }
        })
    };
    use astarot_adapters::osc::OscArg;
    let seen = |name: &str, value: OscArg| heard.lock().unwrap().iter().any(|(n, v)| n == name && *v == value);
    eventually("the avatar starts quiet", || seen("ASTAROT/Speaking", OscArg::Bool(false)));
    run.ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "やった😊" })));
    eventually("the avatar hears the speech", || seen("ASTAROT/Speaking", OscArg::Bool(true)));
    eventually("the bus counts it", || run.status()["completed"] == 1);
    eventually("the avatar is quiet again", || {
        let heard = heard.lock().unwrap();
        let last = |name: &str| heard.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        last("ASTAROT/Speaking") == Some(OscArg::Bool(false))
    });
    assert!(!heard.lock().unwrap().iter().any(|(name, _)| name != "ASTAROT/Speaking"), "only the parameters named are sent");
    listening.store(false, Ordering::SeqCst);
    reader.join().unwrap();
    assert!(!run.process_log().contains("やった"), "the text reached the log");
    run.ui.stop();
}

#[test]
fn either_route_can_retry_a_failed_conversion_without_opening_passthrough() {
    for planned in [false, true] {
        let run = conversion_route(Some(planned));
        let mic = source("Mic (Realtek)").id.to_json();
        let start = |options: Value| {
            let answer = start_direct(&run, json!({ "source": mic, "mode": "converted", "options": options }));
            assert_eq!(answer["status"], 200, "{answer}");
        };
        let state = || run.ui.ok("/get/data/direct_voice_state", None);
        let (_bad, options) = rvc_files("fail:vc_gpu_unavailable");
        start(options);
        eventually("the failed worker is gone", || {
            let row = state();
            row["error"] == "vc_gpu_unavailable" && row["requested"] == false && row["pending"] == false
        });
        assert_eq!(run.voice.captures(), 0);
        let (_good, options) = rvc_files("convert");
        start(options);
        eventually("a fresh conversion supplies the device", || state()["conversion_verified"] == true && run.played_on(OUTPUT) > 0);
        assert_eq!(state()["mode"], "converted");
        assert!(run.voice.passthrough_starts().is_empty());
        run.ui.ok("/run/stop_direct_voice", None);
        eventually("the conversion stops", || state()["requested"] == false && state()["pending"] == false);
        run.ui.stop();
    }
}

#[test]
fn saving_speech_is_explicit_and_a_lost_folder_does_not_interrupt_the_device() {
    use astarot_core::controller::messages::plan::files::{TXT, WAV};
    let run = start(json!({}), Platform::Windows);
    let server = FakeTts::speechcpp(0.2);
    let core = run.ui.backend.core();
    let mut plan = core.default_project().duplicate("Local".into());
    plan.files[1] = TXT | WAV;
    let plan = core.save_project(plan).unwrap();
    assert!(core.select_project(plan.clone(), core.revoke_delivery()));
    speaking(&run, &server);
    let say = |n: usize| {
        run.ui.ok("/run/send_message_box", Some(json!({"id": format!("speech-{n}"), "message": "sample"})));
        eventually("speech finished", || run.status()["completed"] == n);
        assert_eq!(run.played_on(OUTPUT), n * 9600);
    };
    say(1);
    assert!(!core.saving_files());
    let folder = tempfile::tempdir().unwrap();
    core.start_files(&plan, folder.path(), core.delivery_epoch()).unwrap();
    say(2);
    core.stop_files();
    let find = |ext: &str| {
        std::fs::read_dir(folder.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|path| path.extension().is_some_and(|x| x == ext))
    };
    eventually("both files closed", || find("wav").is_some() && find("txt").is_some());
    let wav = std::fs::read(find("wav").unwrap()).unwrap();
    assert_eq!(&wav[44..], &run.voice.played().into_iter().filter(|p| p.device == OUTPUT).nth(1).unwrap().bytes);
    assert_eq!(std::fs::read_to_string(find("txt").unwrap()).unwrap(), "sample\n");
    let lost = tempfile::tempdir().unwrap();
    core.start_files(&plan, lost.path(), core.delivery_epoch()).unwrap();
    lost.close().unwrap();
    say(3);
    eventually("each branch reports the gap", || core.incomplete_files().len() == 2);
    assert!(!core.saving_files());
    say(4);
    run.ui.stop();
}
