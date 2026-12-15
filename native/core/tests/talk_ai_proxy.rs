//! Talk AI's proxy conversation (#980, #1563) through the connection the UI uses: its switch among
//! the experimental features, the first-run notice and the consent of each start, its settings,
//! and a session from what the listening recognition hears to the answer in the user's voice,
//! with the user stepping in.
//!
//! The listening recognition is the speech.cpp stand-in (`common::fake_asr`) on fake devices
//! (`common::fake_capture`); the engine is an OpenAI-compatible stand-in on a loopback port; the
//! speech is `common::fake_tts` into `common::fake_voice`, and the voice conversion is its RVC
//! worker stand-in. No model, device or network beyond this PC.

mod common;

use common::fake_asr::{FakeAsr, KEY, recognition_model};
use common::fake_audio::{FakeAudio, windows};
use common::fake_capture::{FakeCapture, Sound, quiet, speech};
use common::fake_tts::FakeTts;
use common::fake_voice::{FakeVoice, source};
use common::net::eventually;
use common::{Setup, Ui, error_code, rvc_files};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_audio_routing::manager::Topology;
use astarot_core::config::Platform;
use astarot_transcription::capture::Source;

/// Speech into a virtual cable on Windows: the virtual microphone.
const OUTPUT: &str = "Windows WASAPI: CABLE Input (VB-Audio Virtual Cable)";

fn on() -> Value {
    json!({ "saved_phrases": false, "talk_ai_conversation": true, "talk_ai_proxy": true })
}

// CT-16 (docs/spec/contracts.md): a start needs the switch, the notice and the consent.
#[test]
fn the_proxy_waits_for_its_switch_its_notice_and_the_consent_of_each_start() {
    let ui = Ui::with(Setup::default());
    ui.ready();
    // A previously saved proxy switch alone cannot opt the user in.
    ui.ok("/set/data/experimental_features", Some(json!({"talk_ai_proxy": true})));
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(json!({})))), "talk_proxy_disabled");
    assert_eq!(error_code(&ui.request("/get/data/talk_ai_proxy_readiness", None)), "talk_proxy_disabled");
    assert_eq!(error_code(&ui.request("/get/data/talk_ai_proxy_transcript", None)), "talk_proxy_disabled");
    let idle = ui.ok("/get/data/talk_ai_status", None);
    assert_eq!((idle["mode"].clone(), idle["proxy_state"].clone(), idle["phase"].clone()), (Value::Null, Value::Null, json!("idle")));

    ui.ok("/set/data/experimental_features", Some(on()));
    let readiness = ui.ok("/get/data/talk_ai_proxy_readiness", None);
    assert_eq!(readiness["backend"], "openai");
    assert_eq!(readiness["destination"], "https://api.openai.com/v1");
    assert_eq!(readiness["cloud"], true);
    assert_eq!(readiness["notice_acknowledged"], false);
    let missing: Vec<&str> = readiness["missing"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(
        missing,
        ["talk_proxy_names_required", "talk_proxy_model_required", "talk_key_required", "talk_proxy_speech_required", "talk_proxy_listening_required"]
    );

    // Consent to this destination and to the virtual microphone, and the sending band, every time.
    let consent = json!({
        "backend": "openai", "destination": "https://api.openai.com/v1",
        "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
    });
    for (change, code) in [
        (json!({ "destination": "https://other.invalid/v1" }), "talk_proxy_consent_required"),
        (json!({ "backend": "local" }), "talk_proxy_consent_required"),
        (json!({ "consent": { "proxy": false } }), "talk_proxy_consent_required"),
        (json!({ "virtual_mic_ack": false }), "talk_proxy_consent_required"),
        (json!({ "indicator_visible": false }), "talk_indicator_required"),
    ] {
        let mut asked = consent.clone();
        for (field, value) in change.as_object().unwrap() {
            asked[field] = value.clone();
        }
        assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(asked))), code, "{change}");
    }
    // The first start needs the first-run notice acknowledged, then what is missing.
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(consent.clone()))), "talk_proxy_notice_required");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_notice_ack", Some(json!(2)))), "talk_settings_invalid");
    ui.ok("/set/data/talk_ai_proxy_notice_ack", Some(json!(1)));
    assert_eq!(ui.ok("/get/data/talk_ai_proxy_readiness", None)["notice_acknowledged"], true);
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(consent))), "talk_proxy_names_required");

    // The settings take what the proxy can use, and refuse the rest.
    for (endpoint, value) in [
        ("/set/data/talk_ai_proxy_names", json!(["a", "b", "c", "d", "e", "f"])),
        ("/set/data/talk_ai_proxy_names", json!([""])),
        ("/set/data/talk_ai_proxy_instructions", json!("x".repeat(1001))),
        ("/set/data/talk_ai_proxy_backend", json!("gemini")),
        ("/set/data/talk_ai_proxy_model", json!("has space")),
        ("/set/data/talk_ai_proxy_local_url", json!("http://8.8.8.8/v1")),
        ("/set/data/talk_ai_proxy_options", json!({ "per_minute": 0 })),
        ("/set/data/talk_ai_proxy_options", json!({ "unknown": true })),
    ] {
        assert_eq!(error_code(&ui.request(endpoint, Some(value.clone()))), "talk_settings_invalid", "{endpoint} {value}");
    }
    ui.ok("/set/data/talk_ai_proxy_names", Some(json!(["みお", "Mio"])));
    ui.ok("/set/data/talk_ai_proxy_instructions", Some(json!("十分ほど席を外しています。")));
    let options = ui.ok("/set/data/talk_ai_proxy_options", Some(json!({ "auto_stop_minutes": 0 })));
    assert_eq!((options["auto_stop_minutes"].clone(), options["resume_seconds"].clone()), (json!(0), json!(20)));
    let missing = ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"].clone();
    assert!(!missing.as_array().unwrap().contains(&json!("talk_proxy_names_required")));

    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    assert_eq!(saved["TALK_AI_PROXY_NAMES"], json!(["みお", "Mio"]));
    assert_eq!(saved["TALK_AI_PROXY_NOTICE_ACK"], 1);
    // The names and the note never reach the log.
    ui.flush_log();
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("みお") && !log.contains("席を外して"), "the proxy's settings reached the log");
    ui.stop();
}

// CT-16 (docs/spec/contracts.md): nothing but its start begins a proxy session. A launch with
// everything a session needs saved starts none, and neither do the requests the hotkeys, the tray
// menu and the control panel send for an open conversation, nor turning the feature on again.
#[test]
fn nothing_starts_a_proxy_session_at_launch_from_a_hotkey_or_with_its_switch() {
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": "http://127.0.0.1:9/v1",
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let ui = Ui::with(Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() });
    let snapshot = ui.ready();
    // Each field is there and null, not left out: a missing field reads as null through an index.
    let idle = |status: &Value| ["phase", "mode", "proxy_state", "session_id"].map(|key| status.get(key).cloned());
    let none = [Some(json!("idle")), Some(Value::Null), Some(Value::Null), Some(Value::Null)];
    if let Some(status) = snapshot.get("/get/data/talk_ai_status") {
        assert_eq!(idle(status), none, "the start-up snapshot");
    }
    assert_eq!(idle(&ui.ok("/get/data/talk_ai_status", None)), none, "a session started at launch");
    assert_eq!(ui.ok("/get/data/talk_ai_proxy_readiness", None)["notice_acknowledged"], true);

    // What the hotkeys, the tray menu and the control panel send acts only on an open conversation.
    for (endpoint, data) in [
        ("/set/disable/talk_ai", None),
        ("/set/data/talk_ai_interrupt", Some(json!({ "session_id": 0 }))),
        ("/set/data/talk_ai_end_turn", Some(json!({ "session_id": 0 }))),
        ("/set/data/talk_ai_proxy_stop_answer", Some(json!({ "session_id": 0 }))),
        ("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": 0 }))),
        ("/set/disable/talk_ai_proxy", None),
    ] {
        ui.request(endpoint, data);
        assert_eq!(idle(&ui.ok("/get/data/talk_ai_status", None)), none, "{endpoint} started a session");
    }

    // Turning the feature off and on again starts nothing either.
    ui.ok("/set/data/experimental_features", Some(json!({ "saved_phrases": false, "talk_ai_proxy": false })));
    ui.ok("/set/data/experimental_features", Some(on()));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(idle(&ui.ok("/get/data/talk_ai_status", None)), none, "turning the feature on started a session");
    ui.stop();
}

/// An OpenAI-compatible engine on a loopback port: every request it read, and the answer it
/// gives to each.
struct Engine {
    base: String,
    bodies: Arc<Mutex<Vec<Value>>>,
}

impl Engine {
    fn start(answer: &'static str) -> Engine {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&bodies);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut request = Vec::new();
                let mut chunk = [0u8; 8192];
                let body = loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap()))
                            .unwrap_or(0);
                        if rest.len() >= length {
                            break rest.to_owned();
                        }
                    }
                    if read == 0 {
                        break String::new();
                    }
                };
                if let Ok(body) = serde_json::from_str(&body) {
                    seen.lock().unwrap().push(body);
                }
                let content = json!({ "choices": [{ "message": { "role": "assistant", "content": answer } }] }).to_string();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}", content.len());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        Engine { base, bodies }
    }
}

// CT-34 (docs/spec/contracts.md): what it heard and answered stays out of the log.
#[test]
fn a_named_turn_is_answered_in_the_users_voice_and_the_user_steps_in() {
    let engine = Engine::start(r#"{"action":"reply","text":"みおは今、席を外しています。"}"#);
    let asr = FakeAsr::start();
    // One utterance when the test says so, not one every few blocks.
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "みお、いる？".into();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": true, "terms": [] },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_INSTRUCTIONS": "十分ほど席を外しています。",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    // Speech into the virtual cable, in the original's voice.
    let answer = ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    assert_eq!(answer["status"], 200, "{answer}");
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    assert_eq!(ui.ok("/run/enable_tts", Some(json!({ "generation": generation })))["tts_enabled"], true);
    let missing = ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"].clone();
    assert_eq!(missing, json!(["talk_proxy_listening_required"]), "everything but the listening is ready");
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    assert_eq!(ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"], json!([]));

    let start = || ui.ok(
        "/set/enable/talk_ai_proxy",
        Some(json!({
            "backend": "local", "destination": engine.base,
            "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
        })),
    );
    let started = start();
    let session_id = started["session_id"].clone();
    assert_eq!((started["mode"].clone(), started["provider_id"].clone()), (json!("proxy"), json!("local")));
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    assert_eq!(status()["share_output"], true, "the answers go into the virtual microphone");
    // One talk AI session at a time.
    let direct = ui.request("/set/enable/talk_ai", Some(json!({ "provider": "openai", "destination": "wss://api.openai.com/v1/realtime", "consent": { "audio": true } })));
    assert_eq!(error_code(&direct), "talk_already_running");

    // Someone nearby calls the user by name.
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the engine is asked", || !engine.bodies.lock().unwrap().is_empty());
    let body = engine.bodies.lock().unwrap()[0].clone();
    assert_eq!(body["model"], "stand-in");
    assert!(body["messages"][2]["content"].as_str().unwrap().contains("みお、いる？"));
    assert!(body["messages"][1]["content"].as_str().unwrap().contains("十分ほど席を外しています。"));
    // The answer is spoken in the user's voice into the virtual cable, after the notice.
    eventually("the answer is spoken", || tts.requests().iter().any(|r| r["input"].as_str().is_some_and(|text| text.contains("席を外しています"))));
    let spoken = tts.requests().into_iter().find(|r| r["input"].as_str().is_some_and(|text| text.contains("席を外しています"))).unwrap();
    assert_eq!(spoken["input"], "みおの代理のAIです。みおは今、席を外しています。");
    eventually("it plays on the virtual cable", || voice.played().iter().any(|p| p.device == OUTPUT));
    let transcript = || ui.ok("/get/data/talk_ai_proxy_transcript", None);
    eventually("the transcript says it was spoken", || transcript()["entries"][1]["outcome"] == "spoken");
    let entries = transcript()["entries"].clone();
    assert_eq!((entries[0]["role"].clone(), entries[0]["text"].clone()), (json!("heard"), json!("みお、いる？")));
    assert_eq!((entries[1]["role"].clone(), entries[1]["text"].clone()), (json!("proxy"), json!("みおは今、席を外しています。")));

    // Typed text is the user stepping in; Resume listens again.
    ui.ok("/run/send_message_box", Some(json!({ "id": "m-1", "message": "ただいま" })));
    eventually("the proxy yields to typed text", || status()["proxy_state"] == "yielded");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": 0 })))), "talk_not_ready");
    ui.ok("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": session_id })));
    eventually("Resume listens again", || status()["proxy_state"] == "listening");
    // So is the user's microphone, which the session listens to while nothing recognises it.
    eventually("the microphone is watched", || capture.running(Source::Mic) == 1);
    capture.hear(Source::Mic, &[speech(800)]);
    eventually("the proxy yields to the user's voice", || status()["proxy_state"] == "yielded");

    // Ending it keeps the transcript for the user until it is cleared.
    let ended = ui.ok("/set/disable/talk_ai_proxy", None);
    assert_eq!(ended["mode"], "proxy");
    eventually("the session ends", || status()["phase"] == "idle");
    assert_eq!(status()["proxy_state"], Value::Null);
    eventually("the microphone is let go", || capture.running(Source::Mic) == 0);
    assert_eq!(transcript()["entries"], entries);
    let next = start();
    assert_ne!(next["session_id"], session_id);
    eventually("a fresh session listens", || status()["proxy_state"] == "listening");
    assert_eq!(transcript()["entries"], entries, "the record keeps its original times and outcomes");
    ui.ok("/set/data/talk_ai_proxy_clear_transcript", None);
    assert_eq!(transcript()["entries"], json!([]));
    assert_eq!(status()["phase"], "ready");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the second session ends", || status()["phase"] == "idle");
    assert_eq!(transcript()["entries"], json!([]));
    ui.ok("/set/data/talk_ai_proxy_clear_transcript", None);
    assert_eq!(transcript()["entries"], json!([]));

    // Nothing that was heard or said reaches the log.
    ui.flush_log();
    let log = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default();
    assert!(!log.contains("席を外して") && !log.contains("みお、いる"), "the conversation reached the log");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    // CT-34 (docs/spec/contracts.md): nor any other file the core keeps, its settings included,
    // once it has shut down. The note says 席を外しています too, so the answer is looked for whole.
    ui.ok("/run/shutdown", None);
    ui.flush_log();
    let kept = files_holding(&ui.dir, &["みおは今、席を外しています", "みお、いる"]);
    assert!(kept.is_empty(), "the conversation reached {kept:?}");
    ui.stop();
}

/// The files under `dir` that hold any of `texts`, as written or escaped as JSON escapes them.
fn files_holding(dir: &std::path::Path, texts: &[&str]) -> Vec<std::path::PathBuf> {
    let escaped = |text: &str| -> String {
        text.chars().map(|c| if c.is_ascii() { c.to_string() } else { format!("\\u{:04x}", u32::from(c)) }).collect()
    };
    let forms: Vec<String> = texts.iter().flat_map(|&text| [text.to_owned(), escaped(text)]).collect();
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    // A file or folder gone by the time it is read holds nothing. Any other error leaves it
    // unread, and then the test cannot say the conversation is not there.
    let gone = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if gone(&error) => continue,
            Err(error) => panic!("cannot read {}: {error}", folder.display()),
        };
        for entry in entries {
            let path = entry.unwrap_or_else(|error| panic!("cannot read an entry of {}: {error}", folder.display())).path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) if gone(&error) => continue,
                Err(error) => panic!("cannot read {}: {error}", path.display()),
            };
            let text = String::from_utf8_lossy(&bytes).to_lowercase();
            if forms.iter().any(|form| text.contains(form.as_str())) {
                found.push(path);
            }
        }
    }
    found
}

/// #1746: a saved phrase of audio only, pressed while the proxy answers, is the user stepping in.
/// The proxy stops its own answer, and the audio queued behind it plays.
#[test]
fn a_saved_phrases_audio_pressed_while_the_proxy_answers_plays_after_the_answer_stops() {
    let engine = Engine::start(r#"{"action":"reply","text":"みおは今、席を外しています。"}"#);
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    *asr.behaviour.text.lock().unwrap() = "みお、いる？".into();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    // Three seconds of answer, given slowly: it still speaks when the phrase is pressed.
    let tts = FakeTts::speechcpp(3.0);
    tts.set_pace(Duration::from_millis(20));
    let saved = json!({
        "EXPERIMENTAL_FEATURES": { "saved_phrases": true, "talk_ai_conversation": true, "talk_ai_proxy": true },
        "SAVED_PHRASES": { "saved_phrase_1": { "text": "" } },
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    let answer = ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    assert_eq!(answer["status"], 200, "{answer}");
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    assert_eq!(ui.ok("/run/enable_tts", Some(json!({ "generation": generation })))["tts_enabled"], true);
    // Half a second of a 22.05 kHz stereo tone, the slot's only audio.
    let files = tempfile::tempdir().unwrap();
    let wav = files.path().join("laugh.wav");
    let pcm: Vec<u8> = (0..22050usize).flat_map(|i| (if i % 40 < 20 { 900i16 } else { -900 }).to_le_bytes()).collect();
    astarot_tts::Clip::new(pcm, 22050, 2).unwrap().save(&wav).unwrap();
    ui.ok("/run/import_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_1", "path": wav.to_string_lossy() })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    ui.ok(
        "/set/enable/talk_ai_proxy",
        Some(json!({
            "backend": "local", "destination": engine.base,
            "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
        })),
    );
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");

    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the proxy answers", || status()["proxy_state"] == "answering");
    eventually("its answer speaks", || ui.ok("/get/data/voice_status", None)["active"] == true);
    let pressed = ui.ok("/run/play_saved_phrases_audio", Some(json!({ "slot": "saved_phrase_1" })));
    assert_eq!(pressed, json!({ "slot": "saved_phrase_1" }));
    eventually("the proxy yields", || status()["proxy_state"] == "yielded");
    let played = || voice.played().iter().filter(|p| p.device == OUTPUT).map(|p| (p.rate, p.channels, p.bytes.len())).collect::<Vec<_>>();
    eventually("the audio plays, whole", || played().contains(&(22050, 2, 22050 * 4 / 2)));
    let answered: usize = played().iter().filter(|(rate, _, _)| *rate == 24000).map(|(_, _, bytes)| bytes).sum();
    assert!(answered < 24000 * 2 * 3, "the answer was stopped short: {answered} bytes");
    let ended = ui.ok("/get/data/talk_ai_proxy_transcript", None)["entries"][1]["outcome"].clone();
    assert_eq!(ended, "yielded");

    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    ui.stop();
}

/// #1563, the design's 4.5: while the voice conversion runs on the microphone, the session hears
/// the user through the conversion's capture and opens no capture of its own. Once the conversion
/// stops, it opens its own again.
#[test]
fn the_user_steps_in_through_the_voice_conversion_without_a_second_capture() {
    let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Mic, Some("alsa.mic"));
    capture.set_default(Source::Speaker, Some("alsa.out"));
    // The conversion's microphone is the fake's tone, about 1,400 loud.
    let voice = FakeVoice::new();
    voice.set_sources(Some(&["Mic (Realtek)"]));
    voice.set_outputs(&[OUTPUT]);
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        // Louder than the tone: the tone is no voice yet.
        "MIC_THRESHOLD": 2000,
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    // The voice conversion runs on the microphone, into the virtual cable.
    let (_files, options) = rvc_files("convert");
    let started = ui.request("/run/start_direct_voice", Some(json!({ "source": source("Mic (Realtek)").id.to_json(), "mode": "converted", "options": options })));
    assert_eq!(started["status"], 200, "{started}");
    eventually("the conversion runs", || ui.ok("/get/data/direct_voice_state", None)["active"] == true);
    assert_eq!(voice.captures(), 1);
    let consent = || json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    let status = || ui.ok("/get/data/talk_ai_status", None);

    // The session hears the microphone through the conversion: no capture of its own. The tone
    // is quieter than the threshold, so the session goes on listening past its checks.
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(status()["proxy_state"], "listening", "the quiet tone was taken as the user's voice");
    assert_eq!((capture.running(Source::Mic), voice.captures()), (0, 1), "a second capture of the microphone");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");

    // As loud as the threshold, the conversion's microphone is the user speaking: the proxy yields.
    ui.ok("/set/data/mic_threshold", Some(json!(300)));
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy yields to the user's voice in the conversion", || status()["proxy_state"] == "yielded");
    assert_eq!((capture.running(Source::Mic), voice.captures()), (0, 1), "a second capture of the microphone");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");

    // Also while the microphone is recognised, which says nothing here: the conversion is heard.
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "mic" })));
    eventually("the microphone is recognised", || capture.running(Source::Mic) == 1);
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy yields to the conversion beside the recognition", || status()["proxy_state"] == "yielded");
    assert_eq!((capture.running(Source::Mic), voice.captures()), (1, 1), "a capture beside the recognition's and the conversion's");
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    eventually("the recognition lets the microphone go", || capture.running(Source::Mic) == 0);

    // The conversion stopped, the session opens a capture of its own; it lets it go at the end.
    ui.ok("/set/enable/talk_ai_proxy", Some(consent()));
    eventually("the proxy yields to the conversion", || status()["proxy_state"] == "yielded");
    ui.ok("/run/stop_direct_voice", None);
    eventually("the microphone is watched", || capture.running(Source::Mic) == 1);
    ui.ok("/set/disable/talk_ai_proxy", None);
    eventually("the session ends", || status()["phase"] == "idle");
    eventually("the microphone is let go", || capture.running(Source::Mic) == 0);
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    ui.stop();
}

// CT-25 (docs/spec/contracts.md): a change of its settings, turning its feature off and a failure end it.
#[test]
fn turning_the_feature_off_ends_the_open_session() {
    let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
    let asr = FakeAsr::start();
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    let tts = FakeTts::speechcpp(0.3);
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "REALTIME_ASR_SETTINGS": {
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
        },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.transcription.capture = capture.factory();
    let ui = Ui::with(setup);
    ui.ready();
    ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent.clone()));
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    assert_eq!(error_code(&ui.request("/set/enable/talk_ai_proxy", Some(consent))), "talk_already_running");
    // A setting it was started with ends it.
    ui.ok("/set/data/talk_ai_proxy_model", Some(json!("another")));
    eventually("a new setting ends the session", || status()["phase"] == "idle");
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent));
    eventually("the proxy listens again", || status()["proxy_state"] == "listening");
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_conversation": false })));
    eventually("turning Talk AI off ends the proxy session", || status()["phase"] == "idle");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": 1 })))), "talk_proxy_disabled");
    assert_eq!(capture.running(Source::Speaker), 1, "ordinary listening stays on");
    // Listening that stops for good fails a session.
    ui.ok("/set/data/experimental_features", Some(on()));
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent));
    eventually("the proxy listens once more", || status()["proxy_state"] == "listening");
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    // It waits a few seconds first: a restart of the recognition passes.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while status()["phase"] != "failed" {
        assert!(std::time::Instant::now() < deadline, "a session without listening did not fail: {}", status());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(status()["error"], "talk_proxy_listening_failed");
    ui.stop();
}

/// A proxy session that listens on the speaker through the real-time recognition (#1516, #1561),
/// answering through an engine stand-in. The speech.cpp stand-in writes `text` for an utterance
/// after `blocks` 20 ms blocks of sound and places it in the audio as speech.cpp places them, so
/// the core can tell how long its sound lasted.
struct ListeningRun {
    ui: Ui,
    capture: FakeCapture,
    engine: Engine,
    // What the run hears and speaks through, kept until it ends.
    _asr: FakeAsr,
    _voice: FakeVoice,
    _tts: FakeTts,
}

impl ListeningRun {
    fn start(text: &str, blocks: usize) -> ListeningRun {
        let engine = Engine::start(r#"{"action":"reply","text":"みおは今、席を外しています。"}"#);
        let asr = FakeAsr::start();
        asr.behaviour.realtime_after.store(blocks, Ordering::SeqCst);
        asr.behaviour.realtime_hears_sound.store(true, Ordering::SeqCst);
        asr.behaviour.realtime_places.store(true, Ordering::SeqCst);
        *asr.behaviour.text.lock().unwrap() = text.into();
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
        capture.set_default(Source::Speaker, Some("alsa.out"));
        // The fake's tone is at half the device's rate: at 16 kHz the rate conversions keep about a
        // quarter of it (a hum of 600 arrives at about 150, speech of 3000 at about 780).
        capture.set_format(Source::Speaker, 16000, 1);
        let voice = FakeVoice::new();
        let tts = FakeTts::speechcpp(0.3);
        let saved = json!({
            "EXPERIMENTAL_FEATURES": on(),
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            },
            "TALK_AI_PROXY_NAMES": ["みお"],
            "TALK_AI_PROXY_BACKEND": "local",
            "TALK_AI_PROXY_LOCAL_URL": engine.base,
            "TALK_AI_PROXY_MODEL": "stand-in",
            "TALK_AI_PROXY_NOTICE_ACK": 1,
        });
        let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
        setup.services.voice = voice.platform();
        setup.services.transcription.capture = capture.factory();
        let ui = Ui::with(setup);
        ui.ready();
        ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
        let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
        ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
        ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
        eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
        let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
        ui.ok("/set/enable/talk_ai_proxy", Some(consent));
        let run = ListeningRun { ui, capture, engine, _asr: asr, _voice: voice, _tts: tts };
        eventually("the proxy listens", || run.status()["proxy_state"] == "listening");
        run
    }

    fn status(&self) -> Value {
        self.ui.ok("/get/data/talk_ai_status", None)
    }

    fn transcript(&self) -> Value {
        self.ui.ok("/get/data/talk_ai_proxy_transcript", None)
    }

    /// Whether the engine has been asked about a turn.
    fn asked(&self) -> bool {
        !self.engine.bodies.lock().unwrap().is_empty()
    }

    fn stop(self) {
        self.ui.ok("/set/disable/talk_ai_proxy", None);
        self.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
        self.ui.stop();
    }
}

/// #1516, #1561: a hum on the listening device, louder than silence but never as loud as the
/// listening threshold (300), is recognised as words now and then. The proxy does not take such
/// a final, even one that says the user's name: the core tells it how long the final's sound
/// lasted, and the proxy wants `MIN_VOICED_MS` of voice. The listening captions are not judged:
/// the final is shown and processed as before. Speech after it is answered.
#[test]
fn noise_the_listening_recognition_wrote_words_for_does_not_reach_the_proxy() {
    // An utterance after 50 blocks of sound (1 s).
    let run = ListeningRun::start("みお、いる？", 50);

    // The hum's final is shown and settled as the captions settle any final: it is not judged.
    let mark = run.ui.lines().len();
    run.capture.hear(Source::Speaker, &[Sound { level: 600, duration: Duration::from_millis(1200) }]);
    let caption = |state: &str| {
        run.ui.wait_from(mark, state, |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == state)["result"].clone()
    };
    assert_eq!(caption("final")["text"], "みお、いる？", "the hum's final is shown");
    let outcome = caption("outcome");
    assert_ne!(outcome["reason"], "quiet", "the listening captions are not judged: {outcome}");
    // A final the proxy took would be asked about after its pause (1 s): nothing is.
    std::thread::sleep(Duration::from_secs(2));
    assert!(!run.asked(), "the hum reached the engine");
    let transcript = run.transcript();
    assert_eq!((transcript["entries"].clone(), transcript["silent"].clone()), (json!([]), json!(0)), "the hum was taken as a turn");
    assert_eq!(run.status()["proxy_state"], "listening");

    // Speech is heard and answered.
    run.capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the engine is asked", || run.asked());
    eventually("the speech is in the transcript", || run.transcript()["entries"][0]["role"] == "heard");
    assert!(run.transcript()["entries"][0]["text"].as_str().unwrap().contains("みお、いる？"));
    run.stop();
}

/// #1822: a short reply, such as 「はい」 or 「ええ」, has about 0.3 s of voice. That was less than
/// the 350 ms the proxy first wanted, so such a final never reached it. A final with 0.3 s of
/// voice reaches the proxy, and one that says the user's name is answered.
#[test]
fn a_short_reply_reaches_the_proxy() {
    // An utterance after 15 blocks of sound (0.3 s): speech of 0.3 s and nothing after it.
    let run = ListeningRun::start("みお？", 15);
    run.capture.hear(Source::Speaker, &[speech(300)]);
    eventually("the engine is asked", || run.asked());
    eventually("the reply is in the transcript", || run.transcript()["entries"][0]["role"] == "heard");
    assert_eq!(run.transcript()["entries"][0]["text"], "みお？");
    run.stop();
}

/// The headphones, then the cable, as the system's output on Windows.
fn outputs(default: &str) -> astarot_audio_routing::snapshot::RawLists {
    windows(
        &[("Mic A", "{a}")],
        Some("{a}"),
        &[("Headphones (Realtek Audio)", "{p}"), ("CABLE Input (VB-Audio Virtual Cable)", "{c}")],
        Some(default),
    )
}

/// The loopback of the cable the answers play into, as Windows lists it.
const CABLE_LOOPBACK: &str = "CABLE Input (VB-Audio Virtual Cable) [Loopback]";

/// A proxy session that listens through the recorder on the headphones' loopback, with Auto
/// Select following the system's output (#1561).
struct RecorderRun {
    ui: Ui,
    audio: FakeAudio,
    capture: FakeCapture,
    consent: Value,
    // What the run hears and speaks through, kept until it ends.
    _engine: Engine,
    _asr: FakeAsr,
    _voice: FakeVoice,
    _tts: FakeTts,
}

impl RecorderRun {
    fn start() -> RecorderRun {
        let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
        let asr = FakeAsr::start();
        let capture = FakeCapture::new();
        let audio = FakeAudio::with(outputs("{p}"));
        let voice = FakeVoice::new();
        let tts = FakeTts::speechcpp(0.3);
        let saved = json!({
            "EXPERIMENTAL_FEATURES": on(),
            "SELECTED_TRANSCRIPTION_ENGINE": "OpenAI_Whisper",
            "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": null, "OpenAI_Whisper": KEY, "Custom_Whisper": null, "Deepgram": null },
            "TALK_AI_PROXY_NAMES": ["みお"],
            "TALK_AI_PROXY_BACKEND": "local",
            "TALK_AI_PROXY_LOCAL_URL": engine.base,
            "TALK_AI_PROXY_MODEL": "stand-in",
            "TALK_AI_PROXY_NOTICE_ACK": 1,
        });
        let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
        setup.services.voice = voice.platform();
        setup.services.audio = audio.platform();
        setup.services.transcription.capture = capture.factory();
        setup.services.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at(&asr.base());
        let ui = Ui::with(setup);
        ui.ready();
        ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
        let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
        ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
        assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
        // The recorder listens on the headphones' loopback, where the people around are.
        assert_eq!(ui.ok("/get/data/selected_speaker_device", None), "Headphones (Realtek Audio) [Loopback]");
        let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
        let run = RecorderRun { ui, audio, capture, consent, _engine: engine, _asr: asr, _voice: voice, _tts: tts };
        assert_eq!(run.missing(), json!([]));
        run.ui.ok("/set/enable/talk_ai_proxy", Some(run.consent.clone()));
        eventually("the proxy listens", || run.status()["proxy_state"] == "listening");
        run
    }

    fn status(&self) -> Value {
        self.ui.ok("/get/data/talk_ai_status", None)
    }

    fn missing(&self) -> Value {
        self.ui.ok("/get/data/talk_ai_proxy_readiness", None)["missing"].clone()
    }

    /// The system's output moves to the cable, and Auto Select chooses its loopback.
    fn output_moves_to_the_cable(&self) {
        self.audio.set(outputs("{c}"));
        self.audio.event(Topology::DefaultChanged);
    }
}

/// #1561: the answers play into the virtual cable, so the proxy does not listen there. The
/// recorder listens on an output's loopback, which Windows lists as "<output> [Loopback]": on the
/// cable's, the proxy does not start, and a session whose recorder moves onto it, as Auto Select
/// follows the system's output, stops. The recorder's device counts only while the recorder is on.
#[test]
fn the_proxy_does_not_listen_on_the_loopback_of_the_cable_it_answers_into() {
    let run = RecorderRun::start();
    run.output_moves_to_the_cable();
    eventually("the recorder follows the system's output", || run.ui.ok("/get/data/selected_speaker_device", None) == CABLE_LOOPBACK);
    eventually("the session stops", || run.status()["phase"] == "failed");
    assert_eq!(run.status()["error"], "talk_proxy_feedback");
    // Nor does it start there.
    assert_eq!(run.missing(), json!(["talk_proxy_feedback"]));
    assert_eq!(error_code(&run.ui.request("/set/enable/talk_ai_proxy", Some(run.consent.clone()))), "talk_proxy_feedback");
    // With the recorder off, nothing listens on its device.
    run.ui.ok("/set/disable/transcription_receive", None);
    assert_eq!(run.missing(), json!(["talk_proxy_listening_required"]));
    run.ui.stop();
}

/// #1561: the check reads the device the recorder has open, not the one chosen. While the recorder
/// is still opening the cable's loopback, which can take seconds, the session goes on; once the
/// recorder has it open, the session stops.
#[test]
fn the_proxy_stops_once_the_recorder_has_the_cable_open() {
    let run = RecorderRun::start();
    run.capture.hold("{c}");
    run.output_moves_to_the_cable();
    // The session checks the devices each second: two checks pass while the recorder opens.
    std::thread::sleep(Duration::from_millis(2500));
    let status = run.status();
    assert_eq!(status["proxy_state"], "listening", "the session stopped before the recorder had the cable open: {status}");
    run.capture.let_go("{c}");
    eventually("the session stops", || run.status()["phase"] == "failed");
    assert_eq!(run.status()["error"], "talk_proxy_feedback");
    run.ui.stop();
}

/// #1508, #1561: with nobody speaking, a model given the vocabulary as its prompt can write terms
/// of it, and a piece of two passes the recognition's own check of a list (#1508). The proxy does
/// not take such a final for a turn, even with the user's name in it. It checks against the
/// vocabulary the recognition has now, which the user may change while the session is open. The
/// recorder's engines are given no vocabulary, so the same words from the recorder are a turn.
#[test]
fn the_proxy_does_not_take_terms_of_the_vocabulary_hint_for_a_turn() {
    let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
    let asr = FakeAsr::start();
    *asr.behaviour.models.lock().unwrap() = json!({ "data": [recognition_model("qwen3-asr", &["ja", "en"], true, &["prompt"])] });
    // One utterance when the test says so.
    asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
    capture.set_default(Source::Speaker, Some("alsa.out"));
    let voice = FakeVoice::new();
    let tts = FakeTts::speechcpp(0.3);
    let realtime = |term: &str| {
        json!({
            "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "qwen3-asr",
            "mic": { "language": "ja", "endpoint": null, "follow_default": true },
            "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            "vocabulary": { "builtin": false, "terms": [term] },
        })
    };
    let saved = json!({
        "EXPERIMENTAL_FEATURES": on(),
        "REALTIME_ASR_SETTINGS": realtime("ねこまる"),
        "SELECTED_TRANSCRIPTION_ENGINE": "OpenAI_Whisper",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": null, "OpenAI_Whisper": KEY, "Custom_Whisper": null, "Deepgram": null },
        "TALK_AI_PROXY_NAMES": ["みお"],
        "TALK_AI_PROXY_BACKEND": "local",
        "TALK_AI_PROXY_LOCAL_URL": engine.base,
        "TALK_AI_PROXY_MODEL": "stand-in",
        "TALK_AI_PROXY_NOTICE_ACK": 1,
    });
    let audio = FakeAudio::with(windows(&[("Mic A", "{a}")], Some("{a}"), &[("Headphones (Realtek Audio)", "{p}")], Some("{p}")));
    let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
    setup.services.voice = voice.platform();
    setup.services.audio = audio.platform();
    setup.services.transcription.capture = capture.factory();
    setup.services.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at(&asr.base());
    let ui = Ui::with(setup);
    ui.ready();
    ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
    let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
    ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
    let consent = json!({ "backend": "local", "destination": engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
    ui.ok("/set/enable/talk_ai_proxy", Some(consent));
    let status = || ui.ok("/get/data/talk_ai_status", None);
    eventually("the proxy listens", || status()["proxy_state"] == "listening");
    // The recognition writes `text` for the next sound, and its caption is done with.
    let hear = |text: &str| {
        *asr.behaviour.text.lock().unwrap() = text.into();
        let mark = ui.lines().len();
        asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
        capture.hear(Source::Speaker, &[speech(1500)]);
        ui.wait_from(mark, "outcome", |l| l["endpoint"] == "/run/realtime_caption" && l["result"]["state"] == "outcome");
    };

    hear("みお、ねこまる");
    // The user changes the vocabulary: the recognition stops, and starts again with the new hint
    // as the settings page starts it.
    let sessions = asr.turn_detection.lock().unwrap().len();
    ui.ok("/set/data/realtime_asr_settings", Some(realtime("しろくま")));
    eventually("the recognition stops", || capture.running(Source::Speaker) == 0);
    ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the recognition starts again", || asr.turn_detection.lock().unwrap().len() > sessions);
    hear("みお、しろくま");
    // A call is a turn: the first the engine is asked about. A term taken before it would have
    // been asked about first, or with it.
    *asr.behaviour.text.lock().unwrap() = "みお、いる？".into();
    asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
    capture.hear(Source::Speaker, &[speech(1500)]);
    eventually("the engine is asked", || !engine.bodies.lock().unwrap().is_empty());
    let body = engine.bodies.lock().unwrap()[0].to_string();
    assert!(body.contains("みお、いる？"), "the call was not asked about");
    assert!(!body.contains("ねこまる"), "a term of the hint was taken for a turn");
    assert!(!body.contains("しろくま"), "a term of the new hint was taken for a turn");

    // The recorder, whose engine is given no vocabulary, listens instead: the same words are a call.
    ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "speaker" })));
    eventually("the recognition stops", || capture.running(Source::Speaker) == 0);
    assert_eq!(ui.ok("/set/enable/transcription_receive", None), true);
    eventually("the recorder listens", || capture.running(Source::Speaker) == 1);
    *asr.behaviour.text.lock().unwrap() = "みお、しろくま".into();
    capture.hear(Source::Speaker, &[quiet(200), speech(900), quiet(1200)]);
    eventually("the engine is asked again", || engine.bodies.lock().unwrap().len() == 2);
    assert!(engine.bodies.lock().unwrap()[1].to_string().contains("みお、しろくま"), "the recorder's call was not asked about");
    ui.ok("/set/disable/talk_ai_proxy", None);
    ui.ok("/set/disable/transcription_receive", None);
    ui.stop();
}

/// The avatar parameter `ASTAROT/Proxy` the OSC link sent to `socket` within `wait`, if any. The
/// link's other parameters are passed over.
fn proxy_parameter(socket: &std::net::UdpSocket, wait: Duration) -> Option<bool> {
    use astarot_adapters::osc::{OscArg, decode_packet};
    socket.set_read_timeout(Some(wait)).unwrap();
    let mut buffer = [0u8; 4096];
    loop {
        let (size, _) = socket.recv_from(&mut buffer).ok()?;
        for message in decode_packet(&buffer[..size]).unwrap() {
            if let ("/avatar/parameters/ASTAROT/Proxy", Some(OscArg::Bool(on))) = (message.address.as_str(), message.args.first()) {
                return Some(*on);
            }
        }
    }
}

/// The values the link sent to the parameters `names` (a bool each): the first `count` within
/// five seconds, then any more within `quiet`, so that a value sent twice shows. The link's other
/// parameters are passed over.
fn badge_values(socket: &std::net::UdpSocket, names: &[&str], count: usize, quiet: Duration) -> Vec<(String, bool)> {
    use astarot_adapters::osc::{OscArg, decode_packet};
    let mut values = Vec::new();
    let mut deadline = Instant::now() + Duration::from_secs(5);
    let mut buffer = [0u8; 4096];
    loop {
        let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { return values };
        socket.set_read_timeout(Some(left)).unwrap();
        let Ok((size, _)) = socket.recv_from(&mut buffer) else { return values };
        for message in decode_packet(&buffer[..size]).unwrap() {
            let name = message.address.strip_prefix("/avatar/parameters/").filter(|name| names.contains(name));
            if let (Some(name), Some(OscArg::Bool(on))) = (name, message.args.first()) {
                values.push((name.to_string(), *on));
                if values.len() == count {
                    deadline = Instant::now() + quiet;
                }
            }
        }
    }
}

/// A run for the avatar link's badge (#1566): the proxy hears the speaker and answers into the
/// virtual microphone, and VRChat's OSC port is a socket on a loopback address of its own.
struct BadgeRun {
    ui: Ui,
    /// VRChat's OSC port.
    vrchat: std::net::UdpSocket,
    opened: common::fake_osc::Opened,
    engine: Engine,
    // What the run hears and speaks through, kept until it ends.
    _asr: FakeAsr,
    _capture: FakeCapture,
    _voice: FakeVoice,
    _tts: FakeTts,
}

impl BadgeRun {
    /// The run, ready to start a proxy session: text to speech on and the speaker heard.
    fn start() -> BadgeRun {
        let engine = Engine::start(r#"{"action":"silent","reason":"not_addressed"}"#);
        let asr = FakeAsr::start();
        asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
        capture.set_default(Source::Speaker, Some("alsa.out"));
        let voice = FakeVoice::new();
        let tts = FakeTts::speechcpp(0.3);
        let vrchat = std::net::UdpSocket::bind(("127.0.0.2", 0)).unwrap();
        let saved = json!({
            "EXPERIMENTAL_FEATURES": on(),
            "OSC_IP_ADDRESS": "127.0.0.2",
            "OSC_PORT": vrchat.local_addr().unwrap().port(),
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "start_server": true, "base_url": asr.base(), "model": "haas-ja",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
            },
            "TALK_AI_PROXY_NAMES": ["みお"],
            "TALK_AI_PROXY_BACKEND": "local",
            "TALK_AI_PROXY_LOCAL_URL": engine.base,
            "TALK_AI_PROXY_MODEL": "stand-in",
            "TALK_AI_PROXY_NOTICE_ACK": 1,
        });
        let (open_osc, opened) = common::fake_osc::factory(false);
        let mut setup = Setup { saved: Some(saved), platform: Platform::Windows, ..Setup::default() };
        setup.services.voice = voice.platform();
        setup.services.transcription.capture = capture.factory();
        setup.services.adapters.osc = open_osc;
        let ui = Ui::with(setup);
        ui.ready();
        // Receiving is set up on its own thread at start-up; it says so when it is done.
        ui.wait_endpoint(0, "/run/enable_osc_query");
        ui.request("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": OUTPUT, "japanese_url": tts.url, "japanese_server": "external" })));
        let generation = ui.ok("/get/data/voice_status", None)["tts_generation"].clone();
        ui.ok("/run/enable_tts", Some(json!({ "generation": generation })));
        ui.ok("/run/start_realtime_asr", Some(json!({ "source": "speaker" })));
        eventually("the speaker is heard", || capture.running(Source::Speaker) == 1);
        BadgeRun { ui, vrchat, opened, engine, _asr: asr, _capture: capture, _voice: voice, _tts: tts }
    }

    fn status(&self) -> Value {
        self.ui.ok("/get/data/talk_ai_status", None)
    }

    /// Starts a proxy session to the stand-in engine and waits until it listens.
    fn start_proxy(&self) {
        let consent = json!({ "backend": "local", "destination": self.engine.base, "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true });
        self.ui.ok("/set/enable/talk_ai_proxy", Some(consent));
        eventually("the proxy listens", || self.status()["proxy_state"] == "listening");
    }
}

/// #1566, decided in PR #1649 (★1 (b), ★2 (a)): the badge is a part of the avatar link (#382), with
/// its own switch, on by default, and its own name. It goes only while the link is on.
// CT-25 (docs/spec/contracts.md): the end sets the badge back to false once; nothing goes while the link is off.
#[test]
fn the_avatar_link_shows_the_proxy_while_it_answers() {
    let run = BadgeRun::start();
    let (ui, vrchat) = (&run.ui, &run.vrchat);
    assert_eq!(ui.ok("/get/data/avatar_parameters", None)["proxy"], true, "the badge's switch starts on");

    // The avatar link is off (its default): nothing goes, and the proxy works the same.
    run.start_proxy();
    assert_eq!(proxy_parameter(vrchat, Duration::from_millis(1000)), None, "nothing while the link is off");

    // The link turned on while the proxy answers for the user: the badge shows.
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(true), "the badge shows while the proxy is on");
    // A new avatar starts from its defaults: the badge goes again.
    run.opened.last().vrchat_sends("/avatar/change", Vec::new());
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(true), "sent again after the avatar changed");
    ui.ok("/set/disable/talk_ai_proxy", None);
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(false), "cleared when it ends");
    eventually("the session ends", || run.status()["phase"] == "idle");
    assert_eq!(proxy_parameter(vrchat, Duration::from_millis(500)), None, "cleared only once");

    // The badge's switch off: what it had sent is reset once, and a session sends nothing.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "proxy": false })));
    assert_eq!(proxy_parameter(vrchat, Duration::from_secs(5)), Some(false), "the part's reset");
    run.start_proxy();
    assert_eq!(proxy_parameter(vrchat, Duration::from_millis(1500)), None);
    ui.ok("/set/disable/talk_ai_proxy", None);
    run.ui.stop();
}

/// #1566: while the proxy answers for the user, the badge goes back to false once whenever it can
/// no longer show it: its name changes, the avatar link is turned off, the proxy's experimental
/// feature is turned off or the app quits. Otherwise the avatar would keep saying that an AI
/// answers after it has stopped.
#[test]
fn the_badge_goes_back_when_it_can_no_longer_show_the_proxy() {
    let run = BadgeRun::start();
    let ui = &run.ui;
    let sent = |names: &[&str], count: usize| badge_values(&run.vrchat, names, count, Duration::from_millis(500));
    let value = |name: &str, on: bool| (name.to_string(), on);
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    assert_eq!(sent(&["ASTAROT/Proxy"], 1), [value("ASTAROT/Proxy", false)], "off while no proxy answers");
    run.start_proxy();
    assert_eq!(sent(&["ASTAROT/Proxy"], 1), [value("ASTAROT/Proxy", true)]);

    // A new name while it shows: the new name shows it, and the old one goes back once.
    ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "proxy": "Badge/AI" } })));
    assert_eq!(sent(&["ASTAROT/Proxy", "Badge/AI"], 2), [value("Badge/AI", true), value("ASTAROT/Proxy", false)], "renamed");

    // The link turned off while it shows, then on again.
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": false })));
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", false)], "the link off");
    ui.ok("/set/data/experimental_features", Some(json!({ "avatar_parameters": true })));
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", true)], "the link on again");

    // The proxy's experimental feature turned off ends the session (#1563).
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": false })));
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", false)], "the proxy's feature off");
    eventually("the session ends", || run.status()["phase"] == "idle");

    // The app quits while it shows: the badge goes back before OSC closes. The session ends
    // first, so the link may send false for that and again as it stops: once or twice, never
    // more, and never true.
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": true })));
    run.start_proxy();
    assert_eq!(sent(&["Badge/AI"], 1), [value("Badge/AI", true)], "a new session");
    ui.ok("/run/shutdown", None);
    let quit = sent(&["Badge/AI"], 1);
    assert!(matches!(quit.len(), 1 | 2) && quit.iter().all(|(_, on)| !on), "the app quit: {quit:?}");
    run.ui.stop();
}

// CT-25 (docs/spec/contracts.md): a change of any of the proxy's settings, turning its feature off
// and ending it each end the open session for good: it does not come back by itself, and its
// Resume is refused. While the avatar link is off, no session sends its badge, at its start or at
// any of these ends, though the badge's own part is on.
#[test]
fn each_setting_and_each_end_ends_the_session_for_good_and_the_link_off_sends_nothing() {
    let run = BadgeRun::start();
    let ui = &run.ui;
    assert_eq!(ui.ok("/get/data/avatar_parameters", None)["proxy"], true, "the badge's part is on");
    let start = || {
        let readiness = ui.ok("/get/data/talk_ai_proxy_readiness", None);
        let consent = json!({
            "backend": readiness["backend"], "destination": readiness["destination"],
            "consent": { "proxy": true }, "virtual_mic_ack": true, "indicator_visible": true,
        });
        ui.ok("/set/enable/talk_ai_proxy", Some(consent));
        eventually("the proxy listens", || run.status()["proxy_state"] == "listening");
        run.status()["session_id"].clone()
    };
    let ended_for_good = |session_id: &Value, how: &str| {
        eventually(how, || run.status()["phase"] == "idle");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(run.status()["phase"], "idle", "{how}: the session came back");
        let resumed = ui.request("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": session_id })));
        assert_ne!(resumed["status"], 200, "{how}: Resume was taken: {resumed}");
        // The status still names the session that started last, ended: no other session began.
        let status = run.status();
        assert_eq!((status["phase"].clone(), status["proxy_state"].clone(), &status["session_id"]), (json!("idle"), Value::Null, session_id), "{how}");
    };

    // Each of its settings, saved while a session is open. The local URL and the backend come
    // last: the destination they choose is the one the next start consents to.
    for (endpoint, value) in [
        ("/set/data/talk_ai_proxy_names", json!(["みお", "Mio"])),
        ("/set/data/talk_ai_proxy_options", json!({ "auto_stop_minutes": 0 })),
        ("/set/data/talk_ai_proxy_instructions", json!("すぐ戻ります。")),
        ("/set/data/talk_ai_proxy_model", json!("another")),
        ("/set/data/talk_ai_proxy_local_url", json!("http://127.0.0.1:11434/v1")),
    ] {
        let session_id = start();
        ui.ok(endpoint, Some(value));
        ended_for_good(&session_id, endpoint);
    }
    let session_id = start();
    ui.ok("/set/disable/talk_ai_proxy", None);
    ended_for_good(&session_id, "ending it");
    let session_id = start();
    ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": false })));
    eventually("turning the feature off ends the session", || run.status()["phase"] == "idle");
    assert_eq!(error_code(&ui.request("/set/data/talk_ai_proxy_resume", Some(json!({ "session_id": session_id })))), "talk_proxy_disabled");
    ui.ok("/set/data/experimental_features", Some(on()));
    ended_for_good(&session_id, "turning the feature off");
    let session_id = start();
    ui.ok("/set/data/talk_ai_proxy_backend", Some(json!("openai")));
    ended_for_good(&session_id, "/set/data/talk_ai_proxy_backend");

    // Nothing of it reached VRChat while the link was off.
    assert_eq!(proxy_parameter(&run.vrchat, Duration::from_millis(1000)), None, "the badge was sent while the link was off");
    run.ui.stop();
}
