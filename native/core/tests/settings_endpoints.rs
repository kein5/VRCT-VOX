//! The endpoints that read, store or forget a setting whose feature is not running in the core
//! (`src/controller/credentials.rs`, `ocr.rs`, `overlay.rs`, `files.rs`): the answers, the error
//! codes and the rolled-back values are Python's, what is stored reaches `config.json`, and no
//! saved key is written to the logs.

mod common;

use astarot_core::config::Platform;
use common::{Setup, Ui, error_code};
use serde_json::{Value, json};

fn keys() -> Value {
    json!({
        "AUTH_KEYS": {
            "DeepL_API": "deepl-key:fx", "Plamo_API": "plamo-key", "Gemini_API": "gemini-key", "OpenAI_API": "openai-key",
            "OpenAI_Compatible": "compatible-key", "Groq_API": "groq-key", "OpenRouter_API": "openrouter-key",
        },
        "TRANSCRIPTION_AUTH_KEYS": { "Groq_Whisper": "gw-key", "OpenAI_Whisper": "ow-key", "Custom_Whisper": "cw-key", "Deepgram": "dg-key" },
        "OPENAI_COMPATIBLE_URL": "https://api.example.com/v1",
        "TRANSCRIPTION_CUSTOM_URL": "http://127.0.0.1:9000/v1",
        "SELECTED_GEMINI_MODEL": "gemini-2.5-flash",
    })
}

fn with_keys() -> Ui {
    let ui = Ui::with(Setup { saved: Some(keys()), ..Setup::default() });
    ui.ready();
    ui
}

// CT-30 (docs/spec/contracts.md): saved keys stay out of the log.
#[test]
fn saved_keys_and_choices_are_answered_and_in_the_start_up_snapshot() {
    let ui = Ui::with(Setup { saved: Some(keys()), ..Setup::default() });
    let snapshot = ui.ready();
    for (name, key) in [
        ("deepl", "deepl-key:fx"), ("plamo", "plamo-key"), ("gemini", "gemini-key"), ("openai", "openai-key"),
        ("groq", "groq-key"), ("openrouter", "openrouter-key"), ("openai_compatible", "compatible-key"),
        ("groq_whisper", "gw-key"), ("openai_whisper", "ow-key"), ("custom_whisper", "cw-key"), ("deepgram", "dg-key"),
    ] {
        assert_eq!(ui.ok(&format!("/get/data/{name}_auth_key"), None), key, "{name}");
    }
    // An engine without a client keeps its choice; one that lists a server's models forgets it.
    assert_eq!(snapshot["/get/data/selected_gemini_model"], "gemini-2.5-flash");
    assert_eq!(snapshot["/get/data/selectable_gemini_model_list"], json!([]));
    assert_eq!(snapshot["/get/data/selected_lmstudio_model"], Value::Null);
    assert_eq!(snapshot["/get/data/openai_compatible_url"], "https://api.example.com/v1");
    assert_eq!(snapshot["/get/data/lmstudio_url"], "http://127.0.0.1:1234/v1");
    ui.ok("/run/shutdown", None);
    ui.flush_log();
    let logs = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap();
    assert!(logs.contains("/get/data/deepl_auth_key"), "the answers are logged, masked");
    for key in ["deepl-key", "plamo-key", "gemini-key", "compatible-key", "gw-key", "dg-key"] {
        assert!(!logs.contains(key), "{key} is not written to the log");
    }
    ui.stop();
}

#[test]
fn deleting_a_translation_key_forgets_its_models_and_tells_the_ui() {
    let ui = with_keys();
    let mark = ui.send("/delete/data/gemini_auth_key", None);
    let answer = ui.wait_endpoint(mark, "/delete/data/gemini_auth_key");
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["result"], Value::Null);
    assert_eq!(ui.on(mark, "/run/selectable_gemini_model_list")[0]["result"], json!([]));
    assert_eq!(ui.on(mark, "/run/selected_gemini_model")[0]["result"], Value::Null);
    assert!(!ui.on(mark, "/run/translation_engines").is_empty(), "the engines are offered again");
    assert_eq!(ui.ok("/get/data/selected_gemini_model", None), Value::Null);
    // DeepL has no models: only the key goes.
    let mark = ui.send("/delete/data/deepl_auth_key", None);
    assert_eq!(ui.wait_endpoint(mark, "/delete/data/deepl_auth_key")["result"], Value::Null);
    assert!(ui.on(mark, "/run/selected_deepl_model").is_empty());
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(ui.kept_key("AUTH_KEYS", "Gemini_API"), Value::Null);
    assert_eq!(ui.kept_key("AUTH_KEYS", "DeepL_API"), Value::Null);
    assert_eq!(ui.kept_key("AUTH_KEYS", "OpenAI_API"), "openai-key", "another provider's key stays");
    assert_eq!(file["SELECTED_GEMINI_MODEL"], Value::Null);
    ui.stop();
}

#[test]
fn deleting_a_recognition_key_forgets_its_models() {
    let ui = with_keys();
    let mark = ui.send("/delete/data/deepgram_auth_key", None);
    assert_eq!(ui.wait_endpoint(mark, "/delete/data/deepgram_auth_key")["result"], Value::Null);
    assert_eq!(ui.on(mark, "/run/selectable_deepgram_model_list")[0]["result"], json!([]));
    assert_eq!(ui.on(mark, "/run/selected_deepgram_model")[0]["result"], Value::Null);
    ui.ok("/delete/data/custom_whisper_auth_key", None);
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert!(file.get("TRANSCRIPTION_AUTH_KEYS").is_none());
    assert_eq!(ui.kept_key("TRANSCRIPTION_AUTH_KEYS", "Deepgram"), Value::Null);
    assert_eq!(ui.kept_key("TRANSCRIPTION_AUTH_KEYS", "Custom_Whisper"), Value::Null);
    assert_eq!(ui.kept_key("TRANSCRIPTION_AUTH_KEYS", "Groq_Whisper"), "gw-key");
    ui.stop();
}

#[test]
fn a_url_changes_only_after_its_key_is_deleted() {
    let ui = with_keys();
    for (endpoint, invalid, current) in [
        ("/set/data/openai_compatible_url", "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID", "https://api.example.com/v1"),
        ("/set/data/custom_whisper_url", "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID", "http://127.0.0.1:9000/v1"),
    ] {
        // Plain HTTP to a remote host, a key in the query, not a string: refused, rolled back.
        for bad in [json!("http://example.com/v1"), json!("https://api.example.com/v1?api_key=x"), json!(5), json!("")] {
            let answer = ui.request(endpoint, Some(bad.clone()));
            assert_eq!(answer["status"], 400, "{endpoint} {bad}");
            assert_eq!(error_code(&answer), invalid);
            assert_eq!(answer["result"]["data"], current);
        }
        // The same URL (spaces around it are dropped) is not a change.
        assert_eq!(ui.ok(endpoint, Some(json!(format!("  {current} ")))), current);
        // A saved key must be entered again for a new destination.
        let answer = ui.request(endpoint, Some(json!("https://other.example.com/v1")));
        assert_eq!(error_code(&answer), "CREDENTIAL_REENTRY_REQUIRED");
        assert_eq!(answer["result"]["data"], current);
    }
    ui.ok("/delete/data/openai_compatible_auth_key", None);
    ui.ok("/delete/data/custom_whisper_auth_key", None);
    assert_eq!(ui.ok("/set/data/openai_compatible_url", Some(json!("https://other.example.com/v1"))), "https://other.example.com/v1");
    assert_eq!(ui.ok("/set/data/custom_whisper_url", Some(json!("http://localhost:8080/v1"))), "http://localhost:8080/v1");
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(file["OPENAI_COMPATIBLE_URL"], "https://other.example.com/v1");
    assert_eq!(file["TRANSCRIPTION_CUSTOM_URL"], "http://localhost:8080/v1");
    ui.stop();
}

#[test]
fn chat_reading_settings_are_checked_and_stored() {
    let ui = Ui::start();
    ui.ready();
    assert_eq!(ui.ok("/set/data/ocr_window_title", Some(json!("  VRChat Beta "))), "VRChat Beta");
    let answer = ui.request("/set/data/ocr_window_title", Some(json!("   ")));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    assert_eq!(answer["result"]["data"], "VRChat Beta");

    assert_eq!(ui.ok("/set/data/ocr_poll_interval_ms", Some(json!(1000))), 1000);
    assert_eq!(error_code(&ui.request("/set/data/ocr_poll_interval_ms", Some(json!(50)))), "VALIDATION_CONFIG_VALUE_INVALID");
    assert_eq!(ui.ok("/set/data/ocr_min_confidence", Some(json!(0.7))), 0.7);
    let answer = ui.request("/set/data/ocr_min_confidence", Some(json!(1.5)));
    assert_eq!(answer["result"]["data"], 0.7);
    assert_eq!(ui.ok("/set/data/ocr_bubble_min_text_length", Some(json!(4))), 4);

    // Slider values are rounded to four places.
    let region = ui.ok("/set/data/ocr_capture_region", Some(json!({ "x": 0.123456789, "y": 0.1, "width": 0.5, "height": 0.5 })));
    assert_eq!(region, json!({ "x": 0.1235, "y": 0.1, "width": 0.5, "height": 0.5 }));
    let answer = ui.request("/set/data/ocr_vr_capture_region", Some(json!({ "x": 0.9, "y": 0.0, "width": 0.5, "height": 1.0 })));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "outside the frame");
    assert_eq!(answer["result"]["data"], json!({ "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 }));

    assert_eq!(ui.ok("/set/disable/ocr_chatbox_filter", None), false);
    assert_eq!(ui.ok("/set/disable/ocr_use_chatbox_detector", None), false);
    assert_eq!(ui.ok("/set/enable/ocr_use_chatbox_detector", None), true);
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(file["OCR_WINDOW_TITLE"], "VRChat Beta");
    assert_eq!(file["OCR_POLL_INTERVAL_MS"], 1000);
    assert_eq!(file["OCR_CAPTURE_REGION"]["x"], 0.1235);
    assert_eq!(file["OCR_CHATBOX_FILTER"], false);
    assert_eq!(file["OCR_USE_CHATBOX_DETECTOR"], true);
    ui.stop();
}

#[test]
fn vr_window_settings_are_checked_and_stored() {
    let ui = Ui::start();
    ui.ready();
    assert_eq!(ui.ok("/set/data/overlay_vr_panel_opacity", Some(json!(0.456))), 0.46);
    assert_eq!(ui.ok("/set/data/overlay_vr_panel_opacity", Some(json!(0.1 + 0.2))), 0.3, "float noise is rounded away");
    assert_eq!(ui.ok("/set/data/overlay_vr_panel_opacity", Some(json!("0.8"))), 0.8);
    for bad in [json!(0.0), json!(0.19), json!(1.01), json!(-1), json!("x"), Value::Null, json!({})] {
        let answer = ui.request("/set/data/overlay_vr_panel_opacity", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"], 0.8);
    }

    // The launcher moves to the same place on the other hand.
    // The default launcher, on the left wrist.
    let before = json!({ "x_pos": 0.0641, "y_pos": -0.0416 });
    assert_eq!(ui.ok("/set/data/overlay_vr_launcher_hand", Some(json!("RightHand"))), "RightHand");
    let answer = ui.request("/set/data/overlay_vr_launcher_hand", Some(json!("HMD")));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    assert_eq!(answer["result"]["data"], "RightHand");
    ui.ok("/run/shutdown", None);
    let moved = ui.saved()["OVERLAY_VR_LAUNCHER_SETTINGS"].clone();
    assert_eq!(moved["tracker"], "RightHand");
    assert_eq!(moved["x_pos"].as_f64().unwrap(), -before["x_pos"].as_f64().unwrap());
    assert_eq!(moved["y_pos"], before["y_pos"]);
    ui.stop();
}

#[test]
fn the_vr_panel_layout_follows_the_saved_log_size() {
    let mut panel = json!({
        "width": 1200, "height": 900, "x_pos": 0.5209, "y_pos": 0.6442, "z_pos": -0.9509,
        "x_rotation": 95.0133, "y_rotation": 44.0232, "z_rotation": 42.6138,
        "display_duration": 5, "fadeout_duration": 0, "opacity": 1.0, "ui_scaling": 0.4, "tracker": "Playspace",
    });
    let ui = Ui::with(Setup { saved: Some(json!({ "OVERLAY_VR_PANEL_SETTINGS": panel.clone() })), ..Setup::default() });
    let snapshot = ui.ready();
    let layout = &snapshot["/get/data/vr_panel_layout"];
    assert_eq!(layout["atlas"], json!([1928, 1036]));
    assert_eq!(layout["regions"]["panel"], json!([0, 0, 1200, 900]));
    assert_eq!(layout["regions"]["launcher"], json!([10, 908, 880, 128]));
    // The overlay's tooltip generation: random, never 0 (`Overlay.__init__`).
    assert!(layout["tooltip_epoch"].as_u64().is_some_and(|epoch| epoch > 0), "{layout}");
    ui.stop();

    // A size outside the range (an older file) is drawn at the nearest allowed size.
    panel["width"] = json!(300);
    let ui = Ui::with(Setup { saved: Some(json!({ "OVERLAY_VR_PANEL_SETTINGS": panel })), ..Setup::default() });
    ui.ready();
    let layout = ui.ok("/get/data/vr_panel_layout", None);
    assert!(layout["regions"]["panel"][2].as_i64().unwrap() >= 600, "{layout}");
    ui.stop();
}

#[test]
fn turning_the_chat_reading_off_answers_off() {
    let ui = Ui::start();
    ui.ready();
    assert_eq!(ui.ok("/set/disable/ocr_capture", None), false);
    ui.stop();
}

#[test]
fn the_launcher_reset_and_the_overlay_switches() {
    let saved = json!({ "OVERLAY_SMALL_LOG": true, "OVERLAY_VR_PANEL": true, "OVERLAY_VR_PANEL_LOCKED": false });
    let ui = Ui::with(Setup { saved: Some(saved), ..Setup::default() });
    ui.ready();
    ui.ok("/set/data/overlay_vr_launcher_hand", Some(json!("RightHand")));
    let mark = ui.send("/run/vr_launcher_reset", None);
    assert_eq!(ui.wait_endpoint(mark, "/run/vr_launcher_reset")["result"], true);
    assert_eq!(ui.wait_endpoint(mark, "/run/overlay_vr_launcher_hand")["result"], "LeftHand");

    assert_eq!(ui.ok("/set/disable/overlay_small_log", None), false);
    assert_eq!(ui.ok("/set/disable/overlay_vr_panel", None), false);
    assert_eq!(ui.ok("/set/disable/overlay_large_log", None), false);
    assert_eq!(ui.ok("/set/enable/overlay_vr_panel_locked", None), true);
    assert_eq!(ui.ok("/set/disable/overlay_vr_launcher_auto_hide", None), false);

    let small = ui.ok("/get/data/overlay_small_log_settings", None);
    let mut changed = small.clone();
    changed["opacity"] = json!(0.5);
    assert_eq!(ui.ok("/set/data/overlay_small_log_settings", Some(changed.clone())), changed);
    let answer = ui.request("/set/data/overlay_large_log_settings", Some(json!({ "opacity": 0.5 })));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "every key is required");
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(file["OVERLAY_SMALL_LOG"], false);
    assert_eq!(file["OVERLAY_VR_PANEL"], false);
    assert_eq!(file["OVERLAY_VR_PANEL_LOCKED"], true);
    assert_eq!(file["OVERLAY_VR_LAUNCHER_AUTO_HIDE"], false);
    assert_eq!(file["OVERLAY_VR_LAUNCHER_SETTINGS"]["tracker"], "LeftHand");
    assert_eq!(file["OVERLAY_SMALL_LOG_SETTINGS"]["opacity"], 0.5);
    ui.stop();
}

/// The objects that the overlays' settings and the VR page's messages take (#1476): what each
/// request is answered, refused with and saved as. Answers and saved values are compared as text,
/// so the order of the fields and whether a number is whole count too.
#[test]
fn the_overlay_objects_are_answered_and_saved_field_by_field() {
    let ui = Ui::with(Setup::default());
    ui.ready();
    let send = |endpoint: &str, data: Value| {
        let answer = ui.request(endpoint, Some(data));
        (answer["status"].as_u64().unwrap_or_default(), answer["result"].to_string())
    };
    let taken = |result: &str| (200, result.to_string());
    let refused = |data: &str| {
        let body = r#""message":"The provided value was rejected","data":"#;
        (400, format!(r#"{{"error_code":"VALIDATION_CONFIG_VALUE_INVALID",{body}{data},"details":{{}},"category":"validation","severity":"warning"}}"#))
    };

    // A subtitle log: every field of the setting and no other. A field whose value is not of its
    // type keeps the saved value, and the saved order of the fields stays.
    let small = "/set/data/overlay_small_log_settings";
    let first = r#"{"x_pos":0.0,"y_pos":0.0,"z_pos":0.0,"x_rotation":0.0,"y_rotation":0.0,"z_rotation":0.0,"display_duration":5,"fadeout_duration":2,"opacity":1.0,"ui_scaling":1.0,"tracker":"HMD"}"#;
    let every = json!({
        "tracker": "RightHand", "x_pos": 1, "y_pos": -0.5, "z_pos": 0.25, "x_rotation": 10, "y_rotation": 20.5, "z_rotation": -30,
        "display_duration": 7, "fadeout_duration": 0, "opacity": 0.5, "ui_scaling": 2,
    });
    let mut missing = every.clone();
    missing.as_object_mut().unwrap().remove("tracker");
    let mut unknown = every.clone();
    unknown["width"] = json!(900);
    for bad in [json!("HMD"), json!([]), json!(null), missing, unknown] {
        assert_eq!(send(small, bad.clone()), refused(first), "{bad}");
    }
    let changed = r#"{"x_pos":1.0,"y_pos":-0.5,"z_pos":0.25,"x_rotation":10.0,"y_rotation":20.5,"z_rotation":-30.0,"display_duration":7,"fadeout_duration":0,"opacity":0.5,"ui_scaling":2.0,"tracker":"RightHand"}"#;
    assert_eq!(send(small, every), taken(changed));
    let wrong = json!({
        "tracker": "Playspace", "x_pos": "0.5", "y_pos": null, "z_pos": true, "x_rotation": [1], "y_rotation": {}, "z_rotation": 5,
        "display_duration": 2.5, "fadeout_duration": "3", "opacity": false, "ui_scaling": 0.75,
    });
    let kept = r#"{"x_pos":1.0,"y_pos":-0.5,"z_pos":0.25,"x_rotation":10.0,"y_rotation":20.5,"z_rotation":5.0,"display_duration":7,"fadeout_duration":0,"opacity":0.5,"ui_scaling":0.75,"tracker":"RightHand"}"#;
    assert_eq!(send(small, wrong), taken(kept));
    // The whole numbers have no range, and a number above the signed 64-bit range stays as it came.
    let mut whole: Value = serde_json::from_str(kept).unwrap();
    whole["display_duration"] = json!(-1);
    whole["fadeout_duration"] = json!(u64::MAX);
    let small_saved = r#"{"x_pos":1.0,"y_pos":-0.5,"z_pos":0.25,"x_rotation":10.0,"y_rotation":20.5,"z_rotation":5.0,"display_duration":-1,"fadeout_duration":18446744073709551615,"opacity":0.5,"ui_scaling":0.75,"tracker":"RightHand"}"#;
    assert_eq!(send(small, whole), taken(small_saved));

    let large = "/set/data/overlay_large_log_settings";
    let large_first = r#"{"x_pos":0.0,"y_pos":0.0,"z_pos":0.0,"x_rotation":0.0,"y_rotation":0.0,"z_rotation":0.0,"display_duration":5,"fadeout_duration":2,"opacity":1.0,"ui_scaling":1.0,"tracker":"LeftHand"}"#;
    assert_eq!(send(large, json!({ "opacity": 0.5 })), refused(large_first));
    let large_every = json!({
        "x_pos": 0.1, "y_pos": 0.2, "z_pos": 0.3, "x_rotation": 1, "y_rotation": 2, "z_rotation": 3,
        "display_duration": 9, "fadeout_duration": 1, "opacity": 0.8, "ui_scaling": 1.5, "tracker": "HMD",
    });
    let large_saved = r#"{"x_pos":0.1,"y_pos":0.2,"z_pos":0.3,"x_rotation":1.0,"y_rotation":2.0,"z_rotation":3.0,"display_duration":9,"fadeout_duration":1,"opacity":0.8,"ui_scaling":1.5,"tracker":"HMD"}"#;
    assert_eq!(send(large, large_every), taken(large_saved));

    // The desktop captions: every field and no other, and no boolean anywhere. A field out of its
    // range or not of its type keeps the saved value.
    let desktop = "/set/data/overlay_desktop_settings";
    let desktop_first = r#"{"position":"bottom","font_size":28,"display_duration":6,"opacity":0.6}"#;
    for bad in [
        json!("top"),
        json!({ "position": "top" }),
        json!({ "position": "top", "font_size": 28, "display_duration": 6, "opacity": 0.6, "size": 1 }),
    ] {
        assert_eq!(send(desktop, bad.clone()), refused(desktop_first), "{bad}");
    }
    let desktop_changed = r#"{"position":"top","font_size":40,"display_duration":10,"opacity":1.0}"#;
    assert_eq!(send(desktop, json!({ "opacity": 1, "display_duration": 10, "font_size": 40, "position": "top" })), taken(desktop_changed));
    for bad in [
        json!({ "position": "bottom", "font_size": 30, "display_duration": 5, "opacity": false }),
        json!({ "position": true, "font_size": 30, "display_duration": 5, "opacity": 0.5 }),
    ] {
        assert_eq!(send(desktop, bad.clone()), refused(desktop_changed), "{bad}");
    }
    for ignored in [
        json!({ "position": "middle", "font_size": 80, "display_duration": 0, "opacity": 1.5 }),
        json!({ "position": "top", "font_size": 15, "display_duration": 61, "opacity": -0.1 }),
        json!({ "position": null, "font_size": 40.0, "display_duration": "10", "opacity": "0.5" }),
    ] {
        assert_eq!(send(desktop, ignored.clone()), taken(desktop_changed), "{ignored}");
    }
    let low = json!({ "position": "bottom", "font_size": 16, "display_duration": 60, "opacity": 0 });
    assert_eq!(send(desktop, low), taken(r#"{"position":"bottom","font_size":16,"display_duration":60,"opacity":0.0}"#));
    let desktop_saved = r#"{"position":"top","font_size":72,"display_duration":1,"opacity":0.25}"#;
    assert_eq!(send(desktop, json!({ "position": "top", "font_size": 72, "display_duration": 1, "opacity": 0.25 })), taken(desktop_saved));

    // Where the captions' window was dragged: whole pixels within ±100000, or both null.
    let placement = "/set/data/overlay_desktop_placement";
    assert_eq!(send(placement, json!({ "x": 10, "y": -20 })), taken(r#"{"x":10,"y":-20}"#));
    for bad in [
        json!({ "x": null, "y": 5 }),
        json!({ "x": 100001, "y": 0 }),
        json!({ "x": 0, "y": -100001 }),
        json!({ "x": 1.5, "y": 0 }),
        json!({ "x": "1", "y": 0 }),
        json!({ "x": 1, "y": 2, "z": 3 }),
        json!({ "x": 1 }),
        json!([1, 2]),
        json!("1,2"),
    ] {
        assert_eq!(send(placement, bad.clone()), refused(r#"{"x":10,"y":-20}"#), "{bad}");
    }
    assert_eq!(send(placement, json!({ "y": null, "x": null })), taken(r#"{"x":null,"y":null}"#));
    let placement_saved = r#"{"x":-100000,"y":100000}"#;
    assert_eq!(send(placement, json!({ "y": 100000, "x": -100000 })), taken(placement_saved));

    // The input and output flow's captions: a boolean and a whole number from 1 to 3.
    let io_flow = "/set/data/io_flow_overlay_settings";
    assert_eq!(send(io_flow, json!({ "count": 3, "desktop": true })), taken(r#"{"desktop":true,"count":3}"#));
    for bad in [
        json!({ "desktop": "yes", "count": 1 }),
        json!({ "desktop": 1, "count": 1 }),
        json!({ "desktop": true, "count": 4 }),
        json!({ "desktop": true, "count": 0 }),
        json!({ "desktop": true, "count": 2.0 }),
        json!({ "desktop": true, "count": "2" }),
        json!({ "desktop": true }),
        json!({ "desktop": true, "count": 2, "opacity": 1 }),
        json!("desktop"),
    ] {
        assert_eq!(send(io_flow, bad.clone()), refused(r#"{"desktop":true,"count":3}"#), "{bad}");
    }
    let io_flow_saved = r#"{"desktop":false,"count":2}"#;
    assert_eq!(send(io_flow, json!({ "desktop": false, "count": 2 })), taken(io_flow_saved));

    // The VR page's open windows: only `true` opens one.
    let windows = "/run/vr_panel_windows";
    assert_eq!(send(windows, json!({ "log": true, "popup": "yes" })), taken(r#"{"log":true,"popup":false}"#));
    assert_eq!(send(windows, json!({ "popup": true, "log": 1, "menu": true })), taken(r#"{"log":false,"popup":true}"#));
    assert_eq!(send(windows, json!([true, true])), taken(r#"{"log":false,"popup":false}"#));
    // The log size the page drew: two whole numbers, answered as they came.
    let rendered = "/run/vr_panel_layout_rendered";
    assert_eq!(send(rendered, json!([-1, 5_000_000_000_i64])), taken("[-1,5000000000]"));
    for bad in [json!([900]), json!([900, 700, 1]), json!([900.0, 700]), json!([true, 700]), json!(["900", 700]), json!({ "width": 900, "height": 700 })] {
        assert_eq!(send(rendered, bad.clone()), refused("null"), "{bad}");
    }

    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    for (key, saved) in [
        ("OVERLAY_SMALL_LOG_SETTINGS", small_saved),
        ("OVERLAY_LARGE_LOG_SETTINGS", large_saved),
        ("OVERLAY_DESKTOP_SETTINGS", desktop_saved),
        ("OVERLAY_DESKTOP_PLACEMENT", placement_saved),
        ("IO_FLOW_OVERLAY_SETTINGS", io_flow_saved),
    ] {
        assert_eq!(file[key].to_string(), saved, "{key}");
    }
    ui.stop();
}

/// The objects that the speech servers', the speech's and the direct voice's settings take
/// (#1476): what each request is answered, refused with and saved as. Answers and saved values
/// are compared as text, so the order of the fields and whether a number is whole count too.
#[test]
fn the_voice_and_speech_server_settings_are_answered_and_saved_field_by_field() {
    // On Linux: the speech settings' check applies the rules of the core's platform.
    let ui = Ui::with(Setup { platform: Platform::Linux, ..Setup::default() });
    ui.ready();
    let send = |endpoint: &str, data: Value| {
        let answer = ui.request(endpoint, Some(data));
        (answer["status"].as_u64().unwrap_or_default(), answer["result"].to_string())
    };
    let taken = |result: &str| (200, result.to_string());

    // The speech servers: `version` 1 and some fields of some of the three profiles' rows. A
    // missing row or field keeps the saved value (AR-07); an unknown one, or one of the wrong
    // type, refuses the change. The `profile_order` the page reads back is left out.
    let servers = "/set/data/speech_server_settings";
    let answer = |japanese: &str, multilingual: &str, asr: &str| {
        format!(r#"{{"version":1,"profiles":{{"japanese":{japanese},"multilingual":{multilingual},"asr":{asr}}},"profile_order":["japanese","multilingual","asr"]}}"#)
    };
    let row = r#"{"model":"","vad_model":"","diarization_model":"","listening_model":"","voice_file":"","device":"auto","low_latency":false}"#;
    let japanese = r#"{"model":"/m/ja.gguf","vad_model":"","diarization_model":"","listening_model":"","voice_file":"/v/ja.wav","device":"gpu","low_latency":true}"#;
    let asr = r#"{"model":"/m/asr.gguf","vad_model":"/m/vad.gguf","diarization_model":"/m/diar.gguf","listening_model":"/m/listen.gguf","voice_file":"","device":"Vulkan0","low_latency":false}"#;
    let changed = answer(japanese, row, asr);
    let every = json!({
        "profile_order": ["asr"],
        "version": 1,
        "profiles": {
            "asr": { "listening_model": "/m/listen.gguf", "model": "/m/asr.gguf", "vad_model": "/m/vad.gguf", "diarization_model": "/m/diar.gguf", "device": "Vulkan0" },
            "japanese": { "model": "/m/ja.gguf", "voice_file": "/v/ja.wav", "low_latency": true, "device": "gpu" },
        },
    });
    assert_eq!(send(servers, every), taken(&changed));
    let servers_refused = (400, r#"{"error_code":"speech_server_settings_invalid"}"#.to_string());
    let profile = |name: &str, fields: Value| json!({ "profiles": { name: fields } });
    for bad in [
        json!(null),
        json!("profiles"),
        json!([]),
        json!({ "running": true }),
        json!({ "version": 2 }),
        json!({ "version": 1.0 }),
        json!({ "version": true }),
        json!({ "version": "1" }),
        json!({ "profiles": [] }),
        json!({ "profiles": null }),
        profile("asr_listening", json!({})),
        profile("asr", json!(null)),
        profile("asr", json!({ "language": "en" })),
        profile("asr", json!({ "model": 5 })),
        profile("asr", json!({ "device": null })),
        profile("asr", json!({ "device": "Vulkan100" })),
        profile("asr", json!({ "model": "a\nb" })),
        profile("asr", json!({ "model": "m".repeat(4097) })),
        profile("asr", json!({ "voice_file": "/v.wav" })),
        profile("japanese", json!({ "low_latency": "true" })),
        profile("japanese", json!({ "vad_model": "/m/vad.gguf" })),
        profile("multilingual", json!({ "low_latency": true })),
    ] {
        assert_eq!(send(servers, bad.clone()), servers_refused, "{bad}");
    }
    assert_eq!(send("/get/data/speech_server_settings", Value::Null), taken(&changed));
    assert_eq!(send(servers, json!({ "profile_order": 5 })), taken(&changed));
    let multilingual = r#"{"model":"/m/multi.gguf","vad_model":"","diarization_model":"","listening_model":"","voice_file":"","device":"cpu","low_latency":false}"#;
    let shared = r#"{"model":"/m/asr.gguf","vad_model":"/m/vad.gguf","diarization_model":"/m/diar.gguf","listening_model":"","voice_file":"","device":"Vulkan0","low_latency":false}"#;
    let servers_saved = answer(japanese, multilingual, shared);
    let some = json!({ "profiles": { "multilingual": { "device": "cpu", "model": "/m/multi.gguf" }, "asr": { "listening_model": "" } }, "profile_order": null });
    assert_eq!(send(servers, some), taken(&servers_saved));

    // The speech: some of its fields, each a string. A missing field keeps the saved value, and
    // the saved order of the fields stays; an unknown field, a value that is not a string or a
    // value the check refuses refuses the change.
    let voice = "/set/data/voice_settings";
    let voice_first = ui.ok("/get/data/voice_settings", None);
    let voice_refused = (400, r#"{"error_code":"VOICE_SETTINGS_INVALID","message":"Invalid voice settings; select an output and local server.","data":null}"#.to_string());
    let with = |saved: &Value, fields: &[(&str, &str)]| {
        let mut value = saved.clone();
        for (name, text) in fields {
            value[*name] = json!(text);
        }
        value
    };
    assert_eq!(send(voice, json!({})), taken(&voice_first.to_string()));
    let voice_changed = with(&voice_first, &[("mode", "original"), ("output_device", "Speakers"), ("multilingual_voice", "alba"), ("monitor_volume", "50")]);
    assert_eq!(send(voice, json!({ "monitor_volume": "50", "multilingual_voice": "alba", "mode": "original", "output_device": "Speakers" })), taken(&voice_changed.to_string()));
    for bad in [
        json!(null),
        json!("original"),
        json!([]),
        json!({ "unknown": "x" }),
        json!({ "multilingual_voice": "ryan", "unknown": "x" }),
        json!({ "mode": 1 }),
        json!({ "monitor_volume": 50 }),
        json!({ "monitor": null }),
        json!({ "monitor": true }),
        json!({ "monitor_volume": "101" }),
        json!({ "output_device": "" }),
        json!({ "japanese_url": "http://example.com" }),
        json!({ "multilingual_voice": " " }),
    ] {
        assert_eq!(send(voice, bad.clone()), voice_refused, "{bad}");
    }
    assert_eq!(send("/get/data/voice_settings", Value::Null), taken(&voice_changed.to_string()));
    let voice_saved = with(&voice_changed, &[("multilingual_voice", "ryan")]);
    assert_eq!(send(voice, json!({ "multilingual_voice": "ryan" })), taken(&voice_saved.to_string()));

    // The direct voice: some of its fields, over the saved value (AR-07). An unknown field or one
    // of the wrong type or out of range refuses the change, and so does Seed-VC, first.
    let direct = "/set/data/direct_voice_settings";
    let direct_settings = |data: Value| {
        let answer = ui.request(direct, Some(data));
        (answer["status"].as_u64().unwrap_or_default(), answer["result"]["settings"].to_string())
    };
    let direct_changed = r#"{"mode":"converted","runtime":"","reference":"","engine":"rvc","rvc_runtime":"","rvc_model":"/m/voice.onnx","rvc_index":"","rvc_pitch":-24,"rvc_index_rate":1,"rvc_device":"cuda","rvc_threads":64,"rvc_highpass":false}"#;
    let every = json!({
        "rvc_highpass": false, "rvc_pitch": -24, "mode": "converted", "rvc_index_rate": 1, "rvc_threads": 64, "rvc_device": "cuda",
        "rvc_model": "/m/voice.onnx",
    });
    assert_eq!(direct_settings(every), taken(direct_changed));
    let direct_refused = (400, r#"{"error_code":"vc_settings_invalid"}"#.to_string());
    for bad in [
        json!(null),
        json!("passthrough"),
        json!([]),
        json!({ "unknown": 1 }),
        json!({ "engine": "other" }),
        json!({ "engine": null }),
        json!({ "mode": "live" }),
        json!({ "mode": 1 }),
        json!({ "rvc_pitch": 25 }),
        json!({ "rvc_pitch": -25 }),
        json!({ "rvc_pitch": 1.0 }),
        json!({ "rvc_pitch": "1" }),
        json!({ "rvc_index_rate": 1.5 }),
        json!({ "rvc_index_rate": -0.1 }),
        json!({ "rvc_index_rate": true }),
        json!({ "rvc_index_rate": "0.5" }),
        json!({ "rvc_threads": -1 }),
        json!({ "rvc_threads": 65 }),
        json!({ "rvc_threads": 1.0 }),
        json!({ "rvc_device": "tpu" }),
        json!({ "rvc_highpass": 1 }),
        json!({ "rvc_model": "a\nb" }),
        json!({ "runtime": "r".repeat(4097) }),
        json!({ "reference": null }),
    ] {
        assert_eq!(send(direct, bad.clone()), direct_refused, "{bad}");
    }
    let retired = (400, format!(r#"{{"error_code":"vc_engine_unavailable","settings":{direct_changed}}}"#));
    for seed_vc in [json!({ "engine": "seed-vc" }), json!({ "engine": "seed-vc", "unknown": 1 }), json!({ "engine": "seed-vc", "rvc_pitch": 99 })] {
        assert_eq!(send(direct, seed_vc.clone()), retired, "{seed_vc}");
    }
    let direct_kept = direct_changed.replace(r#""rvc_pitch":-24"#, r#""rvc_pitch":3"#);
    assert_eq!(direct_settings(json!({ "rvc_pitch": 3 })), taken(&direct_kept));
    let direct_saved = r#"{"mode":"passthrough","runtime":"","reference":"","engine":"rvc","rvc_runtime":"","rvc_model":"","rvc_index":"","rvc_pitch":3,"rvc_index_rate":0.0,"rvc_device":"auto","rvc_threads":2,"rvc_highpass":true}"#;
    let back = json!({ "mode": "passthrough", "rvc_model": "", "rvc_index_rate": 0.0, "rvc_device": "auto", "rvc_threads": 2, "rvc_highpass": true });
    assert_eq!(direct_settings(back), taken(direct_saved));

    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(file["SPEECH_SERVER_SETTINGS"].to_string(), servers_saved.replace(r#","profile_order":["japanese","multilingual","asr"]"#, ""));
    // The fields 0.5 added are left out while they hold their defaults.
    let direct_file = r#"{"mode":"passthrough","runtime":"","reference":"","engine":"rvc","rvc_runtime":"","rvc_model":"","rvc_index":"","rvc_pitch":3,"rvc_index_rate":0.0,"rvc_threads":2}"#;
    assert_eq!(file["DIRECT_VOICE_SETTINGS"].to_string(), direct_file);
    for (name, text) in [("mode", "original"), ("output_device", "Speakers"), ("multilingual_voice", "ryan"), ("monitor_volume", "50")] {
        assert_eq!(file["VOICE_SETTINGS"][name], text, "{name}");
    }
    ui.stop();
}

#[test]
fn the_old_whisper_weights_are_left_alone() {
    // Up to 0.5 the settings showed the Whisper weights of 0.2 and earlier and removed them on
    // request. That screen went in 0.6.0 (#288): nothing looks at the folder or removes it.
    let temp = tempfile::tempdir().unwrap();
    let whisper = temp.path().join("data").join("weights").join("whisper");
    std::fs::create_dir_all(whisper.join("base")).unwrap();
    std::fs::write(whisper.join("base").join("model.bin"), vec![0u8; 64]).unwrap();
    let ui = Ui::with(Setup { dir: Some(temp.path().to_path_buf()), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot.get("/get/data/old_whisper_weights"), None);
    for removed in ["/get/data/old_whisper_weights", "/run/delete_old_whisper_weights"] {
        assert_eq!(ui.request(removed, None)["status"], 404, "{removed}");
    }
    assert_eq!(std::fs::read(whisper.join("base").join("model.bin")).unwrap().len(), 64);
    ui.stop();
}

#[test]
fn the_remaining_switches_and_choices() {
    // Auto Select off: with it on, start-up replaces the saved choice by the OS default.
    let saved = json!({ "SELECTED_MIC_HOST": "Windows WASAPI", "SELECTED_SPEAKER_DEVICE_ID": "{0.0.0.00000000}.{abc}", "AUTO_MIC_SELECT": false, "AUTO_SPEAKER_SELECT": false });
    let ui = Ui::with(Setup { saved: Some(saved), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/auto_mic_select"], false);
    assert_eq!(snapshot["/get/data/selected_speaker_device_id"], "{0.0.0.00000000}.{abc}");
    assert_eq!(snapshot["/get/data/check_software_updates"], true);
    assert!(snapshot["/get/data/voice_settings"].is_object());

    assert_eq!(ui.ok("/set/enable/logger_feature", None), true);
    assert_eq!(ui.ok("/set/disable/check_software_updates", None), false);
    assert_eq!(ui.ok("/set/disable/translation", None), false);
    assert_eq!(ui.ok("/set/data/mic_word_filter", Some(json!(["a", "b", "a"]))), json!(["a", "b"]));
    assert_eq!(ui.request("/set/data/mic_word_filter", Some(json!("ab")))["status"], 500);
    ui.ok("/run/shutdown", None);
    let file = ui.saved();
    assert_eq!(file["LOGGER_FEATURE"], true);
    assert_eq!(file["CHECK_SOFTWARE_UPDATES"], false);
    assert_eq!(file["MIC_WORD_FILTER"], json!(["a", "b"]));
    ui.stop();
}

// CT-04 (docs/spec/contracts.md): an invalid value is not saved.
#[test]
fn experimental_features_are_all_off_and_a_bad_value_is_refused() {
    // The listed features start off; the check itself is also tested
    // with made-up ids in src/config/schema.rs.
    // Old tray and Talk AI flags cannot opt users in to the new features.
    let off = json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": false, "avatar_parameters": false });
    let ui = Ui::with(Setup { saved: Some(json!({ "EXPERIMENTAL_FEATURES": { "graduated_long_ago": true, "talk_ai": true } })), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/experimental_features"], off, "an id no longer listed is dropped");
    assert_eq!(ui.ok("/get/data/experimental_features", None), off);
    assert_eq!(ui.ok("/set/data/experimental_features", Some(json!({ "unknown": true }))), off);
    let answer = ui.request("/set/data/experimental_features", Some(json!("on")));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    assert_eq!(answer["result"]["data"], off);
    // The tray companion and Talk AI graduated (#355, #388): their old ids are not features any more.
    assert_eq!(ui.ok("/set/data/experimental_features", Some(json!({ "tray_companion": true }))), off);
    assert_eq!(ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai": true }))), off);
    let on = json!({ "saved_phrases": true, "talk_ai_conversation": false, "talk_ai_proxy": false, "avatar_parameters": false });
    assert_eq!(ui.ok("/set/data/experimental_features", Some(json!({ "saved_phrases": true }))), on);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["EXPERIMENTAL_FEATURES"], on);
    assert_eq!(ui.saved()["TRAY_COMPANION_HEXAGRAM"], false, "the old id turns nothing on");
    ui.stop();
}

#[test]
fn usage_presets_start_with_translation_and_keep_the_known_ids_in_order() {
    // Nothing saved: a new install shows what translation needs, in both environments, as the
    // first-run setup leaves it when it is skipped (#1569, decision ★6 (a) of the design).
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/usage_presets"], json!(["translation"]));
    let picked = json!(["nonverbal", "voice_changer", "accessibility"]);
    // Several can be picked; each is kept once, in the list's order, and an id this version
    // does not know is left out. "all" and specific presets are mutually exclusive (#1107).
    let given = json!(["accessibility", "voice_changer", "nonverbal", "nonverbal", "a_later_one"]);
    assert_eq!(ui.ok("/set/data/usage_presets", Some(given)), picked);
    assert_eq!(ui.ok("/set/data/usage_presets", Some(json!(["translation", "all"]))), json!(["all"]));
    assert_eq!(ui.ok("/set/data/usage_presets", Some(picked.clone())), picked);
    // The presets of #554 that no purpose took over are not taken any more.
    for bad in [json!([]), json!(["a_later_one"]), json!(["basic"]), json!(["multilingual"]), json!("translation"), json!([1]), json!(null)] {
        let answer = ui.request("/set/data/usage_presets", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"], picked, "{bad}");
    }
    // A change made against the list it read (AR-07): stored while that list is still saved, and
    // otherwise answered VALIDATION_CONFIG_VALUE_CHANGED with the saved list, nothing changed. The
    // check still decides what it keeps, and a list it refuses keeps the saved one.
    let translation = json!(["translation"]);
    assert_eq!(ui.ok("/set/data/usage_presets", Some(json!({ "value": translation, "expected": picked }))), translation);
    let stale = ui.request("/set/data/usage_presets", Some(json!({ "value": ["all"], "expected": picked })));
    assert_eq!(error_code(&stale), "VALIDATION_CONFIG_VALUE_CHANGED");
    assert_eq!(stale["result"]["data"], translation, "the saved list");
    for bad in [json!({ "value": [], "expected": translation }), json!({ "value": ["all"] }), json!({ "value": ["all"], "expected": translation, "x": 1 })] {
        let answer = ui.request("/set/data/usage_presets", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"], translation, "{bad}");
    }
    assert_eq!(ui.ok("/set/data/usage_presets", Some(json!({ "value": picked, "expected": translation }))), picked);
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["USAGE_PRESETS"], picked);
    ui.stop();
}

#[test]
fn the_usage_environment_starts_at_both_and_takes_one_of_three() {
    // Where the app is used (#1569): VR, the desktop or both; saved at once.
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/usage_environment"], json!("both"));
    for environment in ["vr", "desktop", "both", "desktop"] {
        assert_eq!(ui.ok("/set/data/usage_environment", Some(json!(environment))), json!(environment));
    }
    for bad in [json!("headset"), json!(""), json!(["vr"]), json!(1), json!(null)] {
        let answer = ui.request("/set/data/usage_environment", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"], json!("desktop"), "{bad}");
    }
    assert_eq!(ui.ok("/get/data/usage_environment", None), json!("desktop"));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["USAGE_ENVIRONMENT"], json!("desktop"));
    ui.stop();
    // A saved choice is kept; one this version does not know falls back to both.
    let ui = Ui::with(Setup { saved: Some(json!({ "USAGE_PRESETS": ["voice_changer"], "USAGE_ENVIRONMENT": "vr" })), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/usage_environment"], json!("vr"));
    assert_eq!(snapshot["/get/data/usage_presets"], json!(["voice_changer"]), "a file saved with the environment is not migrated");
    ui.stop();
    let ui = Ui::with(Setup { saved: Some(json!({ "USAGE_PRESETS": ["nonverbal"], "USAGE_ENVIRONMENT": "a_later_one" })), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/usage_environment"], json!("both"));
    assert_eq!(snapshot["/get/data/usage_presets"], json!(["nonverbal"]));
    ui.stop();
}

#[test]
fn the_first_run_setup_opens_by_itself_once_on_a_new_install_only() {
    // A new install (#1572, ★6 (a)): it opens by itself after the usage data notice, once.
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/first_run_setup_auto_open"], json!(true));
    assert_eq!(snapshot["/get/data/first_run_setup"], json!(true), "the suggestion is a key of its own");
    assert_eq!(ui.ok("/set/disable/first_run_setup_auto_open", None), json!(false));
    assert_eq!(ui.ok("/get/data/first_run_setup_auto_open", None), json!(false));
    assert_eq!(ui.ok("/get/data/first_run_setup", None), json!(true), "opening it by itself does not end the suggestion");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["FIRST_RUN_SETUP_AUTO_OPEN"], json!(false));
    ui.stop();
    // An update: the app was used already, so it stays as it was, opened from the first screen (#935).
    let ui = Ui::with(Setup { saved: Some(json!({ "UI_LANGUAGE": "ja" })), ..Setup::default() });
    assert_eq!(ui.ready()["/get/data/first_run_setup_auto_open"], json!(false));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["FIRST_RUN_SETUP_AUTO_OPEN"], json!(false), "the migration was saved");
    ui.stop();
    // A file that could not be read is a new start.
    let ui = Ui::with(Setup { raw: Some("{not json".into()), ..Setup::default() });
    assert_eq!(ui.ready()["/get/data/first_run_setup_auto_open"], json!(true));
    ui.stop();
}

/// What a start makes of the saved usage presets: `(USAGE_PRESETS, USAGE_ENVIRONMENT)` as the
/// start-up answers them and as the file keeps them after.
fn usage_after_start(setup: Setup) -> (Value, Value) {
    let ui = Ui::with(setup);
    let snapshot = ui.ready();
    let answered = (snapshot["/get/data/usage_presets"].clone(), snapshot["/get/data/usage_environment"].clone());
    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    assert_eq!((saved["USAGE_PRESETS"].clone(), saved["USAGE_ENVIRONMENT"].clone()), answered, "the file keeps what the start answered");
    ui.stop();
    answered
}

#[test]
fn an_update_keeps_every_switch_and_page_its_usage_presets_showed() {
    // The migration table of the design (usage-presets-review-2026-11-30.md, 4.1; decision ★5 (a)):
    // each preset of #554 maps to purposes that show at least what it showed, in both environments.
    let saved = |presets: Value| Setup { saved: Some(json!({ "UI_LANGUAGE": "ja", "USAGE_PRESETS": presets })), ..Setup::default() };
    let both = json!("both");
    let cases = [
        (json!(["all"]), json!(["all"])),
        (json!(["basic"]), json!(["translation"])),
        (json!(["nonverbal"]), json!(["translation", "nonverbal"])),
        (json!(["multilingual"]), json!(["translation", "nonverbal"])),
        (json!(["voice_changer"]), json!(["translation", "voice_changer"])),
        // Several: the union, each purpose once, in the purposes' order.
        (json!(["nonverbal", "voice_changer"]), json!(["translation", "nonverbal", "voice_changer"])),
        (json!(["basic", "multilingual"]), json!(["translation", "nonverbal"])),
        // A mix with "all" is "all" (#1107).
        (json!(["basic", "all"]), json!(["all"])),
        // An id no version knew is left out; a list with none known keeps the new default.
        (json!(["basic", "a_later_one"]), json!(["translation"])),
        (json!(["a_later_one"]), json!(["translation"])),
        (json!("basic"), json!(["translation"])),
    ];
    for (presets, migrated) in cases {
        assert_eq!(usage_after_start(saved(presets.clone())), (migrated, both.clone()), "{presets}");
    }
    // Settings saved before the presets (#554, Q-15): everything stays in sight.
    let older = Setup { saved: Some(json!({ "UI_LANGUAGE": "ja", "OVERLAY_VR_PANEL": true })), ..Setup::default() };
    assert_eq!(usage_after_start(older), (json!(["all"]), both.clone()));
    // An older version that opened a newer file kept its environment but saved its own presets:
    // a retired id still maps, and the environment the user chose stays.
    let downgraded = Setup { saved: Some(json!({ "USAGE_PRESETS": ["basic", "nonverbal"], "USAGE_ENVIRONMENT": "desktop" })), ..Setup::default() };
    assert_eq!(usage_after_start(downgraded), (json!(["translation", "nonverbal"]), json!("desktop")));
    // A new install, and a file that could not be read (moved aside, a new start): the defaults.
    assert_eq!(usage_after_start(Setup::default()), (json!(["translation"]), both.clone()));
    let unreadable = Setup { raw: Some("{not json".into()), ..Setup::default() };
    assert_eq!(usage_after_start(unreadable), (json!(["translation"]), both));
}

#[test]
fn the_catalogs_start_as_a_grid_and_keep_the_layout_chosen() {
    // How the model catalogs lay out their cards: a grid at first, a list when chosen, kept for
    // the next start.
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/catalog_layout"], json!("grid"));
    assert_eq!(ui.ok("/set/data/catalog_layout", Some(json!("list"))), json!("list"));
    for bad in [json!("tiles"), json!(""), json!(1), json!(null)] {
        let answer = ui.request("/set/data/catalog_layout", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
    }
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["CATALOG_LAYOUT"], json!("list"));
    ui.stop();
    let ui = Ui::with(Setup { saved: Some(json!({ "UI_LANGUAGE": "ja", "CATALOG_LAYOUT": "list" })), ..Setup::default() });
    assert_eq!(ui.ready()["/get/data/catalog_layout"], json!("list"));
    ui.stop();
}

#[test]
fn the_theme_starts_as_dark_plum_and_keeps_the_preset_and_the_own_colours_chosen() {
    // The app's theme (#965): the brand's Dark Plum at first, with its colours as the user's own;
    // a preset and the user's own colours when chosen, kept for the next start. The colours are
    // saved in lower case; the core checks the preset's form, not the UI's list of presets.
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    let default = json!({ "preset": "dark_plum", "custom": { "base": "#261633", "accent": "#a47af5" } });
    assert_eq!(snapshot["/get/data/theme"], default);
    let chosen = json!({ "preset": "custom", "custom": { "base": "#10272B", "accent": "#3fc8c2" } });
    let saved = json!({ "preset": "custom", "custom": { "base": "#10272b", "accent": "#3fc8c2" } });
    assert_eq!(ui.ok("/set/data/theme", Some(chosen)), saved);
    assert_eq!(ui.ok("/set/data/theme", Some(json!({ "preset": "a_newer_preset_2", "custom": saved["custom"] })))["preset"],
        "a_newer_preset_2");
    for bad in [
        json!("midnight"),
        json!({ "preset": "midnight" }),
        json!({ "preset": "Midnight", "custom": default["custom"] }),
        json!({ "preset": "", "custom": default["custom"] }),
        json!({ "preset": "2nd", "custom": default["custom"] }),
        json!({ "preset": "a".repeat(33), "custom": default["custom"] }),
        json!({ "preset": "custom", "custom": { "base": "#261633" } }),
        json!({ "preset": "custom", "custom": { "base": "#261633", "accent": "#a47af5ff" } }),
        json!({ "preset": "custom", "custom": { "base": "261633", "accent": "#a47af5" } }),
        json!({ "preset": "custom", "custom": { "base": "#26163g", "accent": "#a47af5" } }),
        json!({ "preset": "custom", "custom": { "base": "#261633", "accent": "#a47af5", "text": "#ffffff" } }),
        json!({ "preset": "custom", "custom": default["custom"], "extra": true }),
        json!(null),
    ] {
        let answer = ui.request("/set/data/theme", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
    }
    ui.ok("/set/data/theme", Some(saved.clone()));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["THEME"], saved);
    ui.stop();
    let ui = Ui::with(Setup { saved: Some(json!({ "UI_LANGUAGE": "ja", "THEME": saved })), ..Setup::default() });
    assert_eq!(ui.ready()["/get/data/theme"], saved);
    ui.stop();
}

#[test]
fn the_tray_companions_hexagram_is_a_switch_of_its_own_and_starts_off() {
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/tray_companion_hexagram"], json!(false));
    assert_eq!(ui.ok("/set/enable/tray_companion_hexagram", None), json!(true));
    assert_eq!(ui.ok("/get/data/tray_companion_hexagram", None), json!(true));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["TRAY_COMPANION_HEXAGRAM"], json!(true));
    assert_eq!(ui.saved()["EXPERIMENTAL_FEATURES"], json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": false, "avatar_parameters": false }));
    ui.stop();
}

/// #355: the tray companion graduated from the experimental features, and only its hexagram kept a
/// switch (2026-11-29 decision on #1453). Whoever had the feature on keeps the hexagram, and the
/// file names it by its own key from then on.
#[test]
fn a_tray_companion_turned_on_while_it_was_experimental_keeps_its_hexagram() {
    let ui = Ui::with(Setup { saved: Some(json!({ "EXPERIMENTAL_FEATURES": { "tray_companion": true, "talk_ai": true } })), ..Setup::default() });
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/tray_companion_hexagram"], json!(true));
    assert_eq!(snapshot["/get/data/experimental_features"], json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": false, "avatar_parameters": false }));
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["TRAY_COMPANION_HEXAGRAM"], json!(true));
    assert_eq!(ui.saved()["EXPERIMENTAL_FEATURES"], json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": false, "avatar_parameters": false }));
    ui.stop();

    // Off there, absent, or a file that names the setting itself: nothing is carried over.
    for saved in [
        json!({ "EXPERIMENTAL_FEATURES": { "tray_companion": false } }),
        json!({ "EXPERIMENTAL_FEATURES": { "talk_ai": true } }),
        json!({ "UI_LANGUAGE": "ja" }),
        json!({ "EXPERIMENTAL_FEATURES": { "tray_companion": "true" } }),
        json!({ "TRAY_COMPANION_HEXAGRAM": false, "EXPERIMENTAL_FEATURES": { "tray_companion": true } }),
    ] {
        let ui = Ui::with(Setup { saved: Some(saved.clone()), ..Setup::default() });
        assert_eq!(ui.ready()["/get/data/tray_companion_hexagram"], json!(false), "{saved}");
        ui.stop();
    }
    let ui = Ui::with(Setup { saved: Some(json!({ "TRAY_COMPANION_HEXAGRAM": true, "EXPERIMENTAL_FEATURES": { "tray_companion": false } })), ..Setup::default() });
    assert_eq!(ui.ready()["/get/data/tray_companion_hexagram"], json!(true));
    ui.stop();
}

#[test]
fn the_tray_companion_edge_is_one_of_the_four_and_starts_at_the_right() {
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/tray_companion_edge"], json!("right"));
    assert_eq!(ui.ok("/set/data/tray_companion_edge", Some(json!("bottom"))), json!("bottom"));
    let answer = ui.request("/set/data/tray_companion_edge", Some(json!("middle")));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["TRAY_COMPANION_EDGE"], json!("bottom"));
    ui.stop();
}

// #1502: where along its edge the hexagram is, and how far it was turned, are kept.
#[test]
fn the_hexagram_keeps_its_place_along_the_edge_and_how_far_it_was_turned() {
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/tray_companion_position"], json!("center"));
    assert_eq!(snapshot["/get/data/tray_companion_rotation"], json!(0));
    assert_eq!(ui.ok("/set/data/tray_companion_position", Some(json!("end"))), json!("end"));
    assert_eq!(ui.ok("/set/data/tray_companion_rotation", Some(json!(5))), json!(5));
    for (endpoint, value) in [
        ("/set/data/tray_companion_position", json!("middle")),
        ("/set/data/tray_companion_rotation", json!(6)),
        ("/set/data/tray_companion_rotation", json!(-1)),
        ("/set/data/tray_companion_rotation", json!("2")),
    ] {
        assert_eq!(error_code(&ui.request(endpoint, Some(value))), "VALIDATION_CONFIG_VALUE_INVALID", "{endpoint}");
    }
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["TRAY_COMPANION_POSITION"], json!("end"));
    assert_eq!(ui.saved()["TRAY_COMPANION_ROTATION"], json!(5));
    ui.stop();
}

#[test]
fn the_hexagram_tells_of_the_wheel_until_it_has_been_told_once() {
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/tray_companion_wheel_hint_shown"], json!(false));
    assert_eq!(ui.ok("/set/data/tray_companion_wheel_hint_shown", Some(json!(true))), json!(true));
    let answer = ui.request("/set/data/tray_companion_wheel_hint_shown", Some(json!("yes")));
    assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID");
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["TRAY_COMPANION_WHEEL_HINT_SHOWN"], json!(true));
    ui.stop();
}

#[test]
fn the_tray_companion_monitor_is_a_name_and_starts_empty_for_the_primary_one() {
    let ui = Ui::with(Setup::default());
    let snapshot = ui.ready();
    assert_eq!(snapshot["/get/data/tray_companion_monitor"], json!(""));
    assert_eq!(ui.ok("/set/data/tray_companion_monitor", Some(json!("\\\\.\\DISPLAY2"))), json!("\\\\.\\DISPLAY2"));
    for bad in [json!("a\nb"), json!(1), json!("x".repeat(257))] {
        let answer = ui.request("/set/data/tray_companion_monitor", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
    }
    ui.ok("/run/shutdown", None);
    assert_eq!(ui.saved()["TRAY_COMPANION_MONITOR"], json!("\\\\.\\DISPLAY2"));
    ui.stop();
}

#[test]
fn speaker_names_are_checked_answered_kept_out_of_the_log_and_not_saved() {
    // #447: names for the voices of one realtime session.
    let ui = Ui::with(Setup::default());
    ui.ready();
    let named = ui.ok("/set/data/speaker_names", Some(json!({ "namespace": "0a1b2c", "names": { "A": " ミカ ", "B": "" } })));
    assert_eq!(named, json!({ "namespace": "0a1b2c", "names": { "A": "ミカ" } }));
    let answer = ui.request("/set/data/speaker_names", Some(json!({ "namespace": "0a1b2c", "names": { "a": "x" } })));
    assert_eq!((answer["status"].clone(), error_code(&answer)), (json!(400), "speaker_names_invalid"));
    ui.ok("/run/shutdown", None);
    ui.flush_log();
    let logs = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap();
    assert!(logs.contains("/set/data/speaker_names"));
    assert!(!logs.contains("ミカ"), "a name reached the log");
    assert!(!ui.saved().to_string().contains("ミカ"), "a name was saved");
    ui.stop();
}

#[test]
fn saved_phrases_change_the_slots_named_are_checked_saved_and_kept_out_of_the_log() {
    // #445: eight slots, each a phrase the UI sends as typed text from its hotkey.
    let empty = json!({ "text": "" });
    let ui = Ui::with(Setup {
        saved: Some(json!({ "SAVED_PHRASES": {
            "saved_phrase_1": { "text": "こんにちは" },
            "saved_phrase_2": { "text": 3 },
            "saved_phrase_9": { "text": "from a newer version" },
        } })),
        ..Setup::default()
    });
    let snapshot = ui.ready();
    let phrases = &snapshot["/get/data/saved_phrases"];
    assert_eq!(phrases.as_object().map(|slots| slots.len()), Some(8), "{phrases}");
    assert_eq!(phrases["saved_phrase_1"], json!({ "text": "こんにちは" }), "a readable slot is kept");
    assert_eq!(phrases["saved_phrase_2"], empty, "an unreadable slot loads empty");
    assert!(phrases.get("saved_phrase_9").is_none(), "an unknown slot is left out");
    assert_eq!(snapshot["/get/data/hotkeys"]["saved_phrase_1"], Value::Null);

    let stored = ui.ok("/set/data/saved_phrases", Some(json!({ "saved_phrase_3": { "text": "マイクないです、文字で話します" } })));
    assert_eq!(stored["saved_phrase_3"], json!({ "text": "マイクないです、文字で話します" }));
    assert_eq!(stored["saved_phrase_1"], json!({ "text": "こんにちは" }), "the other slots are kept");
    let cleared = ui.ok("/set/data/saved_phrases", Some(json!({ "saved_phrase_1": { "text": "" } })));
    assert_eq!(cleared["saved_phrase_1"], empty);
    let longest = "あ".repeat(astarot_core::config::schema::SAVED_PHRASE_MAX_CHARS);
    assert_eq!(ui.ok("/set/data/saved_phrases", Some(json!({ "saved_phrase_8": { "text": longest } })))["saved_phrase_8"]["text"], json!(longest));
    for bad in [
        json!({ "saved_phrase_9": { "text": "x" } }),
        json!({ "saved_phrase_4": { "text": "a\nb" } }),
        json!({ "saved_phrase_4": { "text": "a\u{2028}b" } }),
        json!({ "saved_phrase_4": { "text": "a\u{2029}b" } }),
        json!({ "saved_phrase_4": { "text": "x".repeat(astarot_core::config::schema::SAVED_PHRASE_MAX_CHARS + 1) } }),
        json!({ "saved_phrase_4": "x" }),
        json!({ "saved_phrase_4": { "text": "x" }, "saved_phrase_5": { "text": 1 } }),
        json!(["x"]),
    ] {
        let answer = ui.request("/set/data/saved_phrases", Some(bad.clone()));
        assert_eq!(error_code(&answer), "VALIDATION_CONFIG_VALUE_INVALID", "{bad}");
        assert_eq!(answer["result"]["data"]["saved_phrase_4"], empty, "a refused request changes no slot: {bad}");
    }
    // A slot's key is a hotkey like the others.
    let keys = ui.ok("/set/data/hotkeys", Some(json!({ "saved_phrase_3": ["Ctrl", "Alt", "3"] })));
    assert_eq!(keys["saved_phrase_3"], json!(["Ctrl", "Alt", "3"]));
    ui.ok("/run/shutdown", None);
    let saved = ui.saved();
    assert_eq!(saved["SAVED_PHRASES"]["saved_phrase_3"], json!({ "text": "マイクないです、文字で話します" }));
    assert_eq!(saved["HOTKEYS"]["saved_phrase_3"], json!(["Ctrl", "Alt", "3"]));
    ui.flush_log();
    let logs = std::fs::read_to_string(ui.dir.join("logs").join("process.log")).unwrap();
    assert!(logs.contains("/set/data/saved_phrases"));
    for text in ["こんにちは", "マイクないです"] {
        assert!(!logs.contains(text), "a phrase reached the log");
    }
    ui.stop();
}

#[test]
fn hotkey_saves_give_a_chord_to_the_first_writer_and_allow_an_atomic_move() {
    let ui = Ui::with(Setup::default());
    ui.ready();
    let config = ui.backend.core().config();
    let barrier = std::sync::Barrier::new(2);
    let winners = std::thread::scope(|scope| {
        let saves = [json!({"toggle_tts": ["Ctrl", "Shift", "T"]}), json!({"saved_phrase_3": ["Shift", "Control", "t"]})]
            .map(|patch| scope.spawn(|| {
                barrier.wait();
                config.set("HOTKEYS", patch).is_ok()
            }));
        saves.map(|save| save.join().unwrap())
    });
    assert_ne!(winners[0], winners[1]);
    let before = config.get("HOTKEYS");
    assert_eq!(before["toggle_tts"].is_array(), winners[0]);
    assert_eq!(before["saved_phrase_3"].is_array(), winners[1]);
    let refused = ui.request("/set/data/hotkeys", Some(json!({"stop_voice": ["Ctrl", "Shift", "T"], "toggle_rvc": ["F9"]})));
    assert_eq!(error_code(&refused), "VALIDATION_CONFIG_VALUE_INVALID");
    assert_eq!(config.get("HOTKEYS"), before);
    let moved = ui.ok("/set/data/hotkeys", Some(json!({"toggle_tts": null, "saved_phrase_3": null, "stop_voice": ["Ctrl", "Shift", "T"]})));
    assert_eq!(moved["stop_voice"], json!(["Ctrl", "Shift", "T"]));
    ui.stop();
}

#[test]
fn old_hotkey_collisions_can_be_repaired_one_action_at_a_time() {
    let saved = json!({"HOTKEYS": {
        "toggle_tts": ["Ctrl", "T"], "stop_voice": ["Control", "t"], "toggle_rvc": ["Ctrl", "T"],
        "toggle_translation": ["F7"], "saved_phrase_3": ["F7"]
    }});
    let ui = Ui::with(Setup { saved: Some(saved), ..Setup::default() });
    ui.ready();
    let save = "/set/data/hotkeys";
    let first = ui.ok(save, Some(json!({"toggle_tts": null})));
    assert_eq!(first["stop_voice"], json!(["Control", "t"]));
    assert_eq!(first["toggle_rvc"], json!(["Ctrl", "T"]));
    let before = ui.ok(save, Some(json!({"toggle_voice_mute": ["F9"]})));
    // Replacing an owner is a new collision even if the number of duplicates stays the same.
    let refused = ui.request(save, Some(json!({"stop_voice": null, "toggle_tts": ["Control", "t"]})));
    assert_eq!(error_code(&refused), "VALIDATION_CONFIG_VALUE_INVALID");
    assert_eq!(ui.ok("/get/data/hotkeys", None), before);
    ui.ok(save, Some(json!({"toggle_rvc": ["F8"]})));
    ui.ok(save, Some(json!({"saved_phrase_3": null})));
    ui.ok("/run/shutdown", None);
    let keys = ui.saved()["HOTKEYS"].clone();
    assert_eq!(keys["toggle_rvc"], json!(["F8"]));
    assert_eq!(keys["toggle_translation"], json!(["F7"]));
    assert_eq!(keys["toggle_voice_mute"], json!(["F9"]));
    assert_eq!(keys["toggle_tts"], Value::Null);
    assert_eq!(keys["saved_phrase_3"], Value::Null);
    ui.stop();
}
