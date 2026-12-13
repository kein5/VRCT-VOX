//! What the main window's switches need before they can be turned on
//! (`/get/data/feature_readiness`, #1333), over the connection the UI uses: the start-up settings
//! carry it, a request reads it, and the core sends it again when a change of the settings changes
//! it, without a request.

mod common;

use common::Ui;
use serde_json::{Value, json};

const ENDPOINT: &str = "/get/data/feature_readiness";
const SWITCHES: [&str; 6] = ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"];

/// The first answer on the endpoint after `from` whose result matches.
fn readiness_after(ui: &Ui, from: usize, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
    ui.wait_from(from, what, |line| line["endpoint"] == ENDPOINT && line["status"] == 200 && matches(&line["result"]))["result"].clone()
}

#[test]
fn the_start_up_carries_every_switch_and_a_request_reads_the_same() {
    let ui = Ui::start();
    let readiness = ui.ready()[ENDPOINT].clone();
    let switches = readiness.as_object().expect("an object by switch");
    assert_eq!(switches.keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), SWITCHES.into_iter().collect());
    for id in SWITCHES {
        let switch = &readiness[id];
        match switch["ready"].as_bool() {
            Some(true) => assert_eq!(*switch, json!({ "ready": true }), "{id}"),
            Some(false) => {
                assert!(switch["reason"].is_string(), "{id}: {switch}");
                assert!(switch["action"].is_string() || switch["action"].is_null(), "{id}: {switch}");
            }
            None => panic!("{id}: {switch}"),
        }
    }
    assert_eq!(ui.ok(ENDPOINT, None), readiness);
}

#[test]
fn a_setting_that_changes_what_a_switch_needs_sends_it_again() {
    let ui = Ui::start();
    // A new install reads nothing aloud, so text to speech is held off for that first.
    assert_eq!(ui.ready()[ENDPOINT]["tts"]["reason"], "tts_source");
    // Something to read, with the output it needs: the reason goes as the setting is saved,
    // without a request for it.
    let mark = ui.send("/set/data/voice_settings", Some(json!({ "mode": "original", "output_device": "Speakers" })));
    let reading = readiness_after(&ui, mark, "text to speech with something to read", |result| result["tts"]["reason"] != "tts_source");
    assert_eq!(ui.ok(ENDPOINT, None), reading);
    // Nothing to read again: held off, said first, leading to its page.
    let mark = ui.send("/set/data/voice_settings", Some(json!({ "mode": "off" })));
    let held = readiness_after(&ui, mark, "text to speech held off", |result| result["tts"]["reason"] == "tts_source");
    assert_eq!((held["tts"]["ready"].clone(), held["tts"]["action"].clone()), (json!(false), json!("tts")));
}

#[test]
fn the_voice_changer_needs_its_saved_model() {
    let ui = Ui::start();
    let readiness = ui.ready()[ENDPOINT].clone();
    // A new install has no voice changer model chosen.
    assert_eq!(readiness["rvc"], json!({ "ready": false, "reason": "rvc_model", "action": "rvc" }));
}

/// Safe mode (#1971): with sizes known, a switch whose model would pass the limit is held, with
/// the memory, the predicted total and the limit; turning safe mode off, or a smaller deduction,
/// lets it go without a request for the answer.
#[test]
fn safe_mode_holds_a_switch_over_the_limit_until_it_is_turned_off() {
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    // The app's own download folder, beside the settings: a model is known only there.
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("downloaded_models");
    let model = |id: &str, file: &str| models.join(id).join("rev").join(file).to_string_lossy().into_owned();
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } } },
    });
    // A 5 GiB GPU less the default 4 GiB: a 1 GiB limit, which speech recognition's 1,007 MiB fits.
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup { saved: Some(saved), services, dir: Some(dir.path().to_path_buf()), ..common::Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/get/data/resource_budget_deduction_gib", None), 4, "4 GiB by default");
    // The sizes are read off the start: the answer follows once they are there.
    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let held = readiness_after(&ui, mark, "speech recognition held by safe mode", |result| result["transcription_send"]["reason"] == "resource_budget");
    let expected = json!({ "ready": false, "reason": "resource_budget", "action": "advanced_settings",
        "budget": { "resource": "vram", "predicted_bytes": 1007u64 << 20, "limit_bytes": 0 } });
    assert_eq!((held["transcription_send"].clone(), held["transcription_receive"].clone()), (expected.clone(), expected));
    assert_eq!(ui.ok("/get/data/safe_mode", None), true, "on by default");
    // Safe mode off: nothing is held for the memory.
    let mark = ui.send("/set/disable/safe_mode", None);
    let free = readiness_after(&ui, mark, "safe mode off", |result| result["transcription_send"]["ready"] == true);
    assert_eq!(free["transcription_receive"], json!({ "ready": true }));
    // On again with the 1 GiB limit: the model fits.
    ui.ok("/set/data/resource_budget_deduction_gib", Some(json!(4)));
    let mark = ui.send("/set/enable/safe_mode", None);
    ui.wait_from(mark, "safe mode on", |line| line["endpoint"] == "/set/enable/safe_mode");
    assert_eq!(ui.ok(ENDPOINT, None)["transcription_send"], json!({ "ready": true }));
    // A deduction out of range is refused and the saved one stays.
    let refused = ui.request("/set/data/resource_budget_deduction_gib", Some(json!(65)));
    assert_eq!(refused["result"]["error_code"], "VALIDATION_CONFIG_VALUE_INVALID", "{refused}");
    assert_eq!(ui.ok("/get/data/resource_budget_deduction_gib", None), 4);
}

/// Safe mode knows a model also under the download folder as the OS resolves it (#1971): a
/// speech.cpp start keeps its model's resolved path (on Windows with the `\\?\` prefix). Here the
/// settings' folder is reached through a link, and the model is named as resolved.
#[cfg(unix)]
#[test]
fn safe_mode_knows_a_model_under_the_resolved_download_folder() {
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(state.join("downloaded_models")).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&state, &link).unwrap();
    let models = std::fs::canonicalize(link.join("downloaded_models")).unwrap();
    assert_ne!(models, link.join("downloaded_models"));
    let model = |id: &str, file: &str| models.join(id).join("rev").join(file).to_string_lossy().into_owned();
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } } },
    });
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup { saved: Some(saved), services, dir: Some(link.clone()), ..common::Setup::default() });
    ui.ready();
    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    let held = readiness_after(&ui, mark, "speech recognition held by safe mode", |result| result["transcription_send"]["reason"] == "resource_budget");
    assert_eq!(held["transcription_send"]["budget"]["predicted_bytes"], 1007u64 << 20);
}

/// The forecast shown before a switch is turned on (#1925): what each switch would add beside what
/// is on, the memories' sizes and the lines, whether safe mode is on or not.
#[test]
fn the_forecast_says_what_each_switch_would_add_whether_safe_mode_is_on_or_not() {
    use astarot_core::controller::resource_budget::Machine;
    use std::sync::Arc;
    const GIB: u64 = 1 << 30;
    // The app's own download folder, beside the settings: a model is known only there.
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("downloaded_models");
    let model = |id: &str, file: &str| models.join(id).join("rev").join(file).to_string_lossy().into_owned();
    let saved = json!({
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": { "server": "bundled" },
        "SPEECH_SERVER_SETTINGS": { "version": 1, "profiles": { "asr": {
            "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } } },
    });
    let services = common::Setup::default().services.with(|s| {
        s.machine_memory = Arc::new(|| Machine { gpu: Some(5 * GIB), ram: Some(16 * GIB) });
    });
    let ui = Ui::with(common::Setup { saved: Some(saved), services, dir: Some(dir.path().to_path_buf()), ..common::Setup::default() });
    ui.ready();
    // A 5 GiB deduction holds speech recognition once the sizes are read: the answer that says so
    // comes after them.
    let mark = ui.send("/set/data/resource_budget_deduction_gib", Some(json!(5)));
    readiness_after(&ui, mark, "the sizes read", |result| result["transcription_send"]["reason"] == "resource_budget");
    let forecast = ui.ok("/get/data/resource_forecast", None);
    assert_eq!(forecast["state"], "ready", "{forecast}");
    assert_eq!(forecast["vram"], json!({ "size": 5 * GIB, "line": 0 }));
    assert_eq!(forecast["ram"], json!({ "size": 16 * GIB, "line": 11 * GIB }));
    assert_eq!(forecast["in_use"], json!({ "vram": 0, "ram": 0, "measured": true }), "nothing is on");
    let recognition = json!({ "on": false, "adds": { "vram": 1007u64 << 20, "ram": 168u64 << 20 }, "measured": true,
        "cpu": "light", "with_chat_reading": false });
    assert_eq!((forecast["features"]["transcription_send"].clone(), forecast["features"]["transcription_receive"].clone()),
        (recognition.clone(), recognition));
    assert_eq!(forecast["features"]["ocr"]["adds"], json!({ "vram": 0, "ram": 56u64 << 20 }));
    // Safe mode off: the switches are free, and the forecast is the same.
    let mark = ui.send("/set/disable/safe_mode", None);
    readiness_after(&ui, mark, "safe mode off", |result| result["transcription_send"]["ready"] == true);
    assert_eq!(ui.ok("/get/data/resource_forecast", None), forecast);

    // Both ends of the settings menu apply with safe mode off, without restarting.
    for (reserve, gpu, ram) in [(0, 5, 16), (8, 0, 8)] {
        ui.ok("/set/data/resource_budget_deduction_gib", Some(json!(reserve)));
        let updated = ui.ok("/get/data/resource_forecast", None);
        assert_eq!(updated["vram"]["line"], gpu * GIB);
        assert_eq!(updated["ram"]["line"], ram * GIB);
        assert_eq!(updated["features"], forecast["features"]);
    }
}
