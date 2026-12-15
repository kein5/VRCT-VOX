//! Each realtime switch on the bundled speech.cpp server it uses (#1242): Mic input's, and
//! Listening's own while Listening has a model of its own, each started by its switch alone; and
//! Listening refused when its model does not fit beside Mic input's (decided on 2026-11-27). A
//! switch that still waits for its server does not hold up the end of the run (#1340). Nothing
//! turns that off: a saved choice not to start the servers is left out (#1396). With the choice
//! to start them at launch, the launch starts them before any switch, and each switch takes its
//! own over (#1154).
//!
//! The servers are the stand-in executable (`tests/fixture/fake_speech.rs`), which leaves
//! `MODEL.started` when a server runs that model. It does not speak the Realtime API, so a session
//! does not get far: what is checked is which server each switch starts.

mod common;

use common::fake_capture::FakeCapture;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use astarot_core::config::Platform;
use astarot_transcription::capture::Source;

struct Run {
    ui: Ui,
    models: tempfile::TempDir,
    _capture: FakeCapture,
}

impl Run {
    /// Linux, where the main switches run realtime recognition, on the bundled server with Mic
    /// input's model `mic` and Listening's `listening` ("" for none of its own).
    fn start(mic: &str, listening: &str) -> Run {
        Run::with(mic, listening, Duration::from_secs(10), true, false)
    }

    /// [`Run::start`] with the servers' own start timeout.
    fn with_start_timeout(mic: &str, listening: &str, start_timeout: Duration) -> Run {
        Run::with(mic, listening, start_timeout, true, false)
    }

    /// [`Run::start`] from settings an earlier version saved with "Start the bundled ASR server
    /// when a switch is turned on" off (`start_server`), the setting #1396 removed.
    fn saved_with_start_server_off(mic: &str, listening: &str) -> Run {
        Run::with(mic, listening, Duration::from_secs(10), false, false)
    }

    /// [`Run::start`] with the servers started at launch (#1154).
    fn started_at_launch(mic: &str, listening: &str) -> Run {
        Run::with(mic, listening, Duration::from_secs(10), true, true)
    }

    fn with(mic: &str, listening: &str, start_timeout: Duration, start_server: bool, at_launch: bool) -> Run {
        Self::configured(mic, listening, start_timeout, start_server, at_launch, false)
    }

    fn configured(mic: &str, listening: &str, start_timeout: Duration, start_server: bool, at_launch: bool, planned: bool) -> Run {
        let models = tempfile::tempdir().unwrap();
        let gguf = |name: &str| {
            if name.is_empty() {
                return String::new();
            }
            let path = models.path().join(format!("{name}.gguf"));
            std::fs::write(&path, b"GGUF\0\0\0\0\0\0\0\0").unwrap();
            path.canonicalize().unwrap().to_str().unwrap().to_owned()
        };
        let empty = json!({ "model": "", "vad_model": "", "diarization_model": "", "listening_model": "", "voice_file": "", "device": "auto", "low_latency": false });
        let mut asr = empty.clone();
        asr["model"] = json!(gguf(mic));
        asr["vad_model"] = json!(gguf("vad"));
        asr["listening_model"] = json!(gguf(listening));
        let saved = json!({
            "REALTIME_ASR_SETTINGS": {
                "version": 1, "server": "bundled", "start_server": start_server, "base_url": "http://127.0.0.1:8080", "model": "",
                "mic": { "language": "ja", "endpoint": null, "follow_default": true },
                "speaker": { "language": "ja", "endpoint": null, "follow_default": true },
                "vocabulary": { "builtin": true, "terms": [] },
            },
            "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "japanese": empty, "multilingual": empty, "asr": asr } },
            "START_SPEECH_SERVERS_AT_LAUNCH": at_launch,
        });
        let capture = FakeCapture::new();
        capture.add_endpoint(Source::Mic, "alsa.mic", "USB Mic");
        capture.add_endpoint(Source::Speaker, "alsa.out", "Speakers");
        capture.set_default(Source::Mic, Some("alsa.mic"));
        capture.set_default(Source::Speaker, Some("alsa.out"));
        let fake = env!("CARGO_BIN_EXE_fake-speech-core");
        let services = Setup::default().services.with(|s| {
            s.transcription.caption_plan = planned;
            s.transcription.capture = capture.factory();
            s.speech_server_launch = Arc::new(move |_| {
                let mut launch = astarot_speech_server::server::Launch::fixed(fake);
                launch.start_timeout = start_timeout;
                launch
            });
        });
        let ui = Ui::with(Setup { saved: Some(saved), services, platform: Platform::Linux, ..Setup::default() });
        ui.ready();
        Run { ui, models, _capture: capture }
    }

    /// Whether a server ran the model `name`.
    fn ran(&self, name: &str) -> bool {
        Path::new(&self.models.path().join(format!("{name}.gguf.started"))).exists()
    }

    /// The process of the last server that ran the model `name`.
    fn process(&self, name: &str) -> String {
        std::fs::read_to_string(self.models.path().join(format!("{name}.gguf.started"))).unwrap_or_default()
    }

    /// Turns a switch on and waits for its answer.
    fn turn_on(&self, endpoint: &str) -> Value {
        let mark = self.ui.send(endpoint, None);
        self.ui.wait_from(mark, "the switch's answer", |line| line["endpoint"] == endpoint)
    }

    fn state(&self) -> Value {
        self.ui.ok("/get/data/speech_server_state", None)
    }
}

/// Whether a server is down, or on its way down.
fn down(row: &Value) -> bool {
    matches!(row["state"].as_str(), Some("stopped" | "stopping"))
}

const MIC: &str = "/set/enable/transcription_send";
const LISTENING: &str = "/set/enable/transcription_receive";

// The maintainer's wish of 2026-11-27: the two switches stay independent, each starting the
// server it needs. With a model of its own, Listening starts its own server and not Mic input's;
// Mic input starts its own. Without one, Listening uses Mic input's server, as before.
#[test]
fn each_switch_starts_the_server_it_uses() {
    let run = Run::start("asr_mic", "asr_listen");
    run.turn_on(LISTENING);
    assert!(run.ran("asr_listen"), "Listening started its own server");
    assert!(!run.ran("asr_mic"), "and not Mic input's");
    run.turn_on(MIC);
    assert!(run.ran("asr_mic"), "Mic input started its own");
    run.ui.stop();

    for listening in ["", "asr_mic"] {
        let run = Run::start("asr_mic", listening);
        run.turn_on(LISTENING);
        assert!(run.ran("asr_mic"), "one server for both ({listening:?})");
        assert_eq!(run.state()["asr_listening"]["generation"], 0, "Listening's own server never started ({listening:?})");
        run.ui.stop();
    }
}

// #1396 (decided on 2026-11-28): the switches always start the bundled servers their feature needs
// and stop the ones they started once no source uses them; no setting turns that off. With the
// first-run setup's own setup (a model of Listening's own) and the choice not to start the servers
// that an earlier version saved, Listening starts its own server and turns its switch on as far as
// the stand-in lets it, and turning it off stops that server again.
#[test]
fn listening_starts_and_stops_its_own_server_whatever_an_earlier_version_saved() {
    let run = Run::saved_with_start_server_off("asr_mic", "asr_listen");
    assert!(run.ui.ok("/get/data/realtime_asr_settings", None).get("start_server").is_none(), "the old choice is left out");
    let answer = run.turn_on(LISTENING);
    let reason = answer["result"]["details"]["reason"].as_str().unwrap_or_default().to_string();
    // The stand-in does not speak the Realtime API, so the session itself may fail; what matters is
    // that the switch did not stop at its server.
    assert!(!reason.starts_with("speech_server_"), "{answer}");
    assert!(run.ran("asr_listen"), "Listening started its own server");
    assert!(!run.ran("asr_mic"), "and not Mic input's");
    let listening = &run.state()["asr_listening"];
    assert!(listening["generation"].as_u64() > Some(0), "{listening}");
    assert_eq!(run.ui.ok("/set/disable/transcription_receive", None), false);
    common::net::eventually("Listening's server stops once nothing uses it", || down(&run.state()["asr_listening"]));
    run.ui.stop();
}

// #1154 ("B" of the model decided on 2026-11-28): with the choice on, the launch starts the server
// of each switch, Mic input's and Listening's own, and turns no switch on. Each switch takes its own
// server over when it is turned on, without a second start, and stops it when it is turned off, as
// one it started (#1396); a server the launch started for the other switch stays until that one
// takes it. Off (the default), the launch starts nothing.
#[test]
fn the_launch_starts_each_switchs_server_and_the_switch_takes_it_over() {
    let run = Run::started_at_launch("asr_mic", "asr_listen");
    assert_eq!(run.ui.ok("/get/data/start_speech_servers_at_launch", None), true);
    common::net::eventually("both servers are ready", || {
        let state = run.state();
        state["asr"]["state"] == "ready" && state["asr_listening"]["state"] == "ready"
    });
    assert!(run.ui.backend.core().listening_model_busy());
    let endpoint = "/set/data/speech_server_settings";
    let before = run.ui.ok("/get/data/speech_server_settings", None);
    let clear = json!({
        "profiles": {"asr": {"listening_model": ""}},
        "expected_listening_model": before["profiles"]["asr"]["listening_model"],
    });
    let busy = run.ui.request(endpoint, Some(clear.clone()));
    assert_eq!((busy["status"].clone(), error_code(&busy)), (json!(409), "model_target_busy"));
    assert_eq!(run.ui.ok("/get/data/speech_server_settings", None), before);
    let (mic, listening) = (run.process("asr_mic"), run.process("asr_listen"));
    assert!(!mic.is_empty() && !listening.is_empty(), "both servers ran");
    let turned_on = |line: &Value| line["endpoint"].as_str().is_some_and(|endpoint| endpoint.starts_with("/set/enable/transcription_"));
    assert!(!run.ui.lines().iter().any(turned_on), "no switch turned on");

    let answer = run.turn_on(LISTENING);
    let reason = answer["result"]["details"]["reason"].as_str().unwrap_or_default().to_string();
    assert!(!reason.starts_with("speech_server_"), "{answer}");
    assert_eq!(run.process("asr_listen"), listening, "Listening used the launch's server");
    assert_eq!(run.ui.ok("/set/disable/transcription_receive", None), false);
    common::net::eventually("Listening's server stops with its switch", || down(&run.state()["asr_listening"]));
    assert_eq!(run.state()["asr"]["state"], "ready", "Mic input's server waits for its own switch");

    common::net::eventually("Listening can share the mic model again", || !run.ui.backend.core().listening_model_busy());
    assert!(run.ui.backend.core().recognition_models_busy());
    let saved = run.ui.ok(endpoint, Some(clear));
    assert_eq!(saved["profiles"]["asr"]["listening_model"], "");
    assert_eq!(saved["profiles"]["asr"]["model"], before["profiles"]["asr"]["model"]);
    assert_eq!(run.process("asr_mic"), mic);

    run.turn_on(MIC);
    assert_eq!(run.process("asr_mic"), mic, "Mic input used the launch's server");
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    common::net::eventually("Mic input's server stops with its switch", || down(&run.state()["asr"]));
    run.ui.stop();

    let run = Run::start("asr_mic", "asr_listen");
    assert_eq!(run.ui.ok("/get/data/start_speech_servers_at_launch", None), false);
    run.ui.stop();
}

#[test]
fn sharing_an_unset_mic_model_keeps_the_listening_override() {
    let run = Run::start("", "asr_listen");
    let endpoint = "/set/data/speech_server_settings";
    for mic in ["", "  "] {
        let before = run.ui.ok(endpoint, Some(json!({"profiles":{"asr":{"model":mic}}})));
        let path = &before["profiles"]["asr"]["listening_model"];
        assert_ne!(path, "");
        let reply = run.ui.request(endpoint, Some(json!({
            "profiles": {"asr": {"listening_model": ""}},
            "expected_listening_model": path,
        })));
        assert_eq!((reply["status"].clone(), error_code(&reply)), (json!(409), "realtime_asr_model_missing"));
        assert_eq!(run.ui.ok("/get/data/speech_server_settings", None), before);
    }
    run.ui.stop();
}

#[test]
fn clearing_listenings_override_rejects_an_intervening_edit() {
    let run = Run::start("asr_mic", "asr_listen");
    let endpoint = "/set/data/speech_server_settings";
    let before = run.ui.ok("/get/data/speech_server_settings", None);
    let mut clear = json!({
        "profiles": {"asr": {"listening_model": ""}},
        "expected_listening_model": before["profiles"]["asr"]["listening_model"],
    });
    let edited = run.ui.ok(endpoint, Some(json!({"profiles":{"asr":{"listening_model":" newer.gguf "}}})));
    let stale = run.ui.request(endpoint, Some(clear.clone()));
    assert_eq!((stale["status"].clone(), error_code(&stale)), (json!(409), "settings_changed"));
    assert_eq!(run.ui.ok("/get/data/speech_server_settings", None), edited);
    clear["expected_listening_model"] = json!(" newer.gguf ");
    let saved = run.ui.ok(endpoint, Some(clear));
    assert_eq!(saved["profiles"]["asr"]["listening_model"], "");
    assert_eq!(saved["profiles"]["asr"]["model"], before["profiles"]["asr"]["model"]);
    run.ui.stop();
}

// #1154: with Listening on Mic input's model, the launch starts the one server both use.
#[test]
fn the_launch_starts_one_server_for_a_shared_model() {
    let run = Run::started_at_launch("asr_mic", "");
    common::net::eventually("Mic input's server is ready", || run.state()["asr"]["state"] == "ready");
    assert!(run.ui.backend.core().recognition_models_busy());
    for target in ["asr", "vad", "diarization"] {
        assert!(run.ui.backend.core().model_target_busy(target));
    }
    assert!(!run.ui.backend.core().model_target_busy("japanese"));
    assert_eq!(run.state()["asr_listening"]["generation"], 0, "Listening's own server never started");
    run.ui.stop();
}

// Decision 3 of #1242: Listening's own model that does not fit in memory beside Mic input's is
// refused with its own reason, so that the switch can offer one model for both; nothing else
// changes. Alone, the same failure is the server's own.
#[test]
fn listening_is_refused_when_its_model_does_not_fit_beside_mic_inputs() {
    let run = Run::start("asr_mic", "asr_oom");
    let mic = run.ui.request("/run/start_speech_server", Some(json!({ "profile": "asr", "generation": 0 })));
    assert_eq!(mic["status"], 200, "{mic}");
    common::net::eventually("Mic input's server is ready", || run.state()["asr"]["state"] == "ready");
    let answer = run.turn_on(LISTENING);
    assert_eq!(error_code(&answer), "TRANSCRIPTION_RECEIVE_NOT_READY", "{answer}");
    assert_eq!(answer["result"]["details"]["reason"], "realtime_asr_models_do_not_fit", "{answer}");
    assert_eq!(run.state()["asr"]["state"], "ready", "Mic input's server is left as it was");
    run.ui.stop();

    let run = Run::start("asr_mic", "asr_oom");
    let answer = run.turn_on(LISTENING);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_out_of_memory", "{answer}");
    run.ui.stop();
}

// The settings page lists the models of the server a source uses: Listening's own server, once
// it runs, for `{"source": "speaker"}`.
#[test]
fn the_models_list_is_that_of_the_sources_server() {
    let run = Run::start("asr_mic", "asr_listen");
    for profile in ["asr", "asr_listening"] {
        let started = run.ui.request("/run/start_speech_server", Some(json!({ "profile": profile, "generation": 0 })));
        assert_eq!(started["status"], 200, "{started}");
    }
    common::net::eventually("both servers are ready", || {
        let state = run.state();
        state["asr"]["state"] == "ready" && state["asr_listening"]["state"] == "ready"
    });
    let state = run.state();
    let mic = run.ui.ok("/get/data/realtime_asr_models", None);
    let listening = run.ui.ok("/get/data/realtime_asr_models", Some(json!({ "source": "speaker" })));
    assert_eq!(mic["base_url"], state["asr"]["base_url"], "{mic}");
    assert_eq!(listening["base_url"], state["asr_listening"]["base_url"], "{listening}");
    let refused = run.ui.request("/get/data/realtime_asr_models", Some(json!({ "source": "game" })));
    assert_eq!((refused["status"].clone(), error_code(&refused)), (json!(400), "realtime_source_invalid"));
    run.ui.stop();
}

// #1340: Mic input's switch waits for its server holding the talk lock, which the end of the run
// takes before it closes realtime recognition. The end stops the wait instead of waiting for it
// until the server's own start timeout, and the switch is answered as a stale start.
#[test]
fn the_end_of_the_run_does_not_wait_for_a_switch_that_waits_for_its_server() {
    // `gate` never says it is ready (no `.go` is written), and its start timeout is far beyond
    // the stop's limit, so only the stop can end the switch's wait.
    let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
    let mark = run.ui.send(MIC, None);
    common::net::eventually("Mic input's server is launched", || run.ran("asr_gate"));
    let stopping = Instant::now();
    assert!(
        run.ui.backend.kill_and_wait(Duration::from_secs(20)),
        "the end of the run waited for the switch ({:?})",
        stopping.elapsed()
    );
    let answer = run.ui.wait_from(mark, "the switch's answer", |line| line["endpoint"] == MIC);
    assert_eq!(answer["result"]["details"]["reason"], "realtime_stale_start", "{answer}");
    run.ui.stop();
}

// #1393: while a switch waits for the server it started, the source's state says how far the
// start has come (`server_stage`), and the other source's says nothing. The source's stop, which
// does not wait behind the switch's start as its OFF does, ends the wait as a stale start and
// leaves no stage behind; the next ON waits again, and once the server is ready the stage gives
// way to the session's own state.
#[test]
fn a_switch_that_waits_for_its_server_says_how_far_it_has_come() {
    let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
    let stages = || {
        let state = run.ui.ok("/get/data/realtime_asr_state", None);
        (state["mic"]["server_stage"].clone(), state["speaker"]["server_stage"].clone())
    };
    assert_eq!(stages(), (Value::Null, Value::Null));
    let mark = run.ui.send(MIC, None);
    common::net::eventually("Mic input's wait says the model loads", || stages() == (json!("loading"), Value::Null));
    run.ui.ok("/run/stop_realtime_asr", Some(json!({ "source": "mic" })));
    let answer = run.ui.wait_from(mark, "the switch's answer", |line| line["endpoint"] == MIC);
    assert_eq!(answer["result"]["details"]["reason"], "realtime_stale_start", "{answer}");
    assert_eq!(stages(), (Value::Null, Value::Null));
    common::net::eventually("the cancelled start's server stops", || run.state()["asr"]["state"] == "stopped");
    let mark = run.ui.send(MIC, None);
    common::net::eventually("the next ON waits again", || stages() == (json!("loading"), Value::Null));
    std::fs::write(run.models.path().join("asr_gate.gguf.go"), b"").unwrap();
    run.ui.wait_from(mark, "the switch's answer", |line| line["endpoint"] == MIC);
    assert_eq!(stages(), (Value::Null, Value::Null));
    run.ui.stop();
}

// #1393: a start refused while its switch waited for its server (here the server fails to load its
// model) leaves no stage behind: the switch says its refusal, not a wait.
#[test]
fn a_refused_start_leaves_no_stage_behind() {
    let run = Run::start("asr_oom", "");
    let answer = run.turn_on(MIC);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_out_of_memory", "{answer}");
    let state = run.ui.ok("/get/data/realtime_asr_state", None);
    assert_eq!((state["mic"]["server_stage"].clone(), state["speaker"]["server_stage"].clone()), (Value::Null, Value::Null), "{state}");
    run.ui.stop();
}

// #1476: what the main switches read of Settings' requests. Settings turns a switch off while it is
// open (`{"reason": "settings_pause"}`) and on again when it closes (`{"reason": "settings_resume"}`).
// A switch it paused, whose bundled server Settings then stopped, is not turned on again: the
// resume answers false and starts nothing, once. Any other OFF is a plain OFF, and any other ON a
// plain ON that starts the server again. The other fields of a request are not read.
#[test]
fn a_switch_settings_paused_stays_off_once_settings_stopped_its_server() {
    let pause = json!({ "reason": "settings_pause" });
    let resume = json!({ "reason": "settings_resume" });
    for (off, on, resumed) in [
        (pause.clone(), resume.clone(), false),
        (json!({ "reason": "settings_pause", "other": 1 }), json!({ "reason": "settings_resume", "other": 1 }), false),
        (json!({ "reason": "Settings_pause" }), resume.clone(), true),
        (json!({ "reason": 1 }), resume.clone(), true),
        (json!("settings_pause"), resume.clone(), true),
        (Value::Null, resume.clone(), true),
        (pause.clone(), json!({ "reason": "settings_resume " }), true),
        (pause.clone(), json!("settings_resume"), true),
        (pause.clone(), Value::Null, true),
    ] {
        let run = Run::start("asr_mic", "");
        // Started from Settings, the server stays when the switch's start fails (the stand-in
        // lists no models), and it is Settings' to stop.
        run.ui.ok("/run/start_speech_server", Some(json!({ "profile": "asr", "generation": 0 })));
        common::net::eventually("Mic input's server is ready", || run.state()["asr"]["state"] == "ready");
        run.turn_on(MIC);
        let answer = run.ui.request("/set/disable/transcription_send", Some(off.clone()));
        assert_eq!((answer["status"].clone(), answer["result"].clone()), (json!(200), json!(false)), "{off}");
        run.ui.ok("/run/stop_speech_server", Some(json!({ "profile": "asr" })));
        common::net::eventually("the server stopped", || run.state()["asr"]["state"] == "stopped");
        std::fs::remove_file(run.models.path().join("asr_mic.gguf.started")).unwrap();
        let answer = run.ui.request(MIC, Some(on.clone()));
        if resumed {
            assert!(run.ran("asr_mic"), "{off} then {on} starts the server again: {answer}");
        } else {
            assert_eq!((answer["status"].clone(), answer["result"].clone()), (json!(200), json!(false)), "{off} then {on}");
            assert!(!run.ran("asr_mic"), "{off} then {on} starts nothing");
            run.ui.request(MIC, Some(on.clone()));
            assert!(run.ran("asr_mic"), "the next {on} is a plain ON");
        }
        run.ui.stop();
    }
}

/// Points Mic input's model at `path` and saves the settings, as the Settings page does.
fn use_mic_model(run: &Run, path: &str) {
    let mut settings = run.ui.ok("/get/data/speech_server_settings", None);
    settings.as_object_mut().unwrap().remove("profile_order");
    settings["profiles"]["asr"]["model"] = json!(path);
    run.ui.ok("/set/data/speech_server_settings", Some(settings));
}

/// The file of the catalog's first recognition model where a download publishes it, written with
/// `content`, and that model's id.
fn published_recognizer(run: &Run, content: &[u8]) -> (String, String) {
    let catalog = run.ui.ok("/get/data/model_download_catalog", None);
    let row = catalog["models"].as_array().unwrap().iter().find(|row| row["target"] == "asr").unwrap().clone();
    let folder = Path::new(row["destination"].as_str().unwrap()).to_path_buf();
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(row["artifacts"][0]["filename"].as_str().unwrap());
    std::fs::write(&path, content).unwrap();
    (row["id"].as_str().unwrap().to_owned(), path.to_str().unwrap().to_owned())
}

fn unreadable(run: &Run) -> Value {
    run.ui.ok("/get/data/model_download_state", None)["unreadable"].clone()
}

// #517: a model file speech.cpp cannot read refuses the switch with its own reason, not the general
// one, and when the catalog published that file, its download is marked to be got again. Nothing is
// downloaded or removed: the download asks for the consent first. (The stand-in reads a file that
// begins with "GGUF DAMAGED" as speech.cpp reads one cut short.)
#[test]
fn a_model_file_the_server_cannot_read_is_named_and_its_download_marked() {
    let run = Run::start("asr_mic", "");
    // A model of one's own: the reason, and nothing to mark.
    let own = run.models.path().join("asr_own.gguf");
    std::fs::write(&own, b"GGUF DAMAGED").unwrap();
    use_mic_model(&run, own.to_str().unwrap());
    let answer = run.turn_on(MIC);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_model_unreadable", "{answer}");
    assert_eq!(unreadable(&run), json!([]));

    // The catalog's file: marked by the time the switch is refused.
    let (id, path) = published_recognizer(&run, b"GGUF DAMAGED");
    use_mic_model(&run, &path);
    let answer = run.turn_on(MIC);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_model_unreadable", "{answer}");
    assert_eq!(unreadable(&run), json!([id]));
    assert_eq!(std::fs::read(&path).unwrap(), b"GGUF DAMAGED", "the file stays as it is");
    run.ui.stop();
}

// #2006: a model file that a later speech.cpp reads, or of a kind this one does not run, refuses the
// switch with a reason of its own. It is not damaged, so its download is not marked: getting it again
// would not help. (The stand-in reads a file that begins with "GGUF NEWER" or "GGUF FOREIGN" as
// speech.cpp 0.15.0 reads such files.)
#[test]
fn a_model_file_for_another_speech_cpp_is_told_apart_and_its_download_left_unmarked() {
    let run = Run::start("asr_mic", "");
    let (_, path) = published_recognizer(&run, b"GGUF NEWER");
    use_mic_model(&run, &path);
    let answer = run.turn_on(MIC);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_model_too_new", "{answer}");
    assert_eq!(unreadable(&run), json!([]));
    std::fs::write(&path, b"GGUF FOREIGN").unwrap();
    let answer = run.turn_on(MIC);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_model_unsupported", "{answer}");
    assert_eq!(unreadable(&run), json!([]));
    run.ui.stop();
}

// #517: a catalog file that does not begin as GGUF (damaged at its start) is refused before any
// server starts, as before, and its download is marked too.
#[test]
fn a_downloaded_file_that_is_not_gguf_is_refused_and_its_download_marked() {
    let run = Run::start("asr_mic", "");
    let (id, path) = published_recognizer(&run, b"\0\0\0\0 not a model");
    use_mic_model(&run, &path);
    let answer = run.turn_on(MIC);
    assert_eq!(answer["result"]["details"]["reason"], "speech_server_model_invalid", "{answer}");
    assert_eq!(unreadable(&run), json!([id]));
    run.ui.stop();
}

// #517: a server that ends because it cannot read its model marks the download whoever started it,
// here Settings' Start, with no switch waiting for it.
#[test]
fn a_server_started_from_settings_marks_the_download_it_cannot_read() {
    let run = Run::start("asr_mic", "");
    let (id, path) = published_recognizer(&run, b"GGUF DAMAGED");
    use_mic_model(&run, &path);
    let generation = run.state()["asr"]["generation"].clone();
    run.ui.ok("/run/start_speech_server", Some(json!({ "profile": "asr", "generation": generation })));
    common::net::eventually("the download is marked", || unreadable(&run) == json!([id]));
    assert_eq!(run.state()["asr"]["error_code"], "speech_server_model_unreadable");
    run.ui.stop();
}

/// A local Talk AI service that says it is ready and then listens until the run ends.
fn talk_service() -> String {
    use tungstenite::Message;
    let listen = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listen.local_addr().unwrap());
    std::thread::spawn(move || {
        let Ok((stream, _)) = listen.accept() else { return };
        let Ok(mut socket) = tungstenite::accept(stream) else { return };
        let _ = socket.send(Message::text(r#"{"type":"session.created","session":{}}"#));
        let _ = socket.read();
        let _ = socket.send(Message::text(r#"{"type":"session.updated","session":{}}"#));
        while socket.read().is_ok_and(|message| !message.is_close()) {}
    });
    address
}

// #1344: Talk AI takes the microphone from Mic input's switch while the switch still waits for its
// server, without waiting for that wait (the talk lock used to be held across it, up to the
// server's start timeout). The switch gives up, the recognition stays refused while the
// conversation holds the microphone, and the end of the run does not wait for either.
#[test]
fn talk_ai_takes_the_microphone_from_a_switch_that_waits_for_its_server() {
    let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
    let address = talk_service();
    run.ui.ok("/set/data/experimental_features", Some(json!({"talk_ai_conversation": true})));
    run.ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    run.ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    let session = run.ui.ok(
        "/set/enable/talk_ai",
        Some(json!({ "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": { "audio": true } })),
    );
    common::net::eventually("the conversation is ready", || run.ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");

    let mark = run.ui.send(MIC, None);
    common::net::eventually("Mic input's server is launched", || run.ran("asr_gate"));
    let asked = Instant::now();
    let audio = run.ui.request(
        "/set/enable/talk_ai_audio",
        Some(json!({ "session_id": session["session_id"], "indicator_visible": true })),
    );
    assert_eq!(audio["status"], 200, "{audio}");
    assert!(asked.elapsed() < Duration::from_secs(5), "Talk AI waited for the switch ({:?})", asked.elapsed());
    // The switch goes back and says why, as when it is turned on during the conversation.
    let switch = run.ui.wait_from(mark, "the switch's answer", |line| line["endpoint"] == MIC);
    assert_eq!((switch["status"].clone(), error_code(&switch)), (json!(409), "talk_microphone_in_use"), "{switch}");
    // `sending_audio` turns true when the conversation's audio thread, which starts after
    // `/set/enable/talk_ai_audio` has answered, gets its first audio from the microphone (#1073).
    common::net::eventually("the conversation sends the microphone's audio", || run.ui.ok("/get/data/talk_ai_status", None)["sending_audio"] == true);

    let refused = run.ui.request(MIC, None);
    assert_eq!((refused["status"].clone(), error_code(&refused)), (json!(409), "talk_microphone_in_use"), "{refused}");

    let stopping = Instant::now();
    assert!(run.ui.backend.kill_and_wait(Duration::from_secs(20)), "the end of the run waited ({:?})", stopping.elapsed());
    run.ui.stop();
}

// #1344: the other way round. While a conversation holds the microphone, Mic input's switch is
// refused at once; once the conversation ends, the switch starts its server again.
#[test]
fn the_switch_is_refused_while_talk_ai_holds_the_microphone_and_works_after() {
    let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
    let address = talk_service();
    run.ui.ok("/set/data/experimental_features", Some(json!({"talk_ai_conversation": true})));
    run.ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
    run.ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
    let session = run.ui.ok(
        "/set/enable/talk_ai",
        Some(json!({ "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": { "audio": true } })),
    );
    common::net::eventually("the conversation is ready", || run.ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");
    run.ui.ok("/set/enable/talk_ai_audio", Some(json!({ "session_id": session["session_id"], "indicator_visible": true })));

    let refused = run.ui.request(MIC, None);
    assert_eq!(error_code(&refused), "talk_microphone_in_use", "{refused}");
    assert!(!run.ran("asr_gate"), "a refused switch starts no server");

    run.ui.ok("/set/disable/talk_ai", None);
    let mark = run.ui.send(MIC, None);
    common::net::eventually("Mic input's server is launched", || run.ran("asr_gate"));
    assert!(run.ui.backend.kill_and_wait(Duration::from_secs(20)));
    let switch = run.ui.wait_from(mark, "the switch's answer", |line| line["endpoint"] == MIC);
    assert_eq!(switch["result"]["details"]["reason"], "realtime_stale_start", "{switch}");
    run.ui.stop();
}

// #1344: the end of the run comes while Mic input's switch waits for its server and Talk AI takes
// the microphone from it, both still in flight. The stop neither waits for them nor deadlocks
// with them, a few times over to give the races a chance.
#[test]
fn the_run_ends_at_once_while_a_switch_and_talk_ai_take_the_microphone() {
    for round in 0..3 {
        let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
        let address = talk_service();
        run.ui.ok("/set/data/experimental_features", Some(json!({"talk_ai_conversation": true})));
        run.ui.ok("/set/data/talk_ai_provider", Some(json!("vllm_omni")));
        run.ui.ok("/set/data/talk_ai_local_url", Some(json!(address)));
        let session = run.ui.ok(
            "/set/enable/talk_ai",
            Some(json!({ "provider": "vllm_omni", "destination": address, "indicator_visible": true, "consent": { "audio": true } })),
        );
        common::net::eventually("the conversation is ready", || run.ui.ok("/get/data/talk_ai_status", None)["phase"] == "ready");
        run.ui.send(MIC, None);
        common::net::eventually("Mic input's server is launched", || run.ran("asr_gate"));
        run.ui.send("/set/enable/talk_ai_audio", Some(json!({ "session_id": session["session_id"], "indicator_visible": true })));
        let stopping = Instant::now();
        assert!(run.ui.backend.kill_and_wait(Duration::from_secs(20)), "round {round}: the end of the run waited ({:?})", stopping.elapsed());
        assert!(stopping.elapsed() < Duration::from_secs(10), "round {round}: the stop took {:?}", stopping.elapsed());
        run.ui.stop();
    }
}

#[test]
fn a_normal_off_cancels_the_bundled_server_wait() {
    let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
    run.ui.send(MIC, None);
    common::net::eventually("the switch waits for its server", || run.ran("asr_gate"));
    assert_eq!(run.ui.ok("/set/disable/transcription_send", None), false);
    common::net::eventually("the server stops", || down(&run.state()["asr"]));
    run.ui.stop();
}

#[test]
fn stopping_listening_does_not_refuse_a_separate_microphone_resume() {
    for stop in [false, true] {
        let run = Run::start("asr_mic", "asr_speaker");
        run.ui.ok(
            "/set/disable/transcription_send",
            Some(json!({"reason":"settings_pause"})),
        );
        if stop {
            run.ui.ok(
                "/run/stop_speech_server",
                Some(json!({"profile":"asr_listening"})),
            );
        }
        let _ = run
            .ui
            .request(MIC, Some(json!({"reason":"settings_resume"})));
        let ran = run.ran("asr_mic");
        run.ui.stop();
        assert!(ran);
    }
}

#[test]
fn listening_checks_the_server_it_would_use_at_resume() {
    for stopped in ["asr", "asr_listening"] {
        let run = Run::start("asr_mic", "asr_speaker");
        run.ui.ok("/set/disable/transcription_receive", Some(json!({"reason":"settings_pause"})));
        run.ui.ok("/run/stop_speech_server", Some(json!({"profile": stopped})));
        let mut settings = run.ui.ok("/get/data/speech_server_settings", None);
        settings.as_object_mut().unwrap().remove("profile_order");
        settings["profiles"]["asr"]["listening_model"] = json!("");
        run.ui.ok("/set/data/speech_server_settings", Some(settings));
        run.ui.request(LISTENING, Some(json!({"reason":"settings_resume"})));
        assert_eq!(run.ran("asr_mic"), stopped != "asr");
        run.ui.stop();
    }
}

#[test]
fn a_refused_resume_does_not_need_a_default_microphone() {
    let run = Run::start("asr_mic", "");
    run.ui.ok("/set/disable/transcription_send", Some(json!({"reason":"settings_pause"})));
    run.ui.ok("/run/stop_speech_server", Some(json!({"profile":"asr"})));
    run._capture.set_default(Source::Mic, None);
    assert_eq!(run.ui.ok(MIC, Some(json!({"reason":"settings_resume"}))), false);
    assert!(!run.ran("asr_mic"));
    run.ui.stop();
}

#[test]
fn changing_listenings_model_while_the_shared_server_loads_cancels_the_resume() {
    let run = Run::with_start_timeout("asr_gate", "", Duration::from_secs(120));
    run.ui.ok("/set/disable/transcription_receive", Some(json!({"reason":"settings_pause"})));
    let mark = run.ui.send(LISTENING, Some(json!({"reason":"settings_resume"})));
    common::net::eventually("the shared server starts loading", || run.ran("asr_gate"));
    let mut settings = run.ui.ok("/get/data/speech_server_settings", None);
    settings.as_object_mut().unwrap().remove("profile_order");
    let model = run.models.path().join("listening.gguf");
    std::fs::copy(run.models.path().join("asr_gate.gguf"), &model).unwrap();
    settings["profiles"]["asr"]["listening_model"] = json!(model.canonicalize().unwrap());
    run.ui.ok("/set/data/speech_server_settings", Some(settings));
    let answer = run.ui.wait_from(mark, "the old start is stale", |line| line["endpoint"] == LISTENING);
    assert_eq!(answer["result"]["details"]["reason"], "realtime_stale_start", "{answer}");
    common::net::eventually("the shared server stops", || down(&run.state()["asr"]));
    assert!(!run.ran("listening"));
    run.turn_on(LISTENING);
    assert!(run.ran("listening"));
    run.ui.stop();
}

#[test]
fn planned_mic_reuses_the_launch_server_and_releases_it_after_session_failure() {
    let run = Run::configured("asr_mic", "", Duration::from_secs(10), true, true, true);
    common::net::eventually("launch server ready", || run.state()["asr"]["state"] == "ready");
    let process = run.process("asr_mic");
    assert!(!process.is_empty());
    assert!(run.ui.backend.core().recognition_models_busy());
    // The stand-in cannot accept the realtime handshake.
    run.turn_on(MIC);
    common::net::eventually("failed session releases server", || run.state()["asr"]["state"] == "stopped");
    assert_eq!(run.process("asr_mic"), process);
    assert!(!run.ui.backend.core().recognition_models_busy());
    run.ui.stop();
}
