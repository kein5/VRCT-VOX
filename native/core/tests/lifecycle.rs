//! Start-up and shut-down over the connection the UI uses (Issue #285: 起動と終了).

mod common;

use common::{Setup, Ui, error_code};
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use astarot_core::config::Platform;
use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};

#[test]
fn start_up_sends_its_notifications_in_order_and_then_opens_every_endpoint() {
    let ui = Ui::start();
    let snapshot = ui.ready();
    let lines = ui.lines();
    let names: Vec<&str> = lines.iter().map(|l| l["endpoint"].as_str().unwrap_or("")).collect();
    let position = |endpoint: &str| names.iter().position(|n| *n == endpoint).unwrap_or_else(|| panic!("{endpoint} was sent"));
    assert_eq!(lines[position("/run/connected_network")]["result"], Value::Null, "nothing probed without a download due");
    let progress: Vec<Value> = ui.on(0, "/run/initialization_progress").iter().map(|l| l["result"].clone()).collect();
    assert_eq!(progress, [json!(1), json!(2), json!(3), json!(4)]);
    assert!(position("/run/connected_network") < position("/run/initialization_progress"));
    assert!(position("/run/enable_ai_models") < position("/run/selected_translation_engines"));
    assert!(position("/run/translation_engines") < position("/run/initialization_complete"));

    // The snapshot holds the /get/data endpoints, without those that reach outside.
    assert_eq!(snapshot["/get/data/version"], common::VERSION);
    assert_eq!(snapshot["/get/data/ui_language"], "en");
    assert!(snapshot.get("/get/data/available_releases").is_none());
    assert!(snapshot.get("/get/data/speech_server_devices").is_none());
    assert!(snapshot.as_object().unwrap().keys().all(|k| k.starts_with("/get/data/")));

    // An endpoint that waits for start-up now answers at once.
    assert_eq!(ui.ok("/get/data/selected_translation_engines", None), json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2" }));
    ui.stop();
}

#[test]
fn without_the_local_translation_model_ai_models_are_reported_off() {
    let ui = Ui::start();
    ui.ready();
    assert_eq!(ui.on(0, "/run/enable_ai_models")[0]["result"], false);
    assert_eq!(ui.on(0, "/run/translation_engines").last().unwrap()["result"], json!([]), "no engine is offered");
    ui.stop();

    let services = Setup::default().services.with(|s| {
        s.translation.weight_available = Arc::new(|weight| weight == "m2m100_418M-ct2-int8");
    });
    let ui = Ui::with(Setup { services, ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(ui.on(0, "/run/enable_ai_models")[0]["result"], true);
    assert_eq!(snapshot["/get/data/selectable_ctranslate2_weight_type_dict"]["m2m100_418M-ct2-int8"], true);
    assert_eq!(snapshot["/get/data/selectable_ctranslate2_weight_type_dict"]["m2m100_1.2B-ct2-int8"], false);
    let engines = ui.on(0, "/run/translation_engines").last().unwrap()["result"].clone();
    assert!(engines.as_array().unwrap().contains(&json!("CTranslate2")), "{engines}");
    ui.stop();
}

#[test]
fn shutdown_answers_and_keeps_the_settings_for_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/set/data/ui_language", Some(json!("ja"))), "ja");
    assert_eq!(ui.ok("/set/data/transparency", Some(json!(70))), 70);
    assert_eq!(ui.ok("/run/shutdown", None), true);
    assert_eq!(ui.saved()["UI_LANGUAGE"], "ja", "saved at shutdown, without waiting for the 2 s delay");
    assert_eq!(ui.saved()["TRANSPARENCY"], 70);
    ui.stop();

    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/ui_language"], "ja");
    assert_eq!(snapshot["/get/data/transparency"], 70);
    ui.stop();
}

#[test]
fn a_change_is_saved_two_seconds_after_the_last_one() {
    let ui = Ui::start();
    ui.ready();
    // The delay starts after the change arrives, so it is measured from before it is sent: the
    // save can come later on a loaded machine, never sooner. Only its lower bound is checked.
    let sent = Instant::now();
    ui.ok("/set/data/font_family", Some(json!("Noto Sans JP")));
    let font = || ui.saved()["FONT_FAMILY"].clone();
    let early = font();
    if sent.elapsed() < Duration::from_secs(2) {
        assert_eq!(early, "Yu Gothic UI", "not yet");
    }
    let deadline = Instant::now() + common::TIMEOUT;
    while font() != "Noto Sans JP" {
        assert!(Instant::now() < deadline, "the delayed save did not come");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(sent.elapsed() >= Duration::from_secs(2), "saved after {:?}, before the 2 s delay", sent.elapsed());
    // Some settings are saved at once.
    ui.ok("/set/data/main_window_geometry", Some(json!({ "x_pos": 5, "y_pos": 6, "width": 900, "height": 700 })));
    assert_eq!(ui.saved()["MAIN_WINDOW_GEOMETRY"]["x_pos"], 5);
    // The settings window keeps a place of its own, saved the same way (#1236).
    ui.ok("/set/data/settings_window_geometry", Some(json!({ "x_pos": 40, "y_pos": 50, "width": 800, "height": 600 })));
    let saved = ui.saved();
    assert_eq!(saved["SETTINGS_WINDOW_GEOMETRY"], json!({ "x_pos": 40, "y_pos": 50, "width": 800, "height": 600 }));
    assert_eq!(saved["MAIN_WINDOW_GEOMETRY"]["x_pos"], 5, "each window's own");
    ui.stop();
}

#[test]
fn the_backend_stops_itself_when_the_watchdog_is_not_fed() {
    // The timeout is far above the feeding interval: a loaded machine may answer a feed late,
    // and the test is about stopping when no feed comes at all.
    let ui = Ui::with(Setup { watchdog: Some((Duration::from_secs(6), Duration::from_millis(100))), ..Setup::default() });
    ui.ready();
    for _ in 0..8 {
        ui.ok("/run/feed_watchdog", None);
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(ui.wait_exit(Duration::from_millis(100)), None, "fed: still running");
    assert_eq!(ui.wait_exit(Duration::from_secs(20)), Some(0), "not fed: a graceful stop");
}

#[test]
fn a_start_up_that_panics_ends_the_run_so_the_ui_can_say_it_could_not_start() {
    let services = Setup::default().services.with(|s| {
        s.translation.weight_available = Arc::new(|_| panic!("a start-up step failed"));
    });
    let dir = tempfile::tempdir().unwrap();
    let ui = Ui::with(Setup { services, dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    assert_eq!(ui.wait_exit(Duration::from_secs(5)), Some(astarot_core::STARTUP_FAILED_EXIT));
    assert!(ui.on(0, "/run/initialization_complete").is_empty());
    // The run is over: a request is not taken.
    let mark = ui.send("/get/data/version", None);
    std::thread::sleep(Duration::from_millis(200));
    assert!(ui.on(mark, "/get/data/version").is_empty());
    // The log says what happened, never the panic's own words.
    let errors = std::fs::read_to_string(dir.path().join("logs").join("error.log")).unwrap_or_default();
    assert!(errors.contains("The start-up stopped on an internal error"), "{errors}");
    assert!(!errors.contains("a start-up step failed"), "{errors}");
}

#[test]
fn a_start_up_that_does_not_end_in_time_ends_the_run_and_never_opens() {
    let services = Setup::default().services.with(|s| {
        s.translation.weight_available = Arc::new(|_| {
            std::thread::sleep(Duration::from_millis(1500));
            false
        });
    });
    let ui = Ui::with(Setup { services, startup_limit: Some(Duration::from_millis(200)), ..Setup::default() });
    assert_eq!(ui.wait_exit(Duration::from_secs(5)), Some(astarot_core::STARTUP_TIMEOUT_EXIT));
    // The start-up that ends later does not open the endpoints of a run that is over.
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!ui.backend.dispatcher().is_open());
}

#[test]
fn a_start_up_past_its_deadline_starts_nothing_once_it_goes_on() {
    // #427: the stop ran first; the start-up then went on and started the servers, the overlay
    // and the usage events, which nothing stopped any more.
    //
    // The order is the test's, not the clock's (#1073): the deadline passes while the start-up is
    // held in its first step, and the start-up goes on once the run has ended. With a real 200 ms
    // deadline, a 1 s step and a 5 s wait for the start-up's end, a Windows runner whose test
    // process stood still for about 6 s failed the wait.
    let (services, start_up_entered, go_on) = held_start_up();
    let ui = Ui::with(Setup { services, ..Setup::default() });
    start_up_entered.recv_timeout(common::TIMEOUT).expect("the start-up reached its first step");
    ui.backend.pass_startup_deadline();
    assert_eq!(ui.wait_exit(common::TIMEOUT), Some(astarot_core::STARTUP_TIMEOUT_EXIT));
    go_on.send(()).unwrap();
    assert_started_nothing_after_the_stop(&ui);
}

#[test]
fn a_start_up_the_ui_stopped_starts_nothing_once_it_goes_on() {
    // The UI's input closed during the start-up. The stop runs on a thread of its own; a start-up
    // that goes on at once sees it all the same (#1073).
    let (services, start_up_entered, go_on) = held_start_up();
    let ui = Ui::with(Setup { services, ..Setup::default() });
    start_up_entered.recv_timeout(common::TIMEOUT).expect("the start-up reached its first step");
    ui.backend.close_input();
    go_on.send(()).unwrap();
    assert_started_nothing_after_the_stop(&ui);
    assert_eq!(ui.wait_exit(common::TIMEOUT), Some(0));
}

#[test]
fn a_start_up_the_ui_shut_down_runs_none_of_the_requests_that_waited_for_it() {
    // `/run/shutdown` during the start-up stopped the core but did not end the run, and the
    // endpoints opened once the start-up returned: a request held for the start-up then ran on
    // the stopped core, so turning a server on could open a listener nothing stopped (#2056).
    let (services, start_up_entered, go_on) = held_start_up();
    let ui = Ui::with(Setup { services, ..Setup::default() });
    start_up_entered.recv_timeout(common::TIMEOUT).expect("the start-up reached its first step");
    let save = "/set/data/lmstudio_url";
    let held = ui.send(save, Some(json!("http://127.0.0.1:1234/v1")));
    assert_eq!(ui.ok("/run/shutdown", None), true);
    go_on.send(()).unwrap();
    assert_started_nothing_after_the_stop(&ui);
    let answers = ui.on(held, save);
    assert!(answers.iter().all(|a| a["status"] != 200), "the save ran on the stopped core: {answers:?}");
    ui.stop();
}

#[test]
fn a_stop_waits_for_the_endpoints_that_are_opening_and_one_before_keeps_them_closed() {
    // The start-up looked for a stop and then opened the endpoints: a `/run/shutdown` between the
    // two was not seen, and the requests held for the start-up ran on the stopped core (#2056).
    // Recording a stop and the check before opening now take turns. While the endpoints open, a
    // stop on another thread waits; the 0.3 s it is watched only decides whether one that does
    // not wait would be caught.
    let ui = Ui::start();
    ui.ready();
    let core = Arc::clone(ui.backend.core());
    let stopping = Arc::clone(&core);
    let opened = core.open_unless_stopping(|| {
        std::thread::spawn(move || stopping.shutdown());
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            assert!(!core.shutdown_requested(), "a stop was recorded while the endpoints opened");
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    assert!(opened);
    let until = Instant::now() + common::TIMEOUT;
    while !core.shutdown_requested() {
        assert!(Instant::now() < until, "the stop was not recorded once the endpoints had opened");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!core.open_unless_stopping(|| panic!("the endpoints opened after the stop")));
    ui.stop();
}

/// Services whose start-up is held in its first step (the local translation model's check) until
/// the test lets it go on: the services, the sign that it reached the step, and the gate.
fn held_start_up() -> (astarot_core::controller::Services, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (entered, start_up_entered) = std::sync::mpsc::channel();
    let (go_on, gate) = std::sync::mpsc::channel::<()>();
    let hold = Mutex::new(Some((entered, gate)));
    let services = Setup::default().services.with(|s| {
        s.translation.weight_available = Arc::new(move |_| {
            let first = hold.lock().unwrap().take();
            if let Some((entered, gate)) = first {
                let _ = entered.send(());
                let _ = gate.recv();
            }
            false
        });
    });
    (services, start_up_entered, go_on)
}

/// Waits for a start-up the run was stopped during to reach its end, then checks that it stopped
/// at its next check: nothing after the engines started, and the endpoints stayed closed.
fn assert_started_nothing_after_the_stop(ui: &Ui) {
    let log = || {
        ui.flush_log();
        std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap_or_default()
    };
    assert!(ui.backend.wait_startup_ended(common::TIMEOUT), "the start-up did not reach its end; process.log:\n{}", log());
    let log = log();
    assert!(log.contains("The run was stopped during the start-up"), "{log}");
    for started in ["Init Logger", "Init WebSocket Server", "Init Device Manager", "Telemetry Init"] {
        assert!(!log.contains(started), "{started} after the stop:\n{log}");
    }
    assert!(!ui.backend.dispatcher().is_open());
}

// #1797: the log writes on a thread of its own. The end of a run waits for what it was handed,
// so the cause of a failure just before the app exits is in error.log when the UI hears the end,
// even when the disk is slow to take it.
#[test]
fn a_line_handed_to_the_log_just_before_the_end_is_in_the_file_when_the_end_is_heard() {
    let ui = Ui::start();
    ui.ready();
    let log = Arc::clone(ui.backend.core().log());
    let errors = ui.dir.join("logs").join("error.log");
    let held = log.hold_files().expect("the run writes its logs");
    log.error("The last failure before the end");
    let backend = ui.backend.clone();
    let (read, at_end) = std::sync::mpsc::channel();
    // `kill` returns once the end has been heard.
    std::thread::spawn(move || {
        backend.kill();
        let _ = read.send(std::fs::read_to_string(errors).unwrap_or_default());
    });
    // A write that stalls for a while.
    std::thread::sleep(Duration::from_millis(200));
    drop(held);
    assert_eq!(ui.wait_exit(common::TIMEOUT), Some(-1));
    let text = at_end.recv_timeout(common::TIMEOUT).expect("the run ended");
    assert!(text.contains("The last failure before the end"), "{text}");
}

#[test]
fn wait_gives_the_exit_code_only_once_the_log_is_written() {
    // A host may end the process as soon as `wait` answers.
    let ui = Ui::start();
    ui.ready();
    let log = Arc::clone(ui.backend.core().log());
    let errors = ui.dir.join("logs").join("error.log");
    let held = log.hold_files().expect("the run writes its logs");
    log.error("The last failure before the end");
    let killer = ui.backend.clone();
    std::thread::spawn(move || killer.kill());
    // The end has begun, and waits for the log.
    std::thread::sleep(Duration::from_millis(100));
    let waiter = ui.backend.clone();
    let (read, at_end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let code = waiter.wait(common::TIMEOUT);
        let _ = read.send((code, std::fs::read_to_string(errors).unwrap_or_default()));
    });
    std::thread::sleep(Duration::from_millis(100));
    drop(held);
    let (code, text) = at_end.recv_timeout(common::TIMEOUT).expect("the run ended");
    assert_eq!(code, Some(-1));
    assert!(text.contains("The last failure before the end"), "{text}");
}

#[test]
fn a_log_that_cannot_write_holds_the_end_up_for_its_limit_at_most() {
    let ui = Ui::start();
    ui.ready();
    let log = Arc::clone(ui.backend.core().log());
    let held = log.hold_files().expect("the run writes its logs");
    log.error("A line the disk does not take");
    let began = Instant::now();
    // The stop that waits says that the old run's lines are not all written.
    assert!(!ui.backend.kill_and_wait(Duration::from_secs(1)));
    assert_eq!(ui.wait_exit(common::TIMEOUT), Some(-1));
    let took = began.elapsed();
    assert!(took >= astarot_core::log::FLUSH_LIMIT && took < common::TIMEOUT, "the end took {took:?}");
    drop(held);
    assert!(log.flush(common::TIMEOUT), "the line is written once the disk takes it");
}

#[test]
fn a_stop_that_waits_gives_the_log_the_rest_of_its_limit() {
    let ui = Ui::start();
    ui.ready();
    let log = Arc::clone(ui.backend.core().log());
    let errors = ui.dir.join("logs").join("error.log");
    let held = log.hold_files().expect("the run writes its logs");
    log.error("A line the disk takes late");
    let stopper = ui.backend.clone();
    let (told, stopped) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = told.send(stopper.kill_and_wait(common::TIMEOUT));
    });
    // Longer than the end of the run waits for the log.
    std::thread::sleep(astarot_core::log::FLUSH_LIMIT + Duration::from_millis(500));
    drop(held);
    assert_eq!(stopped.recv_timeout(common::TIMEOUT), Ok(true), "the old run's lines were written within the limit");
    assert!(std::fs::read_to_string(errors).unwrap_or_default().contains("A line the disk takes late"));
}

#[test]
fn a_run_started_again_waits_for_the_old_stop_and_keeps_its_log() {
    // #427: the retry started the new run while the old one was still stopping (two settings
    // savers on one config.json), and emptied process.log, losing the failed run's record.
    let dir = tempfile::tempdir().unwrap();
    let first = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    first.ready();
    assert!(first.backend.kill_and_wait(Duration::from_secs(10)), "the old run stopped");
    let log = || std::fs::read_to_string(dir.path().join("logs").join("process.log")).unwrap_or_default();
    assert!(log().contains("Shutdown"), "its stop is over before the next run starts");

    let second = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), continue_logs: true, ..Setup::default() });
    second.ready();
    second.flush_log();
    assert_eq!(log().matches("Start Initialization").count(), 2, "both runs are in process.log");
    second.stop();

    // A normal start still begins with an empty process.log.
    let third = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    third.ready();
    third.flush_log();
    assert_eq!(log().matches("Start Initialization").count(), 1);
    third.stop();
}

#[test]
fn a_start_up_within_its_limit_is_not_ended() {
    let ui = Ui::with(Setup { startup_limit: Some(Duration::from_secs(30)), ..Setup::default() });
    ui.ready();
    assert_eq!(ui.wait_exit(Duration::from_millis(300)), None);
    assert!(ui.backend.dispatcher().is_open());
    ui.stop();
}

#[test]
fn the_backend_stops_when_the_ui_input_closes_but_not_after_a_requested_shutdown() {
    let ui = Ui::start();
    ui.ready();
    ui.backend.close_input();
    assert_eq!(ui.wait_exit(Duration::from_secs(5)), Some(0));

    let ui = Ui::start();
    ui.ready();
    ui.ok("/run/shutdown", None);
    ui.backend.close_input();
    assert_eq!(ui.wait_exit(Duration::from_millis(500)), None, "the shutdown the UI asked for is already under way");
    ui.stop();
}

#[test]
fn an_unreadable_settings_file_is_kept_aside_and_reported_after_start_up() {
    let ui = Ui::with(Setup { raw: Some("{\"UI_LANGUAGE\": ".into()), ..Setup::default() });
    ui.ready();
    let notice = ui.wait_endpoint(0, "/run/config_file_unreadable");
    let backup = notice["result"]["backup"].as_str().unwrap().to_string();
    assert!(backup.contains("config.json.unreadable-"), "{backup}");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), "{\"UI_LANGUAGE\": ", "the old file is kept as it was");
    assert_eq!(ui.saved()["UI_LANGUAGE"], "en", "started with defaults");
    ui.stop();
}

// CT-13 (docs/spec/contracts.md): Tauri leaves the shortcut and migration for CPUI.
#[test]
fn tauri_leaves_quick_chat_unassigned_and_the_native_migration_pending() {
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/hotkeys"].get("open_quick_chat"), Some(&Value::Null));
    assert_eq!(ui.saved()["QUICK_CHAT_HOTKEY_MIGRATED"], json!(false));
    ui.stop();
}

// CT-13 (docs/spec/contracts.md): new hotkey actions are added unassigned.
#[test]
fn settings_of_an_older_version_are_migrated_and_the_user_is_told() {
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "Whisper",
        "UI_LANGUAGE": "zh-Hant",
        "LMSTUDIO_URL": "http://lan.example/v1",
        "CTRANSLATE2_WEIGHT_TYPE": "nllb-200-distilled-600M-ct2-int8",
        "HOTKEYS": { "toggle_translation": ["Ctrl", "T"] },
        "AUTH_KEYS": { "DeepL_API": "kept-key" },
    });
    let ui = Ui::with(Setup { saved: Some(saved), ..Setup::default() });
    let snapshot = ui.ready();
    // The removed Whisper engine loads as none since 0.6.0 (#288): the user chooses again.
    assert_eq!(snapshot["/get/data/selected_transcription_engine"], Value::Null);
    assert_eq!(snapshot.get("/get/data/local_asr_notice"), None, "the notice of 0.3 to 0.5 is gone");
    assert_eq!(snapshot["/get/data/ui_language"], "en");
    assert_eq!(snapshot["/get/data/hotkeys"]["toggle_translation"], json!(["Ctrl", "T"]));
    assert_eq!(snapshot["/get/data/hotkeys"]["toggle_tts"], Value::Null, "new actions are added unset");
    assert_eq!(snapshot["/get/data/hotkeys"]["saved_phrase_8"], Value::Null, "a saved phrase's key is added unset (#445)");

    let url = ui.wait_endpoint(0, "/set/data/lmstudio_url");
    assert_eq!((url["status"].clone(), error_code(&url)), (json!(400), "CONNECTION_LMSTUDIO_URL_INVALID"));
    assert_eq!(url["result"]["data"], "");
    let license = ui.wait_endpoint(0, "/run/ctranslate2_license_notice");
    assert_eq!(error_code(&license), "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE");
    assert_eq!(license["result"]["data"], json!({ "weight_type": "nllb-200-distilled-600M-ct2-int8", "license": "CC-BY-NC-4.0" }));
    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    assert_eq!(ui.kept_key("AUTH_KEYS", "DeepL_API"), "kept-key", "a saved key is kept even while its engine is unavailable");
    assert_eq!(saved["CTRANSLATE2_LICENSE_NOTICE_SHOWN"], true, "the notice is shown once");
    assert_eq!(saved["SELECTED_TRANSCRIPTION_ENGINE"], Value::Null);
    assert_eq!(saved["LOCAL_ASR_MIGRATION"], 2, "written for 0.5 and earlier");
    ui.stop();
}

#[test]
fn a_saved_choice_of_a_model_no_longer_offered_loads_as_the_default_and_the_user_is_told_once() {
    // #565: NLLB-200 3.3B is not offered (it will not be published). A saved choice of it fails
    // the list's check, the default is used, and the UI is told which model went and what is used.
    let saved = json!({ "CTRANSLATE2_WEIGHT_TYPE": "nllb-200-3.3B-ct2-int8" });
    let ui = Ui::with(Setup { saved: Some(saved), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_ctranslate2_weight_type"], "m2m100_418M-ct2-int8");
    let list = snapshot["/get/data/selectable_ctranslate2_weight_type_dict"].as_object().unwrap();
    assert!(!list.contains_key("nllb-200-3.3B-ct2-int8"), "{list:?}");
    let notice = ui.wait_endpoint(0, "/run/translation_model_retired");
    assert_eq!((notice["status"].clone(), error_code(&notice)), (json!(400), "WEIGHT_CTRANSLATE2_RETIRED"));
    assert_eq!(notice["result"]["data"], json!({ "weight_type": "nllb-200-3.3B-ct2-int8", "selected": "m2m100_418M-ct2-int8" }));
    ui.ok("/run/shutdown", None);
    // The file now holds the default, so the next start says nothing.
    let saved = ui.saved();
    assert_ne!(saved["CTRANSLATE2_WEIGHT_TYPE"], "nllb-200-3.3B-ct2-int8");
    ui.stop();
}

#[test]
fn a_saved_whisper_choice_loads_as_none_without_a_notice() {
    // Up to 0.5 a saved choice of the removed Whisper engine moved to speech.cpp once, with a
    // notice ([`test_local_asr_migration.py`]). That migration, its notice and the screen that
    // removed the old Whisper weights went in 0.6.0 (#288): the choice loads as none, like the
    // retired Google engine, and the realtime server stays as saved.
    //
    // [`test_local_asr_migration.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_local_asr_migration.py
    for platform in [Platform::Windows, Platform::Linux] {
        let dir = tempfile::tempdir().unwrap();
        let saved = json!({
            "SELECTED_TRANSCRIPTION_ENGINE": "Whisper",
            "LOCAL_ASR_MIGRATION": 1,
            "LOCAL_ASR_NOTICE_PENDING": true,
            "REALTIME_ASR_SETTINGS": { "server": "external" },
            "WHISPER_WEIGHT_TYPE": "small",
            "SELECTED_TRANSCRIPTION_COMPUTE_TYPE": "int8",
            "SELECTED_TRANSCRIPTION_COMPUTE_DEVICE": { "device": "cpu" },
            "MIC_NO_REPEAT_NGRAM_SIZE": 3,
            "SPEAKER_NO_REPEAT_NGRAM_SIZE": 3,
            "MIC_AVG_LOGPROB": -0.5,
        });
        let whisper = dir.path().join("data").join("weights").join("whisper").join("small");
        std::fs::create_dir_all(&whisper).unwrap();
        std::fs::write(whisper.join("model.bin"), b"weights of 0.2").unwrap();
        let ui = Ui::with(Setup { platform, saved: Some(saved), dir: Some(dir.path().to_path_buf()), ..Setup::default() });
        let snapshot = ui.ready();
        assert_eq!(snapshot["/get/data/selected_transcription_engine"], Value::Null, "{platform:?}");
        assert_eq!(ui.ok("/get/data/realtime_asr_settings", None)["server"], "external", "{platform:?}");
        // The cloud engines still filter segments with this threshold.
        assert_eq!(ui.ok("/get/data/mic_avg_logprob", None), -0.5);
        // The endpoints of the removed engine, of its notice and of its old weights are gone.
        for removed in [
            "/get/data/selectable_whisper_weight_type_dict",
            "/get/data/selected_whisper_weight_type",
            "/set/data/selected_whisper_weight_type",
            "/get/data/selected_transcription_compute_type",
            "/set/data/selected_transcription_compute_type",
            "/get/data/selectable_transcription_compute_device_list",
            "/get/data/selected_transcription_compute_device",
            "/set/data/selected_transcription_compute_device",
            "/run/download_whisper_weight",
            "/get/data/local_asr_notice",
            "/set/disable/local_asr_notice",
            "/get/data/old_whisper_weights",
            "/run/delete_old_whisper_weights",
        ] {
            assert_eq!(ui.request(removed, None)["status"], 404, "{removed}");
            assert_eq!(snapshot.get(removed), None, "{removed}");
        }
        ui.ok("/run/shutdown", None);
        let file = ui.saved();
        assert_eq!(file["LOCAL_ASR_MIGRATION"], 2, "written for 0.5 and earlier");
        assert_eq!(file["SELECTED_TRANSCRIPTION_ENGINE"], Value::Null);
        assert_eq!(file["MIC_AVG_LOGPROB"], -0.5);
        for gone in [
            "WHISPER_WEIGHT_TYPE",
            "SELECTED_TRANSCRIPTION_COMPUTE_TYPE",
            "SELECTED_TRANSCRIPTION_COMPUTE_DEVICE",
            "MIC_NO_REPEAT_NGRAM_SIZE",
            "SPEAKER_NO_REPEAT_NGRAM_SIZE",
            "LOCAL_ASR_NOTICE_PENDING",
        ] {
            assert!(file.get(gone).is_none(), "{gone} is still written");
        }
        // The old weights are left where they are.
        assert!(whisper.join("model.bin").is_file());
        ui.stop();
    }

    // A new install writes the step too.
    let ui = Ui::start();
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/selected_transcription_engine"], Value::Null);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["LOCAL_ASR_MIGRATION"], 2);
    ui.stop();
}

#[test]
fn a_settings_file_that_cannot_be_read_is_left_alone_and_never_overwritten() {
    // Not a parse failure: something the app cannot read at all (here a folder in its place).
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("config.json");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join("inside"), "kept").unwrap();
    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    ui.ready();
    assert_eq!(ui.wait_endpoint(0, "/run/config_save_failed")["result"]["reason"], "load_failed");
    ui.ok("/set/data/main_window_geometry", Some(json!({ "x_pos": 1, "y_pos": 1, "width": 900, "height": 700 })));
    ui.ok("/run/shutdown", None);
    assert!(blocked.is_dir(), "not moved aside or replaced");
    assert_eq!(std::fs::read_to_string(blocked.join("inside")).unwrap(), "kept");
    assert!(ui.on(0, "/run/config_file_unreadable").is_empty(), "nothing was moved aside");
    ui.stop();
}

#[test]
fn no_copy_before_a_migration_is_written_any_more() {
    // Up to 0.5 a file of an older step was copied to `config.json.before-migration-<step>`
    // before the local recognition migration rewrote it. There is no such migration since 0.6.0
    // (#288): the file is read and written as any other, and a copy an earlier version left stays.
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("config.json.before-migration-1");
    std::fs::write(&copy, "{\"kept\": \"from an earlier start\"}").unwrap();
    let saved = json!({ "LOCAL_ASR_MIGRATION": 1, "UI_LANGUAGE": "ja", "SELECTED_TRANSCRIPTION_ENGINE": "Whisper" });
    let ui = Ui::with(Setup { saved: Some(saved), dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/ui_language"], "ja");
    assert_eq!(ui.saved()["LOCAL_ASR_MIGRATION"], 2, "saved");
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "{\"kept\": \"from an earlier start\"}", "the older copy stays");
    let copies: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("before-migration"))
        .collect();
    assert_eq!(copies, ["config.json.before-migration-1"]);
    assert!(ui.on(0, "/run/config_save_failed").is_empty(), "{:?}", ui.on(0, "/run/config_save_failed"));
    ui.stop();
}

#[test]
fn a_failed_save_is_reported_once_and_its_recovery_too() {
    let dir = tempfile::tempdir().unwrap();
    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), ..Setup::default() });
    ui.ready();
    // A folder where the settings file goes makes the rename fail.
    std::fs::remove_file(dir.path().join("config.json")).unwrap();
    std::fs::create_dir(dir.path().join("config.json")).unwrap();
    let mark = ui.send("/set/data/main_window_geometry", Some(json!({ "x_pos": 1, "y_pos": 1, "width": 900, "height": 700 })));
    let failed = ui.wait_endpoint(mark, "/run/config_save_failed");
    assert!(failed["result"]["reason"].is_string());
    assert!(failed["result"]["path"].as_str().unwrap().ends_with("config.json"));
    ui.ok("/set/data/main_window_geometry", Some(json!({ "x_pos": 2, "y_pos": 1, "width": 900, "height": 700 })));
    assert_eq!(ui.on(mark, "/run/config_save_failed").len(), 1, "reported once while it keeps failing");
    // A delayed save started earlier may recover first; watch from before the folder goes.
    let before = ui.lines().len();
    std::fs::remove_dir(dir.path().join("config.json")).unwrap();
    ui.send("/set/data/main_window_geometry", Some(json!({ "x_pos": 3, "y_pos": 1, "width": 900, "height": 700 })));
    ui.wait_endpoint(before, "/run/config_save_recovered");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["MAIN_WINDOW_GEOMETRY"]["x_pos"], 3);
    ui.stop();
}

/// A local translation whose unload waits until the test lets it go, as a translation in flight
/// keeps the model until its request ends.
struct StuckUnload(Arc<(Mutex<bool>, Condvar)>);

impl LocalTranslation for StuckUnload {
    fn load(&self, _: &LocalSetup) -> Result<(), LocalError> {
        Err(LocalError::Missing)
    }
    fn loaded(&self) -> Option<LocalSetup> {
        None
    }
    fn translate(&self, _: &str, _: &str, _: &str) -> Result<String, LocalError> {
        Err(LocalError::Failed)
    }
    fn unload(&self) {
        let (released, changed) = &*self.0;
        let _ = changed.wait_timeout_while(released.lock().unwrap(), Duration::from_secs(60), |released| !*released);
    }
}

// #1341: the end of the run stops the local model, but a translation in flight may keep it for
// two minutes. The end waits 5 s at most, says so in the log, and goes on. The test gives a short
// wait of its own: with 5 s of real time, a runner that stopped for a few seconds made the answer
// miss the test's 10 s limit (#1073).
#[test]
fn the_end_of_the_run_waits_five_seconds_at_most_for_the_local_model_to_stop() {
    assert_eq!(astarot_core::controller::Services::default().translation.local_stop_wait, Duration::from_secs(5), "the app's wait");
    let wait = Duration::from_millis(300);
    let dir = tempfile::tempdir().unwrap();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let local = Arc::new(StuckUnload(Arc::clone(&release)));
    let services = Setup::default().services.with(|s| {
        s.translation.local = Arc::new(move |_| local.clone() as Arc<dyn LocalTranslation>);
        s.translation.local_stop_wait = wait;
    });
    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), services, ..Setup::default() });
    ui.ready();
    let began = Instant::now();
    // The unload holds the model for a minute, until the test lets it go: an answer within the
    // test's limit is an end that did not wait for it.
    assert_eq!(ui.ok("/run/shutdown", None), true);
    let took = began.elapsed();
    assert!(took >= wait, "the end took {took:?}, less than its wait");
    ui.flush_log();
    let log = std::fs::read_to_string(dir.path().join("logs").join("process.log")).unwrap_or_default();
    assert!(log.contains("shutdown: the local translation did not stop in time"), "{log}");
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    ui.stop();
}

#[test]
fn backend_readiness_requires_open_dispatcher_and_clears_after_kill() {
    let ui = Ui::start();
    assert!(ui.backend.wait_ready(common::TIMEOUT));
    assert!(ui.backend.is_ready());
    assert!(
        ui.backend.dispatcher().is_open(),
        "WAIT endpoints must already be open once wait_ready/is_ready return true"
    );

    ui.backend.kill();
    assert!(!ui.backend.is_ready(), "is_ready must be false after kill");
    assert!(
        !ui.backend.wait_ready(Duration::from_millis(50)),
        "wait_ready must be false after kill"
    );
    ui.stop();
}
