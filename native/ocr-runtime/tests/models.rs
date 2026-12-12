//! Model resolution: the catalog table, the character lists and the file checks.

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::{fixture, reference_dir};
use astarot_ocr_runtime::chatbox::{build_chatbox_detector, is_allowed_model_path, ChatboxDetector, UPSTREAM_FILE_NAME};
use astarot_ocr_runtime::failure::Log;
use astarot_ocr_runtime::languages::{resolve_model_spec, selectable_languages, BASE_MODEL_ID};
use astarot_ocr_runtime::models::{catalog, catalog_entry, characters, is_installed, missing_models, resolve_artifact, resolve_model_files, DETECTOR_FILE_NAME, DETECTOR_MODEL_ID};
use astarot_ocr_runtime::Error;

// CT-11 (docs/spec/contracts.md): the models chat reading downloads are entries of the catalog,
// which pins them.
/// Chat reading reads the `ocr` entries of the model catalog, the ones the downloads offer (#1349):
/// every model a language needs, and the chatbox detector, is one of them with the files chat
/// reading resolves by role. `native/core/tests/downloads.rs` checks that the downloads list the
/// same entries.
#[test]
fn each_language_s_models_are_catalog_entries_with_the_files_chat_reading_reads() {
    let roles = |id: &str| -> Vec<&str> { catalog_entry(id).unwrap_or_else(|| panic!("{id} is a chat-reading entry")).artifacts.iter().map(|a| a.role).collect() };
    assert_eq!(roles(BASE_MODEL_ID), ["det", "rec", "dict"]);
    for language in selectable_languages() {
        let spec = resolve_model_spec(language).unwrap();
        if spec.rec_model_id != BASE_MODEL_ID {
            assert_eq!(roles(spec.rec_model_id), ["rec", "dict"], "{language}");
        }
    }
    assert_eq!(roles(DETECTOR_MODEL_ID), ["detector"]);
    assert!(catalog().all(|entry| entry.target == "ocr"));
    // An entry of another target is not one chat reading resolves.
    assert_eq!(catalog_entry("qwen3-06b-q8"), None);
}

/// The character lists read from inference.yml match what PyYAML gave the Python code.
#[test]
#[ignore = "requires OCR reference fixtures"]
fn characters_match_pyyaml() {
    let lists = fixture("engine/characters.json").expect("prepare the OCR reference fixtures");
    let root = reference_dir().join("downloaded_models");
    for (model_id, expected) in lists.as_object().unwrap() {
        let path = resolve_artifact(&root, model_id, "dict").unwrap();
        let found = characters(&path).unwrap();
        let expected: Vec<String> = expected.as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
        assert_eq!(found.len(), expected.len(), "{model_id}");
        assert!(found == expected, "{model_id}: the character lists differ");
    }
    println!("METRIC characters: {} lists identical", lists.as_object().unwrap().len());
}

#[derive(Default)]
struct Logs {
    errors: Mutex<Vec<String>>,
    infos: Mutex<Vec<String>>,
}

impl Log for Logs {
    fn error(&self, message: &str) {
        self.errors.lock().unwrap().push(message.into());
    }
    fn info(&self, message: &str) {
        self.infos.lock().unwrap().push(message.into());
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ocr-runtime-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn missing_and_invalid_downloads_are_reported() {
    let root = scratch("models");
    let logs = Arc::new(Logs::default());
    let log: Arc<dyn Log> = logs.clone();
    // Without the detector's download, chat is read without it, and that is not an error.
    assert!(build_chatbox_detector(&root, 1, &log).is_none());
    assert!(logs.errors.lock().unwrap().is_empty() && logs.infos.lock().unwrap().is_empty());
    let spec = resolve_model_spec("Korean").unwrap();
    assert_eq!(missing_models(&root, &spec), vec![BASE_MODEL_ID.to_string(), "ppocrv5-korean".to_string()]);
    match resolve_model_files(Some(&root), &spec) {
        Err(Error::ModelsMissing(ids)) => assert_eq!(ids, vec![BASE_MODEL_ID.to_string(), "ppocrv5-korean".to_string()]),
        other => panic!("expected ModelsMissing, got {other:?}"),
    }
    match resolve_model_files(None, &spec) {
        Err(Error::ModelsMissing(ids)) => assert_eq!(ids.len(), 2),
        other => panic!("expected ModelsMissing, got {other:?}"),
    }

    // Files of the right size but different content are invalid, not missing.
    let entry = catalog_entry(DETECTOR_MODEL_ID).unwrap();
    let dir = root.join(entry.id).join(entry.revision);
    std::fs::create_dir_all(&dir).unwrap();
    let artifact = entry.artifacts[0];
    std::fs::write(dir.join(artifact.filename), vec![0u8; artifact.size as usize]).unwrap();
    assert!(is_installed(&root, DETECTOR_MODEL_ID));
    assert!(matches!(resolve_artifact(&root, DETECTOR_MODEL_ID, "detector"), Err(Error::ModelsInvalid(_))));
    // A detector that does not match the catalog is not loaded, and the log says why.
    assert!(build_chatbox_detector(&root, 1, &log).is_none());
    assert_eq!(logs.errors.lock().unwrap().len(), 1);
    assert!(logs.errors.lock().unwrap()[0].contains("hash mismatch"));
    assert!(logs.infos.lock().unwrap()[0].contains("does not match the catalog; reading without it"));
    // Truncated: not installed.
    std::fs::write(dir.join(artifact.filename), b"short").unwrap();
    assert!(!is_installed(&root, DETECTOR_MODEL_ID));
    assert!(matches!(resolve_artifact(&root, DETECTOR_MODEL_ID, "detector"), Err(Error::ModelsMissing(_))));
    #[cfg(unix)]
    {
        // A symbolic link in place of the file does not count as a download.
        let target = root.join("elsewhere.onnx");
        std::fs::write(&target, vec![0u8; artifact.size as usize]).unwrap();
        std::fs::remove_file(dir.join(artifact.filename)).unwrap();
        std::os::unix::fs::symlink(&target, dir.join(artifact.filename)).unwrap();
        assert!(!is_installed(&root, DETECTOR_MODEL_ID));
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The upstream VRCT detector never runs in ASTAROT (AGENTS.md): only our download's file name is
/// loaded, and not even that where the upstream detector was shipped beside a frozen Python build.
#[test]
fn only_our_detector_s_file_name_may_be_loaded() {
    let root = scratch("detector");
    assert!(is_allowed_model_path(&root.join(DETECTOR_FILE_NAME)));
    assert!(ChatboxDetector::new(root.join(DETECTOR_FILE_NAME), 1).is_ok());
    for refused in [root.join(UPSTREAM_FILE_NAME), root.join("CHATBOX_YOLOX_TINY.ONNX"), root.join("detector.onnx"), PathBuf::from("/")] {
        assert!(!is_allowed_model_path(&refused), "{refused:?}");
        assert!(matches!(ChatboxDetector::new(refused, 1), Err(Error::Invalid(_))));
    }
    let exe = std::env::current_exe().unwrap();
    let beside = exe.parent().unwrap();
    for shipped in [beside.join("ocr_onnx"), beside.join("_internal").join("ocr_onnx")] {
        assert!(!is_allowed_model_path(&shipped.join(DETECTOR_FILE_NAME)), "{shipped:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn character_lists_refuse_what_they_cannot_read_exactly() {
    let root = scratch("yaml");
    let write = |body: &str| {
        let path = root.join("rec.yml");
        std::fs::write(&path, body).unwrap();
        path
    };
    let ok = write("Global:\n  model_name: x\nPostProcess:\n  name: CTCLabelDecode\n  character_dict:\n  - a\n  - ''''\n  - '#'\n  - ~\n  - 0\nOther: 1\n");
    assert_eq!(characters(&ok).unwrap(), vec!["a", "'", "#", "None", "0"]);
    assert!(matches!(characters(&write("PostProcess:\n  character_dict:\n  - yes\n")), Err(Error::ModelsInvalid(_))));
    assert!(matches!(characters(&write("PostProcess:\n  character_dict:\n  - \"a\"\n")), Err(Error::ModelsInvalid(_))));
    assert!(matches!(characters(&write("PostProcess:\n  name: x\n")), Err(Error::ModelsInvalid(_))));
    // The list ends at the first line of the section that is not an item.
    assert_eq!(characters(&write("PostProcess:\n  character_dict:\n  - a\n  - b\n  name: CTCLabelDecode\n  - c\n")).unwrap(), vec!["a", "b"]);
    // A quoted line break would be folded by YAML: refused, not guessed.
    assert!(matches!(characters(&write("PostProcess:\n  character_dict:\n  - '\r'\n")), Err(Error::ModelsInvalid(_))));
    let _ = std::fs::remove_dir_all(&root);
}

/// Ported from src-python/test/test_ocr_languages.py.
#[test]
fn languages_map_to_models() {
    assert_eq!(selectable_languages(), vec!["auto", "Arabic", "Hindi", "Korean", "Russian", "Thai", "Ukrainian"]);
    let auto = resolve_model_spec("auto").unwrap();
    assert_eq!(auto.model_ids(), vec![BASE_MODEL_ID]);
    assert_eq!(auto.label(), "PP-OCRv6/small/default");
    for covered in ["Japanese", "English", "Chinese Simplified", "Chinese Traditional", "German", "Indonesian"] {
        assert_eq!(resolve_model_spec(covered), Some(auto), "{covered}");
    }
    assert_eq!(resolve_model_spec("Russian"), resolve_model_spec("Ukrainian"));
    let arabic = resolve_model_spec("Arabic").unwrap();
    assert!(arabic.right_to_left());
    assert!(!auto.right_to_left());
    assert_eq!(arabic.model_ids(), vec![BASE_MODEL_ID, "ppocrv5-arabic"]);
    assert_eq!(resolve_model_spec("Hindi").unwrap().label(), "PP-OCRv5/mobile/devanagari");
    assert_eq!(resolve_model_spec(""), None);
    assert_eq!(resolve_model_spec("Klingon"), None);
}
