//! The settings whose value is an object keep their bytes in `config.json` (#1477).
//!
//! The core reads and writes these settings as Rust types of their own. These tests pin what the
//! file holds for each such setting after a start, a change and a save, byte for byte: the form
//! its check leaves, a newer version's value that this version cannot use (#560), and the default
//! when the value an older version saved is refused. Each expected text is the file's own lines
//! for the key, written out by hand, so that a change of the type cannot change them unnoticed.

mod common;

use astarot_core::config::secrets::{Faults, MemoryStore};
use astarot_core::config::{Config, Environment, Platform};
use astarot_speech_server::Profile;
use common::{Setup, Ui};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

/// The lines of `config.json` that hold `key`, as the file has them: from the key's name to the
/// end of its value, with the comma after it.
fn entry(dir: &Path, key: &str) -> String {
    let text = std::fs::read_to_string(dir.join("config.json")).unwrap();
    let name = format!("    \"{key}\": ");
    let mut lines = text.lines().skip_while(|line| !line.starts_with(&name));
    let first = lines.next().unwrap_or_else(|| panic!("{key} is not in the file:\n{text}"));
    let mut entry = vec![first];
    // The value ends where the file's next key begins, or where the file's object ends.
    entry.extend(lines.take_while(|line| !line.starts_with("    \"") && *line != "}"));
    entry.join("\n")
}

/// Starts the core on `dir`, lets `act` change the settings, and saves them as the shutdown does.
fn run(dir: &Path, raw: Option<&str>, act: impl FnOnce(&Ui)) {
    let ui = Ui::with(Setup { dir: Some(dir.to_path_buf()), raw: raw.map(str::to_owned), ..Setup::default() });
    ui.ready();
    act(&ui);
    assert_eq!(ui.ok("/run/shutdown", None), true);
    ui.stop();
}

const SPEECH_SERVERS_DEFAULT: &str = r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 1,
        "profiles": {
            "japanese": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "multilingual": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "asr": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            }
        }
    },"#;

#[test]
fn a_new_install_saves_the_default_speech_server_settings() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "SPEECH_SERVER_SETTINGS"), SPEECH_SERVERS_DEFAULT);
}

#[test]
fn saved_speech_server_settings_are_written_back_whole_and_a_change_keeps_that_form() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version: a part of each row, in another order, without the version.
    let saved = json!({ "SPEECH_SERVER_SETTINGS": { "profiles": {
        "asr": { "device": "Vulkan0", "vad_model": "/models/vad.gguf", "model": "/models/asr.gguf" },
        "japanese": { "low_latency": true, "model": "/models/ja.gguf" },
    } } });
    run(dir.path(), Some(&saved.to_string()), |_| {});
    assert_eq!(
        entry(dir.path(), "SPEECH_SERVER_SETTINGS"),
        r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 1,
        "profiles": {
            "japanese": {
                "model": "/models/ja.gguf",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": true
            },
            "multilingual": {
                "model": "",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": false
            },
            "asr": {
                "model": "/models/asr.gguf",
                "vad_model": "/models/vad.gguf",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "Vulkan0",
                "low_latency": false
            }
        }
    },"#
    );

    // The Settings page sends the fields it changed (AR-07); a downloaded model then replaces one
    // file of the settings.
    run(dir.path(), None, |ui| {
        let sent = json!({ "profiles": {
            "multilingual": { "voice_file": "/models/voice.gguf", "model": "/models/multi.gguf", "device": "cpu" },
            "asr": { "model": "/models/asr.gguf", "listening_model": "/models/listening.gguf", "vad_model": "/models/vad.gguf" },
        } });
        let answer = ui.ok("/set/data/speech_server_settings", Some(sent));
        assert_eq!(answer["profiles"]["japanese"]["model"], "/models/ja.gguf", "a row not sent keeps the saved value");
        assert_eq!(answer["profiles"]["asr"]["device"], "Vulkan0", "a field not sent keeps the saved value");
        let core = ui.backend.core();
        assert_eq!(core.speech_servers().replace_model_file(core, Profile::Asr, "vad_model", "/models/vad.gguf", "/downloads/vad.gguf"), Ok(()));
        // A change the page sends after that, of another field, keeps the downloaded file.
        let answer = ui.ok("/set/data/speech_server_settings", Some(json!({ "profiles": { "multilingual": { "device": "cpu" } } })));
        assert_eq!(answer["profiles"]["asr"]["vad_model"], "/downloads/vad.gguf");
    });
    assert_eq!(
        entry(dir.path(), "SPEECH_SERVER_SETTINGS"),
        r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 1,
        "profiles": {
            "japanese": {
                "model": "/models/ja.gguf",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "",
                "device": "auto",
                "low_latency": true
            },
            "multilingual": {
                "model": "/models/multi.gguf",
                "vad_model": "",
                "diarization_model": "",
                "listening_model": "",
                "voice_file": "/models/voice.gguf",
                "device": "cpu",
                "low_latency": false
            },
            "asr": {
                "model": "/models/asr.gguf",
                "vad_model": "/downloads/vad.gguf",
                "diarization_model": "",
                "listening_model": "/models/listening.gguf",
                "voice_file": "",
                "device": "Vulkan0",
                "low_latency": false
            }
        }
    },"#
    );
}

#[test]
fn speech_server_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    // A newer version's value (#560), beside a key this version does not know and one it retired.
    let newer = json!({
        mark: "99.0.0",
        "SPEECH_SERVER_SETTINGS": { "version": 2, "profiles": { "asr": { "model": "/models/asr.gguf", "engine": "next" } } },
        "SETTING_OF_A_NEWER_VERSION": { "kept": true },
        "WHISPER_WEIGHT_TYPE": "base",
    });
    run(dir.path(), Some(&newer.to_string()), |ui| {
        assert_eq!(ui.ok("/get/data/speech_server_settings", None)["profiles"]["asr"]["model"], "", "this version uses its default");
    });
    assert_eq!(
        entry(dir.path(), "SPEECH_SERVER_SETTINGS"),
        r#"    "SPEECH_SERVER_SETTINGS": {
        "version": 2,
        "profiles": {
            "asr": {
                "model": "/models/asr.gguf",
                "engine": "next"
            }
        }
    },"#
    );
    assert_eq!(
        entry(dir.path(), "SETTING_OF_A_NEWER_VERSION"),
        r#"    "SETTING_OF_A_NEWER_VERSION": {
        "kept": true
    }"#
    );
    assert!(!std::fs::read_to_string(dir.path().join("config.json")).unwrap().contains("WHISPER_WEIGHT_TYPE"));

    // The same value saved by this version or an older one is refused, and the default is saved.
    let older = json!({ "SPEECH_SERVER_SETTINGS": { "version": 2, "profiles": { "asr": { "model": "/models/asr.gguf", "engine": "next" } } } });
    run(dir.path(), Some(&older.to_string()), |_| {});
    assert_eq!(entry(dir.path(), "SPEECH_SERVER_SETTINGS"), SPEECH_SERVERS_DEFAULT);
}

/// The speech settings of a new install. The reading values 0.6 added are left out while they
/// hold their defaults, so that 0.5 can still read the file (`voice_settings::file_voice`).
const VOICE_DEFAULT: &str = r#"    "VOICE_SETTINGS": {
        "mode": "off",
        "mic_mode": "off",
        "direct_policy": "suppress",
        "target_slot": "1",
        "japanese_server": "bundled",
        "japanese_url": "http://127.0.0.1:8080",
        "japanese_voice": "none",
        "multilingual_url": "",
        "multilingual_voice": "ryan",
        "multilingual_server": "bundled",
        "japanese_seed": "",
        "multilingual_seed": "",
        "japanese_instructions": "",
        "multilingual_instructions": "",
        "output_device": "",
        "routing": "external",
        "monitor": "off",
        "monitor_device": "",
        "monitor_volume": "100",
        "conversion": "off",
        "japanese_engine": "speechcpp",
        "voicevox_url": "http://127.0.0.1:50021",
        "coeiroink_url": "http://127.0.0.1:50032",
        "aivis_url": "http://127.0.0.1:10101",
        "sharevox_url": "http://127.0.0.1:50025",
        "engine_voice_id": "",
        "engine_voice_speaker": "",
        "engine_voice_style": "",
        "coeiroink_speed": "1.0",
        "coeiroink_volume": "1.0",
        "coeiroink_pitch": "0.0",
        "coeiroink_intonation": "1.0",
        "coeiroink_pre_phoneme": "0.1",
        "coeiroink_post_phoneme": "0.1",
        "coeiroink_sampling_rate": "24000"
    },"#;

/// [`VOICE_DEFAULT`] with the text of these fields changed, each on its own line.
fn voice_with(values: &[(&str, &str)]) -> String {
    let mut entry = VOICE_DEFAULT.to_owned();
    for (field, value) in values {
        let line = |text: &str| format!("\n        \"{field}\": \"{text}\"");
        let old = VOICE_DEFAULT.lines().find_map(|text| text.strip_prefix(&format!("        \"{field}\": \""))).unwrap_or_else(|| panic!("{field}"));
        let old = old.trim_end_matches(',').trim_end_matches('"');
        assert_eq!(entry.matches(&line(old)).count(), 1, "{field}");
        entry = entry.replace(&line(old), &line(value));
    }
    entry
}

#[test]
fn a_new_install_saves_the_default_speech_settings() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), VOICE_DEFAULT);
}

#[test]
fn saved_speech_settings_are_written_back_whole_and_a_change_keeps_that_form() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version that named no server: it keeps the external ones (#566).
    let saved = json!({ "VOICE_SETTINGS": { "output_device": "Speakers", "japanese_voice": "ono_anna", "mode": "translated" } });
    run(dir.path(), Some(&saved.to_string()), |_| {});
    let restored = voice_with(&[
        ("mode", "translated"),
        ("japanese_server", "external"),
        ("japanese_voice", "ono_anna"),
        ("multilingual_server", "external"),
        ("output_device", "Speakers"),
    ]);
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), restored);

    // The page sends the fields it changed. A reading value 0.6 added is saved once it differs
    // from its default, after the others.
    run(dir.path(), None, |ui| {
        let sent = json!({ "aivis_speed": "1.25", "mode": "original", "monitor": "on", "monitor_volume": "40" });
        let answer = ui.ok("/set/data/voice_settings", Some(sent));
        assert_eq!((answer["mode"].as_str(), answer["voicevox_speed"].as_str()), (Some("original"), Some("1.0")), "the answer holds every field");
    });
    let changed = voice_with(&[
        ("mode", "original"),
        ("japanese_server", "external"),
        ("japanese_voice", "ono_anna"),
        ("multilingual_server", "external"),
        ("output_device", "Speakers"),
        ("monitor", "on"),
        ("monitor_volume", "40"),
    ])
    .replace("\"coeiroink_sampling_rate\": \"24000\"\n", "\"coeiroink_sampling_rate\": \"24000\",\n        \"aivis_speed\": \"1.25\"\n");
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), changed);
}

#[test]
fn a_managed_route_carried_over_to_windows_is_saved_as_the_external_output() {
    let dir = tempfile::tempdir().unwrap();
    let saved = json!({ "VOICE_SETTINGS": {
        "mode": "original", "mic_mode": "original", "routing": "managed", "japanese_voice": "ono_anna",
        "japanese_server": "bundled", "multilingual_server": "bundled",
    } });
    let ui = Ui::with(Setup { dir: Some(dir.path().to_path_buf()), raw: Some(saved.to_string()), platform: astarot_core::config::Platform::Windows, ..Setup::default() });
    ui.ready();
    assert_eq!(ui.ok("/run/shutdown", None), true);
    ui.stop();
    // No such route on Windows: the speech is off until an output is chosen.
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), voice_with(&[("japanese_voice", "ono_anna")]));
}

#[test]
fn speech_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    let value = json!({ "mode": "sing", "japanese_server": "bundled", "multilingual_server": "external" });
    let newer = json!({ mark: "99.0.0", "VOICE_SETTINGS": value });
    run(dir.path(), Some(&newer.to_string()), |ui| {
        assert_eq!(ui.ok("/get/data/voice_settings", None)["mode"], "off", "this version uses its default");
    });
    assert_eq!(
        entry(dir.path(), "VOICE_SETTINGS"),
        r#"    "VOICE_SETTINGS": {
        "mode": "sing",
        "japanese_server": "bundled",
        "multilingual_server": "external"
    },"#
    );

    let older = json!({ "VOICE_SETTINGS": value });
    run(dir.path(), Some(&older.to_string()), |_| {});
    assert_eq!(entry(dir.path(), "VOICE_SETTINGS"), VOICE_DEFAULT);
}

// The objects the store endpoints keep: the experimental features, the avatar link's parameters,
// the message formats and the proxy conversation's names and options.

const EXPERIMENTAL_DEFAULT: &str = r#"    "EXPERIMENTAL_FEATURES": {
        "saved_phrases": false,
        "talk_ai_conversation": false,
        "talk_ai_proxy": false,
        "avatar_parameters": false
    },"#;

const AVATAR_DEFAULT: &str = r#"    "AVATAR_PARAMETERS": {
        "state": true,
        "controls": true,
        "proxy": true,
        "names": {
            "speaking": "ASTAROT/Speaking",
            "translating": "ASTAROT/Translating",
            "rvc": "ASTAROT/RVC",
            "toggle_translation": "ASTAROT/Toggle/Translation",
            "toggle_tts": "ASTAROT/Toggle/TTS",
            "toggle_captions": "ASTAROT/Toggle/Captions",
            "your_language": "ASTAROT/Lang/Mine",
            "target_language": "ASTAROT/Lang/Theirs",
            "proxy": "ASTAROT/Proxy"
        }
    },"#;

const PROXY_NAMES_DEFAULT: &str = r#"    "TALK_AI_PROXY_NAMES": [],"#;

const PROXY_OPTIONS_DEFAULT: &str = r#"    "TALK_AI_PROXY_OPTIONS": {
        "resume_seconds": 20,
        "per_minute": 6,
        "per_ten_minutes": 30,
        "auto_stop_minutes": 60,
        "quiet_greeting": false,
        "chatbox": false
    },"#;

/// The message format of a new install, under `key`.
fn format_default(key: &str) -> String {
    format!(
        r#"    "{key}": {{
        "message": {{
            "prefix": "",
            "suffix": ""
        }},
        "separator": "\n",
        "translation": {{
            "prefix": "",
            "separator": "\n",
            "suffix": ""
        }},
        "translation_first": false
    }},"#
    )
}

#[test]
fn a_new_install_saves_the_default_objects_of_the_store_endpoints() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "EXPERIMENTAL_FEATURES"), EXPERIMENTAL_DEFAULT);
    assert_eq!(entry(dir.path(), "AVATAR_PARAMETERS"), AVATAR_DEFAULT);
    assert_eq!(entry(dir.path(), "SEND_MESSAGE_FORMAT_PARTS"), format_default("SEND_MESSAGE_FORMAT_PARTS"));
    assert_eq!(entry(dir.path(), "RECEIVED_MESSAGE_FORMAT_PARTS"), format_default("RECEIVED_MESSAGE_FORMAT_PARTS"));
    assert_eq!(entry(dir.path(), "TALK_AI_PROXY_NAMES"), PROXY_NAMES_DEFAULT);
    assert_eq!(entry(dir.path(), "TALK_AI_PROXY_OPTIONS"), PROXY_OPTIONS_DEFAULT);
}

#[test]
fn saved_objects_of_the_store_endpoints_keep_their_checks_form_and_a_change_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version: features that graduated or retired, a part of the avatar link
    // with a name two parts share, a format in another order, and options out of their range.
    let saved = json!({
        "EXPERIMENTAL_FEATURES": { "avatar_parameters": true, "tray_companion": true, "talk_ai": true },
        "AVATAR_PARAMETERS": {
            "names": { "rvc": "Avatar/Voice", "translating": "Avatar/Voice", "speaking": "bad name", "glow": "Avatar/Glow" },
            "controls": false,
            "glow": true,
        },
        "SEND_MESSAGE_FORMAT_PARTS": {
            "translation_first": true,
            "translation": { "suffix": "]", "separator": " / ", "prefix": "[" },
            "separator": " ",
            "message": { "suffix": "", "prefix": "" },
        },
        "RECEIVED_MESSAGE_FORMAT_PARTS": { "message": { "prefix": "", "suffix": "" }, "separator": "\n" },
        "TALK_AI_PROXY_NAMES": ["みお", "Mio"],
        "TALK_AI_PROXY_OPTIONS": { "chatbox": true, "per_minute": 50, "resume_seconds": 45, "budget": 3 },
    });
    run(dir.path(), Some(&saved.to_string()), |_| {});
    assert_eq!(
        entry(dir.path(), "EXPERIMENTAL_FEATURES"),
        r#"    "EXPERIMENTAL_FEATURES": {
        "saved_phrases": false,
        "talk_ai_conversation": false,
        "talk_ai_proxy": false,
        "avatar_parameters": true
    },"#
    );
    assert_eq!(
        entry(dir.path(), "AVATAR_PARAMETERS"),
        r#"    "AVATAR_PARAMETERS": {
        "state": true,
        "controls": false,
        "proxy": true,
        "names": {
            "speaking": "ASTAROT/Speaking",
            "translating": "Avatar/Voice",
            "rvc": "",
            "toggle_translation": "ASTAROT/Toggle/Translation",
            "toggle_tts": "ASTAROT/Toggle/TTS",
            "toggle_captions": "ASTAROT/Toggle/Captions",
            "your_language": "ASTAROT/Lang/Mine",
            "target_language": "ASTAROT/Lang/Theirs",
            "proxy": "ASTAROT/Proxy"
        }
    },"#
    );
    // A format is kept as it was given, in its own order.
    assert_eq!(
        entry(dir.path(), "SEND_MESSAGE_FORMAT_PARTS"),
        r#"    "SEND_MESSAGE_FORMAT_PARTS": {
        "translation_first": true,
        "translation": {
            "suffix": "]",
            "separator": " / ",
            "prefix": "["
        },
        "separator": " ",
        "message": {
            "suffix": "",
            "prefix": ""
        }
    },"#
    );
    // A part of a format is refused, and the default is saved.
    assert_eq!(entry(dir.path(), "RECEIVED_MESSAGE_FORMAT_PARTS"), format_default("RECEIVED_MESSAGE_FORMAT_PARTS"));
    assert_eq!(
        entry(dir.path(), "TALK_AI_PROXY_NAMES"),
        r#"    "TALK_AI_PROXY_NAMES": [
        "みお",
        "Mio"
    ],"#
    );
    assert_eq!(
        entry(dir.path(), "TALK_AI_PROXY_OPTIONS"),
        r#"    "TALK_AI_PROXY_OPTIONS": {
        "resume_seconds": 45,
        "per_minute": 6,
        "per_ten_minutes": 30,
        "auto_stop_minutes": 60,
        "quiet_greeting": false,
        "chatbox": true
    },"#
    );

    // The pages send what they change; a format comes whole, in the order the page gives it.
    run(dir.path(), None, |ui| {
        let features = ui.ok("/set/data/experimental_features", Some(json!({ "talk_ai_proxy": true })));
        assert_eq!(features, json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": true, "avatar_parameters": true }));
        let avatar = ui.ok("/set/data/avatar_parameters", Some(json!({ "names": { "rvc": "Avatar/RVC" }, "proxy": false })));
        assert_eq!((avatar["proxy"].clone(), avatar["names"]["rvc"].clone()), (json!(false), json!("Avatar/RVC")));
        let send = json!({
            "message": { "prefix": "", "suffix": "" },
            "separator": " | ",
            "translation": { "prefix": "(", "separator": ", ", "suffix": ")" },
            "translation_first": false,
        });
        assert_eq!(ui.ok("/set/data/send_message_format_parts", Some(send.clone())), send);
        let received = json!({
            "separator": " - ",
            "translation_first": true,
            "message": { "suffix": "", "prefix": ">" },
            "translation": { "separator": "/", "suffix": "", "prefix": "" },
        });
        assert_eq!(ui.ok("/set/data/received_message_format_parts", Some(received.clone())), received);
        assert_eq!(ui.ok("/set/data/talk_ai_proxy_names", Some(json!(["Mio", "みお", "ミオ"]))), json!(["Mio", "みお", "ミオ"]));
        let options = ui.ok("/set/data/talk_ai_proxy_options", Some(json!({ "quiet_greeting": true, "auto_stop_minutes": 0 })));
        assert_eq!(options["resume_seconds"], 45, "a field not sent keeps its value");
    });
    assert_eq!(
        entry(dir.path(), "EXPERIMENTAL_FEATURES"),
        r#"    "EXPERIMENTAL_FEATURES": {
        "saved_phrases": false,
        "talk_ai_conversation": false,
        "talk_ai_proxy": true,
        "avatar_parameters": true
    },"#
    );
    assert_eq!(
        entry(dir.path(), "AVATAR_PARAMETERS"),
        r#"    "AVATAR_PARAMETERS": {
        "state": true,
        "controls": false,
        "proxy": false,
        "names": {
            "speaking": "ASTAROT/Speaking",
            "translating": "Avatar/Voice",
            "rvc": "Avatar/RVC",
            "toggle_translation": "ASTAROT/Toggle/Translation",
            "toggle_tts": "ASTAROT/Toggle/TTS",
            "toggle_captions": "ASTAROT/Toggle/Captions",
            "your_language": "ASTAROT/Lang/Mine",
            "target_language": "ASTAROT/Lang/Theirs",
            "proxy": "ASTAROT/Proxy"
        }
    },"#
    );
    assert_eq!(
        entry(dir.path(), "SEND_MESSAGE_FORMAT_PARTS"),
        r#"    "SEND_MESSAGE_FORMAT_PARTS": {
        "message": {
            "prefix": "",
            "suffix": ""
        },
        "separator": " | ",
        "translation": {
            "prefix": "(",
            "separator": ", ",
            "suffix": ")"
        },
        "translation_first": false
    },"#
    );
    assert_eq!(
        entry(dir.path(), "RECEIVED_MESSAGE_FORMAT_PARTS"),
        r#"    "RECEIVED_MESSAGE_FORMAT_PARTS": {
        "separator": " - ",
        "translation_first": true,
        "message": {
            "suffix": "",
            "prefix": ">"
        },
        "translation": {
            "separator": "/",
            "suffix": "",
            "prefix": ""
        }
    },"#
    );
    assert_eq!(
        entry(dir.path(), "TALK_AI_PROXY_NAMES"),
        r#"    "TALK_AI_PROXY_NAMES": [
        "Mio",
        "みお",
        "ミオ"
    ],"#
    );
    assert_eq!(
        entry(dir.path(), "TALK_AI_PROXY_OPTIONS"),
        r#"    "TALK_AI_PROXY_OPTIONS": {
        "resume_seconds": 45,
        "per_minute": 6,
        "per_ten_minutes": 30,
        "auto_stop_minutes": 0,
        "quiet_greeting": true,
        "chatbox": true
    },"#
    );
}

#[test]
fn objects_of_the_store_endpoints_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    // Values this version's checks refuse, as a newer version might save them (#560).
    let values = json!({
        "EXPERIMENTAL_FEATURES": { "saved_phrases": "beta" },
        "AVATAR_PARAMETERS": ["speaking", "rvc"],
        "SEND_MESSAGE_FORMAT_PARTS": {
            "message": { "prefix": "", "suffix": "" },
            "separator": "\n",
            "translation": { "prefix": "", "separator": "\n", "suffix": "" },
            "translation_first": false,
            "emoji": true,
        },
        "TALK_AI_PROXY_NAMES": ["a", "b", "c", "d", "e", "f"],
        "TALK_AI_PROXY_OPTIONS": "relaxed",
    });
    let mut newer = values.clone();
    newer[mark] = json!("99.0.0");
    run(dir.path(), Some(&newer.to_string()), |ui| {
        assert_eq!(ui.ok("/get/data/experimental_features", None)["saved_phrases"], false, "this version uses its default");
        assert_eq!(ui.ok("/get/data/talk_ai_proxy_names", None), json!([]));
    });
    assert_eq!(
        entry(dir.path(), "EXPERIMENTAL_FEATURES"),
        r#"    "EXPERIMENTAL_FEATURES": {
        "saved_phrases": "beta"
    },"#
    );
    assert_eq!(
        entry(dir.path(), "AVATAR_PARAMETERS"),
        r#"    "AVATAR_PARAMETERS": [
        "speaking",
        "rvc"
    ],"#
    );
    assert_eq!(
        entry(dir.path(), "SEND_MESSAGE_FORMAT_PARTS"),
        r#"    "SEND_MESSAGE_FORMAT_PARTS": {
        "message": {
            "prefix": "",
            "suffix": ""
        },
        "separator": "\n",
        "translation": {
            "prefix": "",
            "separator": "\n",
            "suffix": ""
        },
        "translation_first": false,
        "emoji": true
    },"#
    );
    assert_eq!(
        entry(dir.path(), "TALK_AI_PROXY_NAMES"),
        r#"    "TALK_AI_PROXY_NAMES": [
        "a",
        "b",
        "c",
        "d",
        "e",
        "f"
    ],"#
    );
    assert_eq!(entry(dir.path(), "TALK_AI_PROXY_OPTIONS"), r#"    "TALK_AI_PROXY_OPTIONS": "relaxed","#);

    // The same values saved by this version or an older one are refused, and the defaults are saved.
    run(dir.path(), Some(&values.to_string()), |_| {});
    assert_eq!(entry(dir.path(), "EXPERIMENTAL_FEATURES"), EXPERIMENTAL_DEFAULT);
    assert_eq!(entry(dir.path(), "AVATAR_PARAMETERS"), AVATAR_DEFAULT);
    assert_eq!(entry(dir.path(), "SEND_MESSAGE_FORMAT_PARTS"), format_default("SEND_MESSAGE_FORMAT_PARTS"));
    assert_eq!(entry(dir.path(), "TALK_AI_PROXY_NAMES"), PROXY_NAMES_DEFAULT);
    assert_eq!(entry(dir.path(), "TALK_AI_PROXY_OPTIONS"), PROXY_OPTIONS_DEFAULT);
}

// The direct voice settings: the voice changer's mode, its RVC model and the RVC worker's choices.

/// The direct voice settings of a new install. The RVC worker's choices 0.5 added are left out
/// while they hold their defaults, so that 0.4 can still read the file (`voice_settings::file_direct`).
const DIRECT_DEFAULT: &str = r#"    "DIRECT_VOICE_SETTINGS": {
        "mode": "passthrough",
        "runtime": "",
        "reference": "",
        "engine": "rvc",
        "rvc_runtime": "",
        "rvc_model": "",
        "rvc_index": "",
        "rvc_pitch": 0,
        "rvc_index_rate": 0.0
    },"#;

#[test]
fn a_new_install_saves_the_default_direct_voice_settings() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "DIRECT_VOICE_SETTINGS"), DIRECT_DEFAULT);
}

#[test]
fn saved_direct_voice_settings_keep_their_numbers_as_written_and_a_change_and_a_model_switch_keep_that_form() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by 0.4, in another order: a Seed-VC conversion, which moves to RVC with its other
    // fields kept, and numbers as a person might write them. The check keeps a number as it was
    // written: the index rate's trailing zero stays.
    let saved = r#"{"DIRECT_VOICE_SETTINGS": {"rvc_index_rate": 0.50, "engine": "seed-vc", "mode": "converted", "runtime": "/seed", "reference": "/voice.wav", "rvc_pitch": -3, "rvc_threads": 4, "rvc_highpass": true}}"#;
    run(dir.path(), Some(saved), |_| {});
    assert_eq!(
        entry(dir.path(), "DIRECT_VOICE_SETTINGS"),
        r#"    "DIRECT_VOICE_SETTINGS": {
        "mode": "converted",
        "runtime": "/seed",
        "reference": "/voice.wav",
        "engine": "rvc",
        "rvc_runtime": "",
        "rvc_model": "",
        "rvc_index": "",
        "rvc_pitch": -3,
        "rvc_index_rate": 0.50,
        "rvc_threads": 4
    },"#
    );

    // The voice changer page sends the fields it changed, over the saved value (AR-07): a whole
    // index rate stays whole, and the worker's choices that differ from their defaults are saved.
    run(dir.path(), None, |ui| {
        let sent = json!({
            "rvc_index_rate": 1, "rvc_model": "/models/voice.pth", "rvc_index": "/models/voice.index", "rvc_pitch": 12,
            "rvc_device": "cpu", "rvc_highpass": false,
        });
        let answer = ui.ok("/set/data/direct_voice_settings", Some(sent));
        assert_eq!(answer["settings"]["runtime"], "/seed", "a field not sent keeps the saved value");
    });
    let changed = |model: &str, index: &str| {
        format!(
            r#"    "DIRECT_VOICE_SETTINGS": {{
        "mode": "converted",
        "runtime": "/seed",
        "reference": "/voice.wav",
        "engine": "rvc",
        "rvc_runtime": "",
        "rvc_model": {model},
        "rvc_index": {index},
        "rvc_pitch": 12,
        "rvc_index_rate": 1,
        "rvc_device": "cpu",
        "rvc_threads": 4,
        "rvc_highpass": false
    }},"#
        )
    };
    assert_eq!(entry(dir.path(), "DIRECT_VOICE_SETTINGS"), changed(r#""/models/voice.pth""#, r#""/models/voice.index""#));

    // A model of the user's own replaces the model and the index, and leaves the rest as it was.
    let file = dir.path().join("my models").join("voice.pth");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"pth").unwrap();
    let file = file.to_string_lossy().into_owned();
    run(dir.path(), None, |ui| {
        let registered = ui.ok("/run/register_user_model", Some(json!({ "target": "rvc", "name": "Voice", "paths": { "model": file } })));
        let id = registered["models"][0]["id"].clone();
        let expected = json!({ "model": "/models/voice.pth", "index": "/models/voice.index" });
        assert_eq!(ui.request("/run/apply_user_model", Some(json!({ "id": id, "expected": expected })))["status"], 200);
        // A change the page sends after that, of another field, keeps the model put in.
        let answer = ui.ok("/set/data/direct_voice_settings", Some(json!({ "rvc_pitch": 12 })));
        assert_eq!((answer["settings"]["rvc_model"].as_str(), answer["settings"]["rvc_index"].as_str()), (Some(file.as_str()), Some("")));
    });
    assert_eq!(entry(dir.path(), "DIRECT_VOICE_SETTINGS"), changed(&serde_json::to_string(&file).unwrap(), r#""""#));
}

#[test]
fn direct_voice_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    // An engine and a field this version does not know, as a newer version might save them (#560).
    let newer = format!(r#"{{"{mark}": "99.0.0", "DIRECT_VOICE_SETTINGS": {{"engine": "beatrice", "mode": "converted", "beatrice_model": "/b.bin", "rvc_index_rate": 0.50}}}}"#);
    run(dir.path(), Some(&newer), |ui| {
        assert_eq!(ui.backend.core().config().get("DIRECT_VOICE_SETTINGS")["engine"], "rvc", "this version uses its default");
    });
    assert_eq!(
        entry(dir.path(), "DIRECT_VOICE_SETTINGS"),
        r#"    "DIRECT_VOICE_SETTINGS": {
        "engine": "beatrice",
        "mode": "converted",
        "beatrice_model": "/b.bin",
        "rvc_index_rate": 0.50
    },"#
    );

    let older = r#"{"DIRECT_VOICE_SETTINGS": {"engine": "beatrice", "mode": "converted", "beatrice_model": "/b.bin", "rvc_index_rate": 0.50}}"#;
    run(dir.path(), Some(older), |_| {});
    assert_eq!(entry(dir.path(), "DIRECT_VOICE_SETTINGS"), DIRECT_DEFAULT);
}

// The translation settings: each tab's engine and languages, the translation services' keys and
// the device the local translation runs on.

const ENGINES_DEFAULT: &str = r#"    "SELECTED_TRANSLATION_ENGINES": {
        "1": "CTranslate2",
        "2": "CTranslate2",
        "3": "CTranslate2"
    },"#;

const DEVICE_DEFAULT: &str = r#"    "SELECTED_TRANSLATION_COMPUTE_DEVICE": {
        "device": "cpu",
        "device_index": 0,
        "device_name": "cpu",
        "compute_types": [
            "auto",
            "float32",
            "int8",
            "int8_float32"
        ]
    },"#;

/// One slot of a tab's languages, with its fields in the order given, as the file has it.
fn slot(name: &str, fields: [(&str, &str); 3]) -> String {
    let fields: Vec<String> = fields.iter().map(|(field, value)| format!("                \"{field}\": {value}")).collect();
    format!("            \"{name}\": {{\n{}\n            }}", fields.join(",\n"))
}

/// One tab of a language setting.
fn tab(name: &str, slots: &[String]) -> String {
    format!("        \"{name}\": {{\n{}\n        }}", slots.join(",\n"))
}

/// The lines of a language setting with these tabs.
fn languages(key: &str, tabs: &[String]) -> String {
    format!("    \"{key}\": {{\n{}\n    }},", tabs.join(",\n"))
}

const JAPANESE: [(&str, &str); 3] = [("language", r#""Japanese""#), ("country", r#""Japan""#), ("enable", "true")];

fn english(enable: &'static str) -> [(&'static str, &'static str); 3] {
    [("language", r#""English""#), ("country", r#""United States""#), ("enable", enable)]
}

/// A tab's own language as a new install has it.
fn own_default(name: &str) -> String {
    tab(name, &[slot("1", JAPANESE)])
}

/// A tab's target languages as a new install has them: English, used in the first slot only.
fn targets_default(name: &str) -> String {
    tab(name, &[slot("1", english("true")), slot("2", english("false")), slot("3", english("false"))])
}

/// Starts the core on `dir` with `store` as the key store, as [`run`] does.
fn run_on_store(dir: &Path, store: &Arc<MemoryStore>, raw: Option<&str>, act: impl FnOnce(&Ui)) {
    let ui = Ui::with(Setup {
        dir: Some(dir.to_path_buf()),
        raw: raw.map(str::to_owned),
        services: Setup::default().services.with(|s| s.secret_store = store.source()),
        ..Setup::default()
    });
    ui.ready();
    act(&ui);
    assert_eq!(ui.ok("/run/shutdown", None), true);
    ui.stop();
}

#[test]
fn a_new_install_saves_the_default_translation_settings_and_no_keys() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_ENGINES"), ENGINES_DEFAULT);
    let own = ["1", "2", "3"].map(own_default);
    assert_eq!(entry(dir.path(), "SELECTED_YOUR_LANGUAGES"), languages("SELECTED_YOUR_LANGUAGES", &own));
    let targets = ["1", "2", "3"].map(targets_default);
    assert_eq!(entry(dir.path(), "SELECTED_TARGET_LANGUAGES"), languages("SELECTED_TARGET_LANGUAGES", &targets));
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"), DEVICE_DEFAULT);
    let text = std::fs::read_to_string(dir.path().join("config.json")).unwrap();
    assert!(!text.contains(r#""AUTH_KEYS""#), "the keys are in the key store, not the file:\n{text}");
}

#[test]
fn saved_translation_settings_keep_their_checks_form_and_the_core_s_changes_keep_each_slot_s_order() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version, or by hand: tabs in another order, a tab this version does not
    // have, an engine that is not one, a language that is not one, a slot whose switch is not a
    // switch, slots whose fields are in another order, and a device of the list without its
    // compute types. The check keeps a slot as it was written, its fields in their order.
    let saved = r#"{
        "SELECTED_TAB_NO": "1",
        "SELECTED_TRANSLATION_ENGINES": {"4": "CTranslate2", "3": "DeepL_API", "2": "DeepL_API", "1": "NoSuchEngine"},
        "SELECTED_YOUR_LANGUAGES": {
            "3": "broken",
            "2": {"1": {"enable": true, "country": "United States", "language": "English"}},
            "1": {"1": {"language": "Klingon", "country": "Qo'noS", "enable": true}}
        },
        "SELECTED_TARGET_LANGUAGES": {"2": {
            "2": {"country": "Germany", "language": "German", "enable": true},
            "1": {"language": "Japanese", "enable": true, "country": "Japan"},
            "3": {"language": "French", "country": "France", "enable": "yes"}
        }},
        "SELECTED_TRANSLATION_COMPUTE_DEVICE": {"device_name": "cpu", "device_index": 0, "device": "cpu"}
    }"#;
    run(dir.path(), Some(saved), |_| {});
    assert_eq!(
        entry(dir.path(), "SELECTED_TRANSLATION_ENGINES"),
        r#"    "SELECTED_TRANSLATION_ENGINES": {
        "1": "CTranslate2",
        "2": "DeepL_API",
        "3": "DeepL_API"
    },"#
    );
    let english_reordered = [("enable", "true"), ("country", r#""United States""#), ("language", r#""English""#)];
    let own = [own_default("1"), tab("2", &[slot("1", english_reordered)]), own_default("3")];
    assert_eq!(entry(dir.path(), "SELECTED_YOUR_LANGUAGES"), languages("SELECTED_YOUR_LANGUAGES", &own));
    let german = slot("2", [("country", r#""Germany""#), ("language", r#""German""#), ("enable", "true")]);
    let japanese = slot("1", [("language", r#""Japanese""#), ("enable", "true"), ("country", r#""Japan""#)]);
    let targets = [targets_default("1"), tab("2", &[japanese, german.clone(), slot("3", english("false"))]), targets_default("3")];
    assert_eq!(entry(dir.path(), "SELECTED_TARGET_LANGUAGES"), languages("SELECTED_TARGET_LANGUAGES", &targets));
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"), DEVICE_DEFAULT);

    run(dir.path(), None, |ui| {
        // The second tab: its engine has no key, so the core falls back to the local one.
        assert_eq!(ui.ok("/set/data/selected_tab_no", Some(json!("2"))), "2");
        // The own language and the first target change places, each slot with its fields.
        let swapped = ui.ok("/run/swap_your_language_and_target_language", None);
        assert_eq!(swapped["your"]["2"]["1"]["language"], "Japanese");
        // A target the local translation cannot take: the core puts another language in its
        // place, in the slot as it was written. The request names only that slot, as the UI sends
        // it, and the other tabs and slots keep what is saved (AR-07).
        let basque = json!({ "country": "Spain", "enable": true, "language": "Basque" });
        let answer = ui.ok("/set/data/selected_target_languages", Some(json!({ "2": { "3": basque } })));
        assert_eq!(answer["2"]["3"]["language"], "Chinese Simplified");
        assert_eq!(answer["2"]["2"]["language"], "German");
        // An own language it cannot take: the core gives the tab a new one.
        let telugu = json!({ "country": "India", "language": "Telugu", "enable": true });
        assert_eq!(ui.ok("/set/data/selected_your_languages", Some(json!({ "2": { "1": telugu } })))["2"]["1"]["language"], "Japanese");
        // One tab's engine: the others keep theirs.
        let engines = ui.ok("/set/data/selected_translation_engines", Some(json!({ "1": "CTranslate2" })));
        assert_eq!(engines, json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "DeepL_API" }));
        // The device as the list gives it, whatever the order of the fields sent.
        let device = json!({ "device_index": 0, "device_name": "cpu", "device": "cpu" });
        assert_eq!(ui.ok("/set/data/selected_translation_compute_device", Some(device))["compute_types"][0], "auto");
        assert_eq!(ui.ok("/delete/data/deepl_auth_key", None), Value::Null);
    });
    assert_eq!(
        entry(dir.path(), "SELECTED_TRANSLATION_ENGINES"),
        r#"    "SELECTED_TRANSLATION_ENGINES": {
        "1": "CTranslate2",
        "2": "CTranslate2",
        "3": "DeepL_API"
    },"#
    );
    let own = ["1", "2", "3"].map(own_default);
    assert_eq!(entry(dir.path(), "SELECTED_YOUR_LANGUAGES"), languages("SELECTED_YOUR_LANGUAGES", &own));
    let chinese = slot("3", [("country", r#""China""#), ("enable", "true"), ("language", r#""Chinese Simplified""#)]);
    let targets = [targets_default("1"), tab("2", &[slot("1", english_reordered), german, chinese]), targets_default("3")];
    assert_eq!(entry(dir.path(), "SELECTED_TARGET_LANGUAGES"), languages("SELECTED_TARGET_LANGUAGES", &targets));
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"), DEVICE_DEFAULT);
    let text = std::fs::read_to_string(dir.path().join("config.json")).unwrap();
    assert!(!text.contains(r#""AUTH_KEYS""#), "{text}");
}

#[test]
fn translation_keys_the_store_does_not_take_stay_in_the_file_in_the_order_of_the_services() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::new();
    store.set_faults(Faults { write: true, ..Faults::default() });
    // Saved by 0.4, in another order and with a service this version does not have.
    let saved = r#"{"AUTH_KEYS": {"OpenAI_API": "sk-older-openai", "Unknown_API": "unknown", "DeepL_API": "older-deepl:fx", "Gemini_API": null}}"#;
    run_on_store(dir.path(), &store, Some(saved), |_| {});
    assert_eq!(
        entry(dir.path(), "AUTH_KEYS"),
        r#"    "AUTH_KEYS": {
        "DeepL_API": "older-deepl:fx",
        "OpenAI_API": "sk-older-openai"
    },"#
    );

    // A key deleted while the store still refuses: the file keeps the other.
    run_on_store(dir.path(), &store, None, |ui| {
        assert_eq!(ui.ok("/delete/data/openai_auth_key", None), Value::Null);
    });
    assert_eq!(
        entry(dir.path(), "AUTH_KEYS"),
        r#"    "AUTH_KEYS": {
        "DeepL_API": "older-deepl:fx"
    },"#
    );
}

#[test]
fn a_translation_device_that_needs_a_restart_is_saved_as_the_list_gives_it() {
    let dir = tempfile::tempdir().unwrap();
    let cuda = json!({ "device": "cuda", "device_index": 0, "device_name": "NVIDIA GPU (CUDA)", "compute_types": ["auto", "float16"] });
    let mut waiting = cuda.clone();
    waiting["restart_required"] = json!(true);
    let start = |device: &Value| {
        let mut env = common::environment(dir.path(), Platform::current());
        env.compute_devices = vec![Environment::cpu_device(), device.clone()];
        Config::open_with(env, MemoryStore::new())
    };
    let config = start(&waiting);
    let sent = json!({ "device_name": "NVIDIA GPU (CUDA)", "device_index": 0, "device": "cuda" });
    config.set("SELECTED_TRANSLATION_COMPUTE_DEVICE", sent).unwrap();
    config.save_now();
    config.close();
    drop(config);
    assert_eq!(
        entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"),
        r#"    "SELECTED_TRANSLATION_COMPUTE_DEVICE": {
        "device": "cuda",
        "device_index": 0,
        "device_name": "NVIDIA GPU (CUDA)",
        "compute_types": [
            "auto",
            "float16"
        ],
        "restart_required": true
    },"#
    );

    // The next start loads it: the list gives it without the mark, and so does the file.
    let config = start(&cuda);
    config.save_now();
    config.close();
    drop(config);
    assert_eq!(
        entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"),
        r#"    "SELECTED_TRANSLATION_COMPUTE_DEVICE": {
        "device": "cuda",
        "device_index": 0,
        "device_name": "NVIDIA GPU (CUDA)",
        "compute_types": [
            "auto",
            "float16"
        ]
    },"#
    );
}

#[test]
fn translation_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    // Values this version's checks refuse, as a newer version might save them (#560).
    let values = json!({
        "SELECTED_TRANSLATION_ENGINES": ["DeepL_API"],
        "SELECTED_YOUR_LANGUAGES": "Japanese",
        "SELECTED_TARGET_LANGUAGES": [],
        "SELECTED_TRANSLATION_COMPUTE_DEVICE": { "device": "npu", "device_index": 0, "device_name": "NPU" },
    });
    let mut newer = values.clone();
    newer[mark] = json!("99.0.0");
    run(dir.path(), Some(&newer.to_string()), |ui| {
        assert_eq!(ui.ok("/get/data/selected_translation_compute_device", None)["device"], "cpu", "this version uses its default");
        assert_eq!(ui.ok("/get/data/selected_translation_engines", None), json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2" }));
        // The core checks the tab's engine at the start and again here; the engine stays the
        // same, so the engines are not written (#1821).
        assert_eq!(ui.ok("/set/data/selected_tab_no", Some(json!("2"))), "2");
    });
    let engines_newer = r#"    "SELECTED_TRANSLATION_ENGINES": [
        "DeepL_API"
    ],"#;
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_ENGINES"), engines_newer);
    let own_newer = r#"    "SELECTED_YOUR_LANGUAGES": "Japanese","#;
    assert_eq!(entry(dir.path(), "SELECTED_YOUR_LANGUAGES"), own_newer);
    let targets_newer = r#"    "SELECTED_TARGET_LANGUAGES": [],"#;
    assert_eq!(entry(dir.path(), "SELECTED_TARGET_LANGUAGES"), targets_newer);
    assert_eq!(
        entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"),
        r#"    "SELECTED_TRANSLATION_COMPUTE_DEVICE": {
        "device": "npu",
        "device_index": 0,
        "device_name": "NPU"
    },"#
    );

    // The engines chosen in this version replace the newer version's; the languages nobody
    // changed stay as the newer version saved them.
    run(dir.path(), None, |ui| {
        let engines = ui.ok("/get/data/selected_translation_engines", None);
        assert_eq!(ui.ok("/set/data/selected_translation_engines", Some(engines.clone())), engines);
    });
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_ENGINES"), ENGINES_DEFAULT);
    assert_eq!(entry(dir.path(), "SELECTED_YOUR_LANGUAGES"), own_newer);
    assert_eq!(entry(dir.path(), "SELECTED_TARGET_LANGUAGES"), targets_newer);

    // The same values saved by this version or an older one are refused, and the defaults are saved.
    run(dir.path(), Some(&values.to_string()), |_| {});
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_ENGINES"), ENGINES_DEFAULT);
    let own = ["1", "2", "3"].map(own_default);
    assert_eq!(entry(dir.path(), "SELECTED_YOUR_LANGUAGES"), languages("SELECTED_YOUR_LANGUAGES", &own));
    let targets = ["1", "2", "3"].map(targets_default);
    assert_eq!(entry(dir.path(), "SELECTED_TARGET_LANGUAGES"), languages("SELECTED_TARGET_LANGUAGES", &targets));
    assert_eq!(entry(dir.path(), "SELECTED_TRANSLATION_COMPUTE_DEVICE"), DEVICE_DEFAULT);
}

// The recognition settings: realtime recognition's server, model, dictionary and inputs, and the
// recognition services' keys.

/// The realtime settings of a new install: the bundled server (#1266), nothing chosen yet.
const REALTIME_DEFAULT: &str = r#"    "REALTIME_ASR_SETTINGS": {
        "version": 1,
        "server": "bundled",
        "base_url": "http://127.0.0.1:8080",
        "model": "",
        "vocabulary": {
            "builtin": true,
            "terms": []
        },
        "mic": {
            "language": "ja",
            "endpoint": null,
            "follow_default": true
        },
        "speaker": {
            "language": "auto",
            "endpoint": null,
            "follow_default": true
        }
    },"#;

/// The same, with the external server: what a file saved before #1266 keeps.
fn realtime_external_default() -> String {
    REALTIME_DEFAULT.replace(r#""server": "bundled""#, r#""server": "external""#)
}

#[test]
fn a_new_install_saves_the_default_realtime_settings_and_no_recognition_keys() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), None, |_| {});
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), REALTIME_DEFAULT);
    let text = std::fs::read_to_string(dir.path().join("config.json")).unwrap();
    assert!(!text.contains(r#""TRANSCRIPTION_AUTH_KEYS""#), "the keys are in the key store, not the file:\n{text}");
}

#[test]
fn saved_realtime_settings_keep_their_checks_form_and_a_change_keeps_that_form() {
    let dir = tempfile::tempdir().unwrap();
    // Saved by an earlier version, or by hand: the fields in another order, without the version,
    // with the switch #1396 retired, an address that is the same server written another way, terms
    // to be made canonical (the second is the first's written form again), a threshold written
    // with a trailing zero, a microphone that does not follow the Device page and a pinned output.
    let saved = r#"{"REALTIME_ASR_SETTINGS": {
        "speaker": {"follow_default": false, "endpoint": {"serial": "18446744073709551615", "media_class": "Audio/Sink", "name": "alsa_output.usb", "cookie": "42"}, "language": "en"},
        "vad_threshold": 0.30,
        "start_server": true,
        "vocabulary": {"terms": ["  Avatar   Name = あ , い ", "avatar name=x"], "removed": ["  Friends+ "], "builtin": false},
        "model": "large v3",
        "silence_duration_ms": 600,
        "base_url": " http://localhost:8081/",
        "server": "external",
        "mic": {"follow_devices": false, "language": "en-US"}
    }}"#;
    run(dir.path(), Some(saved), |_| {});
    let kept = r#"    "REALTIME_ASR_SETTINGS": {
        "version": 1,
        "server": "external",
        "base_url": "http://127.0.0.1:8081",
        "model": "large v3",
        "vocabulary": {
            "builtin": false,
            "terms": [
                "Avatar Name=あ,い"
            ],
            "removed": [
                "Friends+"
            ]
        },
        "silence_duration_ms": 600,
        "vad_threshold": 0.3,
        "mic": {
            "language": "en-US",
            "endpoint": null,
            "follow_default": true,
            "follow_devices": false
        },
        "speaker": {
            "language": "en",
            "endpoint": {
                "cookie": "42",
                "serial": "18446744073709551615",
                "name": "alsa_output.usb",
                "media_class": "Audio/Sink"
            },
            "follow_default": false
        }
    },"#;
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), kept);

    // A start leaves them as they are.
    run(dir.path(), None, |ui| {
        assert_eq!(ui.ok("/get/data/realtime_asr_settings", None)["vad_threshold"], json!(0.3));
    });
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), kept);

    // The settings page sends a change (AR-07): the bundled server, a pinned microphone that still
    // follows the Device page, terms without the built-in ones taken out, the threshold back to its
    // default and the other party's language. A field it leaves out keeps the saved value: the
    // address, the silence, whether the built-in terms are used, and the other party's pinned
    // output.
    run(dir.path(), None, |ui| {
        let sent = json!({
            "mic": {
                "follow_devices": true,
                "endpoint": { "media_class": "Audio/Source", "name": "alsa_input.usb", "serial": "7", "cookie": "42" },
                "language": "auto",
            },
            "server": "bundled",
            "model": "haas-ja",
            "vocabulary": { "terms": ["猫丸=ねこまる"], "removed": [] },
            "vad_threshold": null,
            "speaker": { "language": "ja" },
        });
        let answer = ui.ok("/set/data/realtime_asr_settings", Some(sent));
        assert_eq!(answer["base_url"], "http://127.0.0.1:8081", "a field not sent keeps the saved value");
    });
    assert_eq!(
        entry(dir.path(), "REALTIME_ASR_SETTINGS"),
        r#"    "REALTIME_ASR_SETTINGS": {
        "version": 1,
        "server": "bundled",
        "base_url": "http://127.0.0.1:8081",
        "model": "haas-ja",
        "vocabulary": {
            "builtin": false,
            "terms": [
                "猫丸=ねこまる"
            ]
        },
        "silence_duration_ms": 600,
        "mic": {
            "language": "auto",
            "endpoint": {
                "cookie": "42",
                "serial": "7",
                "name": "alsa_input.usb",
                "media_class": "Audio/Source"
            },
            "follow_default": true,
            "follow_devices": true
        },
        "speaker": {
            "language": "ja",
            "endpoint": {
                "cookie": "42",
                "serial": "18446744073709551615",
                "name": "alsa_output.usb",
                "media_class": "Audio/Sink"
            },
            "follow_default": false
        }
    },"#
    );
}

#[test]
fn a_file_saved_before_the_bundled_server_was_the_default_keeps_the_external_one() {
    // #1266: a saved file that did not choose the bundled server itself keeps the external one,
    // with or without realtime settings of its own.
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), Some(r#"{"UI_LANGUAGE": "ja"}"#), |_| {});
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), realtime_external_default());

    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), Some(r#"{"REALTIME_ASR_SETTINGS": {"model": "large v3"}}"#), |_| {});
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), realtime_external_default().replace(r#""model": """#, r#""model": "large v3""#));

    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), Some(r#"{"REALTIME_ASR_SETTINGS": {"server": "bundled"}}"#), |_| {});
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), REALTIME_DEFAULT);
}

#[test]
fn realtime_settings_only_a_newer_version_reads_stay_as_they_were_and_an_older_ones_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = astarot_core::config::NEWEST_SAVING_VERSION;
    // A version and a server this version does not know, as a newer version might save them (#560).
    let newer = format!(r#"{{"{mark}": "99.0.0", "REALTIME_ASR_SETTINGS": {{"version": 2, "server": "cloud", "vad_threshold": 0.50}}}}"#);
    run(dir.path(), Some(&newer), |ui| {
        assert_eq!(ui.ok("/get/data/realtime_asr_settings", None)["server"], "external", "this version uses its default");
    });
    assert_eq!(
        entry(dir.path(), "REALTIME_ASR_SETTINGS"),
        r#"    "REALTIME_ASR_SETTINGS": {
        "version": 2,
        "server": "cloud",
        "vad_threshold": 0.50
    },"#
    );

    let older = r#"{"REALTIME_ASR_SETTINGS": {"version": 2, "server": "cloud", "vad_threshold": 0.50}}"#;
    run(dir.path(), Some(older), |_| {});
    assert_eq!(entry(dir.path(), "REALTIME_ASR_SETTINGS"), realtime_external_default());
}

#[test]
fn recognition_keys_the_store_does_not_take_stay_in_the_file_in_the_order_of_the_services() {
    let dir = tempfile::tempdir().unwrap();
    let store = MemoryStore::new();
    store.set_faults(Faults { write: true, ..Faults::default() });
    // Saved by 0.4, in another order, with a service this version does not have and an empty key.
    let saved = r#"{"TRANSCRIPTION_AUTH_KEYS": {"Deepgram": "dg-older", "Unknown_Whisper": "unknown", "Custom_Whisper": "", "Groq_Whisper": "gsk-older", "OpenAI_Whisper": null}}"#;
    run_on_store(dir.path(), &store, Some(saved), |_| {});
    assert_eq!(
        entry(dir.path(), "TRANSCRIPTION_AUTH_KEYS"),
        r#"    "TRANSCRIPTION_AUTH_KEYS": {
        "Groq_Whisper": "gsk-older",
        "Custom_Whisper": "",
        "Deepgram": "dg-older"
    },"#
    );

    // A key deleted while the store still refuses: the file keeps the others.
    run_on_store(dir.path(), &store, None, |ui| {
        assert_eq!(ui.ok("/delete/data/groq_whisper_auth_key", None), Value::Null);
        assert_eq!(ui.ok("/get/data/deepgram_auth_key", None), "dg-older");
    });
    assert_eq!(
        entry(dir.path(), "TRANSCRIPTION_AUTH_KEYS"),
        r#"    "TRANSCRIPTION_AUTH_KEYS": {
        "Custom_Whisper": "",
        "Deepgram": "dg-older"
    },"#
    );
}
