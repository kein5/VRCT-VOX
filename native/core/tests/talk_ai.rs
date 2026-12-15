mod common;

use common::{Setup, Ui};
use serde_json::json;

#[test]
// CT-17 (docs/spec/contracts.md): the service must see no connection before the band.
fn every_service_refuses_missing_consent_or_an_unpainted_band_before_connecting() {
    let ui = crate::enabled(Setup::default());
    let catalog = ui.ok("/get/data/talk_ai_catalog", None);
    for provider in ["openai", "gemini", "vllm_omni"] {
        ui.ok("/set/data/talk_ai_provider", Some(json!(provider)));
        let entry = catalog.as_array().unwrap().iter().find(|row| row["id"] == provider).unwrap();
        let mut request = json!({"provider":provider, "destination":entry["destination"], "consent":{"audio":true}});
        let refusal = |request| ui.request("/set/enable/talk_ai", Some(request))["result"]["error_code"].clone();
        assert_eq!(refusal(request.clone()), "talk_indicator_required");
        request["indicator_visible"] = false.into();
        assert_eq!(refusal(request.clone()), "talk_indicator_required");
        request["indicator_visible"] = true.into();
        request["consent"]["audio"] = false.into();
        assert_eq!(refusal(request.clone()), "talk_consent_required");
        request["consent"]["audio"] = true.into();
        request["provider"] = if provider == "openai" { "gemini" } else { "openai" }.into();
        assert_eq!(refusal(request), "talk_consent_required");
        assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
    }
    ui.stop();
}

fn enabled(setup: Setup) -> Ui {
    let ui = Ui::with(setup);
    ui.ok("/set/data/experimental_features", Some(json!({"talk_ai_conversation": true})));
    ui
}

#[test]
fn turning_off_talk_ai_ends_the_session_and_refuses_another_start() {
    let (ui, _, server) = ready_conversation(Setup::default());
    ui.ok("/set/data/experimental_features", Some(json!({"talk_ai_conversation": false})));
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
    assert_eq!(common::error_code(&ui.request("/set/enable/talk_ai", None)), "talk_disabled");
    server.join().unwrap();
    ui.stop();
}

#[test]
fn a_conversation_requires_fresh_consent_for_the_selected_destination() {
    let ui = crate::enabled(Setup::default());
    let catalog = ui.ok("/get/data/talk_ai_catalog", None);
    assert_eq!(catalog[0]["vision"], true);
    let consent = json!({
        "provider": "openai",
        "destination": catalog[0]["destination"],
        "indicator_visible": true, "consent": { "audio": true }
    });
    for invalid in [
        json!(null),
        json!({ "provider": "openai", "destination": "wss://other.invalid", "indicator_visible": true, "consent": { "audio": true } }),
    ] {
        assert_eq!(
            ui.request("/set/enable/talk_ai", Some(invalid))["result"]["error_code"],
            "talk_consent_required"
        );
    }
    assert_eq!(
        ui.request("/set/enable/talk_ai", Some(consent))["result"]["error_code"],
        "talk_key_required"
    );
    let idle = ui.ok("/get/data/talk_ai_status", None);
    assert_eq!(idle["phase"], "idle");
    assert_eq!(idle["provider_id"], json!(null));
    assert_eq!(idle["provider_name"], json!(null));
    assert_eq!(idle["share_output"], false);
    assert_eq!(idle["manual_turns"], false);
    ui.stop();
}

#[test]
fn the_key_stays_in_the_credential_store_and_the_api_returns_presence_only() {
    let ui = crate::enabled(Setup::default());
    let key = "test-credential-never-log";
    let configured = json!({ "configured": true, "stored": true });
    assert_eq!(
        ui.ok("/set/data/talk_ai_auth_key", Some(json!(key))),
        configured
    );
    assert_eq!(ui.ok("/get/data/talk_ai_auth_key", None), configured);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("TALK_AI", "openai"), key);
    assert!(!ui.saved().to_string().contains(key));
    ui.stop();
}

#[test]
fn the_local_catalog_address_rejects_public_hosts_and_inline_keys() {
    let ui = crate::enabled(Setup::default());
    for url in [
        "ws://8.8.8.8/v1/realtime",
        "wss://example.com/v1/realtime",
        "wss://server.local/v1/realtime",
        "ws://localhost/v1/realtime?key=example",
    ] {
        assert_eq!(
            ui.request("/set/data/talk_ai_local_url", Some(json!(url)))["result"]["error_code"],
            "talk_settings_invalid"
        );
    }
    let url = "ws://192.168.1.12:8000/v1/realtime";
    ui.ok("/set/data/talk_ai_local_url", Some(json!(url)));
    assert_eq!(
        ui.ok("/get/data/talk_ai_catalog", None)[1]["destination"],
        url
    );
    ui.stop();
}

#[test]
fn audio_waits_for_the_indicator_then_captures_and_plays_on_the_local_output() {
    use astarot_transcription::capture::Source;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    use serde_json::Value;
    use std::{
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    use tungstenite::Message;

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket
            .send(Message::text(r#"{"type":"session.created","session":{}}"#))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(socket.read().unwrap().to_text().unwrap()).unwrap()["type"],
            "session.update"
        );
        socket
            .send(Message::text(r#"{"type":"session.updated","session":{}}"#))
            .unwrap();
        let audio =
            serde_json::from_str::<Value>(socket.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(audio["type"], "input_audio_buffer.append");
        assert_eq!(
            audio["audio"].as_str().unwrap().len(),
            1280,
            "20 ms of 24 kHz PCM in base64"
        );
        socket.send(Message::text(r#"{"type":"response.output_audio.delta","response_id":"response","item_id":"answer","delta":"AQACAA=="}"#)).unwrap();
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
        }
    });

    let fake_capture = FakeCapture::new();
    fake_capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
    fake_capture.set_default(Source::Mic, Some("talk-mic"));
    let fake_voice = FakeVoice::new();
    let mut setup = Setup::default();
    setup.services.transcription.capture = fake_capture.factory();
    setup.services.voice = fake_voice.platform();
    let ui = crate::enabled(setup);
    ui.ready();
    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    let initial = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": {"audio": true}
        })),
    );
    let session_id = initial["session_id"].clone();
    // Every window reads whom the conversation is with from the status (#1498).
    assert_eq!(initial["provider_id"], "vllm_omni");
    assert_eq!(initial["provider_name"], "vLLM-Omni");
    assert_eq!(initial["manual_turns"], true, "the local server waits for the user's turn to end");
    wait_until(|| ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");
    let blocked = ui.request(
        "/set/enable/talk_ai_audio",
        Some(json!({"session_id": session_id})),
    );
    assert_eq!(blocked["result"]["error_code"], "talk_indicator_required");
    assert!(fake_capture.opened().is_empty());
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({"session_id": session_id, "indicator_visible": true})),
    );
    wait_until(|| {
        fake_voice
            .played()
            .iter()
            .any(|output| output.device == "monitor:" && output.bytes == [1, 0, 2, 0])
    });
    let sending = ui.ok("/get/data/talk_ai_status", None);
    assert_eq!(sending["sending_audio"], true);
    assert_eq!(
        sending["share_output"], false,
        "the answer plays on the user's own output"
    );
    let blocked = ui.request("/set/enable/transcription_send", None);
    assert_eq!(blocked["result"]["error_code"], "talk_microphone_in_use");
    let blocked = ui.request(
        "/run/start_realtime_asr",
        Some(json!({"source": "mic", "_realtime_generation": 0})),
    );
    assert_eq!(blocked["result"]["error_code"], "talk_microphone_in_use");
    ui.ok("/set/disable/talk_ai", None);
    wait_until(|| fake_capture.running(Source::Mic) == 0);
    assert_eq!(
        ui.ok("/get/data/talk_ai_status", None)["sending_audio"],
        false
    );
    server.join().unwrap();
    ui.stop();

    fn wait_until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn screen_requires_separate_consent_and_keeps_only_the_latest_jpeg() {
    use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::Value;
    use std::{
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };
    use tungstenite::Message;

    struct Monitor;
    impl ScreenReader for Monitor {
        fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
            Ok(Some(BgrImage::filled(1200, 600, 193)))
        }
    }

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let (sent, latest) = mpsc::channel();
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket
            .send(Message::text(r#"{"type":"session.created","session":{}}"#))
            .unwrap();
        let read = |socket: &mut tungstenite::WebSocket<_>| {
            let message = socket.read().unwrap();
            serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap()
        };
        assert_eq!(read(&mut socket)["type"], "session.update");
        socket
            .send(Message::text(r#"{"type":"session.updated","session":{}}"#))
            .unwrap();
        for id in ["img_1", "img_2"] {
            let event = read(&mut socket);
            assert_eq!(event["type"], "conversation.item.create");
            assert_eq!(event["item"]["id"], id);
            let content = &event["item"]["content"][0];
            assert_eq!(content["detail"], "low");
            let jpeg = STANDARD
                .decode(
                    content["image_url"]
                        .as_str()
                        .unwrap()
                        .strip_prefix("data:image/jpeg;base64,")
                        .unwrap(),
                )
                .unwrap();
            let pixels =
                image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
            assert_eq!((pixels.width(), pixels.height()), (768, 384));
        }
        let previous = read(&mut socket);
        assert_eq!(
            previous,
            json!({"type":"conversation.item.delete", "item_id":"img_1"})
        );
        sent.send(()).unwrap();
    });
    let opened = Arc::new(AtomicUsize::new(0));
    let mut setup = Setup::default();
    setup.services.talk_ai.cloud_url = Box::leak(address.clone().into_boxed_str());
    setup.services.talk_ai.screen = {
        let opened = Arc::clone(&opened);
        Arc::new(move |source, _| {
            assert_eq!(source, "monitor");
            opened.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Monitor))
        })
    };
    let ui = crate::enabled(setup);
    ui.ready();
    ui.ok(
        "/set/data/talk_ai_auth_key",
        Some(json!("test-loopback-key")),
    );
    ui.ok("/set/data/talk_ai_screen_long_edge", Some(json!(768)));
    ui.ok("/set/data/talk_ai_screen_detail", Some(json!("low")));
    ui.ok("/set/data/talk_ai_screen_interval_ms", Some(json!(250)));
    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "openai", "destination": address, "indicator_visible": true, "consent": {"audio": true}
        })),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.ok("/get/data/talk_ai_status", None)["phase"] != "ready" {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    let mut share = json!({
        "session_id": started["session_id"],
        "destination": address,
        "source": "monitor",
        "indicator_visible": true
    });
    assert_eq!(
        ui.request("/set/enable/talk_ai_screen", Some(share.clone()))["result"]["error_code"],
        "talk_consent_required"
    );
    share["consent"] = json!({"screen": true});
    share["indicator_visible"] = json!(false);
    assert_eq!(
        ui.request("/set/enable/talk_ai_screen", Some(share.clone()))["result"]["error_code"],
        "talk_indicator_required"
    );
    assert_eq!(opened.load(Ordering::SeqCst), 0);
    share["indicator_visible"] = json!(true);
    ui.ok("/set/enable/talk_ai_screen", Some(share));
    latest.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    ui.ok("/set/disable/talk_ai", None);
    server.join().unwrap();
    ui.stop();
}

/// The user's own server sees the screen only once the user says its model takes images (#388):
/// until then the catalog says "voice only" and a share is refused. Saying so ends the conversation
/// in progress, as the other settings a conversation starts with do. The next conversation sends
/// the JPEG as OpenAI Realtime's `input_image`, which vLLM-Omni passes on to the model, without the
/// detail that only OpenAI reads.
#[test]
fn the_local_server_sees_the_screen_once_the_user_says_its_model_takes_images() {
    use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};
    use serde_json::Value;
    use std::{
        net::TcpListener,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    };
    use tungstenite::Message;

    struct Monitor;
    impl ScreenReader for Monitor {
        fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
            Ok(Some(BgrImage::filled(640, 360, 87)))
        }
    }

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let (sent, picture) = mpsc::channel();
    let server = thread::spawn(move || {
        let read = |socket: &mut tungstenite::WebSocket<_>| {
            let message = socket.read().unwrap();
            serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap()
        };
        // Two conversations: the first ends when the user turns the screen on for the server.
        for conversation in 0..2 {
            let stream = listen.accept().unwrap().0;
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            socket
                .send(Message::text(r#"{"type":"session.created","session":{}}"#))
                .unwrap();
            assert_eq!(read(&mut socket)["type"], "session.update");
            socket
                .send(Message::text(r#"{"type":"session.updated","session":{}}"#))
                .unwrap();
            if conversation == 1 {
                let event = read(&mut socket);
                assert_eq!(event["type"], "conversation.item.create");
                sent.send(event["item"]["content"][0].clone()).unwrap();
            }
            while let Ok(message) = socket.read() {
                if message.is_close() {
                    break;
                }
            }
        }
    });

    let mut setup = Setup::default();
    setup.services.talk_ai.screen = Arc::new(|_, _| Ok(Box::new(Monitor)));
    let ui = crate::enabled(setup);
    ui.ready();
    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    assert_eq!(ui.ok("/get/data/talk_ai_local_vision", None), false);
    assert_eq!(ui.ok("/get/data/talk_ai_catalog", None)[1]["vision"], false);
    let start = || {
        let started = ui.ok(
            "/set/enable/talk_ai",
            Some(json!({
                "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": {"audio": true}
            })),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.ok("/get/data/talk_ai_status", None)["phase"] != "ready" {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        json!({
            "session_id": started["session_id"], "destination": address, "source": "monitor",
            "consent": {"screen": true}, "indicator_visible": true
        })
    };

    let share = start();
    assert_eq!(
        ui.request("/set/enable/talk_ai_screen", Some(share))["result"]["error_code"],
        "talk_vision_unavailable"
    );
    assert_eq!(ui.ok("/set/enable/talk_ai_local_vision", None), true);
    assert_eq!(
        ui.ok("/get/data/talk_ai_status", None)["phase"],
        "idle",
        "the conversation started without the screen ends"
    );
    assert_eq!(ui.ok("/get/data/talk_ai_catalog", None)[1]["vision"], true);

    let share = start();
    ui.ok("/set/enable/talk_ai_screen", Some(share));
    let content = picture.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(content["type"], "input_image");
    assert!(
        content["image_url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,")
    );
    assert_eq!(content.get("detail"), None, "only OpenAI reads the detail");
    ui.ok("/set/disable/talk_ai", None);
    assert_eq!(ui.ok("/set/disable/talk_ai_local_vision", None), false);
    assert_eq!(ui.ok("/get/data/talk_ai_catalog", None)[1]["vision"], false);
    server.join().unwrap();
    ui.stop();
}

/// The status says when the answer goes into the virtual microphone, where others hear it, so every
/// window can say so on its band (#1498, #1499).
#[test]
fn the_status_says_when_the_answer_goes_into_the_virtual_microphone() {
    use astarot_transcription::capture::Source;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    use serde_json::Value;
    use std::{
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    use tungstenite::Message;

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket
            .send(Message::text(r#"{"type":"session.created","session":{}}"#))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(socket.read().unwrap().to_text().unwrap()).unwrap()["type"],
            "session.update"
        );
        socket
            .send(Message::text(r#"{"type":"session.updated","session":{}}"#))
            .unwrap();
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
        }
    });

    let fake_capture = FakeCapture::new();
    fake_capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
    fake_capture.set_default(Source::Mic, Some("talk-mic"));
    let mut setup = Setup::default();
    setup.services.transcription.capture = fake_capture.factory();
    setup.services.voice = FakeVoice::new().platform();
    let ui = crate::enabled(setup);
    ui.ready();
    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({
            "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": {"audio": true}
        })),
    );
    assert_eq!(started["share_output"], false);
    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.ok("/get/data/talk_ai_status", None)["phase"] != "ready" {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    let audio = ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({
            "session_id": started["session_id"], "indicator_visible": true,
            "output": "astarot.managed.tts", "share_output": true
        })),
    );
    assert_eq!(audio["share_output"], true);
    assert_eq!(audio["provider_name"], "vLLM-Omni");
    let stopped = ui.ok("/set/disable/talk_ai", None);
    assert_eq!(stopped["share_output"], false);
    assert_eq!(stopped["provider_id"], json!(null));
    server.join().unwrap();
    ui.stop();
}

/// RR-16 (#1999): the voice is sent once the microphone's first block comes, which is after
/// `/set/enable/talk_ai_audio` has answered. The core says so then (`/run/talk_ai_status`), once,
/// so no window waits for its next read of the status to show it.
#[test]
fn the_status_is_sent_once_the_voice_starts_to_go_out() {
    use astarot_transcription::capture::Source;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    let (address, answer, server) = answering_server();
    let fake_capture = FakeCapture::new();
    fake_capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
    fake_capture.set_default(Source::Mic, Some("talk-mic"));
    // The microphone opens and gives nothing until the test lets it.
    fake_capture.stall(Source::Mic, true);
    let fake_voice = FakeVoice::new();
    let mut setup = Setup::default();
    setup.services.transcription.capture = fake_capture.factory();
    setup.services.voice = fake_voice.platform();
    let (ui, session_id) = open_conversation(setup, &address);
    let answered = ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({ "session_id": session_id, "indicator_visible": true })),
    );
    assert_eq!(answered["sending_audio"], false, "nothing came from the microphone yet");
    let deadline = Instant::now() + Duration::from_secs(5);
    while fake_capture.running(Source::Mic) == 0 {
        assert!(Instant::now() < deadline, "the conversation opens the microphone");
        thread::sleep(Duration::from_millis(10));
    }
    let sending = |line: &serde_json::Value| line["endpoint"] == "/run/talk_ai_status" && line["result"]["sending_audio"] == true;
    let from = ui.lines().len();
    assert!(ui.on(0, "/run/talk_ai_status").iter().all(|line| !sending(line)), "nothing was sent yet");

    answer.send("greeting").unwrap();
    common::net::eventually("the answer plays before the first microphone block", || {
        fake_voice.played().iter().any(|output| !output.bytes.is_empty())
    });
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["sending_audio"], false);
    ui.ok("/set/data/talk_ai_interrupt", Some(json!({ "session_id": session_id })));
    fake_capture.stall(Source::Mic, false);
    let told = ui.wait_from(from, "status that says the voice is sent", sending);
    assert_eq!(told["result"]["session_id"], session_id);
    assert_eq!(told["result"]["phase"], "ready");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["sending_audio"], true);

    // Two answers play, the second sent once the first has played: the playback loop has turned
    // again before it plays the second, and says nothing more. What it says comes before the
    // answer to the next request.
    let played = || fake_voice.played().iter().map(|output| output.bytes.len()).sum::<usize>();
    for item in ["first", "second"] {
        let before = played();
        answer.send(item).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while played() == before {
            assert!(Instant::now() < deadline, "the {item} answer plays");
            thread::sleep(Duration::from_millis(10));
        }
    }
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["sending_audio"], true);
    let said = || ui.on(from, "/run/talk_ai_status").iter().filter(|line| sending(line)).count();
    assert_eq!(said(), 1, "said once");

    // The stop takes the state's lock that the notice is sent under: none comes after its answer.
    let stopped = ui.ok("/set/disable/talk_ai", None);
    assert_eq!(stopped["sending_audio"], false);
    assert_eq!(said(), 1, "nothing more after the stop");
    drop(answer);
    server.join().unwrap();
    ui.stop();
}

/// Into the virtual microphone, Talk AI's answer follows the voice's Mute, as speech does; Stop
/// speech is for text to speech only (#1499, decided on 2026-11-29 in PR #1497 ★5).
#[test]
fn the_answer_into_the_virtual_microphone_goes_quiet_while_the_voice_is_muted() {
    use astarot_transcription::capture::Source;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    const VIRTUAL: &str = "astarot.managed.tts";
    let (address, answer, server) = answering_server();
    let fake_capture = FakeCapture::new();
    fake_capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
    fake_capture.set_default(Source::Mic, Some("talk-mic"));
    let fake_voice = FakeVoice::new();
    let mut setup = Setup::default();
    setup.services.transcription.capture = fake_capture.factory();
    setup.services.voice = fake_voice.platform();
    let (ui, session_id) = open_conversation(setup, &address);
    ui.ok("/run/mute_voice", None);
    // #977: the AI's avatar is on, and must not go on thinking over an answer that is muted.
    ui.ok("/set/enable/talk_ai_avatar_overlay", None);
    let avatar = ui.lines().len();
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({
            "session_id": session_id, "indicator_visible": true, "output": VIRTUAL, "share_output": true
        })),
    );
    let played = || fake_voice.played().iter().filter(|output| output.device == VIRTUAL).map(|output| output.bytes.len()).sum::<usize>();
    answer.send("muted").unwrap();
    thread::sleep(Duration::from_millis(400));
    assert_eq!(played(), 0, "nothing reaches the virtual microphone while muted");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "ready", "the conversation goes on");
    let thought = ui.wait_from(avatar, "the avatar thinking", |line| line["endpoint"] == "/run/talk_ai_avatar" && line["result"]["state"] == "thinking");
    let after = ui.lines().iter().position(|line| *line == thought).unwrap();
    ui.wait_from(after, "the avatar listening after the muted answer", |line| {
        line["endpoint"] == "/run/talk_ai_avatar" && line["result"]["state"] == "listening"
    });
    // Unmuted (once the route has confirmed the mute), the next answer is heard.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let route = ui.ok("/get/data/voice_route", None);
        if route["phase"] == "muted" {
            break;
        }
        assert!(Instant::now() < deadline, "the mute is confirmed");
        thread::sleep(Duration::from_millis(10));
    }
    ui.ok("/run/resume_voice", None);
    // A resume keeps the speech bus closed until the route confirms it (voice_route.rs), and an
    // answer that comes before then goes quiet as a muted one: the next answer waits for it.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let route = ui.ok("/get/data/voice_route", None);
        if route["phase"] == "open" {
            break;
        }
        assert!(Instant::now() < deadline, "the resume is confirmed");
        thread::sleep(Duration::from_millis(10));
    }
    answer.send("heard").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while played() == 0 {
        assert!(Instant::now() < deadline, "the answer plays after the voice is unmuted");
        thread::sleep(Duration::from_millis(10));
    }
    ui.ok("/set/disable/talk_ai", None);
    drop(answer);
    server.join().unwrap();
    ui.stop();
}

/// Gemini Live in the catalog (#1504): a key of its own, a model the user names, and the voice and
/// instructions passed into its setup; the status names it, and the user ends no turn by hand.
#[test]
fn gemini_live_needs_its_own_key_and_a_model_and_takes_the_voice_and_instructions() {
    use serde_json::Value;
    use std::{
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    use tungstenite::Message;
    use tungstenite::handshake::server::{Request, Response};

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/live", listen.local_addr().unwrap());
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        #[allow(clippy::result_large_err)]
        let check = |request: &Request, response: Response| {
            assert_eq!(request.headers()["x-goog-api-key"], "test-gemini-key");
            Ok(response)
        };
        let mut socket = tungstenite::accept_hdr(stream, check).unwrap();
        let setup: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(setup["setup"]["model"], "models/test-live-model");
        assert_eq!(setup["setup"]["systemInstruction"]["parts"][0]["text"], "Answer briefly.\nIn Japanese.");
        assert_eq!(setup["setup"]["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"], "TestVoice");
        socket.send(Message::text(r#"{"setupComplete":{}}"#)).unwrap();
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
        }
    });

    let mut setup = Setup::default();
    setup.services.talk_ai.gemini_url = Box::leak(address.clone().into_boxed_str());
    let ui = crate::enabled(setup);
    ui.ready();
    let catalog = ui.ok("/get/data/talk_ai_catalog", None);
    let gemini = catalog.as_array().unwrap().iter().find(|item| item["id"] == "gemini").unwrap().clone();
    assert_eq!((gemini["name"].clone(), gemini["cloud"].clone(), gemini["vision"].clone()), (json!("Gemini Live"), json!(true), json!(true)));
    assert_eq!((gemini["destination"].clone(), gemini["direct_client"].clone(), gemini["model"].clone()), (json!(address), json!(true), json!("")));

    // Its own key: the OpenAI key does not open it, and the Gemini key does not show as OpenAI's.
    ui.ok("/set/data/talk_ai_provider", Some(json!("gemini")));
    ui.ok("/set/data/talk_ai_auth_key", Some(json!("test-openai-key")));
    let consent = json!({ "provider": "gemini", "destination": address, "indicator_visible": true, "consent": { "audio": true } });
    assert_eq!(ui.request("/set/enable/talk_ai", Some(consent.clone()))["result"]["error_code"], "talk_model_required");
    for model in ["models/", "bad model", "a/b"] {
        assert_eq!(ui.request("/set/data/talk_ai_gemini_model", Some(json!(model)))["result"]["error_code"], "talk_settings_invalid", "{model}");
    }
    ui.ok("/set/data/talk_ai_gemini_model", Some(json!("test-live-model")));
    assert_eq!(ui.request("/set/enable/talk_ai", Some(consent.clone()))["result"]["error_code"], "talk_key_required");
    assert_eq!(ui.ok("/set/data/talk_ai_gemini_auth_key", Some(json!("test-gemini-key"))), json!({ "configured": true, "stored": true }));
    assert_eq!(ui.ok("/get/data/talk_ai_gemini_auth_key", None)["configured"], true);
    assert_eq!(ui.request("/set/data/talk_ai_instructions", Some(json!("bell\u{7}")))["result"]["error_code"], "talk_settings_invalid");
    ui.ok("/set/data/talk_ai_instructions", Some(json!("Answer briefly.\nIn Japanese.")));
    ui.ok("/set/data/talk_ai_voice", Some(json!("TestVoice")));

    let started = ui.ok("/set/enable/talk_ai", Some(consent));
    assert_eq!((started["provider_id"].clone(), started["manual_turns"].clone()), (json!("gemini"), json!(false)));
    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.ok("/get/data/talk_ai_status", None)["phase"] != "ready" {
        assert!(Instant::now() < deadline, "Gemini Live answers the setup");
        thread::sleep(Duration::from_millis(10));
    }
    // The screen's consent names the address the conversation went to.
    let share = json!({ "session_id": started["session_id"], "destination": "wss://api.openai.com/v1/realtime", "source": "monitor",
        "consent": { "screen": true }, "indicator_visible": true });
    assert_eq!(ui.request("/set/enable/talk_ai_screen", Some(share))["result"]["error_code"], "talk_consent_required");
    ui.ok("/set/disable/talk_ai", None);
    server.join().unwrap();

    // Another partner starts with its own voice; the instructions stay.
    ui.ok("/set/data/talk_ai_provider", Some(json!("openai")));
    assert_eq!(ui.ok("/get/data/talk_ai_voice", None), json!(""));
    assert_eq!(ui.ok("/get/data/talk_ai_instructions", None), json!("Answer briefly.\nIn Japanese."));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.kept_key("TALK_AI", "gemini"), "test-gemini-key");
    assert_eq!(ui.kept_key("TALK_AI", "openai"), "test-openai-key");
    ui.stop();
}

/// "Check connection" on the local card (#1524): the saved address is opened and closed only when
/// the user asks, nothing of a conversation is sent, and the answer says whether the server
/// answered and why not. While a conversation is open, nothing is checked.
#[test]
fn the_local_server_is_checked_only_on_request_and_says_why_it_did_not_answer() {
    use std::{net::TcpListener, thread, time::Duration};
    use tungstenite::Message;

    let ui = crate::enabled(Setup::default());
    ui.ready();
    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    listen.set_nonblocking(true).unwrap();
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    // Saving the address and reading the catalog connect to nothing.
    ui.ok("/get/data/talk_ai_catalog", None);
    thread::sleep(Duration::from_millis(100));
    assert!(listen.accept().is_err(), "nothing connects before the user asks");
    listen.set_nonblocking(false).unwrap();

    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        // The check's first and only word is its close.
        let message = socket.read().unwrap();
        assert!(matches!(message, Message::Close(_)), "{message:?}");
        listen
    });
    let answered = ui.ok("/run/check_talk_ai_local_server", None);
    assert_eq!(answered, json!({ "destination": address, "answered": true, "error": null }));
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle", "no conversation started");
    drop(server.join().unwrap());

    // Nothing listens there any more: the server is not running.
    let silent = ui.ok("/run/check_talk_ai_local_server", None);
    assert_eq!(silent, json!({ "destination": address, "answered": false, "error": "talk_unreachable" }));

    // While a conversation is open, no check runs beside it.
    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let (connected, reached) = std::sync::mpsc::channel();
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        let _ = connected.send(());
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        // The conversation may end before its handshake does.
        let Ok(mut socket) = tungstenite::accept(stream) else { return };
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
        }
    });
    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    ui.ok(
        "/set/enable/talk_ai",
        Some(json!({ "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": { "audio": true } })),
    );
    // Wait until the conversation reaches the server. On a busy machine it can otherwise be ended
    // before it connects, and the server above would wait for it forever.
    reached.recv_timeout(Duration::from_secs(20)).expect("the conversation reaches the server");
    assert_eq!(
        ui.request("/run/check_talk_ai_local_server", None)["result"]["error_code"],
        "talk_already_running"
    );
    ui.ok("/set/disable/talk_ai", None);
    server.join().unwrap();
    ui.stop();
}

#[test]
fn screen_picker_cancellation_source_loss_and_stop_end_the_conversation() {
    use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};
    use std::{sync::Arc, thread, time::{Duration, Instant}};

    use std::sync::{atomic::{AtomicBool, Ordering}, mpsc};
    struct Source {
        empty: mpsc::Sender<()>,
        destroyed: Arc<AtomicBool>,
    }
    impl ScreenReader for Source {
        fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
            if self.destroyed.load(Ordering::Acquire) {
                return Err("talk_window_unavailable");
            }
            let _ = self.empty.send(());
            Ok(None)
        }
    }
    let (empty, reads) = mpsc::channel();
    let destroyed = Arc::new(AtomicBool::new(false));
    let window = Arc::clone(&destroyed);
    let mut setup = Setup::default();
    setup.services.talk_ai.screen = Arc::new(move |source, _| match source {
        "monitor" => Err(astarot_core::errors::UiErrorCode::TalkScreenCancelled.as_str()),
        "window" => Ok(Box::new(Source { empty: empty.clone(), destroyed: Arc::clone(&window) })),
        "vr" => Ok(Box::new(Source { empty: empty.clone(), destroyed: Arc::default() })),
        _ => panic!("unexpected source"),
    });
    let ui = crate::enabled(setup);
    ui.ready();
    ui.ok("/set/data/talk_ai_screen_interval_ms", Some(json!(250)));
    ui.ok("/set/enable/talk_ai_local_vision", None);
    for (source, error) in [("monitor", "talk_screen_cancelled"), ("window", "talk_window_unavailable"), ("vr", "")] {
        let (id, server) = connect_local(&ui);
        let destination = ui.ok("/get/data/talk_ai_local_url", None);
        let mut request = json!({"session_id":id, "destination":destination, "source":source, "indicator_visible":true});
        assert_eq!(common::error_code(&ui.request("/set/enable/talk_ai_screen", Some(request.clone()))), "talk_consent_required");
        request["consent"] = json!({"screen":true});
        ui.ok("/set/enable/talk_ai_screen", Some(request));
        if source == "window" {
            // A second read proves the worker retried after an empty frame.
            for _ in 0..2 {
                reads.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            let status = ui.ok("/get/data/talk_ai_status", None);
            assert_eq!(status["phase"], "ready");
            assert_eq!(status["screen_source"], "window");
            assert_eq!(status["sending_screen"], false);
            destroyed.store(true, Ordering::Release);
        }
        if error.is_empty() {
            let stop = |session| ui.ok("/set/disable/talk_ai_screen", Some(json!({"session_id":session})));
            assert_eq!(stop(json!(0))["phase"], "ready");
            assert_eq!(stop(id)["phase"], "idle");
        } else {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let status = ui.ok("/get/data/talk_ai_status", None);
                if status["phase"] == "failed" {
                    assert_eq!(status["error"], error);
                    assert_eq!(status["sending_screen"], false);
                    assert_eq!(status["sending_audio"], false);
                    assert!(status["screen_source"].is_null());
                    break;
                }
                assert!(Instant::now() < deadline, "{status}");
                thread::sleep(Duration::from_millis(10));
            }
        }
        server.join().unwrap();
    }
    ui.stop();
}

/// A conversation with a local stand-in service (vLLM-Omni) that is ready for its voice, on a core
/// started with `setup`. The service's thread ends with the conversation.
fn ready_conversation(setup: Setup) -> (Ui, serde_json::Value, std::thread::JoinHandle<()>) {
    let ui = crate::enabled(setup);
    ui.ready();
    let (id, server) = connect_local(&ui);
    (ui, id, server)
}

fn connect_local(ui: &Ui) -> (serde_json::Value, std::thread::JoinHandle<()>) {
    use serde_json::Value;
    use std::{net::TcpListener, thread, time::Duration};
    use tungstenite::Message;

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket.send(Message::text(r#"{"type":"session.created","session":{}}"#)).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(socket.read().unwrap().to_text().unwrap()).unwrap()["type"],
            "session.update"
        );
        socket.send(Message::text(r#"{"type":"session.updated","session":{}}"#)).unwrap();
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
        }
    });
    (connect_to(ui, &address), server)
}

/// Opens a conversation with the local server at `address` and waits until it is ready: the window
/// and the conversation's id.
fn open_conversation(setup: Setup, address: &str) -> (Ui, serde_json::Value) {
    let ui = crate::enabled(setup);
    ui.ready();
    let id = connect_to(&ui, address);
    (ui, id)
}

fn connect_to(ui: &Ui, address: &str) -> serde_json::Value {
    use std::{thread, time::{Duration, Instant}};

    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    let started = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({ "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": {"audio": true} })),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while ui.ok("/get/data/talk_ai_status", None)["phase"] != "ready" {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    started["session_id"].clone()
}

/// A local talk AI server that answers each name sent into the channel with one answer of 4 bytes
/// of audio. It ends when the channel is dropped or the conversation closes.
fn answering_server() -> (String, std::sync::mpsc::Sender<&'static str>, std::thread::JoinHandle<()>) {
    use serde_json::Value;
    use std::{net::TcpListener, sync::mpsc, thread, time::Duration};
    use tungstenite::Message;

    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let (answer, answers) = mpsc::channel::<&'static str>();
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket
            .send(Message::text(r#"{"type":"session.created","session":{}}"#))
            .unwrap();
        let mut updated = false;
        loop {
            match socket.read() {
                Ok(message) if message.is_close() => break,
                Ok(message) => {
                    let event: Value = serde_json::from_str(message.to_text().unwrap_or("{}")).unwrap_or_default();
                    if !updated && event["type"] == "session.update" {
                        updated = true;
                        socket
                            .send(Message::text(r#"{"type":"session.updated","session":{}}"#))
                            .unwrap();
                    }
                }
                Err(tungstenite::Error::Io(error)) if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
            match answers.try_recv() {
                Ok(item) => {
                    socket.send(Message::text(format!(r#"{{"type":"response.created","response":{{"id":"r-{item}"}}}}"#))).unwrap();
                    socket
                        .send(Message::text(format!(r#"{{"type":"response.output_audio.delta","response_id":"r-{item}","item_id":"{item}","delta":"AQACAA=="}}"#)))
                        .unwrap();
                    socket.send(Message::text(format!(r#"{{"type":"response.done","response":{{"id":"r-{item}","status":"completed"}}}}"#))).unwrap();
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    });

    (address, answer, server)
}

/// Where the microphone comes from in [`the_microphone_is_checked_against_the_answer_s_output_on_every_path`].
enum Mic {
    /// The Device page follows the system's default microphone, this one.
    FollowedDefault(&'static str),
    /// The Device page has this microphone chosen, while the system's default is another.
    Chosen(&'static str),
    /// The Device page lists nothing: the system's default endpoint, this one.
    DefaultEndpoint(&'static str),
}

/// The microphone is held to where the answer goes on every path that picks it (#1402): the Device
/// page's chosen microphone, the default it follows and the system's default endpoint. A microphone
/// that records the virtual cable the answer is shared into is refused before anything is opened or
/// stopped, as the captions refuse it (`realtime_endpoint_feedback`). The Steam Streaming
/// Microphone stays a microphone while the answer plays elsewhere (#1399).
#[test]
fn the_microphone_is_checked_against_the_answer_s_output_on_every_path() {
    use astarot_transcription::capture::Source;
    use common::fake_audio::{FakeAudio, windows};
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};

    const STEAM_MIC: &str = "Microphone (Steam Streaming Microphone)";
    const STEAM_SPEAKERS: &str = "Speakers (Steam Streaming Microphone)";
    const REAL_MIC: &str = "Microphone (Realtek(R) Audio)";
    let identity = |name: &str| astarot_audio_routing::naming::output_identity("Windows WASAPI", name);
    let cases: Vec<(Mic, Option<String>, Option<&str>)> = vec![
        // The Steam cable pair, through each path, by name and by the saved output identity.
        (Mic::FollowedDefault(STEAM_MIC), Some(STEAM_SPEAKERS.into()), Some("talk_microphone_feedback")),
        (Mic::FollowedDefault(STEAM_MIC), Some(identity(STEAM_SPEAKERS)), Some("talk_microphone_feedback")),
        (Mic::Chosen(STEAM_MIC), Some(STEAM_SPEAKERS.into()), Some("talk_microphone_feedback")),
        // The name MME cuts at 31 characters.
        (Mic::Chosen("Microphone (Steam Streaming Mic"), Some(identity(STEAM_SPEAKERS)), Some("talk_microphone_feedback")),
        (Mic::DefaultEndpoint(STEAM_MIC), Some(STEAM_SPEAKERS.into()), Some("talk_microphone_feedback")),
        // The other cables the naming rules classify.
        (Mic::Chosen("CABLE Output (VB-Audio Virtual Cable)"), Some("CABLE Input (VB-Audio Virtual Cable)".into()), Some("talk_microphone_feedback")),
        (
            Mic::DefaultEndpoint("VoiceMeeter Output (VB-Audio VoiceMeeter VAIO)"),
            Some(identity("VoiceMeeter Input (VB-Audio VoiceMeeter VAIO)")),
            Some("talk_microphone_feedback"),
        ),
        // Linux: the app's own virtual microphone, which the managed TTS input feeds.
        (Mic::DefaultEndpoint("astarot.managed.source"), Some("astarot.managed.tts".into()), Some("talk_microphone_feedback")),
        // Taken: the headset's microphone while the answer plays on the user's own output, a real
        // microphone while the answer goes into the cable, and another cable.
        (Mic::FollowedDefault(STEAM_MIC), None, None),
        (Mic::DefaultEndpoint(STEAM_MIC), None, None),
        (Mic::FollowedDefault(REAL_MIC), Some(STEAM_SPEAKERS.into()), None),
        (Mic::Chosen("CABLE Output (VB-Audio Virtual Cable)"), Some(STEAM_SPEAKERS.into()), None),
    ];
    for (mic, output, refusal) in cases {
        let fake_capture = FakeCapture::new();
        let mut setup = Setup::default();
        let opened = match mic {
            Mic::FollowedDefault(name) | Mic::Chosen(name) => {
                let chosen = matches!(mic, Mic::Chosen(_));
                let mics = [(name, "{mic}"), ("Headset Mic (USB Audio)", "{other}")];
                let lists = windows(&mics, Some(if chosen { "{other}" } else { "{mic}" }), &[("Speakers", "{s}")], Some("{s}"));
                setup.services.audio = FakeAudio::with(lists).platform();
                if chosen {
                    setup.saved = Some(json!({
                        "AUTO_MIC_SELECT": false,
                        "SELECTED_MIC_HOST": "Windows WASAPI",
                        "SELECTED_MIC_DEVICE": name,
                        "SELECTED_MIC_DEVICE_ID": "mic:Windows WASAPI:{mic}",
                    }));
                }
                "{mic}"
            }
            Mic::DefaultEndpoint(name) => {
                fake_capture.add_endpoint(Source::Mic, name, "Microphone");
                fake_capture.set_default(Source::Mic, Some(name));
                name
            }
        };
        let what = format!("{opened} into {output:?}");
        setup.services.transcription.capture = fake_capture.factory();
        setup.services.voice = FakeVoice::new().platform();
        let (ui, session_id, server) = ready_conversation(setup);
        let mut request = json!({ "session_id": session_id, "indicator_visible": true, "output": output });
        if output.is_some() {
            request["share_output"] = json!(true);
        }
        let mark = ui.lines().len();
        let answer = ui.request("/set/enable/talk_ai_audio", Some(request));
        // The recognition gives the microphone up only once the microphone is taken.
        let recognition_stopped = !ui.on(mark, "/set/disable/transcription_send").is_empty();
        match refusal {
            Some(code) => {
                assert_eq!((answer["status"].clone(), answer["result"]["error_code"].clone()), (json!(400), json!(code)), "{what}");
                assert!(fake_capture.opened().is_empty(), "nothing is recorded: {what}");
                assert!(!recognition_stopped, "the recognition is not stopped: {what}");
                assert_eq!(ui.ok("/get/data/talk_ai_status", None)["sending_audio"], false, "{what}");
            }
            None => {
                assert_eq!(answer["status"], 200, "{what}: {answer}");
                assert!(recognition_stopped, "the recognition gives the microphone up: {what}");
                let deadline = std::time::Instant::now() + common::TIMEOUT;
                while fake_capture.opened().is_empty() {
                    assert!(std::time::Instant::now() < deadline, "the microphone opens: {what}");
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert_eq!(fake_capture.opened(), [(Source::Mic, opened.to_string())], "{what}");
            }
        }
        ui.ok("/set/disable/talk_ai", None);
        server.join().unwrap();
        ui.stop();
    }
}

#[test]
fn the_avatar_hears_the_state_the_emotion_and_the_tone_only_while_it_is_on() {
    // #977: what the AI's avatar shows comes on /run/talk_ai_avatar, from the conversation's events
    // and the audio played, and nothing comes while the avatar is off.
    use astarot_transcription::capture::Source;
    use base64::Engine;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    use serde_json::Value;
    use std::{net::TcpListener, sync::mpsc, thread, time::Duration};
    use tungstenite::Message;

    // 80 ms of a 200 Hz tone at 24 kHz, as the service sends an answer's audio.
    let pcm: Vec<u8> = (0..1920)
        .flat_map(|n| ((0.3 * (2.0 * std::f32::consts::PI * 200.0 * n as f32 / 24_000.0).sin() * 32767.0) as i16).to_le_bytes())
        .collect();
    let audio = base64::engine::general_purpose::STANDARD.encode(&pcm);
    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    let (go, answer) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let stream = listen.accept().unwrap().0;
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        socket.send(Message::text(r#"{"type":"session.created","session":{}}"#)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(socket.read().unwrap().to_text().unwrap()).unwrap()["type"], "session.update");
        socket.send(Message::text(r#"{"type":"session.updated","session":{}}"#)).unwrap();
        // The answer comes once the user's audio is sent (an answer before it is not played) and
        // the test has turned the avatar on.
        while serde_json::from_str::<Value>(socket.read().unwrap().to_text().unwrap()).unwrap()["type"] != "input_audio_buffer.append" {}
        answer.recv().unwrap();
        socket.send(Message::text(r#"{"type":"response.created","response":{"id":"r1"}}"#)).unwrap();
        socket.send(Message::text(r#"{"type":"response.output_audio_transcript.delta","item_id":"answer","delta":"やったね😆"}"#)).unwrap();
        socket.send(Message::text(json!({ "type": "response.output_audio.delta", "response_id": "r1", "item_id": "answer", "delta": audio }).to_string())).unwrap();
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
        }
    });

    let fake_capture = FakeCapture::new();
    fake_capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
    fake_capture.set_default(Source::Mic, Some("talk-mic"));
    let fake_voice = FakeVoice::new();
    let mut setup = Setup::default();
    setup.services.transcription.capture = fake_capture.factory();
    setup.services.voice = fake_voice.platform();
    let ui = crate::enabled(setup);
    ui.ready();
    // The avatar's settings: off by default, and kept as they are checked.
    assert_eq!(ui.ok("/get/data/talk_ai_avatar_overlay", None), false);
    assert_eq!(ui.ok("/get/data/talk_ai_avatar_model", None), "");
    assert_eq!(ui.ok("/get/data/talk_ai_avatar_corner", None), "bottom_right");
    assert_eq!(ui.ok("/get/data/talk_ai_avatar_size", None), 40);
    for (endpoint, value) in [
        ("/set/data/talk_ai_avatar_model", json!("model.vrm/")),
        ("/set/data/talk_ai_avatar_model", json!("//server/share/model.vrm")),
        ("/set/data/talk_ai_avatar_model", json!("C:\\Avatars\\model.glb")),
        ("/set/data/talk_ai_avatar_model", json!("a\nb.vrm")),
        ("/set/data/talk_ai_avatar_corner", json!("top")),
        ("/set/data/talk_ai_avatar_size", json!(81)),
    ] {
        let refused = ui.request(endpoint, Some(value));
        assert_eq!(common::error_code(&refused), "VALIDATION_CONFIG_VALUE_INVALID", "{endpoint}");
    }
    for path in ["partner.vrm", "/tmp/.vrm", "Z:\\partner.VRM"] {
        assert_eq!(ui.ok("/set/data/talk_ai_avatar_model", Some(json!(path))), path);
    }
    assert_eq!(ui.ok("/set/data/talk_ai_avatar_model", Some(json!("C:\\Avatars\\モデル.VRM"))), "C:\\Avatars\\モデル.VRM");
    assert_eq!(ui.ok("/set/data/talk_ai_avatar_corner", Some(json!("bottom_left"))), "bottom_left");
    assert_eq!(ui.ok("/set/data/talk_ai_avatar_size", Some(json!(60))), 60);

    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    let started = ui.ok("/set/enable/talk_ai", Some(json!({ "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": {"audio": true} })));
    let session_id = started["session_id"].clone();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while ui.ok("/get/data/talk_ai_status", None)["phase"] != "ready" {
        assert!(std::time::Instant::now() < deadline, "the conversation is not ready");
        thread::sleep(Duration::from_millis(10));
    }
    ui.ok("/set/enable/talk_ai_audio", Some(json!({ "session_id": session_id, "indicator_visible": true })));
    ui.wait_from(0, "sending audio", |line| {
        line["endpoint"] == "/run/talk_ai_status" && line["result"]["sending_audio"] == true
    });
    ui.ok("/set/data/talk_ai_end_turn", Some(json!({ "session_id": session_id })));
    assert!(ui.on(0, "/run/talk_ai_avatar").is_empty(), "nothing while the avatar is off");

    // Turning it on does not end the conversation.
    let on = ui.send("/set/enable/talk_ai_avatar_overlay", None);
    ui.wait_endpoint(on, "/set/enable/talk_ai_avatar_overlay");
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "ready");
    let thinking = ui.wait_from(on, "thinking", |line| line["endpoint"] == "/run/talk_ai_avatar" && line["result"]["state"] == "thinking");
    assert_eq!(thinking["result"]["session_id"], session_id);
    assert!(thinking["result"]["tone"].is_null());
    go.send(()).unwrap();
    let felt = ui.wait_from(on, "the emotion", |line| line["endpoint"] == "/run/talk_ai_avatar" && line["result"]["emotion"] == "happy");
    assert_eq!(felt["result"]["emotion_weight"], 1.0);
    let spoken = ui.wait_from(on, "the tone", |line| line["endpoint"] == "/run/talk_ai_avatar" && !line["result"]["tone"].is_null());
    let tone = &spoken["result"]["tone"];
    assert_eq!((spoken["result"]["state"].as_str(), tone["frame_ms"].as_u64()), (Some("speaking"), Some(40)));
    assert_eq!(tone["level"].as_array().unwrap().len(), 2);
    for pitch in tone["pitch"].as_array().unwrap() {
        assert!((pitch.as_f64().unwrap() - 200.0).abs() < 10.0, "{tone}");
    }
    // The notices carry no words of the conversation.
    assert!(!spoken.to_string().contains("やったね"));
    // After a pause in the audio the avatar listens again.
    ui.wait_from(on, "listening again", |line| {
        line["endpoint"] == "/run/talk_ai_avatar" && line["result"]["state"] == "listening" && line["result"]["emotion"] == "happy"
    });
    ui.ok("/set/disable/talk_ai_avatar_overlay", None);
    let again = ui.send("/set/enable/talk_ai_avatar_overlay", None);
    let restored = ui.wait_from(again, "restored expression", |line| line["endpoint"] == "/run/talk_ai_avatar");
    let cue = &restored["result"];
    assert_eq!(cue["session_id"], session_id);
    assert_eq!(cue["state"], "listening");
    assert_eq!(cue["emotion"], "happy");
    assert!(cue["elapsed_since_speech_ms"].is_u64());
    assert!(cue["tone"].is_null());
    ui.ok("/set/disable/talk_ai", None);
    server.join().unwrap();
    ui.stop();
}

mod handover {
    use super::*;
    use astarot_transcription::capture::Source;
    use common::{fake_asr::FakeAsr, fake_capture::FakeCapture, fake_voice::FakeVoice, net::eventually};
    use std::time::Instant;

    fn setup(planned: bool) -> (Ui, FakeCapture, FakeAsr, FakeVoice, std::net::UdpSocket) {
        setup_on(planned, astarot_core::config::Platform::Linux, |_| {})
    }

    fn setup_on(
        planned: bool,
        platform: astarot_core::config::Platform,
        configure: impl FnOnce(&mut astarot_core::controller::RealtimeLimits),
    ) -> (Ui, FakeCapture, FakeAsr, FakeVoice, std::net::UdpSocket) {
        // OSCQuery for VRChat mute sync runs on the local address.
        let ip = if platform == astarot_core::config::Platform::Windows { "127.0.0.1" } else { "127.0.0.2" };
        let chatbox = std::net::UdpSocket::bind((ip, 0)).unwrap();
        let asr = FakeAsr::start();
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, "mic", "Microphone");
        capture.set_default(Source::Mic, Some("mic"));
        let mut setup = Setup {
            platform,
            saved: Some(json!({"SELECTED_TRANSCRIPTION_ENGINE": "Groq_Whisper", "OSC_IP_ADDRESS": ip, "OSC_PORT": chatbox.local_addr().unwrap().port(), "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "external", "base_url": asr.base(), "model": "haas-ja",
                "mic": {"language": "ja", "follow_default": true}
            }})),
            ..Setup::default()
        };
        setup.services.transcription.capture = capture.factory();
        setup.services.transcription.caption_plan = planned;
        configure(&mut setup.services.transcription.realtime_limits);
        let voice = FakeVoice::new();
        setup.services.voice = voice.platform();
        let ui = crate::enabled(setup);
        ui.ready();
        (ui, capture, asr, voice, chatbox)
    }

    fn ready(ui: &Ui) -> bool {
        ui.ok("/get/data/realtime_asr_state", None)["mic"]["state"] == "ready"
    }

    fn start(ui: &Ui) {
        // The worker releases its lease just after closing its devices.
        eventually("the microphone is available", || {
            let reply = ui.request("/set/enable/transcription_send", None);
            if reply["result"]["error_code"] == "talk_microphone_in_use" {
                return false;
            }
            assert_eq!(reply["result"], true);
            true
        });
        eventually("recognition owns the microphone", || ready(ui));
    }

    fn audio(ui: &Ui, id: serde_json::Value) {
        ui.ok("/set/enable/talk_ai_audio", Some(json!({"session_id": id, "indicator_visible": true})));
    }

    #[test]
    fn only_live_branches_return_on_each_handover() {
        use std::sync::atomic::Ordering;
        let (ui, capture, asr, _, chatbox) = setup(true);
        chatbox.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        asr.behaviour.realtime_after.store(0, Ordering::SeqCst);
        start(&ui);
        for cycle in 0..3 {
            let (id, server) = connect_local(&ui);
            assert!(ready(&ui));
            let before = Instant::now();
            audio(&ui, id);
            eventually("Talk AI sends alone", || ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);
            let acquire = before.elapsed();
            assert_eq!(capture.running(Source::Mic), 1);
            assert!(!ready(&ui));
            assert!(!ui.backend.core().stop_planned_mic_captions());
            assert_eq!(ui.request("/set/enable/transcription_send", None)["result"]["error_code"], "talk_microphone_in_use");
            let before = Instant::now();
            ui.ok("/set/disable/talk_ai", None);
            eventually("recognition returns", || ready(&ui));
            eprintln!("cycle {cycle}: acquire {acquire:?}, restore {:?}", before.elapsed());
            server.join().unwrap();
            assert_eq!(capture.running(Source::Mic), 1);
            assert_eq!(capture.opened().len(), 3 + 2 * cycle);
            let mark = ui.lines().len();
            let text = format!("utterance {cycle}");
            *asr.behaviour.text.lock().unwrap() = text.clone();
            asr.behaviour.realtime_announce.store(1, Ordering::SeqCst);
            // A duplicate from a previous owner would arrive before this final.
            let mut bytes = [0; 4096];
            let size = chatbox.recv(&mut bytes).unwrap();
            let packets = astarot_adapters::osc::decode_packet(&bytes[..size]).unwrap();
            assert_eq!(packets[0].address, "/chatbox/input");
            assert_eq!(packets[0].args[0], astarot_adapters::osc::OscArg::String(text));
            let captions = ui.on(mark, "/run/realtime_caption");
            assert_eq!(captions.iter().any(|line| line["result"]["state"] == "final"), cycle == 0);
            assert_eq!(ui.backend.core().stop_planned_mic_captions(), cycle == 0);
        }
        ui.ok("/set/disable/transcription_send", None);
        eventually("last user releases capture", || capture.running(Source::Mic) == 0);
        ui.stop();
    }

    #[test]
    fn a_refused_talk_capture_returns_the_lease_after_opening_output() {
        let (ui, capture, _asr, voice, _chatbox) = setup(true);
        start(&ui);
        let (id, server) = connect_local(&ui);
        capture.add_endpoint(Source::Mic, "blocked", "Blocked");
        capture.set_default(Source::Mic, Some("blocked"));
        capture.hold("blocked");
        capture.refuse("blocked");
        audio(&ui, id);
        eventually("Talk AI attempts capture", || capture.waiting("blocked"));
        assert_eq!(capture.running(Source::Mic), 0);
        assert!(!voice.played()[0].closed);
        capture.set_default(Source::Mic, Some("mic"));
        capture.let_go("blocked");
        eventually("capture refused", || ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed");
        eventually("recognition restored after failure", || ready(&ui));
        assert!(voice.played()[0].closed);
        assert_eq!(capture.running(Source::Mic), 1);
        assert!(ui.backend.core().stop_planned_mic_captions());
        server.join().unwrap();
        ui.stop();
    }

    #[test]
    fn a_later_off_an_idle_input_and_the_legacy_route_stay_off() {
        for (planned, active) in [(true, true), (true, false), (false, true)] {
            let (ui, capture, _asr, _, _chatbox) = setup(planned);
            if active {
                start(&ui);
            }
            let (id, server) = connect_local(&ui);
            audio(&ui, id);
            eventually("sending", || ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);
            if planned && active {
                ui.ok("/set/disable/transcription_send", None);
            }
            ui.ok("/set/disable/talk_ai", None);
            server.join().unwrap();
            eventually("capture stopped", || capture.running(Source::Mic) == 0);
            assert_eq!(ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"], false);
            start(&ui);
            assert_eq!(capture.opened().len(), 2 + usize::from(active));
            ui.stop();
        }
    }

    #[test]
    fn stop_during_return_cancels_the_model_lookup() {
        use std::sync::atomic::Ordering;
        let (ui, capture, asr, _, _chatbox) = setup_on(true, astarot_core::config::Platform::Linux, |limits| {
            // Longer than the 5 s assertion deadline: a client timeout cannot pass the test.
            limits.models = std::time::Duration::from_secs(30);
        });
        start(&ui);
        let (id, server) = connect_local(&ui);
        audio(&ui, id);
        eventually("sending", || ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);
        asr.behaviour.models_silent.store(true, Ordering::SeqCst);
        let mark = ui.lines().len();
        ui.ok("/set/disable/talk_ai", None);
        eventually("return waits for the model", || asr.requested("GET /v1/models") == 2);
        ui.ok("/run/stop_realtime_asr", Some(json!({"source": "mic"})));
        eventually("client closed the unanswered request", || asr.behaviour.models_disconnected.load(Ordering::SeqCst));
        asr.behaviour.models_silent.store(false, Ordering::SeqCst);
        server.join().unwrap();
        start(&ui);
        assert!(ui.on(mark, "/set/enable/transcription_send").iter().all(|line| line["status"] == 200));
        assert_eq!(capture.opened().len(), 3);
        assert_eq!(capture.running(Source::Mic), 1);
        ui.stop();
    }

    #[test]
    fn an_unconfirmed_capture_stop_does_not_restart_recognition() {
        let (ui, capture, asr, voice, _chatbox) = setup(true);
        start(&ui);
        let (id, server) = connect_local(&ui);
        audio(&ui, id);
        eventually("sending", || ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);
        capture.fail_stop(Source::Mic, true);
        ui.ok("/set/disable/talk_ai", None);
        eventually("playback closed after the failed stop", || voice.played()[0].closed);
        server.join().unwrap();
        capture.fail_stop(Source::Mic, false);
        start(&ui);
        assert_eq!(asr.requested("GET /v1/models"), 2, "only the two explicit starts");
        ui.stop();
    }

    #[test]
    fn windows_off_cancels_a_page_return_before_owner_registration() {
        let (ui, capture, _asr, _, _chatbox) = setup_on(true, astarot_core::config::Platform::Windows, |_| {});
        assert_eq!(ui.ok("/get/data/selected_transcription_engine", None), "Groq_Whisper");
        ui.ok("/run/start_realtime_asr", Some(json!({"source": "mic"})));
        eventually("page session", || ready(&ui));
        let (id, server) = connect_local(&ui);
        audio(&ui, id);
        eventually("sending", || ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);
        // The endpoint label is read after reserving the new generation, under the source lock.
        let (listing, release) = capture.hold_next_listing();
        ui.ok("/set/disable/talk_ai", None);
        listing.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let state = || ui.ok("/get/data/realtime_asr_state", None)["mic"].clone();
        assert_eq!(state()["requested"], true);
        let off = "/set/disable/transcription_send";
        let mark = ui.send(off, None);
        eventually("OFF invalidates the pending session", || state()["requested"] == false);
        release.send(()).unwrap();
        assert_eq!(ui.wait_endpoint(mark, off)["result"], false);
        server.join().unwrap();
        assert_eq!(capture.opened().len(), 2);
        assert_eq!(state()["requested"], false);
        ui.stop();
    }

    #[test]
    fn windows_mute_sync_loss_while_the_return_opens_capture_cancels_only_that_session() {
        let (ui, capture, _asr, _, _chatbox) = setup_on(true, astarot_core::config::Platform::Windows, |_| {});
        assert_eq!(ui.ok("/get/data/selected_transcription_engine", None), "Groq_Whisper");
        assert_eq!(ui.wait_endpoint(0, "/run/enable_osc_query")["result"]["data"], true);
        assert_eq!(ui.ok("/set/enable/vrc_mic_mute_sync", None), true);
        let page_start = || ui.ok("/run/start_realtime_asr", Some(json!({"source": "mic"})));
        page_start();
        eventually("page session", || ready(&ui));
        let (id, server) = connect_local(&ui);
        audio(&ui, id);
        eventually("Talk AI owns capture", || capture.running(Source::Mic) == 1 && !ready(&ui));

        // The returning worker is past registration and launch, but not yet ready.
        capture.hold("mic");
        ui.ok("/set/disable/talk_ai", None);
        eventually("return opening the device", || capture.waiting("mic"));
        let mark = ui.lines().len();
        ui.ok("/set/data/osc_ip_address", Some(json!("127.0.0.3")));
        assert_eq!(ui.wait_endpoint(mark, "/run/enable_osc_query")["result"]["microphone_stopped"], true);
        capture.let_go("mic");
        server.join().unwrap();
        eventually("stale return releases the microphone", || {
            !capture.waiting("mic") && capture.running(Source::Mic) == 0
                && ui.ok("/get/data/realtime_asr_state", None)["mic"]["requested"] == false
        });
        assert!(!ui.backend.core().stop_planned_mic_captions());

        // A fresh page start has no dependency on the old loss count.
        page_start();
        eventually("explicit start", || ready(&ui));
        ui.stop();
    }

    #[test]
    fn a_return_failure_reports_why_the_switch_stayed_off() {
        let (ui, _, asr, _, _chatbox) = setup(true);
        start(&ui);
        let (id, server) = connect_local(&ui);
        audio(&ui, id);
        eventually("sending", || ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);
        *asr.behaviour.models.lock().unwrap() = json!({"data":[]});
        let mark = ui.send("/set/disable/talk_ai", None);
        let error = ui.wait_endpoint(mark, "/set/enable/transcription_send");
        assert_eq!(error["status"], 400);
        assert_eq!(error["result"]["details"]["reason"], "realtime_model_unavailable");
        server.join().unwrap();
        ui.stop();
    }

    #[test]
    fn a_capture_start_timeout_cancels_the_return() {
        let (ui, capture, asr, voice, _chatbox) = setup(true);
        start(&ui);
        let (id, server) = connect_local(&ui);
        capture.refuse_with("mic", astarot_audio_routing::Error::new(astarot_audio_routing::Code::AsrCaptureStartTimeout));
        audio(&ui, id);
        eventually("capture timed out", || ui.ok("/get/data/talk_ai_status", None)["phase"] == "failed");
        server.join().unwrap();
        assert!(voice.played()[0].closed);
        ui.stop();
        assert_eq!(asr.requested("GET /v1/models"), 1);
    }

    #[test]
    fn a_drain_timeout_refuses_audio_without_another_model_lookup() {
        let (ui, capture, asr, _, _chatbox) = setup_on(true, astarot_core::config::Platform::Linux, |limits| {
            limits.drain = std::time::Duration::from_millis(250);
        });
        start(&ui);
        let (id, server) = connect_local(&ui);
        let (stopping, release) = capture.hold_next_stop();
        let endpoint = "/set/enable/talk_ai_audio";
        let mark = ui.send(endpoint, Some(json!({"session_id": id, "indicator_visible": true})));
        stopping.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let refusal = ui.wait_endpoint(mark, endpoint);
        assert_eq!(refusal["status"], 409);
        assert_eq!(refusal["result"]["error_code"], "talk_microphone_in_use");
        assert_eq!(asr.requested("GET /v1/models"), 1);
        assert_eq!(capture.opened().len(), 1);
        release.send(()).unwrap();
        ui.ok("/set/disable/talk_ai", None);
        server.join().unwrap();
        start(&ui);
        ui.stop();
    }
}

// AC-08/09: one connection, one microphone and exactly one copy at each chosen sink.
#[test]
fn planned_answers_reach_only_the_confirmed_outputs() {
    use astarot_transcription::capture::Source;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    const CABLE: &str = "astarot.managed.tts";
    const SECOND: &str = "CABLE Input (VB-Audio Virtual Cable)";
    for (game, stream, confirmed, expected) in [
        (Some(""), None, vec![], vec!["monitor:"]),
        (Some(CABLE), None, vec![CABLE], vec![CABLE]),
        (None, Some("Speakers"), vec![], vec!["monitor:Speakers"]),
        (None, Some(CABLE), vec![CABLE], vec![CABLE]),
        (Some(""), Some(CABLE), vec![CABLE], vec!["monitor:", CABLE]),
        (Some(CABLE), Some("Speakers"), vec![CABLE], vec![CABLE, "monitor:Speakers"]),
        (Some("A"), Some("B"), vec![], vec!["monitor:A", "monitor:B"]),
        (Some(CABLE), Some(SECOND), vec![CABLE, SECOND], vec![CABLE, SECOND]),
        (Some(CABLE), Some(CABLE), vec![CABLE, CABLE], vec![CABLE]),
        (Some("A"), Some("A"), vec![], vec!["monitor:A"]),
        (Some(""), Some("A"), vec![], vec!["monitor:A"]),
    ] {
        let shared = !confirmed.is_empty();
        let (address, answer, server) = answering_server();
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
        capture.set_default(Source::Mic, Some("talk-mic"));
        let voice = FakeVoice::new();
        if stream == Some("A") {
            voice.set_default_monitor("A");
        }
        let mut setup = Setup::default();
        setup.services.transcription.capture = capture.factory();
        setup.services.voice = voice.platform();
        let ui = crate::enabled(setup);
        ui.ready();
        ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
        ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
        ui.ok("/set/enable/talk_ai_local_vision", None);
        let start = ui.ok("/set/enable/talk_ai", Some(json!({
            "provider":"vllm_omni", "destination":address, "indicator_visible":true,
            "consent":{"audio":true, "answers":{"game":game, "stream":stream, "confirmed":confirmed, "epoch":0}}
        })));
        let id = &start["session_id"];
        common::net::eventually("ready", || ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");
        let redirect = ui.request("/set/enable/talk_ai_audio", Some(json!({
            "session_id":id, "indicator_visible":true, "output":CABLE, "share_output":true
        })));
        assert_eq!(common::error_code(&redirect), "talk_output_consent_required");
        if shared {
            let screen = ui.request("/set/enable/talk_ai_screen", Some(json!({
                "session_id":id, "destination":address, "indicator_visible":true, "source":"monitor", "consent":{"screen":true}
            })));
            assert_eq!(common::error_code(&screen), "talk_vision_unavailable");
        }
        let state = ui.ok("/set/enable/talk_ai_audio", Some(json!({"session_id":id, "indicator_visible":true})));
        assert_eq!(state["share_output"], shared);
        assert_eq!(state["game_output"], game.is_some());
        assert_eq!(state["game_shared"], game.is_some_and(|id| confirmed.contains(&id)));
        assert_eq!(state["stream_output"], stream.is_some());
        assert_eq!(state["stream_shared"], stream.is_some_and(|id| confirmed.contains(&id)));
        common::net::eventually("single capture", || capture.running(Source::Mic) == 1);
        answer.send("one").unwrap();
        let bytes = |name: &str| voice.played().into_iter().filter(|p| p.device == name).flat_map(|p| p.bytes).collect::<Vec<_>>();
        common::net::eventually("all selected outputs", || expected.iter().all(|id| !bytes(id).is_empty()));
        assert_eq!(voice.played().len(), expected.len());
        for device in expected {
            assert_eq!(bytes(device), [1, 0, 2, 0], "{game:?} {stream:?} {device}");
        }
        ui.ok("/set/disable/talk_ai", None);
        drop(answer);
        server.join().unwrap();
        ui.stop();
    }
}

// AC-09/10: untrusted requests cannot turn a private answer into a post or a stream.
#[test]
fn invalid_answer_plans_are_refused_before_connecting() {
    let ui = enabled(Setup::default());
    ui.ready();
    ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    let address = ui.ok("/get/data/talk_ai_local_url", None);
    let private = json!({"game":"", "stream":null, "epoch":0});
    for (field, value) in [
        ("game", json!("astarot.managed.tts")), ("stream", json!("astarot.managed.tts")), ("game", json!(null)), ("obs", json!(true)),
        ("chat", json!("post")), ("plugin", json!("third-party")), ("epoch", json!(1)), ("share_output", json!(true)),
    ] {
        let mut plan = private.clone();
        plan[field] = value.clone();
        let refused = ui.request("/set/enable/talk_ai", Some(json!({
            "provider":"vllm_omni", "destination":address, "indicator_visible":true, "consent":{"audio":true, "answers":plan}
        })));
        assert_eq!(refused["status"], 400, "{field}: {refused}");
        if value == "astarot.managed.tts" {
            assert_eq!(common::error_code(&refused), "talk_output_consent_required");
        } else {
            assert!(matches!(common::error_code(&refused), "talk_output_invalid" | "talk_output_consent_required"));
        }
    }
    assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "idle");
    ui.stop();
}

// AC-09: a local choice must never follow an OS default into a virtual microphone.
#[test]
fn virtual_default_refuses_local_playback_before_capture() {
    use astarot_transcription::capture::Source;
    use common::{fake_capture::FakeCapture, fake_voice::FakeVoice};
    let (address, answer, server) = answering_server();
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "talk-mic", "Microphone");
    capture.set_default(Source::Mic, Some("talk-mic"));
    let voice = FakeVoice::new();
    let mut setup = Setup::default();
    setup.services.transcription.capture = capture.factory();
    setup.services.voice = voice.platform();
    let (ui, id) = open_conversation(setup, &address);
    voice.set_default_monitor("astarot.managed.tts");
    ui.ok("/set/enable/talk_ai_audio", Some(json!({"session_id":id, "indicator_visible":true})));
    common::net::eventually("unsafe default refused", || {
        ui.ok("/get/data/talk_ai_status", None)["error"] == "talk_output_consent_required"
    });
    assert!(voice.played().is_empty());
    assert_eq!(capture.running(Source::Mic), 0);
    drop(answer);
    server.join().unwrap();
    ui.stop();
}
