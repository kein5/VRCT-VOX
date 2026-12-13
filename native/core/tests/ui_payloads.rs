//! What the core answers the reads whose answers the UI checks at its boundary
//! (`src-ui/logics/ipc/codecs/`, #1334), for the UI's contract tests.
//!
//! The UI checks the shape of these answers by hand-written decoders (decided as ★7 (a)). This
//! test writes the core's own answers, on a fresh configuration, to
//! `tests/contracts/core_payloads.json`, and fails when the committed file differs, so a
//! change to one of these answers shows up in the UI's contract test as well:
//!
//! ```sh
//! VRCT_UI_PAYLOADS_WRITE=1 cargo test --manifest-path native/core/Cargo.toml --test ui_payloads
//! ```
//!
//! The answers are those of a fixed environment, so that the file is the same on every PC: the
//! paths begin with placeholders, the platform is Windows, where most users are, and the devices,
//! the inputs and the speech server are fakes.

mod common;

use std::path::Path;
use std::sync::Arc;

use astarot_core::config::{Config, Platform};
use astarot_core::controller::messages::{Recognized, Source as Heard};
use astarot_core::controller::{Core, Services};
use astarot_transcription::capture::Source;
use common::fake_asr::{FakeAsr, KEY};
use common::fake_audio::{FakeAudio, windows};
use common::fake_capture::FakeCapture;
use common::{Setup, Ui};
use serde_json::{Map, Value, json};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/contracts/core_payloads.json");

/// The reads, and the writes whose answers have the same shape, that the UI decodes.
pub const ENDPOINTS: &[&str] = &[
    "/get/data/model_download_catalog",
    "/get/data/model_download_state",
    "/get/data/model_download_hardware",
    "/get/data/user_models",
    "/get/data/vc_runtime_catalog",
    "/get/data/vc_runtime_state",
    "/get/data/translation_catalog",
    "/get/data/transcription_catalog",
    "/get/data/voice_settings",
    "/get/data/voice_status",
    "/get/data/voice_route",
    "/get/data/voice_output_devices",
    "/get/data/direct_voice_sources",
    "/get/data/speech_server_settings",
    "/get/data/speech_server_state",
    "/get/data/speech_server_devices",
    "/get/data/direct_voice_state",
    "/get/data/realtime_asr_settings",
    "/get/data/feature_readiness",
    "/get/data/io_flow",
    "/get/data/selected_tab_no",
    "/get/data/selected_your_languages",
    "/get/data/selected_target_languages",
    "/get/data/selected_translation_engines",
    "/get/data/selectable_translation_engines",
    "/get/data/selectable_language_list",
    "/get/data/vr_panel_layout",
];

/// What a setting's write takes: the value read, one of its fields, or a value of its own.
pub enum Write {
    Read,
    Field(&'static str),
    Value(&'static str),
}

/// The settings whose value is an object (`settings.ts` in the codecs): each is read, then written
/// with what the UI sends it, so that both answers are the core's.
pub const OBJECT_SETTINGS: &[(&str, Write)] = &[
    ("hotkeys", Write::Read),
    ("theme", Write::Read),
    ("saved_phrases", Write::Read),
    ("overlay_small_log_settings", Write::Read),
    ("overlay_large_log_settings", Write::Read),
    ("overlay_desktop_settings", Write::Read),
    ("overlay_desktop_placement", Write::Read),
    ("io_flow_overlay_settings", Write::Read),
    ("ocr_capture_region", Write::Read),
    ("ocr_vr_capture_region", Write::Read),
    ("avatar_parameters", Write::Read),
    ("send_message_format_parts", Write::Read),
    ("received_message_format_parts", Write::Read),
    // The user's answer to the notice: whether to send.
    ("telemetry_notice", Write::Value(r#"{ "send": false }"#)),
    ("websocket_tls", Write::Read),
    // The folder the user chose.
    ("path_logs", Write::Field("path")),
    ("experimental_features", Write::Read),
    ("talk_ai_proxy_options", Write::Read),
    // The VR panel's route switches (#1077).
    ("route_switches", Write::Read),
];

/// A request the UI decodes the answer of, with what the UI sends it, in the order they are sent
/// after the reads. A request that is not written only sets the stage for those after it. `<asr>`
/// in what is sent is the address of the fake speech server.
pub struct Request {
    pub endpoint: &'static str,
    pub data: &'static str,
    pub written: bool,
}

const fn written(endpoint: &'static str, data: &'static str) -> Request {
    Request { endpoint, data, written: true }
}

pub const REQUESTS: &[Request] = &[
    // The inputs of one source: the read takes the source.
    written("/get/data/realtime_asr_endpoints", r#"{ "source": "mic" }"#),
    // The models of Mic input's server: an external one, the fake, so that the answer lists one.
    Request { endpoint: "/set/data/realtime_asr_settings", data: r#"{ "server": "external", "base_url": "<asr>" }"#, written: false },
    written("/get/data/realtime_asr_models", "null"),
    // What the Japanese server's model takes: the server is not running.
    written("/get/data/tts_model_options", r#"{ "role": "japanese", "request_id": "ui-1" }"#),
    // The check of an installed speech engine without an address: answered at once.
    written("/get/data/tts_engine_voices", r#"{ "engine": "voicevox", "url": "", "request_id": "ui-2" }"#),
    // A typed message without text: the core answers at once, in the shape of every message it
    // sends for the conversation log.
    written("/run/send_message_box", r#"{ "id": "<id>", "message": "" }"#),
    // It changes the languages, so it comes after every read of them.
    written("/run/swap_your_language_and_target_language", "null"),
];

/// The notices the core sends for the conversation log, which no request answers: a recognised
/// line the word filter takes, and a speaker that does not open.
pub const NOTICES: &[&str] = &["/run/word_filter", "/run/transcription_recognition_error"];

/// The answer as it is on every PC: a path under the test's folder has the folder as `<state>`
/// and `/` between its parts, the fake speech server's address is `<asr>`, an observation number
/// (a count of the core's reads or a time, so it depends on what was read before; the core sends
/// it as a string) is `<observation>`, and
/// the VR panel's tooltip epoch (a random number drawn when its engine is made) is 0.
fn portable(value: Value, places: &[(&str, &str)]) -> Value {
    match value {
        Value::String(text) if places.iter().any(|(place, _)| text.contains(place)) => {
            let text = places.iter().fold(text, |text, (place, name)| text.replace(place, name));
            json!(text.replace('\\', "/"))
        }
        Value::Array(items) => Value::Array(items.into_iter().map(|item| portable(item, places)).collect()),
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, item)| {
                    let item = match key.as_str() {
                        // Only a string: a number would differ from run to run, and the test says so.
                        "observation_id" if item.is_string() => json!("<observation>"),
                        "tooltip_epoch" => json!(0),
                        _ => portable(item, places),
                    };
                    (key, item)
                })
                .collect(),
        ),
        other => other,
    }
}

/// The audio devices of both runs: one microphone and one speaker, each the default.
fn devices() -> astarot_audio_routing::snapshot::RawLists {
    windows(&[("Mic A", "{a}")], Some("{a}"), &[("Speakers", "{s}")], Some("{s}"))
}

fn answers() -> Map<String, Value> {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(common::environment(dir.path(), Platform::Windows), astarot_core::config::secrets::MemoryStore::new());
    struct Quiet;
    impl astarot_core::dispatch::Output for Quiet {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }
    // Offer one build so the fixture exercises both an offered role and roles without a row. One
    // microphone and one speaker, one input of direct voice and one input of realtime recognition.
    let voice = common::fake_voice::FakeVoice::new();
    voice.set_runtime(astarot_voice_conversion::runtime::llamacpp_runtime(astarot_voice_conversion::runtime::Target::Windows));
    voice.set_sources(Some(&["Mic A"]));
    let capture = FakeCapture::new();
    capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
    let audio = FakeAudio::with(devices());
    audio.set_outputs(Some(&[("{s}", "Speakers")]));
    let services = Services::default().with(|s| {
        s.voice = voice.platform();
        s.audio = audio.platform();
        s.transcription.capture = capture.factory();
    });
    let core = Core::new(config, Arc::new(astarot_core::log::Log::disabled()), Arc::new(Quiet), services);
    let routes = astarot_core::controller::routes(&core);
    let asr = FakeAsr::start();
    let (folder, base) = (dir.path().to_string_lossy().into_owned(), asr.base());
    let places = [(folder.as_str(), "<state>"), (base.as_str(), "<asr>")];
    let mut answers = Map::new();
    let ask = |endpoint: &str, data: &Value| {
        let route = routes.get(endpoint).unwrap_or_else(|| panic!("the core has no route {endpoint}"));
        let reply = (route.handler)(data);
        assert_eq!(reply.status, 200, "{endpoint} answers 200 on a fresh configuration: {}", reply.result);
        reply.result
    };
    for endpoint in ENDPOINTS {
        answers.insert(endpoint.to_string(), portable(ask(endpoint, &Value::Null), &places));
    }
    for (name, write) in OBJECT_SETTINGS {
        let read = ask(&format!("/get/data/{name}"), &Value::Null);
        let sent = match write {
            Write::Read => read.clone(),
            Write::Field(field) => read[field].clone(),
            Write::Value(value) => serde_json::from_str(value).unwrap(),
        };
        let written = ask(&format!("/set/data/{name}"), &sent);
        answers.insert(format!("/get/data/{name}"), portable(read, &places));
        answers.insert(format!("/set/data/{name}"), portable(written, &places));
    }
    for request in REQUESTS {
        let data: Value = serde_json::from_str(&request.data.replace("<asr>", &base)).unwrap();
        let answer = ask(request.endpoint, &data);
        if request.written {
            answers.insert(request.endpoint.to_string(), portable(answer, &places));
        }
    }
    answers
}

/// The notices of [`NOTICES`], from a running core: the word filter takes a recognised line, and
/// the speakers do not open when Listening comes on with a cloud engine
/// (`a_device_that_does_not_open_falls_back_to_another` in transcription.rs).
fn notices() -> Map<String, Value> {
    let asr = FakeAsr::start();
    let capture = FakeCapture::new();
    capture.refuse("{s}");
    let audio = FakeAudio::with(devices());
    let services = Setup::default().services.with(|s| {
        s.audio = audio.platform();
        s.transcription.capture = capture.factory();
        s.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at(&asr.base());
    });
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "OpenAI_Whisper",
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": null, "OpenAI_Whisper": KEY, "Custom_Whisper": null, "Deepgram": null },
        "MIC_WORD_FILTER": ["spam"],
        "ENABLE_TRANSCRIPTION_SEND": true,
    });
    let ui = Ui::with(Setup { saved: Some(saved), services, platform: Platform::Windows, ..Setup::default() });
    ui.ready();
    let mut notices = Map::new();
    let mark = ui.lines().len();
    let heard = Recognized { text: "this is spam".into(), language: Some("English".into()), ..Recognized::default() };
    ui.backend.core().deliver_transcription(Heard::Mic, heard, None);
    notices.insert(NOTICES[0].into(), ui.wait_endpoint(mark, NOTICES[0])["result"].clone());
    let mark = ui.send("/set/enable/transcription_receive", None);
    notices.insert(NOTICES[1].into(), ui.wait_endpoint(mark, NOTICES[1])["result"].clone());
    let folder = ui.dir.to_string_lossy().into_owned();
    ui.stop();
    notices.into_iter().map(|(endpoint, value)| (endpoint, portable(value, &[(folder.as_str(), "<state>")]))).collect()
}

fn payloads() -> Value {
    let mut answers = answers();
    answers.extend(notices());
    json!({
        "_comment": "Written by native/core/tests/ui_payloads.rs from the core; the UI's codecs are tested against it (contract.test.ts). Do not edit by hand.",
        "answers": answers,
    })
}

#[test]
fn the_committed_answers_are_the_core_s() {
    let text = serde_json::to_string_pretty(&payloads()).unwrap() + "\n";
    let path = Path::new(FILE);
    if std::env::var_os("VRCT_UI_PAYLOADS_WRITE").is_some() {
        std::fs::write(path, &text).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        committed == text,
        "tests/contracts/core_payloads.json is not the core's; run \
         `VRCT_UI_PAYLOADS_WRITE=1 cargo test --test ui_payloads` in native/core"
    );
}
