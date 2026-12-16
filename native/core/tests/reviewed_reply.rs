mod common;

use astarot_adapters::osc::{OscArg, PARAMETER_MUTE_SELF, decode_packet};
use astarot_core::controller::talk_ai::{BgrImage, ReviewView, ScreenReader};
use astarot_transcription::capture::Source;
use common::{
    Setup, Ui,
    fake_capture::{FakeCapture, speech},
    fake_voice::FakeVoice,
    net::eventually,
};
use serde_json::{Value, json};
use std::{
    net::{TcpListener, UdpSocket},
    sync::{Arc, atomic::Ordering},
    thread,
};
use tungstenite::Message;

struct Window;
impl ScreenReader for Window {
    fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
        Ok(Some(BgrImage::filled(1000, 500, 128)))
    }
}

#[test]
fn only_the_reviewed_revision_reaches_the_loopback_chatbox() {
    run("stop");
}
#[test]
fn microphone_mute_blocks_requests_until_vrchat_confirms_the_unmute() {
    run("mic-mute");
}
#[test]
fn mute_revokes_a_draft() {
    run("mute");
}
#[test]
fn osc_failure_does_not_end_the_conversation() {
    run("failure");
}

fn run(scenario: &str) {
    let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = receiver.local_addr().unwrap().port();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/live", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let stream = listener.accept().unwrap().0;
        stream.set_read_timeout(Some(common::TIMEOUT)).unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let setup: Value = serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap();
        assert_eq!(setup["setup"]["outputAudioTranscription"], json!({}));
        assert_eq!(setup["setup"]["contextWindowCompression"]["slidingWindow"], json!({}));
        socket.send(Message::text(r#"{"setupComplete":{}}"#)).unwrap();
        while let Ok(message) = socket.read() {
            if message.is_close() {
                break;
            }
            let value: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            if let Some(image) = value["realtimeInput"]["video"]["data"].as_str() {
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                let frame = image::load_from_memory(&STANDARD.decode(image).unwrap()).unwrap();
                assert_eq!((frame.width(), frame.height()), (768, 384));
                for content in [
                    json!({"outputTranscription":{"text":"private-"}}),
                    json!({"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"AQACAA=="}}]}}),
                    // The last transcript fragment can arrive after generation, before turn completion.
                    json!({"generationComplete":true}),
                    json!({"outputTranscription":{"text":"reply"}}),
                    json!({"turnComplete":true}),
                ] {
                    socket
                        .send(Message::text(json!({"serverContent":content}).to_string()))
                        .unwrap();
                }
            }
        }
    });
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "mic", "Microphone");
    capture.set_default(Source::Mic, Some("mic"));
    capture.set_format(Source::Mic, 24000, 1);
    let mut setup = Setup {
        saved: Some(
            json!({"OSC_PORT":port,"OSC_IP_ADDRESS":"127.0.0.1","SEND_MESSAGE_TO_VRC":true,"NOTIFICATION_VRC_SFX":true}),
        ),
        ..Setup::default()
    };
    let (factory, opened) = common::fake_osc::factory(false);
    setup.services.adapters.osc = factory;
    setup.services.talk_ai.gemini_url = Box::leak(url.clone().into_boxed_str());
    setup.services.talk_ai.screen = Arc::new(|source, _| {
        assert_eq!(source, "window");
        Ok(Box::new(Window))
    });
    setup.services.transcription.capture = capture.factory();
    setup.services.voice = FakeVoice::new().platform();
    let ui = Ui::with(setup);
    ui.ready();
    ui.ok(
        "/set/data/experimental_features",
        Some(json!({"talk_ai_conversation":true})),
    );
    ui.ok("/set/data/talk_ai_provider", Some(json!("gemini")));
    ui.ok("/set/data/talk_ai_gemini_model", Some(json!("test-model")));
    ui.ok("/set/data/talk_ai_gemini_auth_key", Some(json!("test-key")));
    let start = ui.ok(
        "/set/enable/talk_ai",
        Some(json!({"provider":"gemini","destination":url,"indicator_visible":true,"consent":{"audio":true}})),
    );
    let id = start["session_id"].as_u64().unwrap();
    eventually("ready", || ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");
    ui.ok(
        "/set/enable/talk_ai_audio",
        Some(json!({"session_id":id,"indicator_visible":true})),
    );
    let core = ui.backend.core();
    let mut share = json!({"session_id":id,"destination":url,"source":"monitor","indicator_visible":true,"consent":{"screen":true},
        "review":{"node":"talk.screen","protocol":"gemini-live-v1beta","model":"test-model","version":common::VERSION,"silent":false}});
    assert_eq!(
        common::error_code(&ui.request("/set/enable/talk_ai_screen", Some(share.clone()))),
        "talk_consent_required"
    );
    share["source"] = "window".into();
    ui.ok("/set/enable/talk_ai_screen", Some(share));
    eventually("screen grant", || {
        matches!(core.reply_view(id), Some(ReviewView::Consent(_)))
    });
    assert!(!core.request_reply(id));
    let allow = || {
        let Some(ReviewView::Consent(target)) = core.reply_view(id) else {
            panic!("expected consent")
        };
        core.allow_replies(&target);
    };
    allow();
    let get = || {
        let Some(ReviewView::Draft(draft)) = core.reply_view(id) else {
            panic!("expected a draft")
        };
        draft
    };
    let ask = || {
        eventually("accept one request", || core.request_reply(id));
        capture.hear(Source::Mic, &[speech(1200)]);
        eventually("private draft", || {
            matches!(core.reply_view(id), Some(ReviewView::Draft(_)))
        });
        let draft = get();
        assert_eq!(draft.text, "private-reply");
        draft
    };
    if scenario == "mic-mute" {
        ui.wait_endpoint(0, "/run/enable_osc_query");
        ui.ok("/set/enable/vrc_mic_mute_sync", None);
        let osc = opened.last();
        osc.vrchat_sends(PARAMETER_MUTE_SELF, vec![OscArg::Bool(true)]);
        assert!(matches!(core.reply_view(id), Some(ReviewView::Muted)));
        assert!(!core.request_reply(id));
        osc.vrchat_sends(PARAMETER_MUTE_SELF, vec![OscArg::Bool(false)]);
        eventually("confirmed unmute", || matches!(core.reply_view(id), Some(ReviewView::Ready)));
        assert!(core.request_reply(id));
    } else if scenario == "mute" {
        let muted = ask();
        ui.ok("/run/mute_voice", None);
        assert!(!core.approve_reply(&muted));
        assert!(matches!(core.reply_view(id), Some(ReviewView::Muted)));
        assert!(!core.request_reply(id));
    } else if scenario == "failure" {
        let draft = ask();
        opened.last().fail_chatbox.store(true, Ordering::SeqCst);
        assert!(!core.approve_reply(&draft));
        assert!(matches!(core.reply_view(id), Some(ReviewView::Failed)));
        assert_eq!(ui.ok("/get/data/talk_ai_status", None)["phase"], "ready");
        assert!(!core.approve_reply(&draft));
    } else {
        let rejected = ask();
        assert!(core.revise_reply(&rejected, None));
        assert!(!core.approve_reply(&rejected));
        let old = ask();
        assert!(core.revise_reply(&old, Some("edited-line".into())));
        assert!(!core.approve_reply(&old));
        let edited = get();
        assert!(core.approve_reply(&edited));
        assert!(!core.approve_reply(&edited));
        receiver.set_nonblocking(true).unwrap();
        let mut bytes = [0; 1024];
        let size = receiver.recv(&mut bytes).unwrap();
        let packets = decode_packet(&bytes[..size]).unwrap();
        assert_eq!(packets[0].address, "/chatbox/input");
        assert_eq!(
            packets[0].args,
            vec![
                OscArg::String("edited-line".into()),
                OscArg::Bool(true),
                OscArg::Bool(true)
            ]
        );
        let before = ask();
        let other = UdpSocket::bind("127.0.0.1:0").unwrap();
        ui.ok("/set/data/osc_port", Some(json!(other.local_addr().unwrap().port())));
        ui.ok("/set/data/osc_port", Some(json!(port)));
        assert!(!core.approve_reply(&before));
        allow();
        let last = ask();
        let osc = opened.last();
        osc.hold_sends(true);
        let sender = core.clone();
        let worker = thread::spawn(move || sender.approve_reply(&last));
        eventually("waiting at OSC", || osc.sends_waiting.load(Ordering::SeqCst) > 0);
        ui.ok("/set/disable/talk_ai_screen", Some(json!({"session_id":id})));
        osc.hold_sends(false);
        assert!(!worker.join().unwrap());
        assert!(receiver.recv(&mut bytes).is_err());
        other.set_nonblocking(true).unwrap();
        assert!(other.recv(&mut bytes).is_err());
    }
    ui.ok("/set/disable/talk_ai", None);
    receiver.set_nonblocking(true).unwrap();
    assert!(receiver.recv(&mut [0; 1024]).is_err());
    ui.flush_log();
    let log = std::fs::read_to_string(ui.dir.join("logs/process.log")).unwrap();
    for private in ["private-reply", "edited-line"] {
        assert!(!log.contains(private));
        assert!(!json!(ui.lines()).to_string().contains(private));
    }
    server.join().unwrap();
    ui.stop();
}
