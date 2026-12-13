//! Locale keys for errors the native UI displays.
//!
//! A code is the string on the wire (`astarot_error_codes::UiErrorCode::as_str`, a crate's own
//! table, or one the UI itself reports such as `backend_unavailable`). The locales keep the texts
//! in lists, one key per code: `backend_errors.<code>` for the answers of settings,
//! `voice_ui.errors.<code>` for a voice feature's state, and so on. A list does not have every
//! code, so each lookup returns `None` when no text is written for the code. The caller then
//! shows the general words of its place ([`ErrorContext::fallback`]) or, for a notice, the core's
//! English message.
//!
//! ```
//! use astarot_i18n::errors::{self, ErrorContext};
//!
//! # let _turn = astarot_i18n::testing::use_language("en");
//! astarot_i18n::install("en");
//! let key = errors::error_key("VALIDATION_INVALID_IP", ErrorContext::Setting, &[]).unwrap();
//! assert!(key.to_string().starts_with("That is not an IP address."));
//! // A code without words of its own under a settings field: the field's general words.
//! let general = errors::error_key("no_such_code", ErrorContext::Setting, &[]);
//! assert_eq!(general, ErrorContext::Setting.fallback());
//! ```

use crate::{Key, keys};

/// Where an error is said. Each place has its own lists of texts and its own general words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorContext {
    /// Under a settings field whose save the core refused.
    Setting,
    /// A model download.
    ModelDownload,
    /// A model the user registered.
    UserModel,
    /// An entry of the translation catalog. Its general words take the code (`code`).
    TranslationCatalog,
    /// The state of a voice feature. It has no general words: the caller shows the code with the
    /// page to check (`voice_ui.check_settings`).
    Voice,
    /// The folder the message logs go to.
    LogDirectory,
}

const LOG_DIRECTORY_ERRORS: &str = "config_page.others.auto_export_message_logs.errors";

impl ErrorContext {
    /// The lists a code is looked up in, as `<list>.<code>`, in order.
    pub const fn lists(self) -> &'static [&'static str] {
        match self {
            ErrorContext::Setting => &["backend_errors"],
            ErrorContext::ModelDownload => &["model_downloads.errors"],
            ErrorContext::UserModel => &["user_models.errors", "model_downloads.errors"],
            ErrorContext::TranslationCatalog => &["translation_catalog.errors"],
            ErrorContext::Voice => &["voice_ui.errors", "voice.input_errors"],
            ErrorContext::LogDirectory => &[LOG_DIRECTORY_ERRORS],
        }
    }

    /// The general words for a code without words of its own.
    pub const fn fallback(self) -> Option<Key> {
        match self {
            ErrorContext::Setting => Some(keys::config_page::auto_save::SAVE_FAILED),
            ErrorContext::ModelDownload | ErrorContext::UserModel => {
                Some(keys::model_downloads::errors::DOWNLOAD_FAILED)
            }
            ErrorContext::TranslationCatalog => Some(keys::translation_catalog::errors::OTHER),
            ErrorContext::Voice => None,
            ErrorContext::LogDirectory => Some(
                keys::config_page::others::auto_export_message_logs::errors::LOG_DIRECTORY_INVALID,
            ),
        }
    }
}

/// Whether `code` has the shape of a code: letters, digits and `_`. A sentence or a path is never
/// made into a key.
pub fn is_error_code(code: &str) -> bool {
    !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The key `<list>.<code>`, when the locales have it.
pub fn key_in(list: &str, code: &str) -> Option<Key> {
    if !is_error_code(code) {
        return None;
    }
    Key::find(&format!("{list}.{code}"))
}

/// The key that says `code` in `context`: the first that the locales have of the lists the
/// caller names first (`first`, such as `"voice_setup_errors"` for that route's own codes), then
/// the lists of the context, then the context's general words. `None` only for
/// [`ErrorContext::Voice`], which has no general words.
///
/// The key's [variables](Key::variables) say what its text takes; the general words of
/// [`ErrorContext::TranslationCatalog`] take `code`.
pub fn error_key(code: &str, context: ErrorContext, first: &[&str]) -> Option<Key> {
    let common = if context == ErrorContext::Setting {
        common_error_key(code)
    } else {
        None
    };
    common
        .or_else(|| {
            first
                .iter()
                .chain(context.lists())
                .find_map(|list| key_in(list, code))
        })
        .or(context.fallback())
}

/// Codes whose words are outside `backend_errors`, under a field and in a notice alike.
fn common_error_key(code: &str) -> Option<Key> {
    use keys::common_error as common;
    Some(match code {
        "AUTH_DEEPL_LENGTH" => common::DEEPL_AUTH_KEY_INVALID_LENGTH,
        "AUTH_DEEPL_FAILED" => common::DEEPL_AUTH_KEY_FAILED_AUTHENTICATION,
        "TRANSCRIPTION_API_AUTH_FAILED" => common::TRANSCRIPTION_API_AUTH_FAILED,
        _ => return None,
    })
}

/// The notice codes whose words are outside `backend_errors`, with [`common_error_key`]'s.
fn own_notice_key(code: &str) -> Option<Key> {
    use keys::common_error as common;
    use keys::config_page::translation::ctranslate2_weight_type as weight_type;
    Some(match code {
        "MESSAGE_OUTPUT_FAILED" => keys::backend_errors::MESSAGE_OUTPUT_FAILED,
        "DEVICE_NO_MIC" => common::NO_DEVICE_MIC,
        "DEVICE_NO_SPEAKER" => common::NO_DEVICE_SPEAKER,
        "TRANSLATION_ENGINE_LIMIT" => common::TRANSLATION_LIMIT,
        "TRANSLATION_LANGUAGE_UNSUPPORTED" => common::TRANSLATION_LANGUAGE_UNSUPPORTED,
        "WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED" => {
            common::CTRANSLATE2_LICENSE_CONSENT_REQUIRED
        }
        "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE" => weight_type::NON_COMMERCIAL_NOTICE,
        "WEIGHT_CTRANSLATE2_RETIRED" => weight_type::RETIRED_RESET,
        "UPDATE_SOFTWARE_DOWNLOAD" => common::FAILED_UPDATE_SOFTWARE,
        "UPDATE_SOFTWARE_VERIFY" => common::FAILED_UPDATE_SOFTWARE_VERIFY,
        "VALIDATION_MIC_THRESHOLD" | "VALIDATION_SPEAKER_THRESHOLD" => {
            common::THRESHOLD_INVALID_VALUE
        }
        "VALIDATION_MIC_RECORD_TIMEOUT" => common::INVALID_VALUE_MIC_RECORD_TIMEOUT,
        "VALIDATION_MIC_PHRASE_TIMEOUT" => common::INVALID_VALUE_MIC_PHRASE_TIMEOUT,
        "VALIDATION_MIC_MAX_PHRASES" => common::INVALID_VALUE_MIC_MAX_PHRASE,
        "VALIDATION_SPEAKER_RECORD_TIMEOUT" => common::INVALID_VALUE_SPEAKER_RECORD_TIMEOUT,
        "VALIDATION_SPEAKER_PHRASE_TIMEOUT" => common::INVALID_VALUE_SPEAKER_PHRASE_TIMEOUT,
        "VALIDATION_SPEAKER_MAX_PHRASES" => common::INVALID_VALUE_SPEAKER_MAX_PHRASE,
        "VALIDATION_CONFIG_VALUE_INVALID" => common::INVALID_CONFIG_VALUE,
        "VALIDATION_CONFIG_VALUE_CHANGED" => common::CONFIG_VALUE_CHANGED,
        "MODEL_TRANSCRIPTION_INVALID" => common::TRANSCRIPTION_MODEL_INVALID,
        "OBS_BROWSER_SOURCE_FONT_COLOR_INVALID"
        | "OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID" => common::INVALID_HEX_COLOR,
        "OCR_DISABLED_ENGINE_UNAVAILABLE" => common::OCR_ENGINE_UNAVAILABLE,
        "OCR_DISABLED_MODEL_LOAD_FAILED" => common::OCR_MODEL_LOAD_FAILED,
        "OCR_DISABLED_UNSUPPORTED_LANGUAGE" => common::OCR_UNSUPPORTED_LANGUAGE,
        "OCR_DISABLED_MODEL_MISSING" => common::OCR_MODEL_MISSING,
        "OCR_DISABLED_WINDOW_NOT_FOUND" => common::OCR_WINDOW_NOT_FOUND,
        "OCR_DISABLED_CAPTURE_UNAVAILABLE" => common::OCR_CAPTURE_UNAVAILABLE,
        "OCR_DISABLED_UNKNOWN" => common::OCR_UNKNOWN,
        _ => return common_error_key(code),
    })
}

/// The key of the notice of one of the core's refusals or failures: the code's own words outside
/// `backend_errors` when it has them, or its `backend_errors` words. `None` when the locales have
/// neither; the notice then says the core's English message.
pub fn notice_key(code: &str) -> Option<Key> {
    own_notice_key(code).or_else(|| key_in("backend_errors", code))
}

/// The `backend_errors` words of `code` for one case of it, the way i18next's `context` chooses
/// them: `backend_error_key("AUDIO_OPEN_ERROR", Some("mic"))` is `backend_errors.AUDIO_OPEN_ERROR_mic`.
/// A code without words for the case gets its plain words.
pub fn backend_error_key(code: &str, case: Option<&str>) -> Option<Key> {
    case.filter(|case| is_error_code(case))
        .and_then(|case| key_in("backend_errors", &format!("{code}_{case}")))
        .or_else(|| key_in("backend_errors", code))
}

/// The words for a failure the UI has no text for: what to do, with the code (`code`).
pub const fn unexpected_error_key() -> Key {
    keys::common_error::UNEXPECTED_ERROR
}
