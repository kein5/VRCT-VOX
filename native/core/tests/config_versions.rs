//! Settings across versions (#560): a version that is started after a newer one, and then the newer
//! one again, must not have lost the newer one's settings on the way.

use serde_json::{Map, Value, json};
use std::path::Path;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform, RETIRED_KEYS};

fn environment(dir: &Path) -> Environment {
    Environment {
        version: "0.0.0".into(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.join("app"),
        data_dir: dir.join("data"),
        platform: Platform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("token".into()),
    }
}

fn read(dir: &Path) -> Map<String, Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).unwrap()).unwrap()
}

/// Makes the file the owner's only, as the app writes it: on Unix a file others may read is
/// written again at start, which these tests do not want.
fn owner_only(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}

// CT-04 (docs/spec/contracts.md): an unknown key is not used and is written back.
#[test]
fn a_setting_this_version_does_not_know_is_written_back_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let newer = json!({ "kind": "added later", "list": [1, 2.5, null], "nested": { "on": true } });
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string(&json!({
            "UI_LANGUAGE": "ja",
            "SETTING_OF_A_NEWER_VERSION": newer,
            "WHISPER_WEIGHT_TYPE": "base",
            "VERSION": "9.9.9",
        }))
        .unwrap(),
    )
    .unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    // It is not used ...
    assert_eq!(config.get("SETTING_OF_A_NEWER_VERSION"), Value::Null);
    assert_eq!(config.get("UI_LANGUAGE"), "ja");
    let saved = read(dir.path());
    // ... but it stays in the file, after the keys this version writes.
    assert_eq!(saved["SETTING_OF_A_NEWER_VERSION"], newer);
    assert_eq!(saved.keys().last().map(String::as_str), Some("SETTING_OF_A_NEWER_VERSION"));
    // A key an earlier version saved and this one retired goes, and so does a fixed value.
    assert!(RETIRED_KEYS.contains(&"WHISPER_WEIGHT_TYPE"));
    assert!(!saved.contains_key("WHISPER_WEIGHT_TYPE"));
    assert!(!saved.contains_key("VERSION"));

    // A change made in this version keeps it too.
    config.set("UI_LANGUAGE", json!("en")).unwrap();
    config.save_now();
    let saved = read(dir.path());
    assert_eq!(saved["UI_LANGUAGE"], "en");
    assert_eq!(saved["SETTING_OF_A_NEWER_VERSION"], newer);
    config.close();
    drop(config);

    // And the next start keeps it again.
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(read(dir.path())["SETTING_OF_A_NEWER_VERSION"], newer);
    config.close();
}

#[test]
fn the_settings_of_the_removed_local_whisper_are_not_written_back() {
    // The local Whisper engine and its options went in #288: a saved file of that time still
    // names them, and the migration leaves them out of the file (`lifecycle.rs`). They must not
    // come back as unknown keys kept for a newer version.
    let retired = json!({
        "WHISPER_WEIGHT_TYPE": "small",
        "SELECTED_TRANSCRIPTION_COMPUTE_DEVICE": { "device": "cpu", "device_index": 0 },
        "SELECTED_TRANSCRIPTION_COMPUTE_TYPE": "int8",
        "MIC_NO_REPEAT_NGRAM_SIZE": 3,
        "SPEAKER_NO_REPEAT_NGRAM_SIZE": 3,
        // The notice of the move to speech.cpp, retired in 0.6.0 (#288).
        "LOCAL_ASR_NOTICE_PENDING": true,
    });
    assert_eq!(retired.as_object().unwrap().len(), RETIRED_KEYS.len());
    let known: Vec<&str> = astarot_core::config::schema::keys().iter().map(|key| key.name).collect();
    for key in RETIRED_KEYS {
        assert!(retired.get(key).is_some(), "{key} is checked here");
        assert!(!known.contains(&key), "{key} is retired but still a setting");
    }
    for older in [
        // Before the move to speech.cpp (migrated with a notice up to 0.5).
        json!({ "SELECTED_TRANSCRIPTION_ENGINE": "Whisper", "LOCAL_ASR_MIGRATION": 1 }),
        // Already migrated: nothing else to change, so only the retired keys make it written.
        json!({ "LOCAL_ASR_MIGRATION": 2, "UI_LANGUAGE": "ja" }),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut saved = older.as_object().unwrap().clone();
        saved.extend(retired.as_object().unwrap().clone());
        saved.insert("SETTING_OF_A_NEWER_VERSION".into(), json!(true));
        std::fs::write(dir.path().join("config.json"), serde_json::to_string(&saved).unwrap()).unwrap();
        owner_only(&dir.path().join("config.json"));
        let config = Config::open_with(environment(dir.path()), MemoryStore::new());
        for check in ["at start", "after a change"] {
            let file = read(dir.path());
            for key in RETIRED_KEYS {
                assert!(!file.contains_key(key), "{older} {check}: {key} is still written");
            }
            assert_eq!(file["SETTING_OF_A_NEWER_VERSION"], true, "{older} {check}: the unknown key is kept");
            config.set("UI_LANGUAGE", json!("en")).unwrap();
            config.save_now();
        }
        config.close();
    }
}

#[test]
fn a_start_that_changes_nothing_leaves_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    // The first start writes every setting.
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    config.close();
    drop(config);
    let written = read(dir.path());
    assert!(!written.is_empty());

    // The same settings in another layout (as another version may write them, the keys in
    // another order): the next start has nothing to change, so it does not write.
    let mut reordered: Vec<(String, Value)> = written.clone().into_iter().collect();
    reordered.reverse();
    let compact = serde_json::to_string(&Value::Object(reordered.into_iter().collect())).unwrap();
    std::fs::write(&path, &compact).unwrap();
    owner_only(&path);
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), compact, "the file was written at start");
    config.close();
    drop(config);

    // A start that changes something writes it.
    let mut older = written.clone();
    older.shift_remove("USAGE_PRESETS");
    std::fs::write(&path, serde_json::to_string(&older).unwrap()).unwrap();
    owner_only(&path);
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(read(dir.path())["USAGE_PRESETS"], json!(["all"]), "the migration was saved");
    config.close();
}

/// `(japanese_server, multilingual_server)` of the speech settings.
fn servers(voice: &Value) -> (String, String) {
    (voice["japanese_server"].as_str().unwrap().into(), voice["multilingual_server"].as_str().unwrap().into())
}

#[test]
fn a_saved_file_that_never_chose_a_speech_server_keeps_the_external_one() {
    // New settings speak through the bundled server (#566). Before that a missing choice meant the
    // external server, so an update keeps it for a saved file that names none; a new install does
    // not get it. Python's `_migrateSpeechServers` does the same (tests/voice/test_speech_server_migration.py).
    let bundled = || ("bundled".to_string(), "bundled".to_string());
    let cases: [(Option<&str>, (&str, &str)); 8] = [
        (None, ("bundled", "bundled")),
        (Some("{}"), ("bundled", "bundled")),
        (Some("{not json"), ("bundled", "bundled")),
        (Some(r#"{"UI_LANGUAGE": "ja"}"#), ("external", "external")),
        (Some(r#"{"VOICE_SETTINGS": "not settings"}"#), ("external", "external")),
        (Some(r#"{"VOICE_SETTINGS": {"mode": "original", "output_device": "cable", "japanese_url": "http://127.0.0.1:50080"}}"#), ("external", "external")),
        (Some(r#"{"VOICE_SETTINGS": {"japanese_server": "bundled"}}"#), ("bundled", "external")),
        (Some(r#"{"VOICE_SETTINGS": {"japanese_server": "external", "multilingual_server": "bundled"}}"#), ("external", "bundled")),
    ];
    for (file, (japanese, multilingual)) in cases {
        let dir = tempfile::tempdir().unwrap();
        if let Some(text) = file {
            std::fs::write(dir.path().join("config.json"), text).unwrap();
        }
        let config = Config::open_with(environment(dir.path()), MemoryStore::new());
        let want = (japanese.to_string(), multilingual.to_string());
        let voice = config.get("VOICE_SETTINGS");
        assert_eq!(servers(&voice), want, "{file:?}");
        let written = read(dir.path())["VOICE_SETTINGS"].clone();
        assert_eq!(servers(&written), want, "{file:?}: the choice is saved");
        // The rest of the saved settings is kept as it was.
        let saved = file.and_then(|text| serde_json::from_str::<Value>(text).ok());
        match saved.as_ref().and_then(|saved| saved["VOICE_SETTINGS"].as_object()) {
            Some(fields) => {
                for (field, value) in fields {
                    assert_eq!(&written[field], value, "{file:?}: {field}");
                }
            }
            None => assert_eq!(written["japanese_url"], "http://127.0.0.1:8080", "{file:?}"),
        }
        config.close();
    }

    // A choice this version saved stays on the next start; a fresh file stays on the bundled server.
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(servers(&config.get("VOICE_SETTINGS")), bundled());
    let mut voice = config.get("VOICE_SETTINGS");
    voice["multilingual_server"] = json!("external");
    config.set("VOICE_SETTINGS", voice).unwrap();
    config.save_now();
    config.close();
    drop(config);
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(servers(&config.get("VOICE_SETTINGS")), ("bundled".to_string(), "external".to_string()));
    config.close();
}

#[test]
fn a_saved_file_keeps_its_recognition_server_and_a_new_install_takes_the_bundled_one() {
    // New settings recognize through the bundled server (#1266). Before that the default was the
    // external server, so a saved file keeps it unless it chose the bundled one itself; a value
    // the core cannot read counts as no choice. A new install, or a file that could not be read,
    // takes the bundled server.
    let cases: [(Option<&str>, &str); 9] = [
        (None, "bundled"),
        (Some("{}"), "bundled"),
        (Some("{not json"), "bundled"),
        (Some(r#"{"UI_LANGUAGE": "ja"}"#), "external"),
        (Some(r#"{"REALTIME_ASR_SETTINGS": {"version": 1}}"#), "external"),
        (Some(r#"{"REALTIME_ASR_SETTINGS": {"server": "cloud"}}"#), "external"),
        (Some(r#"{"REALTIME_ASR_SETTINGS": "not settings"}"#), "external"),
        (Some(r#"{"REALTIME_ASR_SETTINGS": {"server": "external", "base_url": "http://127.0.0.1:8090"}}"#), "external"),
        (Some(r#"{"REALTIME_ASR_SETTINGS": {"server": "bundled"}}"#), "bundled"),
    ];
    for (file, want) in cases {
        let dir = tempfile::tempdir().unwrap();
        if let Some(text) = file {
            std::fs::write(dir.path().join("config.json"), text).unwrap();
        }
        let config = Config::open_with(environment(dir.path()), MemoryStore::new());
        assert_eq!(config.get("REALTIME_ASR_SETTINGS")["server"], want, "{file:?}");
        let written = read(dir.path())["REALTIME_ASR_SETTINGS"].clone();
        assert_eq!(written["server"], want, "{file:?}: the choice is saved");
        // The rest of a saved choice is kept as it was.
        if file.is_some_and(|text| text.contains("8090")) {
            assert_eq!(written["base_url"], "http://127.0.0.1:8090");
        }
        config.close();
    }

    // A choice this version saved stays on the next start.
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    let mut realtime = config.get("REALTIME_ASR_SETTINGS");
    assert_eq!(realtime["server"], "bundled");
    realtime["server"] = json!("external");
    config.set("REALTIME_ASR_SETTINGS", realtime).unwrap();
    config.save_now();
    config.close();
    drop(config);
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(config.get("REALTIME_ASR_SETTINGS")["server"], "external", "the external server chosen here stays");
    config.close();
}

#[cfg(unix)]
#[test]
fn a_file_others_may_read_is_written_at_start_for_the_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    config.close();
    drop(config);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    config.close();
}

#[test]
fn a_translation_device_that_needs_a_restart_is_kept_for_the_next_start() {
    // A GPU build of ONNX Runtime set up during the run is listed with `restart_required`
    // (decision 2 (c)): it can be chosen, and the next start, which loads it, keeps the choice.
    let dir = tempfile::tempdir().unwrap();
    let cpu = Environment::cpu_device();
    let cuda = json!({ "device": "cuda", "device_index": 0, "device_name": "NVIDIA GPU (CUDA)", "compute_types": ["auto", "float32", "float16", "int4"] });
    let mut waiting = cuda.clone();
    waiting["restart_required"] = json!(true);
    let mut env = environment(dir.path());
    env.compute_devices = vec![cpu.clone(), waiting.clone()];
    let config = Config::open_with(env, MemoryStore::new());
    // Not in use yet.
    assert_eq!(config.get("COMPUTE_MODE"), "cpu");
    config.set("SELECTED_TRANSLATION_COMPUTE_DEVICE", json!({ "device": "cuda", "device_index": 0, "device_name": "NVIDIA GPU (CUDA)" })).unwrap();
    assert_eq!(config.get("SELECTED_TRANSLATION_COMPUTE_DEVICE"), waiting);
    config.set("SELECTED_TRANSLATION_COMPUTE_TYPE", json!("float16")).unwrap();
    config.save_now();
    config.close();
    drop(config);

    let mut env = environment(dir.path());
    env.compute_devices = vec![cpu.clone(), cuda.clone()];
    let config = Config::open_with(env, MemoryStore::new());
    assert_eq!(config.get("SELECTED_TRANSLATION_COMPUTE_DEVICE"), cuda);
    assert_eq!(config.get("SELECTED_TRANSLATION_COMPUTE_TYPE"), "float16");
    assert_eq!(config.get("COMPUTE_MODE"), "cuda");
    config.close();
    drop(config);

    // Started without it (the build was removed): the CPU, as with any device that is gone.
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(config.get("SELECTED_TRANSLATION_COMPUTE_DEVICE"), cpu);
    config.close();
}

#[test]
fn the_installer_s_language_is_taken_once_and_its_marker_goes() {
    // The installer leaves the language it ran in next to the app (`installer_language.txt`).
    // The first start takes it as the UI language and removes the file, so that a language
    // chosen later in the settings stays. A value other than `en` or `ja` is not taken, and its
    // file goes all the same.
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let marker = app.join("installer_language.txt");
    std::fs::write(&marker, " ja\n").unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(config.get("UI_LANGUAGE"), "ja");
    assert!(!marker.exists(), "the marker is used once");
    config.set("UI_LANGUAGE", json!("en")).unwrap();
    config.save_now();
    config.close();
    drop(config);

    // The next start has no marker: the language chosen in the settings stays.
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(config.get("UI_LANGUAGE"), "en");
    config.close();
    drop(config);

    // A language the app does not have is not taken, and its marker goes too.
    std::fs::write(&marker, "fr").unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    assert_eq!(config.get("UI_LANGUAGE"), "en");
    assert!(!marker.exists());
    config.close();
}

/// The installer preselects the UI language of the settings it installs over (#1261). It does not
/// parse `config.json` (distribution/nsis/template.nsi, ReadSavedUiLanguage): it finds the line of
/// `"UI_LANGUAGE"` as text and reads `"ja"` or `"en"` on it. So the saved file keeps the key on a
/// line of its own, with nothing else on that line that could read as a language.
#[test]
fn the_saved_ui_language_is_on_a_line_of_its_own_for_the_installer() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(environment(dir.path()), MemoryStore::new());
    config.set("UI_LANGUAGE", json!("ja")).unwrap();
    config.save_now();
    config.close();
    drop(config);
    let text = std::fs::read_to_string(dir.path().join("config.json")).unwrap();
    let lines: Vec<&str> = text.lines().filter(|line| line.contains("\"UI_LANGUAGE\"")).collect();
    assert_eq!(lines.len(), 1, "one line names the key");
    assert_eq!(lines[0].trim_end_matches(','), "    \"UI_LANGUAGE\": \"ja\"");
}

/// A value a newer version saved that this version cannot use (here a choice of the catalog's
/// layout this version does not have) is not used, but it is written back as it was, also after
/// this version saved and started again, until it is changed here (#560). The file names the
/// newest version that saved it, so it stays marked while this one runs. The same value saved by
/// this version, or by one that did not mark the file, is dropped (CT-04).
#[test]
fn a_value_only_a_newer_version_accepts_is_written_back_until_it_is_changed_here() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    let write = |saved: Value| std::fs::write(dir.path().join("config.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let open = || {
        let mut env = environment(dir.path());
        env.version = "0.6.0".into();
        Config::open_with(env, MemoryStore::new())
    };

    write(json!({ mark: "0.7.0", "CATALOG_LAYOUT": "compact", "UI_LANGUAGE": "ja" }));
    let config = open();
    assert_eq!(config.get("CATALOG_LAYOUT"), "grid", "this version uses its default");
    assert_eq!(config.get("UI_LANGUAGE"), "ja");
    config.save_now();
    let saved = read(dir.path());
    assert_eq!((saved["CATALOG_LAYOUT"].clone(), saved[mark].clone()), (json!("compact"), json!("0.7.0")));
    config.close();

    // Started again, it is still the newer version's value in a file marked by that version.
    let config = open();
    config.save_now();
    assert_eq!(read(dir.path())["CATALOG_LAYOUT"], "compact");
    // Changed here, the new value is written.
    config.set("CATALOG_LAYOUT", json!("list")).unwrap();
    config.save_now();
    let saved = read(dir.path());
    assert_eq!((saved["CATALOG_LAYOUT"].clone(), saved[mark].clone()), (json!("list"), json!("0.7.0")));
    config.close();

    // Saved by this version, or by one that did not mark the file: not a newer version's value.
    for marked in [Some("0.6.0"), None] {
        let mut saved = json!({ "CATALOG_LAYOUT": "compact" });
        if let Some(version) = marked {
            saved[mark] = json!(version);
        }
        write(saved);
        let config = open();
        config.save_now();
        let saved = read(dir.path());
        assert_eq!((saved["CATALOG_LAYOUT"].clone(), saved[mark].clone()), (json!("grid"), json!("0.6.0")), "{marked:?}");
        config.close();
    }
}

/// Dev or placeholder build versions (`0.0.0`, `0.0.0-dev`, empty, or unparseable) must never
/// stamp `NEWEST_SAVING_VERSION` on an unmarked/fresh file or downgrade a recorded version.
#[test]
fn placeholder_or_older_version_never_overwrites_or_stamps_newest_saving_version() {
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    let open_version = |dir: &Path, version: &str| {
        let mut env = environment(dir);
        env.version = version.into();
        Config::open_with(env, MemoryStore::new())
    };

    // 1. Fresh config.json with placeholder version: NEWEST_SAVING_VERSION is omitted, not "0.0.0".
    for placeholder in ["0.0.0", "0.0.0-dev", "0.0.0+build.1", "", "not-a-semver", "0.8.0+"] {
        let dir = tempfile::tempdir().unwrap();
        let config = open_version(dir.path(), placeholder);
        config.save_now();
        let saved = read(dir.path());
        assert!(!saved.contains_key(mark), "placeholder {placeholder:?} must not stamp {mark}");
        config.close();
    }

    // 1b. Valid semver with build metadata (e.g. Cargo version `0.8.0+build.1`) IS recorded.
    {
        let dir = tempfile::tempdir().unwrap();
        let config = open_version(dir.path(), "0.8.0+build.1");
        config.save_now();
        assert_eq!(read(dir.path())[mark], "0.8.0+build.1");
        config.close();
    }

    // 2. Existing unmarked config.json opened by "0.0.0": does not stamp "0.0.0".
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.json"), r#"{"UI_LANGUAGE":"ja"}"#).unwrap();
    let config = open_version(dir.path(), "0.0.0");
    config.save_now();
    let saved = read(dir.path());
    assert!(!saved.contains_key(mark), "0.0.0 must not stamp an unmarked config.json");
    assert_eq!(saved["UI_LANGUAGE"], "ja");
    config.close();

    // 3. Existing config.json marked by a real version opened by "0.0.0" or an older version:
    //    preserves the newer recorded version untouched.
    for (existing, running) in [
        ("0.8.0", "0.0.0"),
        ("0.8.0-beta.1", "0.0.0"),
        ("0.8.0", "0.7.0"),
        ("0.8.0", "0.8.0-beta.1"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("config.json"),
            serde_json::to_string(&json!({ mark: existing, "UI_LANGUAGE": "ja" })).unwrap(),
        )
        .unwrap();
        let config = open_version(dir.path(), running);
        config.save_now();
        let saved = read(dir.path());
        assert_eq!(
            saved[mark], existing,
            "running {running} must preserve recorded {existing}"
        );
        config.close();
    }

    // 4. A file previously polluted with "0.0.0" is cleaned up rather than perpetuating "0.0.0",
    //    and a real version upgrades it cleanly.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string(&json!({ mark: "0.0.0", "UI_LANGUAGE": "ja" })).unwrap(),
    )
    .unwrap();
    let config = open_version(dir.path(), "0.0.0");
    config.save_now();
    assert!(!read(dir.path()).contains_key(mark), "bogus 0.0.0 mark is dropped");
    config.close();

    let config = open_version(dir.path(), "0.8.0");
    config.save_now();
    assert_eq!(read(dir.path())[mark], "0.8.0");
    config.close();
}

/// The speech and direct voice settings are written in a form older versions read
/// (`voice_settings::file_voice`, `file_direct`); a newer version's value this one cannot use is
/// still written back as it was (#560).
#[test]
fn a_newer_versions_speech_and_direct_voice_settings_are_written_back_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    let voice = json!({ "mode": "sing", "japanese_server": "bundled", "multilingual_server": "bundled" });
    let direct = json!({ "mode": "converted", "engine": "added_later" });
    let write = |saved: Value| std::fs::write(dir.path().join("config.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let open = || Config::open_with(environment(dir.path()), MemoryStore::new());

    write(json!({ mark: "99.0.0", "VOICE_SETTINGS": voice, "DIRECT_VOICE_SETTINGS": direct }));
    let config = open();
    assert_eq!((config.get("VOICE_SETTINGS")["mode"].clone(), config.get("DIRECT_VOICE_SETTINGS")["engine"].clone()), (json!("off"), json!("rvc")), "this version uses its defaults");
    config.save_now();
    let saved = read(dir.path());
    assert_eq!((saved["VOICE_SETTINGS"].clone(), saved["DIRECT_VOICE_SETTINGS"].clone()), (voice.clone(), direct.clone()));
    // Changed here, the new value is written, in the form older versions read.
    config.set("VOICE_SETTINGS", json!({ "japanese_voice": "ono_anna" })).unwrap();
    config.save_now();
    let saved = read(dir.path());
    assert_eq!(saved["VOICE_SETTINGS"]["japanese_voice"], "ono_anna");
    assert!(saved["VOICE_SETTINGS"].get("voicevox_speed").is_none(), "a reading value 0.6 added stays out at its default");
    assert_eq!(saved["DIRECT_VOICE_SETTINGS"], direct);
    config.close();

    // Saved by this version or an older one: refused, and the defaults are written.
    write(json!({ "VOICE_SETTINGS": voice, "DIRECT_VOICE_SETTINGS": direct }));
    let config = open();
    config.save_now();
    let saved = read(dir.path());
    assert_eq!((saved["VOICE_SETTINGS"]["mode"].clone(), saved["DIRECT_VOICE_SETTINGS"]["engine"].clone()), (json!("off"), json!("rvc")));
    config.close();
}

/// The usage presets across versions (#1569): the presets of #554 are mapped once, and what a
/// version does not know never stops a start. A newer version's environment this one does not
/// have is written back as it was (#560); a purpose it does not have is left out of the list.
#[test]
fn the_usage_presets_carry_across_older_and_newer_versions() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    let write = |saved: Value| std::fs::write(dir.path().join("config.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let open = || Config::open_with(environment(dir.path()), MemoryStore::new());
    let usage = |saved: &Map<String, Value>| (saved["USAGE_PRESETS"].clone(), saved["USAGE_ENVIRONMENT"].clone());

    // Saved by a version with the presets of #554: mapped, and the mapping is saved.
    write(json!({ "USAGE_PRESETS": ["multilingual", "voice_changer"] }));
    let config = open();
    assert_eq!(config.get("USAGE_PRESETS"), json!(["translation", "nonverbal", "voice_changer"]));
    assert_eq!(usage(&read(dir.path())), (json!(["translation", "nonverbal", "voice_changer"]), json!("both")), "the migration was saved");
    config.close();
    drop(config);
    // Started again, nothing is mapped twice: the file has an environment now.
    let config = open();
    assert_eq!(config.get("USAGE_PRESETS"), json!(["translation", "nonverbal", "voice_changer"]));
    config.close();
    drop(config);

    // Saved by a newer version: the purposes this one knows are used, and the environment it does
    // not know is written back until it is changed here.
    write(json!({ mark: "0.7.0", "USAGE_PRESETS": ["accessibility", "a_later_purpose"], "USAGE_ENVIRONMENT": "a_later_place" }));
    let config = open();
    assert_eq!((config.get("USAGE_PRESETS"), config.get("USAGE_ENVIRONMENT")), (json!(["accessibility"]), json!("both")));
    config.save_now();
    assert_eq!(usage(&read(dir.path())), (json!(["accessibility"]), json!("a_later_place")));
    config.set("USAGE_ENVIRONMENT", json!("vr")).unwrap();
    config.save_now();
    assert_eq!(read(dir.path())["USAGE_ENVIRONMENT"], "vr");
    config.close();
}
