//! The text of error codes: the lists of the locales against the table of codes
//! (`astarot-error-codes`), and the lookups against what the Tauri UI decides.

use std::collections::{BTreeMap, BTreeSet};

use astarot_error_codes::UiErrorCode;
use astarot_i18n::errors::{self, ErrorContext};
use astarot_i18n::{Key, keys, testing};

/// The keys directly under `list`, without the list's name.
fn codes_of(list: &str) -> Vec<&'static str> {
    let prefix = format!("{list}.");
    Key::all()
        .iter()
        .filter_map(|key| key.name().strip_prefix(&prefix))
        .filter(|rest| !rest.contains('.'))
        .collect()
}

#[test]
fn every_backend_error_text_is_for_a_code_of_the_table() {
    // A key is a code, or a code with the case it is said for (`AUDIO_OPEN_ERROR_mic`).
    let cases = ["mic", "speaker", "recording", "moving", "os_store"];
    let texts = codes_of("backend_errors");
    assert!(texts.len() > 50, "the list is read: {}", texts.len());
    for name in texts {
        let code = cases
            .iter()
            .find_map(|case| name.strip_suffix(&format!("_{case}")))
            .filter(|code| UiErrorCode::from_wire(code).is_some())
            .unwrap_or(name);
        assert!(
            UiErrorCode::from_wire(code).is_some(),
            "backend_errors.{name} is for no code of astarot-error-codes"
        );
        assert!(
            errors::backend_error_key(code, None).is_some(),
            "{code} has its plain words"
        );
    }
}

#[test]
fn a_code_is_said_in_the_words_of_its_place() {
    let key = |name: &str| Key::find(name).unwrap_or_else(|| panic!("{name}"));
    let setting = |code: &str| errors::error_key(code, ErrorContext::Setting, &[]);
    assert_eq!(
        setting("VALIDATION_INVALID_IP"),
        Some(keys::backend_errors::VALIDATION_INVALID_IP)
    );
    // A code whose words are outside the list.
    assert_eq!(
        setting("AUTH_DEEPL_LENGTH"),
        Some(keys::common_error::DEEPL_AUTH_KEY_INVALID_LENGTH)
    );
    // No words of its own, and text that is not a code: the general words of the place.
    assert_eq!(
        setting("no_such_code"),
        Some(keys::config_page::auto_save::SAVE_FAILED)
    );
    assert_eq!(
        setting("C:\\models\\voice.pth"),
        Some(keys::config_page::auto_save::SAVE_FAILED)
    );
    assert_eq!(setting(""), Some(keys::config_page::auto_save::SAVE_FAILED));

    assert_eq!(
        errors::error_key("hash_mismatch", ErrorContext::ModelDownload, &[]),
        Some(key("model_downloads.errors.hash_mismatch"))
    );
    // A registered model's own list first, then the downloads'.
    assert_eq!(
        errors::error_key("user_model_exists", ErrorContext::UserModel, &[]),
        Some(key("user_models.errors.user_model_exists"))
    );
    assert_eq!(
        errors::error_key("hash_mismatch", ErrorContext::UserModel, &[]),
        Some(key("model_downloads.errors.hash_mismatch"))
    );
    assert_eq!(
        errors::error_key("nothing", ErrorContext::UserModel, &[]),
        Some(keys::model_downloads::errors::DOWNLOAD_FAILED)
    );
    let general = errors::error_key("nothing", ErrorContext::TranslationCatalog, &[]).unwrap();
    assert_eq!(
        general.variables(),
        ["code"],
        "the catalog's general words say the code"
    );
    assert_eq!(
        errors::error_key("nothing", ErrorContext::LogDirectory, &[]).map(|key| key.name()),
        Some("config_page.others.auto_export_message_logs.errors.log_directory_invalid")
    );

    // A voice code: its sentence, the lists the caller names first, and nothing without words.
    assert_eq!(
        errors::error_key("vc_model_missing", ErrorContext::Voice, &[]),
        Some(key("voice.input_errors.vc_model_missing"))
    );
    assert_eq!(
        errors::error_key(
            "managed_setup_busy",
            ErrorContext::Voice,
            &["voice_setup_errors"]
        ),
        Some(key("voice_setup_errors.managed_setup_busy"))
    );
    assert_eq!(
        errors::error_key("managed_setup_busy", ErrorContext::Voice, &[]),
        None
    );
    assert_eq!(ErrorContext::Voice.fallback(), None);
}

#[test]
fn every_list_and_general_text_of_a_place_exists() {
    let places = [
        ErrorContext::Setting,
        ErrorContext::ModelDownload,
        ErrorContext::UserModel,
        ErrorContext::TranslationCatalog,
        ErrorContext::Voice,
        ErrorContext::LogDirectory,
    ];
    for place in places {
        for list in place.lists() {
            assert!(!codes_of(list).is_empty(), "{place:?}: {list} has no texts");
        }
        if let Some(general) = place.fallback() {
            assert_eq!(Key::find(general.name()), Some(general));
        }
    }
    assert!(!codes_of("voice_setup_errors").is_empty());
}

#[test]
fn a_backend_error_has_words_for_a_case() {
    let name = |key: Option<Key>| key.map(|key| key.name());
    assert_eq!(
        name(errors::backend_error_key("AUDIO_OPEN_ERROR", Some("mic"))),
        Some("backend_errors.AUDIO_OPEN_ERROR_mic")
    );
    assert_eq!(
        name(errors::backend_error_key("AUDIO_READ_ERROR", Some("mic"))),
        Some("backend_errors.AUDIO_READ_ERROR"),
        "no words for the case: the plain words"
    );
    assert_eq!(
        name(errors::backend_error_key("AUDIO_OPEN_ERROR", None)),
        Some("backend_errors.AUDIO_OPEN_ERROR")
    );
    assert_eq!(
        errors::backend_error_key("GENERAL_UNKNOWN", Some("mic")),
        None
    );
    assert_eq!(
        errors::backend_error_key("AUDIO_OPEN_ERROR.mic", None),
        None
    );

    let _language = testing::use_language("ja");
    let mic = errors::backend_error_key("AUDIO_OPEN_ERROR", Some("mic"))
        .unwrap()
        .to_string();
    assert!(mic.starts_with("マイクを開けませんでした"), "{mic}");
    let unexpected = errors::unexpected_error_key()
        .message()
        .arg("code", "E42")
        .to_string();
    assert!(unexpected.contains("E42"), "{unexpected}");
}

#[test]
fn notices_keep_their_translation_keys() {
    let rows: BTreeMap<String, String> = include_str!("../../../tests/contracts/notices.txt")
        .lines()
        .map(|line| {
            let (code, key) = line.split_once(' ').unwrap();
            (code.to_owned(), key.to_owned())
        })
        .collect();
    assert!(rows.len() >= 30, "the tables are read: {}", rows.len());
    for (code, key) in &rows {
        assert!(
            UiErrorCode::from_wire(code).is_some(),
            "{code} is a code of the table"
        );
        assert_eq!(
            errors::notice_key(code).map(|key| key.name()),
            Some(key.as_str()),
            "{code}"
        );
    }
    // Every other code: its backend_errors words, or none (the core's English message).
    let own: BTreeSet<&str> = rows.keys().map(String::as_str).collect();
    for code in UiErrorCode::ALL
        .iter()
        .map(|code| code.as_str())
        .filter(|code| !own.contains(code))
    {
        let expected = Key::find(&format!("backend_errors.{code}"));
        assert_eq!(errors::notice_key(code), expected, "{code}");
    }
    assert_eq!(errors::notice_key("not a code"), None);
}
