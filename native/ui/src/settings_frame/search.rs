//! The settings search: which settings it finds, by which words.
//!
//! This follows `useConfigSearch.ts` of the Tauri UI. A setting is found by the texts of its
//! keys in the language shown and, while another language is shown, in English after them. The
//! query and the texts are compared without their case and in Unicode's NFKC form, so full-width
//! letters find half-width ones; a query matches where it stands anywhere in a text. Each result
//! is listed under the menu's name for its page.
//!
//! The settings the search knows are the ones the pages of this screen show ([`SETTINGS`]). A
//! page that gets its settings adds them here, with the section the page draws them in.

use astarot_i18n::keys::config_page::common::compute_device as compute_text;
use astarot_i18n::keys::cpui::settings as text;
use astarot_i18n::keys::{app_update, config_page, fork_distribution, main_page, model_catalog, model_downloads, quick_chat, realtime, source_models, speech_servers, telemetry_contents, user_models, vc_runtime, virtual_mic, voice, voice_ui, vr_panel};
use astarot_i18n::{DEFAULT_LANGUAGE, Key};
use unicode_normalization::UnicodeNormalization;

use super::pages::PageId;

/// The sections the pages of this screen draw, by the names [`SettingEntry::section`] uses.
pub mod sections {
    /// Starting and stopping speech recognition, its microphone and its outputs.
    pub const VOICE_ROUTE: &str = "voice_route";
    /// The engine that recognizes speech.
    pub const TRANSCRIPTION_ENGINE: &str = "transcription_engine";
    /// The models of speech.cpp, which recognizes on this PC, and their downloads.
    pub const TRANSCRIPTION_LOCAL: &str = "transcription_local";
    /// The API keys of the recognition services, one's own Whisper server, and their models.
    pub const TRANSCRIPTION_API: &str = "transcription_api";
    /// The thresholds of the Whisper engines' results.
    pub const TRANSCRIPTION_FILTER: &str = "transcription_filter";
    /// How the microphone's speech becomes messages: checking, the word filter, the timeouts.
    pub const TRANSCRIPTION_MIC: &str = "transcription_mic";
    /// How the speaker's speech becomes messages: the timeouts.
    pub const TRANSCRIPTION_SPEAKER: &str = "transcription_speaker";
    /// The translation's instructions and its processing device.
    pub const TRANSLATION: &str = "translation";
    /// The model that translates on this PC, and the downloads of the models.
    pub const TRANSLATION_LOCAL: &str = "translation_local";
    /// The API keys of the translation services, and their models.
    pub const TRANSLATION_API: &str = "translation_api";
    /// LM Studio, Ollama and the OpenAI-compatible server.
    pub const TRANSLATION_SERVERS: &str = "translation_servers";
    /// What the LLM engines are asked besides the text: the temperature.
    pub const TRANSLATION_LLM: &str = "translation_llm";
    /// The font, the UI size and the window's behavior.
    pub const DISPLAY: &str = "display";
    /// The virtual microphone guide, where a virtual cable is needed.
    pub const VIRTUAL_MIC: &str = "virtual_mic";
    /// What is read aloud, the translation slot it reads, and the output device.
    pub const TTS_MAIN: &str = "tts_main";
    /// The engine that reads Japanese, and the servers of speech.cpp with their voices.
    pub const TTS_ENGINE: &str = "tts_engine";
    /// The engine one installs, and the servers of speech.cpp one starts oneself.
    pub const TTS_EXTERNAL: &str = "tts_external";
    /// The bundled servers of speech.cpp: their state, starting them at launch, their models.
    pub const TTS_LOCAL: &str = "tts_local";
    /// The way to the voice route on the Device page.
    pub const TTS_ROUTE: &str = "tts_route";
    /// Hearing speech on one's own speakers too.
    pub const TTS_MONITOR: &str = "tts_monitor";
    /// Reading the microphone's speech aloud, and the direct input meanwhile.
    pub const TTS_MIC: &str = "tts_mic";
    /// Whether the messages are saved as text files, and where.
    pub const ADVANCED_LOGS: &str = "advanced_logs";
    /// Where the settings are kept.
    pub const ADVANCED_CONFIG_FILE: &str = "advanced_config_file";
    /// Whether usage data is sent, and what is sent.
    pub const TELEMETRY: &str = "telemetry";
    /// The check of the GPUs, and its report.
    pub const ADVANCED_GPU_CHECK: &str = "advanced_gpu_check";
    /// Where OSC is sent, and OSCQuery.
    pub const ADVANCED_OSC: &str = "advanced_osc";
    /// The WebSocket server: whether it runs, where it listens, its certificate and its key.
    pub const ADVANCED_WEBSOCKET: &str = "advanced_websocket";
    /// The OBS Browser Source: whether it is served, and how it shows the messages.
    pub const ADVANCED_OBS: &str = "advanced_obs";
    /// The block length of the voice changer.
    pub const ADVANCED_RVC: &str = "advanced_rvc";
    /// Safe mode, and what its limit leaves of each memory (#1971).
    pub const ADVANCED_SAFE_MODE: &str = "advanced_safe_mode";
    /// The models offered for download, each with its review and consent.
    pub const MODEL_DOWNLOADS: &str = "model_downloads";
    /// The models of one's own: registered under a name, and the form that registers one.
    pub const USER_MODELS: &str = "user_models";
    /// The runtimes the features run on, each with its review and consent.
    pub const RUNTIME_SETUP: &str = "runtime_setup";
    /// Whether messages go to VRChat's chatbox, and whether a VRChat that takes them is found.
    pub const VRCHAT_CHATBOX: &str = "vrchat_chatbox";
    /// How the app works with VRChat: the notification sound, forwarding, mute sync, the check.
    pub const VRCHAT_MORE: &str = "vrchat_more";
    /// The formats of the messages sent to VRChat, each with its preview.
    pub const VRCHAT_FORMATS: &str = "vrchat_formats";
    /// The caption overlays of the VR headset.
    pub const VR_CAPTIONS: &str = "vr_captions";
    /// Whether SteamVR starts the app.
    pub const VR_STEAMVR: &str = "vr_steamvr";
    /// The VR UI and its launcher.
    pub const VR_PANEL: &str = "vr_panel";
    /// What the captions show, and voice typing.
    pub const VR_COMMON: &str = "vr_common";
    /// Where each caption overlay of the headset stands and how it looks.
    pub const VR_LOOK: &str = "vr_look";
    /// The desktop captions' switch, where this PC can show them.
    pub const VR_DESKTOP: &str = "vr_desktop";
    /// Where the desktop captions stand and how they look.
    pub const VR_DESKTOP_LOOK: &str = "vr_desktop_look";
    /// The version that runs, whether a newer one is out, and fetching it.
    pub const UPDATER: &str = "updater";
    /// The buttons that check for an update and fetch one, for the copies that look for updates.
    pub const UPDATER_CHECK: &str = "updater_check";
    /// The update channel and the check at start, for the copies that look for updates.
    pub const UPDATER_SETTINGS: &str = "updater_settings";
    /// What the app is, where it comes from, and the notices it owes.
    pub const ABOUT: &str = "about";
    /// The microphone: its audio system and its device.
    pub const DEVICE_MIC: &str = "device_mic";
    /// The speaker's device.
    pub const DEVICE_SPEAKER: &str = "device_speaker";
    /// How the microphone tells speech from silence, and its volume check.
    pub const DEVICE_MIC_SENSITIVITY: &str = "device_mic_sensitivity";
    /// The same for the speaker.
    pub const DEVICE_SPEAKER_SENSITIVITY: &str = "device_speaker_sensitivity";
    /// The route of the app's voice, and its mute.
    pub const DEVICE_ROUTE: &str = "device_route";
    /// The language of the screen and the theme.
    pub const APPEARANCE_LOOK: &str = "appearance_look";
    /// How the message box sends, and the reading aids.
    pub const APPEARANCE_MORE: &str = "appearance_more";
    /// The font of the headset's captions.
    pub const VR_FONT: &str = "vr_font";
    /// The keys that stop and mute the app's voice, with the note that the hotkeys are paused.
    pub const HOTKEYS_TALK: &str = "hotkeys_talk";
    pub const HOTKEYS_PROXY: &str = "hotkeys_proxy";
    pub const HOTKEYS_STOP: &str = "hotkeys_stop";
    /// The key that opens Quick Chat, and the button that opens it.
    pub const HOTKEYS_QUICK_CHAT: &str = "hotkeys_quick_chat";
    /// The saved phrases: each one's words, audio and key.
    pub const SAVED_PHRASES: &str = "saved_phrases";
    /// The features being tried out, and the avatar link's parts and names.
    pub const EXPERIMENTAL_FEATURES: &str = "experimental_features";
    /// The voice changer: its state, choosing RVC, its model, runtime and numbers, its input.
    pub const RVC: &str = "rvc";
    /// How the voice changer's worker converts: the device, the threads, the high-pass filter.
    pub const RVC_WORKER: &str = "rvc_worker";
    /// The keys of the window and of the feature switches.
    pub const HOTKEYS_TOGGLES: &str = "hotkeys_toggles";
    /// What chat reading does, and the language it reads.
    pub const OCR_STATUS: &str = "ocr_status";
    /// The models chat reading needs, each with its review and consent.
    pub const OCR_MODELS: &str = "ocr_models";
    /// Where chat reading reads: the chatbox detector, the reading areas, the chatbox filter.
    pub const OCR_DETECTION: &str = "ocr_detection";
    /// The window chat reading reads.
    pub const OCR_CAPTURE: &str = "ocr_capture";
    /// How often chat reading reads, and what it keeps.
    pub const OCR_PERFORMANCE: &str = "ocr_performance";
}

/// One setting the search finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingEntry {
    /// The setting's id, unique among [`SETTINGS`].
    pub id: &'static str,
    /// The page the setting is on.
    pub page: PageId,
    /// The section of the page that draws it ([`PageUi::section`](super::PageUi::section)): a
    /// result leads there.
    pub section: &'static str,
    /// The setting's name, as its row says it.
    pub label: Key,
    /// What its row says of it, shown under the name in the results.
    pub description: Option<Key>,
    /// More texts the setting is found by: the words of its choices and its buttons.
    pub texts: &'static [Key],
    /// Names it is found by that are written the same in every language: the names of what
    /// its rows list, as the core's catalog gives them.
    pub names: &'static [&'static str],
    /// The setting it is shown under, by its id: the results say that it needs that one.
    pub under: Option<&'static str>,
    /// Whether the page keeps it in its "More settings" fold, which a result opens.
    pub advanced: bool,
    /// A name the label takes in its placeholder, as its row fills it: (placeholder, value).
    pub label_arg: Option<(&'static str, Key)>,
}

impl SettingEntry {
    /// The setting's name as its row says it, with the placeholder of its label filled.
    pub fn label_text(&self) -> String {
        match self.label_arg {
            Some((name, value)) => self.label.message().arg(name, value.to_string().as_str()).to_string(),
            None => self.label.to_string(),
        }
    }
}

const fn entry(id: &'static str, page: PageId, section: &'static str, label: Key, description: Option<Key>, texts: &'static [Key]) -> SettingEntry {
    SettingEntry { id, page, section, label, description, texts, names: &[], under: None, advanced: false, label_arg: None }
}

/// The names of the runtimes in the core's catalog (`native/voice-conversion/src/runtime.rs`), as
/// their rows show them. A test with the core's own catalog keeps the two alike.
pub const RUNTIME_NAMES: &[&str] = &["RVC", "ONNX Runtime · CUDA", "ONNX Runtime · DirectML", "llama.cpp · Vulkan", "VOICEVOX CORE"];

/// The words of a message format's editor that both formats are found by.
const FORMAT_TEXTS: &[Key] = &[
    config_page::others::SECTION_LABEL_MESSAGE_FORMATS,
    config_page::others::message_format_common::example_view::TITLE,
    config_page::others::message_format_common::settings::BEFORE_ORIGINAL,
    config_page::others::message_format_common::settings::AFTER_ORIGINAL,
    config_page::others::message_format_common::settings::BETWEEN,
    config_page::others::message_format_common::settings::BEFORE_TRANSLATION,
    config_page::others::message_format_common::settings::AFTER_TRANSLATION,
];

/// The same, with the text only the format that is sent has: the one between several
/// translations.
const SEND_FORMAT_TEXTS: &[Key] = &[
    config_page::others::SECTION_LABEL_MESSAGE_FORMATS,
    config_page::others::message_format_common::example_view::TITLE,
    config_page::others::message_format_common::settings::BEFORE_ORIGINAL,
    config_page::others::message_format_common::settings::AFTER_ORIGINAL,
    config_page::others::message_format_common::settings::BETWEEN,
    config_page::others::message_format_common::settings::BEFORE_TRANSLATION,
    config_page::others::message_format_common::settings::AFTER_TRANSLATION,
    config_page::others::message_format_common::settings::FOR_MULTI_TRANSLATION,
    config_page::others::message_format_common::settings::BETWEEN_TRANSLATIONS,
];

/// Every setting the search finds, in the order of the menu's pages and of their rows.
pub const SETTINGS: &[SettingEntry] = &[
    entry(
        "translation.model",
        PageId::Translation,
        sections::TRANSLATION_LOCAL,
        config_page::translation::ctranslate2_weight_type::LABEL,
        Some(config_page::translation::ctranslate2_weight_type::DESC),
        &[config_page::translation::local_section::LABEL],
    ),
    SettingEntry {
        names: &["M2M100", "NLLB-200"],
        ..entry(
            "translation.downloads",
            PageId::Translation,
            sections::TRANSLATION_LOCAL,
            model_downloads::TITLE,
            None,
            &[model_downloads::REVIEW],
        )
    },    entry(
        "translation.instructions",
        PageId::Translation,
        sections::TRANSLATION,
        config_page::translation::llm_translation_instructions::LABEL,
        Some(text::translation::INSTRUCTIONS_DESCRIPTION),
        &[text::translation::INSTRUCTIONS_PLACEHOLDER],
    ),
    entry(
        "translation.compute_device",
        PageId::Translation,
        sections::TRANSLATION,
        config_page::translation::translation_compute_device::LABEL,
        Some(text::translation::COMPUTE_DEVICE_DESCRIPTION),
        &[],
    ),
    entry(
        "translation.compute_type",
        PageId::Translation,
        sections::TRANSLATION,
        compute_text::LABEL_TYPE,
        Some(text::translation::COMPUTE_TYPE_DESCRIPTION),
        &[],
    ),    SettingEntry {
        names: &["DeepL"],
        ..entry("translation.deepl_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::deepl_auth_key::LABEL, Some(config_page::translation::deepl_auth_key::DESC), &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Google Cloud"],
        ..entry("translation.google_cloud_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::google_cloud_auth_key::LABEL, Some(config_page::translation::google_cloud_auth_key::DESC), &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Papago"],
        ..entry("translation.papago_client_id", PageId::Translation, sections::TRANSLATION_API, config_page::translation::papago_client_id::LABEL, Some(config_page::translation::papago_client_id::DESC), &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Papago"],
        ..entry("translation.papago_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::papago_auth_key::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Plamo"],
        ..entry("translation.plamo_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::plamo_auth_key::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Plamo"],
        ..entry("translation.select_plamo_model", PageId::Translation, sections::TRANSLATION_API, config_page::translation::select_plamo_model::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Gemini"],
        ..entry("translation.gemini_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::gemini_auth_key::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Gemini"],
        ..entry("translation.select_gemini_model", PageId::Translation, sections::TRANSLATION_API, config_page::translation::select_gemini_model::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["OpenAI"],
        ..entry("translation.openai_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::openai_auth_key::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["OpenAI"],
        ..entry("translation.select_openai_model", PageId::Translation, sections::TRANSLATION_API, config_page::translation::select_openai_model::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Groq"],
        ..entry("translation.groq_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::groq_auth_key::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["Groq"],
        ..entry("translation.select_groq_model", PageId::Translation, sections::TRANSLATION_API, config_page::translation::select_groq_model::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["OpenRouter"],
        ..entry("translation.openrouter_auth_key", PageId::Translation, sections::TRANSLATION_API, config_page::translation::openrouter_auth_key::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["OpenRouter"],
        ..entry("translation.select_openrouter_model", PageId::Translation, sections::TRANSLATION_API, config_page::translation::select_openrouter_model::LABEL, None, &[config_page::translation::api_section::LABEL])
    },
    SettingEntry {
        names: &["LM Studio"],
        ..entry("translation.lmstudio_url", PageId::Translation, sections::TRANSLATION_SERVERS, text::translation::LMSTUDIO_URL, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["LM Studio"],
        ..entry("translation.lmstudio_connection", PageId::Translation, sections::TRANSLATION_SERVERS, config_page::translation::lmstudio_connection_check::LABEL, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["LM Studio"],
        ..entry("translation.select_lmstudio_model", PageId::Translation, sections::TRANSLATION_SERVERS, config_page::translation::select_lmstudio_model::LABEL, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["Ollama"],
        ..entry("translation.ollama_url", PageId::Translation, sections::TRANSLATION_SERVERS, config_page::translation::ollama_url::LABEL, Some(config_page::translation::ollama_url::DESC), &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["Ollama"],
        ..entry("translation.ollama_connection", PageId::Translation, sections::TRANSLATION_SERVERS, config_page::translation::ollama_connection_check::LABEL, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["Ollama"],
        ..entry("translation.select_ollama_model", PageId::Translation, sections::TRANSLATION_SERVERS, config_page::translation::select_ollama_model::LABEL, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["OpenAI-compatible"],
        ..entry("translation.openai_compatible_url", PageId::Translation, sections::TRANSLATION_SERVERS, text::translation::COMPATIBLE_URL, Some(config_page::translation::openai_compatible_url::DESC), &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["OpenAI-compatible"],
        ..entry("translation.openai_compatible_auth_key", PageId::Translation, sections::TRANSLATION_SERVERS, text::translation::COMPATIBLE_KEY, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        names: &["OpenAI-compatible"],
        ..entry("translation.select_openai_compatible_model", PageId::Translation, sections::TRANSLATION_SERVERS, text::translation::COMPATIBLE_MODEL, None, &[config_page::common::connection_check::BUTTON_LABEL])
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "translation.temperature",
            PageId::Translation,
            sections::TRANSLATION_LLM,
            config_page::translation::llm_translation_temperature::LABEL,
            Some(config_page::translation::llm_translation_temperature::DESC),
            &[config_page::translation::SECTION_LABEL_LLM_OPTIONS],
        )
    },
    entry(
        "voice_route.start_stop",
        PageId::Transcription,
        sections::VOICE_ROUTE,
        text::voice_route::START_STOP,
        Some(text::voice_route::START_STOP_DESCRIPTION),
        &[text::voice_route::START, text::voice_route::STOP, text::voice_route::REFRESH_DEVICES],
    ),
    entry(
        "voice_route.auto_mic_select",
        PageId::Transcription,
        sections::VOICE_ROUTE,
        text::voice_route::AUTO_MIC_SELECT,
        Some(text::voice_route::AUTO_MIC_SELECT_DESCRIPTION),
        &[],
    ),
    entry(
        "voice_route.microphone",
        PageId::Transcription,
        sections::VOICE_ROUTE,
        text::voice_route::MICROPHONE,
        Some(text::voice_route::MICROPHONE_DESCRIPTION),
        &[],
    ),
    entry(
        "voice_route.outputs",
        PageId::Transcription,
        sections::VOICE_ROUTE,
        text::voice_route::OUTPUTS,
        Some(text::voice_route::OUTPUTS_DESCRIPTION),
        &[
            text::voice_route::TRANSLATION,
            text::voice_route::CHATBOX,
            text::voice_route::CAPTION_OVERLAY,
            main_page::TTS,
        ],
    ),
    entry(
        "transcription.engine",
        PageId::Transcription,
        sections::TRANSCRIPTION_ENGINE,
        config_page::transcription::select_transcription_engine::LABEL,
        // The page's own words: the shipping description leads to rows this screen does not have.
        Some(text::transcription::ENGINE_DESC),
        &[config_page::transcription::SECTION_LABEL_TRANSCRIPTION_ENGINES, config_page::transcription::select_transcription_engine::engines::SPEECHCPP],
    ),
    entry("transcription.server", PageId::Transcription, sections::TRANSCRIPTION_LOCAL, text::transcription::SERVER, Some(text::transcription::SERVER_HELP), &[]),
    entry(
        "transcription.mic_model",
        PageId::Transcription,
        sections::TRANSCRIPTION_LOCAL,
        source_models::MIC,
        Some(source_models::HELP),
        &[config_page::transcription::speechcpp_section::LABEL],
    ),
    entry(
        "transcription.listening_model",
        PageId::Transcription,
        sections::TRANSCRIPTION_LOCAL,
        realtime::LISTENING_MODEL,
        Some(realtime::LISTENING_MODEL_HELP),
        &[realtime::LISTENING_SAME, config_page::transcription::speechcpp_section::LABEL],
    ),
    SettingEntry {
        names: &["speech.cpp", "Silero VAD", "VAD"],
        ..entry(
            "transcription.downloads",
            PageId::Transcription,
            sections::TRANSCRIPTION_LOCAL,
            config_page::transcription::speechcpp_section::LABEL,
            Some(text::transcription::LOCAL_DESC),
            &[model_downloads::HELP, model_catalog::group::VAD, model_catalog::group::ASR, model_catalog::group::DIARIZATION],
        )
    },
    entry("transcription.groq_whisper_auth_key", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::groq_whisper_auth_key::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    entry("transcription.select_groq_whisper_model", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::select_groq_whisper_model::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    entry("transcription.openai_whisper_auth_key", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::openai_whisper_auth_key::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    entry("transcription.select_openai_whisper_model", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::select_openai_whisper_model::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    entry("transcription.deepgram_auth_key", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::deepgram_auth_key::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    entry("transcription.select_deepgram_model", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::select_deepgram_model::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    entry(
        "transcription.custom_whisper_url",
        PageId::Transcription,
        sections::TRANSCRIPTION_API,
        config_page::transcription::custom_whisper_url::LABEL,
        Some(config_page::transcription::custom_whisper_url::DESC),
        &[config_page::transcription::cloud_section::LABEL],
    ),
    entry(
        "transcription.custom_whisper_auth_key",
        PageId::Transcription,
        sections::TRANSCRIPTION_API,
        config_page::transcription::custom_whisper_auth_key::LABEL,
        Some(config_page::transcription::custom_whisper_auth_key::DESC),
        &[config_page::transcription::cloud_section::LABEL],
    ),
    entry("transcription.select_custom_whisper_model", PageId::Transcription, sections::TRANSCRIPTION_API, config_page::transcription::select_custom_whisper_model::LABEL, None, &[config_page::transcription::cloud_section::LABEL]),
    // The filter of Whisper's results: drawn, and so found, while a Whisper engine is chosen.
    entry(
        "transcription.mic_avg_logprob",
        PageId::Transcription,
        sections::TRANSCRIPTION_FILTER,
        config_page::transcription::whisper_filter::mic_avg_logprob::LABEL,
        Some(config_page::transcription::whisper_filter::mic_avg_logprob::DESC),
        &[config_page::transcription::whisper_filter::TITLE],
    ),
    entry(
        "transcription.mic_no_speech_prob",
        PageId::Transcription,
        sections::TRANSCRIPTION_FILTER,
        config_page::transcription::whisper_filter::mic_no_speech_prob::LABEL,
        Some(config_page::transcription::whisper_filter::mic_no_speech_prob::DESC),
        &[config_page::transcription::whisper_filter::TITLE],
    ),
    entry(
        "transcription.speaker_avg_logprob",
        PageId::Transcription,
        sections::TRANSCRIPTION_FILTER,
        config_page::transcription::whisper_filter::speaker_avg_logprob::LABEL,
        Some(config_page::transcription::whisper_filter::speaker_avg_logprob::DESC),
        &[config_page::transcription::whisper_filter::TITLE],
    ),
    entry(
        "transcription.speaker_no_speech_prob",
        PageId::Transcription,
        sections::TRANSCRIPTION_FILTER,
        config_page::transcription::whisper_filter::speaker_no_speech_prob::LABEL,
        Some(config_page::transcription::whisper_filter::speaker_no_speech_prob::DESC),
        &[config_page::transcription::whisper_filter::TITLE],
    ),
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.mic_confirm_before_send",
            PageId::Transcription,
            sections::TRANSCRIPTION_MIC,
            config_page::transcription::mic_confirm_before_send::LABEL,
            Some(config_page::transcription::mic_confirm_before_send::DESC),
            &[config_page::transcription::SECTION_LABEL_MIC],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.mic_word_filter",
            PageId::Transcription,
            sections::TRANSCRIPTION_MIC,
            config_page::transcription::mic_word_filter::LABEL,
            Some(config_page::transcription::mic_word_filter::DESC),
            &[config_page::transcription::SECTION_LABEL_MIC],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.mic_record_timeout",
            PageId::Transcription,
            sections::TRANSCRIPTION_MIC,
            config_page::transcription::mic_record_timeout::LABEL,
            Some(config_page::transcription::mic_record_timeout::DESC),
            &[config_page::transcription::SECTION_LABEL_MIC, config_page::transcription::TIMING_TITLE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.mic_phrase_timeout",
            PageId::Transcription,
            sections::TRANSCRIPTION_MIC,
            config_page::transcription::mic_phrase_timeout::LABEL,
            Some(config_page::transcription::mic_phrase_timeout::DESC),
            &[config_page::transcription::SECTION_LABEL_MIC, config_page::transcription::TIMING_TITLE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.mic_max_phrases",
            PageId::Transcription,
            sections::TRANSCRIPTION_MIC,
            config_page::transcription::mic_max_phrase::LABEL,
            Some(config_page::transcription::mic_max_phrase::DESC),
            &[config_page::transcription::SECTION_LABEL_MIC, config_page::transcription::TIMING_TITLE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.speaker_record_timeout",
            PageId::Transcription,
            sections::TRANSCRIPTION_SPEAKER,
            config_page::transcription::speaker_record_timeout::LABEL,
            Some(config_page::transcription::speaker_record_timeout::DESC),
            &[config_page::transcription::SECTION_LABEL_SPEAKER, config_page::transcription::TIMING_TITLE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.speaker_phrase_timeout",
            PageId::Transcription,
            sections::TRANSCRIPTION_SPEAKER,
            config_page::transcription::speaker_phrase_timeout::LABEL,
            Some(config_page::transcription::speaker_phrase_timeout::DESC),
            &[config_page::transcription::SECTION_LABEL_SPEAKER, config_page::transcription::TIMING_TITLE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "transcription.speaker_max_phrases",
            PageId::Transcription,
            sections::TRANSCRIPTION_SPEAKER,
            config_page::transcription::speaker_max_phrase::LABEL,
            Some(config_page::transcription::speaker_max_phrase::DESC),
            &[config_page::transcription::SECTION_LABEL_SPEAKER, config_page::transcription::TIMING_TITLE],
        )
    },
    entry(
        "vrchat.send_message_to_vrc",
        PageId::Vrchat,
        sections::VRCHAT_CHATBOX,
        config_page::others::send_message_to_vrc::LABEL,
        Some(config_page::others::send_message_to_vrc::DESC),
        &[config_page::vrchat::SECTION_LABEL_CHATBOX],
    ),
    entry(
        "vrchat.send_only_translated_messages",
        PageId::Vrchat,
        sections::VRCHAT_CHATBOX,
        config_page::others::send_only_translated_messages::LABEL,
        None,
        &[],
    ),
    SettingEntry {
        advanced: true,
        ..entry(
            "vrchat.notification_vrc_sfx",
            PageId::Vrchat,
            sections::VRCHAT_MORE,
            config_page::others::notification_vrc_sfx::LABEL,
            Some(config_page::others::notification_vrc_sfx::DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vrchat.send_received_message_to_vrc",
            PageId::Vrchat,
            sections::VRCHAT_MORE,
            config_page::others::send_received_message_to_vrc::LABEL,
            Some(config_page::others::send_received_message_to_vrc::DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vrchat.vrc_mic_mute_sync",
            PageId::Vrchat,
            sections::VRCHAT_MORE,
            config_page::others::vrc_mic_mute_sync::LABEL,
            Some(config_page::others::vrc_mic_mute_sync::DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vrchat.vrchat_presence_check",
            PageId::Vrchat,
            sections::VRCHAT_MORE,
            config_page::others::vrchat_presence_check::LABEL,
            Some(config_page::others::vrchat_presence_check::DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vrchat.send_message_format",
            PageId::Vrchat,
            sections::VRCHAT_FORMATS,
            config_page::others::send_message_format::LABEL,
            Some(config_page::others::send_message_format::DESC),
            SEND_FORMAT_TEXTS,
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vrchat.received_message_format",
            PageId::Vrchat,
            sections::VRCHAT_FORMATS,
            config_page::others::received_message_format::LABEL,
            Some(config_page::others::received_message_format::DESC),
            FORMAT_TEXTS,
        )
    },
    // What is used in the headset is kept behind "More settings" while the app is used on the
    // desktop alone, so a result opens that fold; in VR the same rows are at the head of the page.
    SettingEntry { advanced: true, ..entry("vr.overlay_small_log", PageId::Vr, sections::VR_CAPTIONS, config_page::vr::OVERLAY_ENABLE_SINGLE, None, &[config_page::vr::SECTION_LABEL_OVERLAY]) },
    SettingEntry { advanced: true, ..entry("vr.overlay_large_log", PageId::Vr, sections::VR_CAPTIONS, config_page::vr::OVERLAY_ENABLE_MULTI, None, &[config_page::vr::SECTION_LABEL_OVERLAY]) },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.steamvr_auto_launch",
            PageId::Vr,
            sections::VR_STEAMVR,
            config_page::vr::steamvr_auto_launch::LABEL,
            Some(config_page::vr::steamvr_auto_launch::DESC),
            &[config_page::vr::SECTION_LABEL_STEAMVR],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.overlay_vr_panel",
            PageId::Vr,
            sections::VR_PANEL,
            config_page::vr::vr_panel::LABEL,
            Some(config_page::vr::vr_panel::DESC),
            &[config_page::vr::SECTION_LABEL_VR_PANEL],
        )
    },
    SettingEntry {
        advanced: true,
        under: Some("vr.overlay_vr_panel"),
        ..entry(
            "vr.reset_launcher",
            PageId::Vr,
            sections::VR_PANEL,
            config_page::vr::vr_panel::reset_launcher::LABEL,
            Some(config_page::vr::vr_panel::reset_launcher::DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.overlay_look",
            PageId::Vr,
            sections::VR_LOOK,
            config_page::vr::SECTION_LABEL_OVERLAY_LOOK,
            Some(config_page::vr::position_rotation::DESC),
            &[
                config_page::vr::SINGLE_LINE,
                config_page::vr::MULTI_LINES,
                config_page::vr::position_rotation::LABEL,
                config_page::vr::X_POSITION,
                config_page::vr::Y_POSITION,
                config_page::vr::Z_POSITION,
                config_page::vr::X_ROTATION,
                config_page::vr::Y_ROTATION,
                config_page::vr::Z_ROTATION,
                config_page::vr::OPACITY,
                config_page::vr::UI_SCALING,
                config_page::vr::DISPLAY_DURATION,
                config_page::vr::FADEOUT_DURATION,
                config_page::vr::TRACKER,
                config_page::vr::HMD,
                config_page::vr::LEFT_HAND,
                config_page::vr::RIGHT_HAND,
            ],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.sample_text",
            PageId::Vr,
            sections::VR_LOOK,
            config_page::vr::sample_text_button::LABEL,
            Some(config_page::vr::sample_text_button::DESC),
            &[config_page::vr::sample_text_button::START, config_page::vr::sample_text_button::STOP],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.desktop_overlay",
            PageId::Vr,
            sections::VR_DESKTOP,
            config_page::vr::desktop_overlay::LABEL,
            Some(text::desktop_captions::SWITCH_DESC),
            &[config_page::vr::SECTION_LABEL_DESKTOP_OVERLAY],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.desktop_overlay_position",
            PageId::Vr,
            sections::VR_DESKTOP_LOOK,
            config_page::vr::desktop_overlay_position::LABEL,
            Some(text::desktop_captions::POSITION_DESC),
            &[config_page::vr::desktop_overlay_position::BOTTOM, config_page::vr::desktop_overlay_position::TOP],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry("vr.desktop_overlay_font_size", PageId::Vr, sections::VR_DESKTOP_LOOK, config_page::vr::desktop_overlay_font_size::LABEL, None, &[])
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.desktop_overlay_display_duration",
            PageId::Vr,
            sections::VR_DESKTOP_LOOK,
            config_page::vr::desktop_overlay_display_duration::LABEL,
            Some(text::desktop_captions::DISPLAY_DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.desktop_overlay_opacity",
            PageId::Vr,
            sections::VR_DESKTOP_LOOK,
            config_page::vr::desktop_overlay_opacity::LABEL,
            Some(config_page::vr::desktop_overlay_opacity::DESC),
            &[],
        )
    },    SettingEntry {
        advanced: true,
        ..entry("vr.restore_default_settings", PageId::Vr, sections::VR_LOOK, config_page::vr::RESTORE_DEFAULT_SETTINGS, None, &[])
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.overlay_show_only_translated_messages",
            PageId::Vr,
            sections::VR_COMMON,
            config_page::vr::overlay_show_only_translated_messages::LABEL,
            None,
            &[config_page::vr::COMMON_SETTINGS],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "vr.voice_typing_mode",
            PageId::Vr,
            sections::VR_COMMON,
            config_page::vr::voice_typing_mode::LABEL,
            Some(config_page::vr::voice_typing_mode::DESC),
            &[],
        )
    },    entry(
        "vr.overlay_font_family",
        PageId::Vr,
        sections::VR_FONT,
        config_page::vr::overlay_font_family::LABEL,
        Some(config_page::vr::overlay_font_family::DESC),
        &[config_page::vr::overlay_font_family::AUTO],
    ),
    entry(
        "voice_cable.guide",
        PageId::Tts,
        sections::VIRTUAL_MIC,
        virtual_mic::entry::LABEL,
        Some(virtual_mic::entry::FOUND),
        &[virtual_mic::entry::OPEN, virtual_mic::entry::MISSING],
    ),
    entry("tts.mode", PageId::Tts, sections::TTS_MAIN, voice::MODE, None, &[config_page::tts::tts_settings::LABEL, voice::ORIGINAL, voice::TRANSLATED]),
    entry("tts.target_slot", PageId::Tts, sections::TTS_MAIN, voice::TARGET_SLOT, None, &[config_page::tts::tts_settings::LABEL]),
    entry("tts.output_device", PageId::Tts, sections::TTS_MAIN, voice::OUTPUT_DEVICE, Some(voice_ui::OUTPUT_HINT), &[voice::REFRESH]),
    // The engines one installs are found by their names too, as the choice lists them.
    SettingEntry { names: &["VOICEVOX", "COEIROINK", "AivisSpeech", "SHAREVOX"], ..entry("tts.engine", PageId::Tts, sections::TTS_ENGINE, voice_ui::engine::LABEL, Some(voice_ui::engine::DESCRIPTION_SPEECHCPP), &[voice_ui::engine::SPEECHCPP, speech_servers::JAPANESE]) },
    entry("tts.multilingual_server", PageId::Tts, sections::TTS_ENGINE, speech_servers::MULTILINGUAL_SELECTION, None, &[speech_servers::MULTILINGUAL, speech_servers::BUNDLED, speech_servers::EXTERNAL]),
    entry("tts.multilingual_voice", PageId::Tts, sections::TTS_ENGINE, voice::MULTILINGUAL_VOICE, Some(voice_ui::VOICE_LIST_HINT), &[speech_servers::MULTILINGUAL]),
    entry(
        "tts.japanese_model",
        PageId::Tts,
        sections::TTS_ENGINE,
        text::tts::JAPANESE_MODEL,
        Some(text::tts::MODEL_DESC),
        &[speech_servers::JAPANESE, config_page::tts::local_section::LABEL],
    ),
    entry(
        "tts.multilingual_model",
        PageId::Tts,
        sections::TTS_ENGINE,
        text::tts::MULTILINGUAL_MODEL,
        Some(text::tts::MODEL_DESC),
        &[speech_servers::MULTILINGUAL, config_page::tts::local_section::LABEL],
    ),
    entry("tts.start_at_launch", PageId::Tts, sections::TTS_LOCAL, speech_servers::START_AT_LAUNCH, Some(speech_servers::START_AT_LAUNCH_HELP), &[config_page::tts::local_section::LABEL]),
    SettingEntry {
        names: &["speech.cpp"],
        ..entry("tts.downloads", PageId::Tts, sections::TTS_LOCAL, config_page::tts::local_section::LABEL, Some(config_page::tts::local_section::DESC), &[speech_servers::SETUP_TITLE, model_catalog::group::JAPANESE, model_catalog::group::MULTILINGUAL])
    },
    SettingEntry { advanced: true, ..entry("tts.monitor", PageId::Tts, sections::TTS_MONITOR, voice::MONITOR, Some(voice::MONITOR_HINT), &[voice_ui::MONITOR_HEADING]) },
    SettingEntry { advanced: true, ..entry("tts.monitor_device", PageId::Tts, sections::TTS_MONITOR, voice::MONITOR_DEVICE, None, &[voice_ui::MONITOR_HEADING, voice::MONITOR_DEFAULT]) },
    SettingEntry { advanced: true, ..entry("tts.monitor_volume", PageId::Tts, sections::TTS_MONITOR, voice::MONITOR_VOLUME, None, &[voice_ui::MONITOR_HEADING]) },
    SettingEntry { advanced: true, ..entry("tts.mic_mode", PageId::Tts, sections::TTS_MIC, voice::MIC_MODE, Some(voice::MIC_HINT), &[]) },
    SettingEntry { advanced: true, ..entry("tts.direct_policy", PageId::Tts, sections::TTS_MIC, voice::DIRECT_POLICY, None, &[voice::DIRECT_SUPPRESS, voice::DIRECT_MIX]) },
    SettingEntry { advanced: true, ..entry("tts.conversion", PageId::Tts, sections::TTS_MIC, voice::CONVERSION, Some(voice::CONVERSION_HINT), &[]) },
    entry(
        "device.mic_host_device",
        PageId::Device,
        sections::DEVICE_MIC,
        config_page::device::mic_host_device::LABEL,
        Some(config_page::device::mic_host_device::DESC),
        &[config_page::device::SECTION_LABEL_MIC, config_page::device::LABEL_AUTO_SELECT, config_page::device::LABEL_HOST, config_page::device::LABEL_DEVICE],
    ),
    entry(
        "device.speaker_device",
        PageId::Device,
        sections::DEVICE_SPEAKER,
        config_page::device::speaker_device::LABEL,
        None,
        &[config_page::device::SECTION_LABEL_SPEAKER, config_page::device::LABEL_AUTO_SELECT, config_page::device::LABEL_DEVICE],
    ),
    SettingEntry {
        advanced: true,
        ..entry(
            "device.mic_sensitivity_mode",
            PageId::Device,
            sections::DEVICE_MIC_SENSITIVITY,
            config_page::device::mic_dynamic_energy_threshold::LABEL,
            Some(config_page::device::mic_dynamic_energy_threshold::DESC_FOR_VAD),
            &[
                config_page::device::SECTION_LABEL_MIC_SENSITIVITY,
                config_page::device::mic_dynamic_energy_threshold::OPTION_VAD,
                config_page::device::mic_dynamic_energy_threshold::OPTION_AUTO,
                config_page::device::mic_dynamic_energy_threshold::OPTION_MANUAL,
            ],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "device.mic_check_volume",
            PageId::Device,
            sections::DEVICE_MIC_SENSITIVITY,
            config_page::device::CHECK_VOLUME,
            None,
            &[config_page::device::SECTION_LABEL_MIC_SENSITIVITY, text::device::MIC_LEVEL],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry("device.mic_threshold", PageId::Device, sections::DEVICE_MIC_SENSITIVITY, vr_panel::MIC_THRESHOLD, None, &[])
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "device.speaker_sensitivity_mode",
            PageId::Device,
            sections::DEVICE_SPEAKER_SENSITIVITY,
            config_page::device::speaker_dynamic_energy_threshold::LABEL,
            Some(config_page::device::speaker_dynamic_energy_threshold::DESC_FOR_VAD),
            &[
                config_page::device::SECTION_LABEL_SPEAKER_SENSITIVITY,
                config_page::device::speaker_dynamic_energy_threshold::OPTION_VAD,
                config_page::device::speaker_dynamic_energy_threshold::OPTION_AUTO,
                config_page::device::speaker_dynamic_energy_threshold::OPTION_MANUAL,
            ],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "device.speaker_check_volume",
            PageId::Device,
            sections::DEVICE_SPEAKER_SENSITIVITY,
            config_page::device::CHECK_VOLUME,
            None,
            &[config_page::device::SECTION_LABEL_SPEAKER_SENSITIVITY, text::device::SPEAKER_LEVEL],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry("device.speaker_threshold", PageId::Device, sections::DEVICE_SPEAKER_SENSITIVITY, vr_panel::SPEAKER_THRESHOLD, None, &[])
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "device.voice_route",
            PageId::Device,
            sections::DEVICE_ROUTE,
            voice::ROUTING,
            Some(voice_ui::ROUTE_HINT),
            &[voice::ROUTING_EXTERNAL, voice::ROUTING_MANAGED],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry("device.voice_mute", PageId::Device, sections::DEVICE_ROUTE, voice_ui::MUTE_ROW, None, &[voice::MUTE, voice::RESUME])
    },
    entry(
        "hotkeys.stop_voice",
        PageId::Hotkeys,
        sections::HOTKEYS_STOP,
        config_page::hotkeys::stop_voice::LABEL,
        None,
        &[config_page::hotkeys::SECTION_LABEL_STOP],
    ),
    entry(
        "hotkeys.toggle_voice_mute",
        PageId::Hotkeys,
        sections::HOTKEYS_STOP,
        config_page::hotkeys::toggle_voice_mute::LABEL,
        None,
        &[config_page::hotkeys::SECTION_LABEL_STOP],
    ),
    SettingEntry {
        advanced: true,
        ..entry(
            "hotkeys.open_quick_chat",
            PageId::Hotkeys,
            sections::HOTKEYS_QUICK_CHAT,
            quick_chat::LABEL,
            Some(quick_chat::SHORTCUT_HINT),
            &[config_page::hotkeys::SECTION_LABEL_QUICK_CHAT, quick_chat::OPEN],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry("hotkeys.talk_ai_stop", PageId::Hotkeys, sections::HOTKEYS_TALK,
            config_page::hotkeys::talk_ai_stop::LABEL, None, &[config_page::side_menu_labels::TALK_AI])
    },
    SettingEntry {
        advanced: true,
        ..entry("hotkeys.talk_ai_interrupt", PageId::Hotkeys, sections::HOTKEYS_TALK,
            config_page::hotkeys::talk_ai_interrupt::LABEL, None, &[config_page::side_menu_labels::TALK_AI])
    },
    SettingEntry {
        advanced: true,
        ..entry("hotkeys.talk_ai_end_turn", PageId::Hotkeys, sections::HOTKEYS_TALK,
            config_page::hotkeys::talk_ai_end_turn::LABEL, None, &[config_page::side_menu_labels::TALK_AI])
    },
    SettingEntry {
        advanced: true,
        ..entry("hotkeys.talk_ai_resume", PageId::Hotkeys, sections::HOTKEYS_PROXY,
            config_page::hotkeys::talk_ai_resume::LABEL, None, &[config_page::side_menu_labels::TALK_AI])
    },
    // The switches' keys are found by the part they stand in: their names carry the names of
    // the features, which the features' own pages are found by.
    SettingEntry {
        advanced: true,
        ..entry(
            "hotkeys.toggle_vrct_visibility",
            PageId::Hotkeys,
            sections::HOTKEYS_TOGGLES,
            config_page::hotkeys::toggle_vrct_visibility::LABEL,
            None,
            &[config_page::hotkeys::SECTION_LABEL_TOGGLES],
        )
    },
    // Each feature's key, found by the feature's own name too (its label names it through a
    // placeholder).
    SettingEntry {
        advanced: true,
        label_arg: Some(("translation", main_page::TRANSLATION)),
        ..entry(
            "hotkeys.toggle_translation",
            PageId::Hotkeys,
            sections::HOTKEYS_TOGGLES,
            config_page::hotkeys::toggle_translation::LABEL,
            None,
            &[config_page::hotkeys::SECTION_LABEL_TOGGLES, main_page::TRANSLATION],
        )
    },
    SettingEntry {
        advanced: true,
        label_arg: Some(("transcription_send", main_page::TRANSCRIPTION_SEND)),
        ..entry(
            "hotkeys.toggle_transcription_send",
            PageId::Hotkeys,
            sections::HOTKEYS_TOGGLES,
            config_page::hotkeys::toggle_transcription_send::LABEL,
            None,
            &[config_page::hotkeys::SECTION_LABEL_TOGGLES, main_page::TRANSCRIPTION_SEND],
        )
    },
    SettingEntry {
        advanced: true,
        label_arg: Some(("transcription_receive", main_page::TRANSCRIPTION_RECEIVE)),
        ..entry(
            "hotkeys.toggle_transcription_receive",
            PageId::Hotkeys,
            sections::HOTKEYS_TOGGLES,
            config_page::hotkeys::toggle_transcription_receive::LABEL,
            None,
            &[config_page::hotkeys::SECTION_LABEL_TOGGLES, main_page::TRANSCRIPTION_RECEIVE],
        )
    },
    SettingEntry {
        advanced: true,
        label_arg: Some(("name", main_page::TTS)),
        ..entry(
            "hotkeys.toggle_tts",
            PageId::Hotkeys,
            sections::HOTKEYS_TOGGLES,
            config_page::hotkeys::toggle_voice_switch::LABEL,
            None,
            &[config_page::hotkeys::SECTION_LABEL_TOGGLES, main_page::TTS],
        )
    },
    SettingEntry {
        advanced: true,
        label_arg: Some(("name", main_page::RVC)),
        ..entry(
            "hotkeys.toggle_rvc",
            PageId::Hotkeys,
            sections::HOTKEYS_TOGGLES,
            config_page::hotkeys::toggle_voice_switch::LABEL,
            None,
            &[config_page::hotkeys::SECTION_LABEL_TOGGLES, main_page::RVC],
        )
    },
    entry(
        "experimental_features.saved_phrases",
        PageId::ExperimentalFeatures,
        sections::EXPERIMENTAL_FEATURES,
        config_page::experimental_features::items::saved_phrases::LABEL,
        Some(text::experimental_features::SAVED_PHRASES_DESC),
        &[config_page::experimental_features::SECTION_LABEL],
    ),
    entry(
        "experimental_features.talk_ai_conversation",
        PageId::ExperimentalFeatures,
        sections::EXPERIMENTAL_FEATURES,
        config_page::experimental_features::items::talk_ai_conversation::LABEL,
        Some(config_page::experimental_features::items::talk_ai_conversation::DESC),
        &[config_page::experimental_features::SECTION_LABEL],
    ),
    entry(
        "experimental_features.talk_ai_proxy",
        PageId::ExperimentalFeatures,
        sections::EXPERIMENTAL_FEATURES,
        config_page::experimental_features::items::talk_ai_proxy::LABEL,
        Some(config_page::experimental_features::items::talk_ai_proxy::DESC),
        &[config_page::experimental_features::SECTION_LABEL],
    ),
    entry(
        "experimental_features.avatar_parameters",
        PageId::ExperimentalFeatures,
        sections::EXPERIMENTAL_FEATURES,
        config_page::experimental_features::items::avatar_parameters::LABEL,
        Some(config_page::experimental_features::items::avatar_parameters::DESC),
        &[config_page::experimental_features::SECTION_LABEL],
    ),
    entry("rvc.rvc_runtime", PageId::Rvc, sections::RVC, voice::VC_RVC_RUNTIME, None, &[voice_ui::SETUP_RVC]),
    entry("rvc.rvc_model", PageId::Rvc, sections::RVC, voice::VC_RVC_MODEL, None, &[voice_ui::SETUP_RVC]),
    entry("rvc.rvc_index", PageId::Rvc, sections::RVC, voice::VC_RVC_INDEX, None, &[]),
    entry("rvc.rvc_pitch", PageId::Rvc, sections::RVC, voice::VC_RVC_PITCH, None, &[]),
    entry("rvc.rvc_index_rate", PageId::Rvc, sections::RVC, voice::VC_RVC_INDEX_RATE, None, &[]),
    entry("rvc.source", PageId::Rvc, sections::RVC, voice::INPUT_SOURCE, Some(voice::INPUT_SELECTION_HINT), &[voice::INPUT_START]),
    SettingEntry { advanced: true, ..entry("rvc.rvc_device", PageId::Rvc, sections::RVC_WORKER, voice::VC_RVC_DEVICE, None, &[voice_ui::RVC_WORKER_TITLE]) },
    SettingEntry { advanced: true, ..entry("rvc.rvc_threads", PageId::Rvc, sections::RVC_WORKER, voice::VC_RVC_THREADS, None, &[voice_ui::RVC_WORKER_TITLE]) },
    SettingEntry { advanced: true, ..entry("rvc.rvc_highpass", PageId::Rvc, sections::RVC_WORKER, voice::VC_RVC_HIGHPASS, None, &[voice_ui::RVC_WORKER_TITLE]) },    entry("appearance.ui_language", PageId::Appearance, sections::APPEARANCE_LOOK, config_page::appearance::ui_language::LABEL, None, &[]),
    entry(
        "appearance.theme",
        PageId::Appearance,
        sections::APPEARANCE_LOOK,
        config_page::appearance::theme::LABEL,
        Some(config_page::appearance::theme::DESC),
        &[
            config_page::appearance::theme::presets::DARK_PLUM,
            config_page::appearance::theme::presets::MIDNIGHT,
            config_page::appearance::theme::presets::LAGOON,
            config_page::appearance::theme::presets::FOREST,
            config_page::appearance::theme::presets::ROSE,
            config_page::appearance::theme::presets::GRAPHITE,
            config_page::appearance::theme::CUSTOM,
        ],
    ),
    SettingEntry {
        under: Some("appearance.theme"),
        ..entry(
            "appearance.theme_base",
            PageId::Appearance,
            sections::APPEARANCE_LOOK,
            config_page::appearance::theme::base::LABEL,
            Some(config_page::appearance::theme::base::DESC),
            &[],
        )
    },
    SettingEntry {
        under: Some("appearance.theme"),
        ..entry(
            "appearance.theme_accent",
            PageId::Appearance,
            sections::APPEARANCE_LOOK,
            config_page::appearance::theme::accent::LABEL,
            Some(config_page::appearance::theme::accent::DESC),
            &[],
        )
    },
    entry(
        "display.font",
        PageId::Appearance,
        sections::DISPLAY,
        config_page::appearance::font_family::LABEL,
        Some(text::display::FONT_DESCRIPTION),
        &[],
    ),
    entry(
        "display.scaling",
        PageId::Appearance,
        sections::DISPLAY,
        config_page::appearance::ui_size::LABEL,
        Some(text::display::SCALING_DESCRIPTION),
        &[text::display::SCALING_RESET],
    ),
    entry("display.foreground", PageId::Appearance, sections::DISPLAY, text::display::FOREGROUND, None, &[]),
    entry(
        "display.resend_button",
        PageId::Appearance,
        sections::DISPLAY,
        config_page::appearance::show_resend_button::LABEL,
        Some(text::display::RESEND_BUTTON_DESCRIPTION),
        &[],
    ),
    entry(
        "display.auto_clear",
        PageId::Appearance,
        sections::DISPLAY,
        config_page::others::auto_clear_the_message_box::LABEL,
        None,
        &[],
    ),
    SettingEntry {
        advanced: true,
        ..entry(
            "appearance.send_message_button_type",
            PageId::Appearance,
            sections::APPEARANCE_MORE,
            config_page::appearance::send_message_button_type::LABEL,
            None,
            &[
                config_page::appearance::SECTION_LABEL_SEND_BUTTONS,
                config_page::appearance::send_message_button_type::HIDE,
                config_page::appearance::send_message_button_type::SHOW,
                config_page::appearance::send_message_button_type::SHOW_AND_DISABLE_ENTER_KEY,
            ],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "appearance.convert_message_to_hiragana",
            PageId::Appearance,
            sections::APPEARANCE_MORE,
            config_page::others::convert_message_to_hiragana::LABEL,
            Some(config_page::others::common_convert_message_hiragana_romaji::DESC_1),
            &[config_page::others::SECTION_LABEL_READING_AIDS],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "appearance.convert_message_to_romaji",
            PageId::Appearance,
            sections::APPEARANCE_MORE,
            config_page::others::convert_message_to_romaji::LABEL,
            Some(config_page::others::common_convert_message_hiragana_romaji::DESC_1),
            &[config_page::others::SECTION_LABEL_READING_AIDS],
        )
    },
    entry(
        "updater.check",
        PageId::Updater,
        sections::UPDATER_CHECK,
        app_update::CHECK,
        None,
        &[config_page::side_menu_labels::UPDATER, app_update::status::UP_TO_DATE],
    ),
    // Every copy of the app has the way to the releases, also one that does not check.
    entry("updater.releases", PageId::Updater, sections::UPDATER, fork_distribution::RELEASES, None, &[config_page::side_menu_labels::UPDATER]),
    entry(
        "updater.release_channel",
        PageId::Updater,
        sections::UPDATER_SETTINGS,
        config_page::updater::release_channel::LABEL,
        Some(config_page::updater::release_channel::DESC),
        &[config_page::updater::release_channel::STABLE, config_page::updater::release_channel::BETA],
    ),
    entry(
        "updater.check_at_start",
        PageId::Updater,
        sections::UPDATER_SETTINGS,
        app_update::CHECK_AT_START,
        Some(app_update::CHECK_AT_START_LEAD),
        &[app_update::CHECK_AT_START_DESC],
    ),
    entry(
        "advanced.auto_export_message_logs",
        PageId::AdvancedSettings,
        sections::ADVANCED_LOGS,
        config_page::others::auto_export_message_logs::LABEL,
        Some(config_page::others::auto_export_message_logs::DESC),
        &[config_page::advanced_settings::SECTION_LABEL_LOGS],
    ),
    entry(
        "advanced.message_logs_destination",
        PageId::AdvancedSettings,
        sections::ADVANCED_LOGS,
        config_page::others::auto_export_message_logs::DESTINATION_LABEL,
        None,
        &[
            config_page::others::auto_export_message_logs::CHOOSE_FOLDER,
            config_page::others::auto_export_message_logs::RESET_FOLDER,
            config_page::others::auto_export_message_logs::OPEN_FOLDER,
        ],
    ),
    entry(
        "usage_data.send",
        PageId::AdvancedSettings,
        sections::TELEMETRY,
        config_page::advanced_settings::telemetry::LABEL,
        Some(config_page::advanced_settings::telemetry::LEAD),
        &[config_page::advanced_settings::SECTION_LABEL_TELEMETRY, telemetry_contents::SHOW],
    ),
    entry(
        "advanced.open_config_filepath",
        PageId::AdvancedSettings,
        sections::ADVANCED_CONFIG_FILE,
        config_page::advanced_settings::open_config_filepath::LABEL,
        None,
        &[config_page::advanced_settings::SECTION_LABEL_CONFIG_FILE, config_page::advanced_settings::open_config_filepath::OPEN_FOLDER],
    ),
    entry(
        "advanced.gpu_check",
        PageId::AdvancedSettings,
        sections::ADVANCED_GPU_CHECK,
        config_page::advanced_settings::SECTION_LABEL_GPU_CHECK,
        Some(config_page::advanced_settings::gpu_check::DESC),
        &[config_page::advanced_settings::gpu_check::START, config_page::advanced_settings::gpu_check::OPEN_ISSUE],
    ),
    entry(
        "advanced.osc_ip_address",
        PageId::AdvancedSettings,
        sections::ADVANCED_OSC,
        config_page::advanced_settings::osc_ip_address::LABEL,
        Some(config_page::vrchat::osc_pointer::DESC),
        &[config_page::advanced_settings::SECTION_LABEL_OSC],
    ),
    entry(
        "advanced.osc_port",
        PageId::AdvancedSettings,
        sections::ADVANCED_OSC,
        config_page::advanced_settings::osc_port::LABEL,
        None,
        &[config_page::advanced_settings::SECTION_LABEL_OSC],
    ),
    entry(
        "advanced.osc_query",
        PageId::AdvancedSettings,
        sections::ADVANCED_OSC,
        config_page::advanced_settings::osc_query::LABEL,
        Some(config_page::advanced_settings::osc_query::DESC),
        &[],
    ),
    entry("advanced.enable_websocket", PageId::AdvancedSettings, sections::ADVANCED_WEBSOCKET, config_page::advanced_settings::enable_websocket::LABEL, None, &[]),
    entry(
        "advanced.websocket_host",
        PageId::AdvancedSettings,
        sections::ADVANCED_WEBSOCKET,
        config_page::advanced_settings::websocket_host::LABEL,
        Some(config_page::advanced_settings::websocket_host::DESC),
        &[],
    ),
    entry("advanced.websocket_port", PageId::AdvancedSettings, sections::ADVANCED_WEBSOCKET, config_page::advanced_settings::websocket_port::LABEL, None, &[]),
    entry(
        "advanced.websocket_tls_cert_file",
        PageId::AdvancedSettings,
        sections::ADVANCED_WEBSOCKET,
        config_page::advanced_settings::websocket_tls_cert_file::LABEL,
        Some(config_page::advanced_settings::websocket_tls_cert_file::DESC),
        &[],
    ),
    entry(
        "advanced.websocket_tls_key_file",
        PageId::AdvancedSettings,
        sections::ADVANCED_WEBSOCKET,
        config_page::advanced_settings::websocket_tls_key_file::LABEL,
        Some(config_page::advanced_settings::websocket_tls_key_file::DESC),
        &[],
    ),
    entry(
        "advanced.websocket_url",
        PageId::AdvancedSettings,
        sections::ADVANCED_WEBSOCKET,
        config_page::advanced_settings::websocket_url::LABEL,
        None,
        &[config_page::advanced_settings::websocket_url::COPY],
    ),
    entry(
        "advanced.websocket_token",
        PageId::AdvancedSettings,
        sections::ADVANCED_WEBSOCKET,
        config_page::advanced_settings::websocket_token::LABEL,
        Some(config_page::advanced_settings::websocket_token::DESC),
        &[],
    ),
    entry(
        "advanced.websocket_speaker_names",
        PageId::AdvancedSettings,
        sections::ADVANCED_WEBSOCKET,
        config_page::advanced_settings::websocket_speaker_names::LABEL,
        Some(config_page::advanced_settings::websocket_speaker_names::DESC),
        &[],
    ),
    entry(
        "advanced.enable_obs_browser_source",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::enable_obs_browser_source::LABEL,
        Some(config_page::advanced_settings::enable_obs_browser_source::DESC),
        &[config_page::advanced_settings::obs_browser_source::SECTION_LABEL],
    ),
    entry(
        "advanced.obs_browser_source_url",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_url::LABEL,
        None,
        &[config_page::advanced_settings::obs_browser_source_url::COPY],
    ),
    entry("advanced.obs_browser_source_port", PageId::AdvancedSettings, sections::ADVANCED_OBS, config_page::advanced_settings::obs_browser_source_port::LABEL, None, &[]),
    entry(
        "advanced.obs_browser_source_max_messages",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_max_messages::LABEL,
        Some(config_page::advanced_settings::obs_browser_source_max_messages::DESC),
        &[],
    ),
    entry(
        "advanced.obs_browser_source_display_duration",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_display_duration::LABEL,
        Some(config_page::advanced_settings::obs_browser_source_display_duration::DESC),
        &[],
    ),
    entry(
        "advanced.obs_browser_source_fadeout_duration",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_fadeout_duration::LABEL,
        Some(config_page::advanced_settings::obs_browser_source_fadeout_duration::DESC),
        &[],
    ),
    entry(
        "advanced.obs_browser_source_font_size",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_font_size::LABEL,
        Some(config_page::advanced_settings::obs_browser_source_font_size::DESC),
        &[],
    ),
    entry("advanced.obs_browser_source_font_color", PageId::AdvancedSettings, sections::ADVANCED_OBS, config_page::advanced_settings::obs_browser_source_font_color::LABEL, None, &[]),
    entry(
        "advanced.obs_browser_source_font_outline_thickness",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_font_outline_thickness::LABEL,
        Some(config_page::advanced_settings::obs_browser_source_font_outline_thickness::DESC),
        &[],
    ),
    entry(
        "advanced.obs_browser_source_font_outline_color",
        PageId::AdvancedSettings,
        sections::ADVANCED_OBS,
        config_page::advanced_settings::obs_browser_source_font_outline_color::LABEL,
        None,
        &[],
    ),
    entry(
        "advanced.rvc_block_ms",
        PageId::AdvancedSettings,
        sections::ADVANCED_RVC,
        config_page::advanced_settings::rvc_block_ms::LABEL,
        Some(config_page::advanced_settings::rvc_block_ms::DESC),
        &[config_page::advanced_settings::SECTION_LABEL_RVC, config_page::advanced_settings::rvc_block_ms::AUTOMATIC],
    ),
    entry(
        "advanced.safe_mode",
        PageId::AdvancedSettings,
        sections::ADVANCED_SAFE_MODE,
        config_page::advanced_settings::safe_mode::LABEL,
        Some(config_page::advanced_settings::safe_mode::DESC),
        &[config_page::advanced_settings::SECTION_LABEL_SAFE_MODE],
    ),
    entry(
        "advanced.resource_budget_deduction",
        PageId::AdvancedSettings,
        sections::ADVANCED_SAFE_MODE,
        config_page::advanced_settings::resource_budget_deduction::LABEL,
        Some(config_page::advanced_settings::resource_budget_deduction::DESC),
        &[config_page::advanced_settings::SECTION_LABEL_SAFE_MODE],
    ),
    entry(
        "models.catalog",
        PageId::AdvancedSettings,
        sections::MODEL_DOWNLOADS,
        model_downloads::TITLE,
        Some(model_downloads::HELP),
        &[model_downloads::REVIEW, model_downloads::HARDWARE_REFRESH],
    ),
    entry(
        "models.user_models",
        PageId::AdvancedSettings,
        sections::USER_MODELS,
        text::user_models::TITLE,
        Some(user_models::REGISTER_HELP),
        &[user_models::REGISTER_TITLE, user_models::REGISTER],
    ),
    // The runtimes are listed under the models, in a section of their own. Their rows show the
    // catalog's names, which the search finds them by.
    SettingEntry {
        names: RUNTIME_NAMES,
        ..entry(
            "runtimes.catalog",
            PageId::AdvancedSettings,
            sections::RUNTIME_SETUP,
            vc_runtime::WARNING_TITLE,
            None,
            &[vc_runtime::REVIEW, vc_runtime::RESUME, vc_runtime::INSTALLED],
        )
    },
    // Chat reading (OCR): its status, its language and its models first; where and how often it
    // reads under the page's "More settings".
    entry("ocr.status", PageId::Ocr, sections::OCR_STATUS, config_page::ocr::SECTION_TITLE, Some(text::ocr::SECTION_DESC), &[config_page::ocr::models::REFRESH]),
    entry(
        "ocr.source_language",
        PageId::Ocr,
        sections::OCR_STATUS,
        config_page::ocr::source_language::LABEL,
        Some(config_page::ocr::source_language::DESC),
        &[config_page::ocr::source_language::AUTO],
    ),
    entry("ocr.models", PageId::Ocr, sections::OCR_MODELS, config_page::ocr::models::TITLE, Some(config_page::ocr::models::DESC), &[config_page::ocr::models::REQUIRED]),
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.detector",
            PageId::Ocr,
            sections::OCR_DETECTION,
            config_page::ocr::detector::LABEL,
            Some(config_page::ocr::detector::DESC),
            &[config_page::ocr::detector::MODELS_TITLE, config_page::ocr::DETECTION],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.region",
            PageId::Ocr,
            sections::OCR_DETECTION,
            config_page::ocr::region::WINDOW_LABEL,
            Some(config_page::ocr::region::DESC),
            &[config_page::ocr::region::LABEL, config_page::ocr::region::RESET, config_page::ocr::region::VR_LABEL],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.chatbox_filter",
            PageId::Ocr,
            sections::OCR_DETECTION,
            config_page::ocr::chatbox_filter::LABEL,
            Some(config_page::ocr::chatbox_filter::DESC),
            &[],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.window_title",
            PageId::Ocr,
            sections::OCR_CAPTURE,
            config_page::ocr::window_title::LABEL,
            Some(config_page::ocr::window_title::DESC),
            &[config_page::ocr::CAPTURE_TARGET],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.poll_interval_ms",
            PageId::Ocr,
            sections::OCR_PERFORMANCE,
            config_page::ocr::poll_interval_ms::LABEL,
            Some(config_page::ocr::poll_interval_ms::DESC),
            &[config_page::ocr::PERFORMANCE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.min_confidence",
            PageId::Ocr,
            sections::OCR_PERFORMANCE,
            config_page::ocr::min_confidence::LABEL,
            Some(config_page::ocr::min_confidence::DESC),
            &[config_page::ocr::PERFORMANCE],
        )
    },
    SettingEntry {
        advanced: true,
        ..entry(
            "ocr.bubble_min_text_length",
            PageId::Ocr,
            sections::OCR_PERFORMANCE,
            config_page::ocr::bubble_min_text_length::LABEL,
            Some(config_page::ocr::bubble_min_text_length::DESC),
            &[config_page::ocr::PERFORMANCE],
        )
    },
    // The last page of the menu: found by its name and by what it links to.
    entry(
        "about.astarot",
        PageId::AboutVrct,
        sections::ABOUT,
        config_page::side_menu_labels::ABOUT_VRCT,
        Some(config_page::about_vrct::SUMMARY),
        &[
            config_page::about_vrct::links::REPOSITORY,
            config_page::about_vrct::links::RELEASES,
            config_page::about_vrct::links::ISSUES,
            config_page::about_vrct::links::DISCORD,
            config_page::about_vrct::links::LICENSES,
            config_page::about_vrct::ORIGINAL_HEADING,
            config_page::about_vrct::VOICEVOX_HEADING,
        ],
    ),
];

impl SettingEntry {
    /// The setting of an id.
    pub fn find(id: &str) -> Option<&'static SettingEntry> {
        SETTINGS.iter().find(|entry| entry.id == id)
    }

    /// The setting this one is shown under.
    pub fn parent(&self) -> Option<&'static SettingEntry> {
        self.under.and_then(SettingEntry::find)
    }

    /// Every key the setting is found by.
    fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        std::iter::once(self.label).chain(self.description).chain(self.texts.iter().copied())
    }

    /// Whether `query`, already [`searchable`], stands in one of the setting's texts: those of
    /// the language shown and, when `english` is set, the English ones too.
    fn matches(&self, query: &str, english: bool) -> bool {
        self.names.iter().any(|name| searchable(name).contains(query))
            || self.keys().any(|key| {
                searchable(&key.to_string()).contains(query)
                    || (english && searchable(key.reference_text()).contains(query))
            })
            || self.filled_label_matches(query, english)
    }

    /// Whether `query` stands in the label as the results show it, with its placeholder filled
    /// ("Toggle Text to speech (TTS)"), and in its English text when `english` is set.
    fn filled_label_matches(&self, query: &str, english: bool) -> bool {
        let Some((name, value)) = self.label_arg else { return false };
        if searchable(&self.label_text()).contains(query) {
            return true;
        }
        english && searchable(&self.label.reference_text().replace(&format!("{{{{{name}}}}}"), value.reference_text())).contains(query)
    }
}

/// A text without its `{{variables}}`, trimmed.
pub fn without_variables(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start..].find("}}") else {
            break;
        };
        out.push_str(&rest[..start]);
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// A text as the search compares it: without its variables, in NFKC and in lower case.
pub fn searchable(text: &str) -> String {
    without_variables(text).nfkc().collect::<String>().to_lowercase()
}

/// A query as the search compares it, or `None` for one that is empty or only spaces.
pub fn normalized_query(query: &str) -> Option<String> {
    let query = query.nfkc().collect::<String>().trim().to_lowercase();
    (!query.is_empty()).then_some(query)
}

/// The settings `query` finds while `language` is shown, in the order of [`SETTINGS`]. An empty
/// query finds none. `shown` leaves out the settings of a section the screen does not draw now.
pub fn search(query: &str, language: &str, shown: impl Fn(&SettingEntry) -> bool) -> Vec<&'static SettingEntry> {
    let Some(query) = normalized_query(query) else {
        return Vec::new();
    };
    let english = language != DEFAULT_LANGUAGE;
    SETTINGS.iter().filter(|entry| shown(entry) && entry.matches(&query, english)).collect()
}

/// `text` cut where `query` stands in it, normalized in NFKC and without regard to case: each
/// part and whether it is a match, for drawing the matches in another color. A query that is not
/// found, or is empty, gives the text as one part.
pub fn highlight_parts<'a>(text: &'a str, query: &str) -> Vec<(&'a str, bool)> {
    let whole = vec![(text, false)];
    let Some(query) = normalized_query(query) else {
        return whole;
    };
    if text.is_empty() {
        return whole;
    }
    // Normalize each character of `text` with NFKC + lower case (matching `searchable`), and keep
    // each output byte's original UTF-8 character range in `text`.
    let mut norm = String::with_capacity(text.len());
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (orig_start, ch) in text.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for nfkc_ch in std::iter::once(ch).nfkc() {
            for lower_ch in nfkc_ch.to_lowercase() {
                norm.push(lower_ch);
                spans.resize(norm.len(), (orig_start, orig_end));
            }
        }
    }
    let mut parts = Vec::new();
    let mut orig_from = 0;
    let mut norm_from = 0;
    while let Some(found) = norm[norm_from..].find(&query) {
        let norm_start = norm_from + found;
        let norm_end = norm_start + query.len();
        let orig_start = spans[norm_start].0;
        let orig_end = spans[norm_end - 1].1;
        if orig_start >= orig_from {
            if orig_start > orig_from {
                parts.push((&text[orig_from..orig_start], false));
            }
            parts.push((&text[orig_start..orig_end], true));
            orig_from = orig_end;
        }
        norm_from = norm_end;
        while norm_from < spans.len() && spans[norm_from].0 < orig_from {
            norm_from += 1;
        }
    }
    if parts.is_empty() {
        return whole;
    }
    if orig_from < text.len() {
        parts.push((&text[orig_from..], false));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_the_tts_and_the_rvc_switch_are_named_apart() {
        let _language = astarot_i18n::testing::use_language("en");
        let named = |id: &str| SETTINGS.iter().find(|entry| entry.id == id).expect("listed").label_text();
        let (tts, rvc) = (named("hotkeys.toggle_tts"), named("hotkeys.toggle_rvc"));
        assert_ne!(tts, rvc);
        assert!(tts.contains("TTS") && rvc.contains("RVC"), "{tts} / {rvc}");
        assert!(!tts.contains("{{"), "the placeholder is filled: {tts}");
        // The name the results show finds the setting, also while another language is shown.
        assert!(found(&tts, "en").contains(&"hotkeys.toggle_tts"), "{tts}");
        assert!(!found(&tts, "en").contains(&"hotkeys.toggle_rvc"), "{tts}");
        drop(_language);
        let _language = astarot_i18n::testing::use_language("ja");
        assert!(found(&tts, "ja").contains(&"hotkeys.toggle_tts"), "the English name: {tts}");
    }

    fn found(query: &str, language: &str) -> Vec<&'static str> {
        search(query, language, |_| true).into_iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn every_setting_has_an_id_of_its_own_and_a_known_parent() {
        for (index, entry) in SETTINGS.iter().enumerate() {
            assert!(SETTINGS[..index].iter().all(|other| other.id != entry.id), "{} is listed twice", entry.id);
            assert!(entry.under.is_none() || entry.parent().is_some(), "{} is under an unknown setting", entry.id);
        }
    }

    #[test]
    fn a_setting_is_found_by_its_texts_in_the_language_shown() {
        let _language = astarot_i18n::testing::use_language("ja");
        assert_eq!(found("フォント", "ja"), ["display.font", "advanced.obs_browser_source_font_size", "advanced.obs_browser_source_font_color"]);
        // By its description, and by the words of its choices.
        assert_eq!(found("文字と余白", "ja"), ["display.scaling"]);
        assert_eq!(found("チャットボックスに送信", "ja"), ["voice_route.outputs"]);
        // Full-width letters find half-width ones, whatever their case.
        assert_eq!(found("ｕｉ", "ja"), found("UI", "ja"));
        assert!(found("ｕｉ", "ja").contains(&"display.scaling"));
        assert_eq!(found("  ", "ja"), Vec::<&str>::new());
        assert_eq!(found("", "ja"), Vec::<&str>::new());
        assert_eq!(found("どこにもない言葉", "ja"), Vec::<&str>::new());
    }

    #[test]
    fn the_runtimes_are_found_by_the_names_their_rows_show_and_lead_to_their_own_section() {
        let _language = astarot_i18n::testing::use_language("ja");
        for query in ["ONNX Runtime", "onnx runtime · directml", "llama.cpp", "VOICEVOX CORE", "rvc"] {
            assert!(found(query, "ja").contains(&"runtimes.catalog"), "{query}");
        }
        let runtimes = SettingEntry::find("runtimes.catalog").expect("the runtimes");
        let models = SettingEntry::find("models.catalog").expect("the models");
        assert_ne!(runtimes.section, models.section, "a result leads to the runtimes, not to the top of the models");
        // One language at a time: the first is let go before the next is asked for.
        drop(_language);
        let _language = astarot_i18n::testing::use_language("en");
        assert!(found("Review and resume", "en").contains(&"runtimes.catalog"));
    }

    #[test]
    fn in_another_language_a_setting_is_also_found_by_its_english_texts() {
        let _language = astarot_i18n::testing::use_language("ja");
        assert_eq!(found("always on top", "ja"), ["display.foreground"]);
        assert!(found("font", "ja").contains(&"display.font"));
        drop(_language);
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(found("Always on top", "en"), ["display.foreground"]);
        // English shown: the Japanese words find nothing.
        assert_eq!(found("フォント", "en"), Vec::<&str>::new());
    }

    #[test]
    fn a_text_only_one_of_two_alike_settings_has_finds_that_one() {
        let _language = astarot_i18n::testing::use_language("en");
        // Both message formats are found by what they share; the text between several
        // translations is in the format that is sent only.
        assert_eq!(found("before the original", "en"), ["vrchat.send_message_format", "vrchat.received_message_format"]);
        assert_eq!(found("between translations", "en"), ["vrchat.send_message_format"]);
    }

    #[test]
    fn a_section_the_screen_does_not_draw_is_left_out() {
        let _language = astarot_i18n::testing::use_language("en");
        let drawn = |entry: &SettingEntry| entry.section != sections::VOICE_ROUTE && entry.section != sections::VIRTUAL_MIC;
        // What is left is found on the pages that are drawn: the mute sync, the speech of the
        // microphone and the monitor of the TTS page, the Device page's microphone, the desktop
        // captions (which show what the microphone heard), the input the voice changer converts, the voice
        // changer's block length and chat reading (which translates as the microphone does)
        // speak of the microphone too.
        let without_voice: Vec<&str> = search("microphone", "en", drawn).iter().map(|entry| entry.id).collect();
        assert_eq!(
            without_voice,
            [
                "vrchat.vrc_mic_mute_sync",
                "vr.desktop_overlay",
                "tts.monitor",
                "tts.mic_mode",
                "tts.conversion",
                "device.mic_host_device",
                "device.mic_sensitivity_mode",
                "device.mic_check_volume",
                "device.mic_threshold",
                "device.voice_route",
                "rvc.source",
                "advanced.rvc_block_ms",
                "ocr.status"
            ]
        );
        assert!(found("microphone", "en").len() > without_voice.len());
        assert_eq!(found("microphone device", "en"), ["voice_route.microphone", "device.mic_host_device"]);
    }

    #[test]
    fn variables_are_left_out_of_what_is_compared() {
        assert_eq!(without_variables("Copy version {{version}}"), "Copy version");
        assert_eq!(without_variables("{{a}} and {{b}}"), "and");
        assert_eq!(without_variables("half {{open"), "half {{open");
        assert_eq!(searchable("ＵＩ Ｓｃａｌｉｎｇ {{percent}}"), "ui scaling");
    }

    #[test]
    fn the_matches_are_cut_out_of_a_text() {
        assert_eq!(highlight_parts("UI font", "ui"), [("UI", true), (" font", false)]);
        assert_eq!(highlight_parts("Font of the UI", "f"), [("F", true), ("ont o", false), ("f", true), (" the UI", false)]);
        assert_eq!(highlight_parts("UIのフォント", "フォント"), [("UIの", false), ("フォント", true)]);
        assert_eq!(highlight_parts("UIサイズ", "ｕｉ"), [("UI", true), ("サイズ", false)]);
        assert_eq!(highlight_parts("ＵＩサイズ", "ui"), [("ＵＩ", true), ("サイズ", false)]);
        assert_eq!(highlight_parts("ﬁle", "f"), [("ﬁ", true), ("le", false)]);
        assert_eq!(highlight_parts("UI font", "zzz"), [("UI font", false)]);
        assert_eq!(highlight_parts("UI font", " "), [("UI font", false)]);
        assert_eq!(highlight_parts("", "a"), [("", false)]);
    }
}
