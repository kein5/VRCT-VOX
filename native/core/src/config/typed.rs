//! The settings as typed values: what the rest of the core reads and writes, instead of a key's
//! name and a JSON value.
//!
//! Every key of [`schema`](super::schema) has one typed handle in [`keys`], a [`Setting`] that
//! carries the key's name and the Rust type of its value. [`Config::read`] gives the value as that
//! type and [`Config::write`] sets it through the key's own check, as [`Config::set`] does. The
//! keys are grouped by what they belong to, and each group reads at once as a struct
//! ([`Config::audio`], [`Config::translation`] and so on), from one look at the values.
//!
//! The groups keep three kinds of value apart ([`Kind`]):
//!
//! - [`Kind::Saved`]: the user's settings, written to `config.json` (`persistence.rs`).
//! - [`Kind::Live`]: the state of this run that the core keeps beside them but never saves: the
//!   main switches ([`LiveSwitches`]) and what the engines and services offer now
//!   ([`OfferedChoices`]).
//! - [`Kind::Fixed`]: what the core fills in for the run (its version, its folders, the lists the
//!   choices are checked against). A request never sets them ([`FixedValues`]).
//!
//! A test checks that every key is in exactly one group, of the kind its schema entry says, and
//! that every default is of the type its handle names. A value in memory has passed its key's
//! check (or was stored by the core itself), so it is of that type; [`SettingValue::from_stored`]
//! still gives a value for anything else, the one the untyped readers gave (`false` for a switch,
//! `""` for a name).
//!
//! A setting whose value is an object is read and written as its own Rust type where it has one
//! (#1477): the speech servers' settings as `astarot_speech_server::settings::Settings`, the
//! speech settings as `astarot_tts::settings::VoiceSettings`, and the core's own objects of
//! [`objects`](super::objects): the experimental features, the avatar link's parameters and the
//! message formats. The proxy conversation's options are [`ProxyOptions`], beside their check in
//! the talk AI's controller, and its names a list of names. The direct voice settings are
//! [`DirectSettings`] and the realtime recognition settings [`RealtimeAsrSettings`], each beside
//! its check in `voice_settings`. The translation settings of [`translation`](super::translation)
//! are each tab's engine and languages ([`TabEngines`], [`YourLanguages`], [`TargetLanguages`]) and
//! the local translation's device ([`ComputeDevice`]). The services' keys, translation's
//! ([`AuthKeys`]) and recognition's ([`TranscriptionKeys`]), are of one type
//! ([`ServiceKeys`](super::ServiceKeys)). Such a type reads the value with the
//! setting's own normalization, or field by field where the check alone keeps the rules, and
//! writes the form its check keeps, so `config.json` holds the same bytes. The other objects stay
//! JSON, shaped by their checks.

use super::{
    AuthKeys, AvatarParameters, ComputeDevice, Config, ExperimentalFeatures, Invalid, MessageFormat, RouteSwitches, TabEngines,
    TargetLanguages, TranscriptionKeys, YourLanguages,
};
use crate::controller::talk_ai::ProxyOptions;
use crate::voice_settings::{DirectSettings, RealtimeAsrSettings};
use astarot_speech_server::settings::Settings as SpeechServerSettings;
use astarot_tts::settings::VoiceSettings;
use serde_json::{Map, Value, json};
use std::marker::PhantomData;

/// The value one setting holds, as its check leaves it in memory.
pub trait SettingValue: Sized {
    /// The value in memory as this type. A value of another type (none passes a check) gives the
    /// type's empty value.
    fn from_stored(value: &Value) -> Self;
    /// The value as it is stored and checked.
    fn to_stored(&self) -> Value;
    /// Whether `value` is of this type, as a default and every checked value is.
    fn holds(value: &Value) -> bool;
}

impl SettingValue for bool {
    fn from_stored(value: &Value) -> Self {
        value.as_bool().unwrap_or(false)
    }
    fn to_stored(&self) -> Value {
        Value::Bool(*self)
    }
    fn holds(value: &Value) -> bool {
        value.is_boolean()
    }
}

impl SettingValue for i64 {
    fn from_stored(value: &Value) -> Self {
        value.as_i64().unwrap_or(0)
    }
    fn to_stored(&self) -> Value {
        json!(self)
    }
    fn holds(value: &Value) -> bool {
        value.is_i64() || value.is_u64()
    }
}

/// A number the check takes whole or not. Written as a float; a check that keeps the number as it
/// was given is written through [`Config::write_json`].
impl SettingValue for f64 {
    fn from_stored(value: &Value) -> Self {
        value.as_f64().unwrap_or(0.0)
    }
    fn to_stored(&self) -> Value {
        json!(self)
    }
    fn holds(value: &Value) -> bool {
        value.is_number()
    }
}

impl SettingValue for String {
    fn from_stored(value: &Value) -> Self {
        value.as_str().unwrap_or_default().to_string()
    }
    fn to_stored(&self) -> Value {
        Value::String(self.clone())
    }
    fn holds(value: &Value) -> bool {
        value.is_string()
    }
}

/// A name that may be unset (`null`): a model or an engine not chosen yet.
impl SettingValue for Option<String> {
    fn from_stored(value: &Value) -> Self {
        value.as_str().map(str::to_owned)
    }
    fn to_stored(&self) -> Value {
        self.as_ref().map_or(Value::Null, |text| Value::String(text.clone()))
    }
    fn holds(value: &Value) -> bool {
        value.is_null() || value.is_string()
    }
}

/// A list of names.
impl SettingValue for Vec<String> {
    fn from_stored(value: &Value) -> Self {
        value.as_array().map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
    }
    fn to_stored(&self) -> Value {
        json!(self)
    }
    fn holds(value: &Value) -> bool {
        value.as_array().is_some_and(|items| items.iter().all(Value::is_string))
    }
}

/// A list whose items are objects, or whatever an engine or a service listed.
impl SettingValue for Vec<Value> {
    fn from_stored(value: &Value) -> Self {
        value.as_array().cloned().unwrap_or_default()
    }
    fn to_stored(&self) -> Value {
        Value::Array(self.clone())
    }
    fn holds(value: &Value) -> bool {
        value.is_array()
    }
}

/// The bundled speech servers' settings (`SPEECH_SERVER_SETTINGS`): read with their own
/// normalization, and written as their check keeps them (#1477).
impl SettingValue for SpeechServerSettings {
    fn from_stored(value: &Value) -> Self {
        astarot_speech_server::settings::normalize_settings(value).unwrap_or_default()
    }
    fn to_stored(&self) -> Value {
        self.to_json()
    }
    fn holds(value: &Value) -> bool {
        astarot_speech_server::settings::normalize_settings(value).is_ok_and(|settings| settings.to_json() == *value)
    }
}

/// The speech settings (`VOICE_SETTINGS`): every field a string, as their check keeps them. The
/// check applies the rules of the core's platform; the value in memory passed it, so it is read
/// back without them (#1477).
impl SettingValue for VoiceSettings {
    fn from_stored(value: &Value) -> Self {
        VoiceSettings::read_fields(value).unwrap_or_default()
    }
    fn to_stored(&self) -> Value {
        self.to_value()
    }
    fn holds(value: &Value) -> bool {
        VoiceSettings::read_fields(value).is_ok_and(|settings| settings.to_value() == *value)
    }
}

/// An object its check gives the shape of: the check is the one place that knows its fields.
/// The objects that have a type of their own are read and written as that type instead.
impl SettingValue for Value {
    fn from_stored(value: &Value) -> Self {
        value.clone()
    }
    fn to_stored(&self) -> Value {
        self.clone()
    }
    fn holds(_: &Value) -> bool {
        true
    }
}

/// One key of the settings and the type of its value.
pub struct Setting<T> {
    name: &'static str,
    value: PhantomData<fn() -> T>,
}

impl<T> Setting<T> {
    const fn new(name: &'static str) -> Self {
        Self { name, value: PhantomData }
    }

    /// The key's name, as `config.json` and the schema name it.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// The same key, as the JSON it is stored as: for a list of keys of different types that are
    /// only read and answered as they are.
    pub const fn as_json(self) -> Setting<Value> {
        Setting::new(self.name)
    }
}

impl<T> Clone for Setting<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Setting<T> {}

impl<T> std::fmt::Debug for Setting<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl<T> PartialEq for Setting<T> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl<T> Eq for Setting<T> {}

/// What a group of keys holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The user's settings: checked when set, and saved.
    Saved,
    /// The state of this run: checked when set, never saved.
    Live,
    /// Filled in by the core for the run; a request never sets it.
    Fixed,
}

fn stored<T: SettingValue>(values: &Map<String, Value>, setting: Setting<T>) -> T {
    T::from_stored(values.get(setting.name).unwrap_or(&Value::Null))
}

impl Config {
    /// Capture only the graph settings, under one lock. Never copy credentials or devices.
    pub(crate) fn delivery_settings(&self) -> (RouteSwitches, String, YourLanguages, TargetLanguages, TabEngines) {
        let state = self.state.lock().unwrap();
        let values = &state.values;
        (stored(values, keys::ROUTE_SWITCHES), stored(values, keys::SELECTED_TAB_NO),
         stored(values, keys::SELECTED_YOUR_LANGUAGES), stored(values, keys::SELECTED_TARGET_LANGUAGES),
         stored(values, keys::SELECTED_TRANSLATION_ENGINES))
    }

    /// The value of `setting` now.
    pub fn read<T: SettingValue>(&self, setting: Setting<T>) -> T {
        stored(&self.state.lock().unwrap().values, setting)
    }

    /// The value of `setting` as it is stored: the JSON an answer to the UI carries.
    pub fn read_json<T>(&self, setting: Setting<T>) -> Value {
        self.get(setting.name)
    }

    /// Sets `setting` through its check and schedules the save ([`Config::set`]). Returns the
    /// value as stored.
    pub fn write<T: SettingValue>(&self, setting: Setting<T>, value: T) -> Result<T, Invalid> {
        self.set(setting.name, value.to_stored()).map(|stored| T::from_stored(&stored))
    }

    /// Sets `setting` to a value as the UI sent it, through the key's check: the check decides what
    /// it keeps of it (a number stays whole or not, as it came). Returns the value as stored.
    pub fn write_json<T>(&self, setting: Setting<T>, value: Value) -> Result<Value, Invalid> {
        self.set(setting.name, value)
    }

    /// [`Config::write_json`] of what `change` makes of the saved value, read as the new one is
    /// written ([`Config::set_from`]). Returns the value as stored.
    pub fn write_json_from<T>(&self, setting: Setting<T>, change: impl FnOnce(&Value) -> Value) -> Result<Value, Invalid> {
        self.set_from(setting.name, change)
    }

    /// [`Config::write_json_from`] where `change` may leave the saved value as it is (`None`), which
    /// stores nothing and gives `Ok(None)` ([`Config::set_when`]).
    pub fn write_json_when<T>(&self, setting: Setting<T>, change: impl FnOnce(&Value) -> Option<Value>) -> Result<Option<Value>, Invalid> {
        self.set_when(setting.name, change)
    }

    /// Stores a value the core worked out itself, without the check ([`Config::put`]).
    pub fn store_computed<T: SettingValue>(&self, setting: Setting<T>, value: T) {
        self.put(setting.name, value.to_stored());
    }

    /// [`Config::store_computed`] with the value as JSON: a list or an object the core built.
    pub fn store_json<T>(&self, setting: Setting<T>, value: Value) {
        self.put(setting.name, value);
    }
}

/// Declares the groups: each group's struct and its reader on [`Config`], and every key's handle
/// in [`keys`].
macro_rules! groups {
    ($(
        $(#[$doc:meta])*
        $kind:ident $name:ident, fn $reader:ident {
            $( $(#[$field_doc:meta])* $field:ident: $ty:ty = $key:ident, )+
        }
    )+) => {
        /// Every key of the settings, with the type of its value.
        pub mod keys {
            use super::{
                AuthKeys, AvatarParameters, ComputeDevice, DirectSettings, ExperimentalFeatures, MessageFormat, ProxyOptions,
                RealtimeAsrSettings, RouteSwitches, Setting, SpeechServerSettings, TabEngines, TargetLanguages, TranscriptionKeys,
                VoiceSettings, YourLanguages,
            };
            use serde_json::Value;
            $( $( $(#[$field_doc])* pub const $key: Setting<$ty> = Setting::new(stringify!($key)); )+ )+
        }

        $(
            $(#[$doc])*
            #[derive(Clone, Debug, PartialEq)]
            pub struct $name {
                $( $(#[$field_doc])* pub $field: $ty, )+
            }

            impl $name {
                /// What these keys hold.
                pub const KIND: Kind = Kind::$kind;
                /// The keys, in the order of the fields.
                pub const KEYS: &'static [&'static str] = &[$(stringify!($key)),+];

                fn from_values(values: &Map<String, Value>) -> Self {
                    Self { $( $field: stored(values, keys::$key), )+ }
                }
            }

            impl Config {
                $(#[$doc])*
                pub fn $reader(&self) -> $name {
                    $name::from_values(&self.state.lock().unwrap().values)
                }
            }
        )+

        /// Every group's keys and kind.
        pub const GROUPS: &[(&str, Kind, &[&str])] = &[$((stringify!($name), Kind::$kind, $name::KEYS)),+];

        /// Whether each key's default is of its handle's type, by key.
        #[cfg(test)]
        fn default_types(defaults: &Map<String, Value>) -> Vec<(&'static str, bool)> {
            vec![$( $( (stringify!($key), defaults.get(stringify!($key)).is_some_and(<$ty as SettingValue>::holds)), )+ )+]
        }
    };
}

groups! {
    /// How the windows look and where they are.
    Saved AppearanceConfig, fn appearance {
        /// The main window stays above the others.
        foreground: bool = ENABLE_FOREGROUND,
        sidebar_compact_mode: bool = MAIN_WINDOW_SIDEBAR_COMPACT_MODE,
        /// In percent.
        transparency: i64 = TRANSPARENCY,
        /// In percent.
        ui_scaling: i64 = UI_SCALING,
        /// In percent.
        textbox_ui_scaling: i64 = TEXTBOX_UI_SCALING,
        message_box_ratio: f64 = MESSAGE_BOX_RATIO,
        /// One of `SEND_MESSAGE_BUTTON_TYPE_LIST`.
        send_message_button_type: String = SEND_MESSAGE_BUTTON_TYPE,
        show_resend_button: bool = SHOW_RESEND_BUTTON,
        font_family: String = FONT_FAMILY,
        /// One of `SELECTABLE_UI_LANGUAGE_LIST`.
        ui_language: String = UI_LANGUAGE,
        /// `x_pos`, `y_pos`, `width` and `height`.
        main_window_geometry: Value = MAIN_WINDOW_GEOMETRY,
        /// `x_pos`, `y_pos`, `width` and `height` (#1236).
        settings_window_geometry: Value = SETTINGS_WINDOW_GEOMETRY,
        /// What the settings menu and the main switches show (#554): what the app is used for.
        usage_presets: Vec<String> = USAGE_PRESETS,
        /// Where the app is used: `vr`, `desktop` or `both` (#1569).
        usage_environment: String = USAGE_ENVIRONMENT,
        /// `grid` or `list`.
        catalog_layout: String = CATALOG_LAYOUT,
        /// `preset` and the `custom` colors (#965).
        theme: Value = THEME,
        /// The screen edge the tray companion's hexagram hides at.
        tray_companion_edge: String = TRAY_COMPANION_EDGE,
        /// The monitor it shows on; empty for the primary one.
        tray_companion_monitor: String = TRAY_COMPANION_MONITOR,
        tray_companion_wheel_hint_shown: bool = TRAY_COMPANION_WHEEL_HINT_SHOWN,
        /// `start`, `center` or `end` along the hexagram's edge (#1502).
        tray_companion_position: String = TRAY_COMPANION_POSITION,
        /// How far the hexagram was turned, in points of 60° (0 to 5, #1502).
        tray_companion_rotation: i64 = TRAY_COMPANION_ROTATION,
        /// The tray companion's hexagram at a screen edge (#355).
        tray_companion_hexagram: bool = TRAY_COMPANION_HEXAGRAM,
    }

    /// The hotkeys, and the saved phrases they send.
    Saved HotkeyConfig, fn hotkeys {
        /// Each action's key combination, or `null`.
        hotkeys: Value = HOTKEYS,
        /// CPUI has offered its default once, even if another action already had the keys.
        quick_chat_hotkey_migrated: bool = QUICK_CHAT_HOTKEY_MIGRATED,
        /// `{slot: {"text": phrase}}` for the eight slots (#445).
        saved_phrases: Value = SAVED_PHRASES,
    }

    /// The experimental features the user turned on, and the avatar link's own settings (#382).
    Saved ExperimentalConfig, fn experimental {
        /// `{feature id: on}` for every feature of `EXPERIMENTAL_FEATURE_IDS`.
        features: ExperimentalFeatures = EXPERIMENTAL_FEATURES,
        /// The avatar link's parts and the avatar's parameter names (#382).
        avatar_parameters: AvatarParameters = AVATAR_PARAMETERS,
    }

    /// The microphone and the speaker: which devices, and how loud speech must be.
    Saved AudioConfig, fn audio {
        mic_threshold: i64 = MIC_THRESHOLD,
        mic_automatic_threshold: bool = MIC_AUTOMATIC_THRESHOLD,
        speaker_threshold: i64 = SPEAKER_THRESHOLD,
        speaker_automatic_threshold: bool = SPEAKER_AUTOMATIC_THRESHOLD,
        auto_mic_select: bool = AUTO_MIC_SELECT,
        auto_speaker_select: bool = AUTO_SPEAKER_SELECT,
        mic_host: String = SELECTED_MIC_HOST,
        mic_device: String = SELECTED_MIC_DEVICE,
        mic_device_id: String = SELECTED_MIC_DEVICE_ID,
        speaker_device: String = SELECTED_SPEAKER_DEVICE,
        speaker_device_id: String = SELECTED_SPEAKER_DEVICE_ID,
    }

    /// Speech recognition of the microphone and the speaker.
    Saved TranscriptionConfig, fn transcription {
        /// In seconds.
        mic_record_timeout: i64 = MIC_RECORD_TIMEOUT,
        /// In seconds.
        mic_phrase_timeout: i64 = MIC_PHRASE_TIMEOUT,
        mic_max_phrases: i64 = MIC_MAX_PHRASES,
        mic_avg_logprob: f64 = MIC_AVG_LOGPROB,
        mic_no_speech_prob: f64 = MIC_NO_SPEECH_PROB,
        /// In seconds.
        speaker_record_timeout: i64 = SPEAKER_RECORD_TIMEOUT,
        /// In seconds.
        speaker_phrase_timeout: i64 = SPEAKER_PHRASE_TIMEOUT,
        speaker_max_phrases: i64 = SPEAKER_MAX_PHRASES,
        speaker_avg_logprob: f64 = SPEAKER_AVG_LOGPROB,
        speaker_no_speech_prob: f64 = SPEAKER_NO_SPEECH_PROB,
        mic_enable_vad: bool = MIC_ENABLE_VAD,
        speaker_enable_vad: bool = SPEAKER_ENABLE_VAD,
        /// Words a recognized microphone line must not contain.
        mic_word_filter: Vec<String> = MIC_WORD_FILTER,
        /// A recognized microphone line waits in the message box instead of being sent (#1622).
        mic_confirm_before_send: bool = MIC_CONFIRM_BEFORE_SEND,
        /// One of `SELECTABLE_TRANSCRIPTION_ENGINE_LIST`, or none chosen.
        engine: Option<String> = SELECTED_TRANSCRIPTION_ENGINE,
        /// The recognition services' keys, by service.
        auth_keys: TranscriptionKeys = TRANSCRIPTION_AUTH_KEYS,
        custom_url: String = TRANSCRIPTION_CUSTOM_URL,
        groq_whisper_model: Option<String> = SELECTED_GROQ_WHISPER_MODEL,
        openai_whisper_model: Option<String> = SELECTED_OPENAI_WHISPER_MODEL,
        custom_whisper_model: Option<String> = SELECTED_CUSTOM_WHISPER_MODEL,
        deepgram_model: Option<String> = SELECTED_DEEPGRAM_MODEL,
        /// Realtime recognition: the server, the model, the dictionary, the timing and the inputs.
        realtime: RealtimeAsrSettings = REALTIME_ASR_SETTINGS,
        /// Written for 0.5 and earlier (`LOCAL_ASR_MIGRATION_LATEST`).
        local_asr_migration: i64 = LOCAL_ASR_MIGRATION,
    }

    /// Translation: the languages of each tab, the engines and their keys and models.
    Saved TranslationConfig, fn translation {
        /// One of `SELECTABLE_TAB_NO_LIST`.
        tab: String = SELECTED_TAB_NO,
        /// The engine of each tab.
        engines: TabEngines = SELECTED_TRANSLATION_ENGINES,
        /// The user's languages of each tab.
        your_languages: YourLanguages = SELECTED_YOUR_LANGUAGES,
        /// The target languages of each tab.
        target_languages: TargetLanguages = SELECTED_TARGET_LANGUAGES,
        /// The translation services' keys, by service.
        auth_keys: AuthKeys = AUTH_KEYS,
        lmstudio_url: String = LMSTUDIO_URL,
        ollama_url: String = OLLAMA_URL,
        papago_client_id: String = PAPAGO_CLIENT_ID,
        openai_compatible_url: String = OPENAI_COMPATIBLE_URL,
        /// One of `SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST`.
        weight_type: String = CTRANSLATE2_WEIGHT_TYPE,
        license_notice_shown: bool = CTRANSLATE2_LICENSE_NOTICE_SHOWN,
        plamo_model: Option<String> = SELECTED_PLAMO_MODEL,
        gemini_model: Option<String> = SELECTED_GEMINI_MODEL,
        openai_model: Option<String> = SELECTED_OPENAI_MODEL,
        groq_model: Option<String> = SELECTED_GROQ_MODEL,
        openrouter_model: Option<String> = SELECTED_OPENROUTER_MODEL,
        lmstudio_model: Option<String> = SELECTED_LMSTUDIO_MODEL,
        openai_compatible_model: Option<String> = SELECTED_OPENAI_COMPATIBLE_MODEL,
        ollama_model: Option<String> = SELECTED_OLLAMA_MODEL,
        /// A decimal from 0 to 2 as text, or empty for the provider's own (#392).
        llm_temperature: String = LLM_TRANSLATION_TEMPERATURE,
        /// Added to the system prompt; empty adds none (#392).
        llm_instructions: String = LLM_TRANSLATION_INSTRUCTIONS,
        compute_type: String = SELECTED_TRANSLATION_COMPUTE_TYPE,
        /// One of `SELECTABLE_COMPUTE_DEVICE_LIST`.
        compute_device: ComputeDevice = SELECTED_TRANSLATION_COMPUTE_DEVICE,
    }

    /// What is done with a message: its form, where it goes and the log of them.
    Saved MessageConfig, fn messages {
        convert_to_romaji: bool = CONVERT_MESSAGE_TO_ROMAJI,
        convert_to_hiragana: bool = CONVERT_MESSAGE_TO_HIRAGANA,
        /// How a message sent and its translations are joined.
        send_format: MessageFormat = SEND_MESSAGE_FORMAT_PARTS,
        /// How a message received and its translations are joined.
        received_format: MessageFormat = RECEIVED_MESSAGE_FORMAT_PARTS,
        auto_clear_message_box: bool = AUTO_CLEAR_MESSAGE_BOX,
        send_only_translated: bool = SEND_ONLY_TRANSLATED_MESSAGES,
        send_to_vrc: bool = SEND_MESSAGE_TO_VRC,
        send_received_to_vrc: bool = SEND_RECEIVED_MESSAGE_TO_VRC,
        /// The VR panel's route switches (#1077): which outputs take their input, and whether with
        /// the translation.
        routes: RouteSwitches = ROUTE_SWITCHES,
        /// The conversation log.
        logger: bool = LOGGER_FEATURE,
        /// Where the conversation log goes; none for the default folder.
        log_directory: Option<String> = CONVERSATION_LOG_DIRECTORY,
        clipboard: bool = ENABLE_CLIPBOARD,
    }

    /// Chat reading (OCR).
    Saved OcrConfig, fn ocr {
        /// One of `SELECTABLE_OCR_SOURCE_LANGUAGE_LIST`.
        source_language: String = OCR_SOURCE_LANGUAGE,
        window_title: String = OCR_WINDOW_TITLE,
        poll_interval_ms: i64 = OCR_POLL_INTERVAL_MS,
        min_confidence: f64 = OCR_MIN_CONFIDENCE,
        bubble_min_text_length: i64 = OCR_BUBBLE_MIN_TEXT_LENGTH,
        /// `x`, `y`, `width` and `height` as parts of the window.
        capture_region: Value = OCR_CAPTURE_REGION,
        /// The same in the headset's view.
        vr_capture_region: Value = OCR_VR_CAPTURE_REGION,
        chatbox_filter: bool = OCR_CHATBOX_FILTER,
        use_chatbox_detector: bool = OCR_USE_CHATBOX_DETECTOR,
        /// The screen cast portal's token for the window chosen last (Linux).
        portal_restore_token: String = OCR_PORTAL_RESTORE_TOKEN,
    }

    /// The captions and panels on the desktop and in VR.
    Saved OverlayConfig, fn overlay {
        small_log: bool = OVERLAY_SMALL_LOG,
        small_log_settings: Value = OVERLAY_SMALL_LOG_SETTINGS,
        large_log: bool = OVERLAY_LARGE_LOG,
        large_log_settings: Value = OVERLAY_LARGE_LOG_SETTINGS,
        desktop: bool = OVERLAY_DESKTOP,
        desktop_settings: Value = OVERLAY_DESKTOP_SETTINGS,
        desktop_placement: Value = OVERLAY_DESKTOP_PLACEMENT,
        io_flow: Value = IO_FLOW_OVERLAY_SETTINGS,
        vr_panel: bool = OVERLAY_VR_PANEL,
        vr_panel_settings: Value = OVERLAY_VR_PANEL_SETTINGS,
        vr_panel_locked: bool = OVERLAY_VR_PANEL_LOCKED,
        vr_panel_font_size: i64 = OVERLAY_VR_PANEL_FONT_SIZE,
        vr_launcher_settings: Value = OVERLAY_VR_LAUNCHER_SETTINGS,
        vr_launcher_auto_hide: bool = OVERLAY_VR_LAUNCHER_AUTO_HIDE,
        vr_tooltip: bool = OVERLAY_VR_TOOLTIP,
        /// The subtitles' font family; empty for automatic.
        font_family: String = OVERLAY_FONT_FAMILY,
        show_only_translated: bool = OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES,
    }

    /// Speech, the direct voice and the voice conversion.
    Saved VoiceConfig, fn voice {
        /// Text to speech: the engines, the voices and the servers.
        speech: VoiceSettings = VOICE_SETTINGS,
        /// The direct voice and its RVC model.
        direct: DirectSettings = DIRECT_VOICE_SETTINGS,
        /// The block an RVC conversion cuts the microphone into, in ms; 0 for the worker's
        /// choice (#531).
        rvc_block_ms: i64 = RVC_BLOCK_MS,
        /// The volume of the speech the TTS output plays, in percent (#1835).
        tts_output_volume: i64 = TTS_OUTPUT_VOLUME,
        /// The volume of the voice the conversion plays, in percent (#1835).
        rvc_output_volume: i64 = RVC_OUTPUT_VOLUME,
    }

    /// The bundled speech.cpp servers.
    Saved SpeechServerConfig, fn speech_servers {
        /// Each role's profile: its models and options.
        settings: SpeechServerSettings = SPEECH_SERVER_SETTINGS,
        /// The launch starts them before any switch (#1154).
        start_at_launch: bool = START_SPEECH_SERVERS_AT_LAUNCH,
    }

    /// What the app sends to and hears from other programs: OSC, the WebSocket server and the OBS
    /// browser source.
    Saved AdapterConfig, fn adapters {
        osc_ip_address: String = OSC_IP_ADDRESS,
        osc_port: i64 = OSC_PORT,
        /// OSCQuery: VRChat's parameters, the mDNS advertisement and the discovery (#559).
        osc_query: bool = OSC_QUERY,
        /// Whether the app looks for VRChat on this PC when the UI asks (#1662).
        vrchat_presence_check: bool = VRCHAT_PRESENCE_CHECK,
        vrc_mic_mute_sync: bool = VRC_MIC_MUTE_SYNC,
        notification_vrc_sfx: bool = NOTIFICATION_VRC_SFX,
        websocket_server: bool = WEBSOCKET_SERVER,
        websocket_speaker_names: bool = WEBSOCKET_SPEAKER_NAMES,
        websocket_host: String = WEBSOCKET_HOST,
        websocket_port: i64 = WEBSOCKET_PORT,
        websocket_auth_token: String = WEBSOCKET_AUTH_TOKEN,
        websocket_tls_cert_file: String = WEBSOCKET_TLS_CERT_FILE,
        websocket_tls_key_file: String = WEBSOCKET_TLS_KEY_FILE,
        obs_browser_source: bool = OBS_BROWSER_SOURCE,
        obs_port: i64 = OBS_BROWSER_SOURCE_PORT,
        obs_max_messages: i64 = OBS_BROWSER_SOURCE_MAX_MESSAGES,
        obs_display_duration: i64 = OBS_BROWSER_SOURCE_DISPLAY_DURATION,
        obs_fadeout_duration: i64 = OBS_BROWSER_SOURCE_FADEOUT_DURATION,
        obs_font_size: i64 = OBS_BROWSER_SOURCE_FONT_SIZE,
        obs_font_color: String = OBS_BROWSER_SOURCE_FONT_COLOR,
        obs_font_outline_thickness: i64 = OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS,
        obs_font_outline_color: String = OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR,
    }

    /// The Talk AI conversation.
    Saved TalkAiConfig, fn talk_ai {
        /// `openai`, `vllm_omni` or `gemini` (#1504).
        provider: String = TALK_AI_PROVIDER,
        local_url: String = TALK_AI_LOCAL_URL,
        /// The user's own server takes pictures of the screen: its model takes images.
        local_vision: bool = TALK_AI_LOCAL_VISION,
        /// Gemini Live's model; empty until the user gives one.
        gemini_model: String = TALK_AI_GEMINI_MODEL,
        /// The answer's voice by the service's name for it; empty for the service's own.
        voice: String = TALK_AI_VOICE,
        /// Short instructions for the AI; empty for none.
        instructions: String = TALK_AI_INSTRUCTIONS,
        screen_interval_ms: i64 = TALK_AI_SCREEN_INTERVAL_MS,
        screen_long_edge: i64 = TALK_AI_SCREEN_LONG_EDGE,
        /// `auto`, `low` or `high`.
        screen_detail: String = TALK_AI_SCREEN_DETAIL,
        /// Proxy conversation's call names (#1563): at most five.
        proxy_names: Vec<String> = TALK_AI_PROXY_NAMES,
        /// The user's note about their situation for the proxy; empty for none.
        proxy_instructions: String = TALK_AI_PROXY_INSTRUCTIONS,
        /// `openai` or `local`.
        proxy_backend: String = TALK_AI_PROXY_BACKEND,
        /// The engine's model; empty until the user names one.
        proxy_model: String = TALK_AI_PROXY_MODEL,
        /// An OpenAI-compatible server on this PC or the LAN.
        proxy_local_url: String = TALK_AI_PROXY_LOCAL_URL,
        /// The return after a step-in, the budget, the unattended limit, the quiet greeting, the
        /// chatbox.
        proxy_options: ProxyOptions = TALK_AI_PROXY_OPTIONS,
        /// The version of the first-run notice the user acknowledged.
        proxy_notice_ack: i64 = TALK_AI_PROXY_NOTICE_ACK,
        /// The AI's avatar shows on the screen during a conversation (#977).
        avatar_overlay: bool = TALK_AI_AVATAR_OVERLAY,
        /// The user's VRM file; empty for none yet.
        avatar_model: String = TALK_AI_AVATAR_MODEL,
        /// `bottom_right` or `bottom_left`.
        avatar_corner: String = TALK_AI_AVATAR_CORNER,
        /// The avatar's height, in percent of the screen's work area.
        avatar_size: i64 = TALK_AI_AVATAR_SIZE,
    }

    /// The app itself: updates, usage events, model downloads and the notices still to show.
    Saved AppConfig, fn app {
        check_software_updates: bool = CHECK_SOFTWARE_UPDATES,
        /// One of `SELECTABLE_RELEASE_CHANNEL_LIST`.
        release_channel: String = SELECTED_RELEASE_CHANNEL,
        /// The user chose the channel; until then it follows the running version (#466).
        release_channel_chosen: bool = RELEASE_CHANNEL_CHOSEN,
        telemetry: bool = ENABLE_TELEMETRY,
        /// The version of the usage notice the user answered.
        telemetry_notice: i64 = TELEMETRY_NOTICE,
        auto_download_models: bool = AUTO_DOWNLOAD_MODELS,
        /// A main switch whose predicted memory passes the budget line cannot be turned on
        /// (#1971). On by default.
        safe_mode: bool = SAFE_MODE,
        /// What the budget line leaves from each memory's size, in GiB (#1925).
        resource_budget_deduction_gib: i64 = RESOURCE_BUDGET_DEDUCTION_GIB,
        /// The consents to the downloads of the models of earlier versions, by model.
        legacy_model_download_consents: Value = LEGACY_MODEL_DOWNLOAD_CONSENTS,
        virtual_mic_notice_pending: bool = VIRTUAL_MIC_NOTICE_PENDING,
        /// The Linux virtual microphone took its ASTAROT name (ADR-014, 2.8).
        managed_route_rename_notice_pending: bool = MANAGED_ROUTE_RENAME_NOTICE_PENDING,
        first_run_setup_pending: bool = FIRST_RUN_SETUP_PENDING,
        /// The first-run setup still opens by itself once: a new install, until it has (#1572).
        first_run_setup_auto_open: bool = FIRST_RUN_SETUP_AUTO_OPEN,
    }

    /// The main switches of this run: they start off at every launch.
    Live LiveSwitches, fn switches {
        translation: bool = ENABLE_TRANSLATION,
        transcription_send: bool = ENABLE_TRANSCRIPTION_SEND,
        transcription_receive: bool = ENABLE_TRANSCRIPTION_RECEIVE,
        ocr_capture: bool = ENABLE_OCR_CAPTURE,
        check_energy_send: bool = ENABLE_CHECK_ENERGY_SEND,
        check_energy_receive: bool = ENABLE_CHECK_ENERGY_RECEIVE,
    }

    /// What the engines and services offer in this run: the models they list, and which engines
    /// are usable.
    Live OfferedChoices, fn offered {
        /// Which built-in weights are downloaded.
        weight_types: Value = SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT,
        translation_engines: Value = SELECTABLE_TRANSLATION_ENGINE_STATUS,
        transcription_engines: Value = SELECTABLE_TRANSCRIPTION_ENGINE_STATUS,
        plamo_models: Vec<Value> = SELECTABLE_PLAMO_MODEL_LIST,
        gemini_models: Vec<Value> = SELECTABLE_GEMINI_MODEL_LIST,
        openai_models: Vec<Value> = SELECTABLE_OPENAI_MODEL_LIST,
        groq_models: Vec<Value> = SELECTABLE_GROQ_MODEL_LIST,
        openrouter_models: Vec<Value> = SELECTABLE_OPENROUTER_MODEL_LIST,
        lmstudio_models: Vec<Value> = SELECTABLE_LMSTUDIO_MODEL_LIST,
        openai_compatible_models: Vec<Value> = SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST,
        ollama_models: Vec<Value> = SELECTABLE_OLLAMA_MODEL_LIST,
        groq_whisper_models: Vec<Value> = SELECTABLE_GROQ_WHISPER_MODEL_LIST,
        openai_whisper_models: Vec<Value> = SELECTABLE_OPENAI_WHISPER_MODEL_LIST,
        custom_whisper_models: Vec<Value> = SELECTABLE_CUSTOM_WHISPER_MODEL_LIST,
        deepgram_models: Vec<Value> = SELECTABLE_DEEPGRAM_MODEL_LIST,
        /// The languages of each Deepgram model.
        deepgram_model_languages: Value = DEEPGRAM_MODEL_LANGUAGES,
    }

    /// What the core fills in for the run.
    Fixed FixedValues, fn fixed {
        version: String = VERSION,
        path_local: String = PATH_LOCAL,
        path_data: String = PATH_DATA,
        path_config: String = PATH_CONFIG,
        path_logs: String = PATH_LOGS,
        github_url: String = GITHUB_URL,
        github_releases_list_url: String = GITHUB_RELEASES_LIST_URL,
        min_supported_version: String = MIN_SUPPORTED_VERSION,
        release_channels: Vec<String> = SELECTABLE_RELEASE_CHANNEL_LIST,
        max_mic_threshold: i64 = MAX_MIC_THRESHOLD,
        max_speaker_threshold: i64 = MAX_SPEAKER_THRESHOLD,
        /// In seconds.
        watchdog_timeout: i64 = WATCHDOG_TIMEOUT,
        /// In seconds.
        watchdog_interval: i64 = WATCHDOG_INTERVAL,
        tabs: Vec<String> = SELECTABLE_TAB_NO_LIST,
        target_language_slots: Vec<String> = SELECTED_TAB_TARGET_LANGUAGES_NO_LIST,
        weight_types: Vec<String> = SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_LIST,
        translation_engines: Vec<String> = SELECTABLE_TRANSLATION_ENGINE_LIST,
        transcription_engines: Vec<String> = SELECTABLE_TRANSCRIPTION_ENGINE_LIST,
        ui_languages: Vec<String> = SELECTABLE_UI_LANGUAGE_LIST,
        ocr_source_languages: Vec<String> = SELECTABLE_OCR_SOURCE_LANGUAGE_LIST,
        /// `cuda` or `cpu`.
        compute_mode: String = COMPUTE_MODE,
        compute_devices: Vec<Value> = SELECTABLE_COMPUTE_DEVICE_LIST,
        send_message_button_types: Vec<String> = SEND_MESSAGE_BUTTON_TYPE_LIST,
        tray_companion_edges: Vec<String> = TRAY_COMPANION_EDGE_LIST,
        /// Where along its edge the hexagram can be (#1502).
        tray_companion_positions: Vec<String> = TRAY_COMPANION_POSITION_LIST,
    }
}

impl ExperimentalConfig {
    /// Whether the user turned the feature `id` on.
    pub fn is_on(&self, id: &str) -> bool {
        self.features.is_on(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Environment, LanguageChoice, Platform, schema};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn environment() -> Environment {
        Environment {
            version: "0.0.0".into(),
            state_dir: std::env::temp_dir(),
            app_dir: std::env::temp_dir(),
            data_dir: std::env::temp_dir(),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("token".into()),
        }
    }

    #[test]
    fn every_key_is_in_one_group_of_the_kind_its_schema_entry_says() {
        let mut grouped: BTreeMap<&str, (&str, Kind)> = BTreeMap::new();
        for (group, kind, keys) in GROUPS {
            for key in *keys {
                assert!(grouped.insert(key, (group, *kind)).is_none(), "{key} is in two groups");
            }
        }
        let schema = schema::keys();
        for key in &schema {
            let Some((group, kind)) = grouped.remove(key.name) else { panic!("{} is in no group", key.name) };
            let expected = if key.readonly {
                Kind::Fixed
            } else if key.serialize {
                Kind::Saved
            } else {
                Kind::Live
            };
            assert_eq!(kind, expected, "{} is in {group}", key.name);
        }
        assert!(grouped.is_empty(), "not in the schema: {:?}", grouped.keys().collect::<Vec<_>>());
    }

    #[test]
    fn every_default_is_of_its_handles_type() {
        let defaults = schema::defaults(&environment());
        let wrong: Vec<&str> = default_types(&defaults).into_iter().filter(|(_, ok)| !ok).map(|(key, _)| key).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn a_handle_reads_and_writes_through_the_keys_check() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment();
        env.state_dir = dir.path().to_path_buf();
        env.app_dir = dir.path().to_path_buf();
        env.data_dir = dir.path().to_path_buf();
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        assert_eq!(config.read(keys::OCR_POLL_INTERVAL_MS), 750);
        assert_eq!(config.write(keys::OCR_POLL_INTERVAL_MS, 500), Ok(500));
        assert_eq!(config.get("OCR_POLL_INTERVAL_MS"), json!(500));
        // The check refuses, and the value stays.
        assert!(config.write(keys::OCR_POLL_INTERVAL_MS, 50).is_err());
        assert_eq!(config.read(keys::OCR_POLL_INTERVAL_MS), 500);
        assert_eq!(config.read(keys::SELECTED_TRANSCRIPTION_ENGINE), None);
        assert_eq!(config.read(keys::UI_LANGUAGE), "en");
        // A number as the UI sent it stays whole.
        assert_eq!(config.write_json(keys::MESSAGE_BOX_RATIO, json!(12)), Ok(json!(12)));
        assert_eq!(config.read(keys::MESSAGE_BOX_RATIO), 12.0);
        assert_eq!(config.read_json(keys::MESSAGE_BOX_RATIO), json!(12));
        // A group reads every key at once.
        let ocr = config.ocr();
        assert_eq!((ocr.poll_interval_ms, ocr.window_title.as_str(), ocr.chatbox_filter), (500, "VRChat", true));
        assert!(!config.switches().translation);
        assert!(!config.experimental().is_on("saved_phrases"));
        assert_eq!(config.fixed().version, "0.0.0");
        config.close();
    }

    #[test]
    fn a_value_of_another_type_reads_as_the_untyped_readers_gave_it() {
        assert!(!bool::from_stored(&json!("true")));
        assert_eq!(String::from_stored(&json!(1)), "");
        assert_eq!(i64::from_stored(&Value::Null), 0);
        assert_eq!(Option::<String>::from_stored(&json!(false)), None);
        assert_eq!(Vec::<String>::from_stored(&json!(["a", 1, "b"])), ["a", "b"]);
        assert!(Vec::<Value>::from_stored(&json!({})).is_empty());
        assert_eq!(SpeechServerSettings::from_stored(&json!({ "version": 2 })), SpeechServerSettings::default());
        assert_eq!(VoiceSettings::from_stored(&json!({ "mode": 1 })), VoiceSettings::default());
        assert_eq!(DirectSettings::from_stored(&json!("rvc")), DirectSettings::default());
        assert_eq!(TabEngines::from_stored(&json!(["DeepL_API"])), TabEngines::default());
        assert_eq!(YourLanguages::from_stored(&json!("Japanese")), YourLanguages::default());
        assert_eq!(TargetLanguages::from_stored(&json!([])), TargetLanguages::default());
        assert_eq!(AuthKeys::from_stored(&json!("key")), AuthKeys::default());
        assert_eq!(TranscriptionKeys::from_stored(&json!("key")), TranscriptionKeys::default());
        assert_eq!(ComputeDevice::from_stored(&json!("cuda")), ComputeDevice::cpu());
        assert_eq!(RealtimeAsrSettings::from_stored(&json!("bundled")), RealtimeAsrSettings::default());
    }

    #[test]
    fn an_object_with_a_type_of_its_own_holds_only_the_form_its_check_keeps() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment();
        env.state_dir = dir.path().to_path_buf();
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let stored = config.read_json(keys::SPEECH_SERVER_SETTINGS);
        assert!(SpeechServerSettings::holds(&stored));
        assert_eq!(config.read(keys::SPEECH_SERVER_SETTINGS).to_stored(), stored);
        // A part of it is checked whole, so it is not the type's form.
        assert!(!SpeechServerSettings::holds(&json!({ "version": 1 })));

        let mut settings = config.read(keys::SPEECH_SERVER_SETTINGS);
        *settings.file_mut(astarot_speech_server::Profile::Asr, "model").unwrap() = "/models/asr.gguf".into();
        let written = config.write(keys::SPEECH_SERVER_SETTINGS, settings.clone());
        assert_eq!(written, Ok(settings.clone()));
        assert_eq!(config.read_json(keys::SPEECH_SERVER_SETTINGS)["profiles"]["asr"]["model"], "/models/asr.gguf");
        assert_eq!(config.speech_servers().settings, settings);

        // The speech settings: every field, as their check keeps them.
        let stored = config.read_json(keys::VOICE_SETTINGS);
        assert!(VoiceSettings::holds(&stored));
        assert!(!VoiceSettings::holds(&json!({ "mode": "off" })));
        let mut voice = config.read(keys::VOICE_SETTINGS);
        voice.japanese_voice = "ono_anna".into();
        assert_eq!(config.write(keys::VOICE_SETTINGS, voice.clone()), Ok(voice.clone()));
        assert_eq!(config.voice().speech, voice);
        // The check is the platform's own: a value it refuses is not written.
        voice.routing = "loudly".into();
        assert!(config.write(keys::VOICE_SETTINGS, voice).is_err());
        assert_eq!(config.read(keys::VOICE_SETTINGS).routing, "external");
        config.close();
    }

    #[test]
    fn the_experimental_features_and_the_avatar_link_read_field_by_field_and_write_what_their_checks_keep() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment();
        env.state_dir = dir.path().to_path_buf();
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());

        // Only a true turns a feature on, as the readers of the JSON had it.
        let features = ExperimentalFeatures::from_stored(&json!({ "saved_phrases": true, "talk_ai_proxy": "true", "avatar_parameters": 1 }));
        assert!(features.is_on("saved_phrases") && !features.is_on("talk_ai_proxy") && !features.is_on("avatar_parameters"));
        assert!(!features.is_on("tray_companion"), "an id that is not listed");
        assert_eq!(ExperimentalFeatures::from_stored(&json!([])), ExperimentalFeatures::default());
        // The form the check keeps: every listed id, a bool each.
        assert!(ExperimentalFeatures::holds(&json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": true, "avatar_parameters": false })));
        assert!(!ExperimentalFeatures::holds(&json!({ "saved_phrases": false, "talk_ai_proxy": true })), "an id left out");
        assert!(!ExperimentalFeatures::holds(&json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": 1, "avatar_parameters": false })));
        let on = ExperimentalFeatures::from_stored(&json!({ "talk_ai_proxy": true }));
        assert_eq!(config.write(keys::EXPERIMENTAL_FEATURES, on.clone()), Ok(on.clone()));
        assert_eq!(config.read_json(keys::EXPERIMENTAL_FEATURES), json!({ "saved_phrases": false, "talk_ai_conversation": false, "talk_ai_proxy": true, "avatar_parameters": false }));
        assert!(config.experimental().is_on("talk_ai_proxy"));

        // A switch is on unless it says false; a name is the default unless one is given.
        let parameters = AvatarParameters::from_stored(&json!({ "state": false, "proxy": "off", "names": { "rvc": "", "speaking": "Talking", "toggle_tts": 3 } }));
        assert_eq!((parameters.state, parameters.controls, parameters.proxy), (false, true, true));
        assert_eq!((parameters.name("speaking"), parameters.name("rvc"), parameters.name("toggle_tts")), (Some("Talking"), None, Some("ASTAROT/Toggle/TTS")));
        assert_eq!(AvatarParameters::from_stored(&json!("on")), AvatarParameters::default());
        let stored = config.read_json(keys::AVATAR_PARAMETERS);
        assert!(AvatarParameters::holds(&stored));
        let mut without_badge = stored.clone();
        without_badge.as_object_mut().unwrap().remove("proxy");
        assert!(!AvatarParameters::holds(&without_badge), "a switch left out is a part of the value");
        let mut extra = stored.clone();
        extra["names"]["glow"] = json!("Glow");
        assert!(!AvatarParameters::holds(&extra));
        // The check keeps the type's form as it is, in the order of the parts.
        assert_eq!(config.write(keys::AVATAR_PARAMETERS, parameters.clone()), Ok(parameters.clone()));
        let written = config.read_json(keys::AVATAR_PARAMETERS);
        assert_eq!(written.to_string(), parameters.to_stored().to_string());
        assert_eq!(written["names"]["speaking"], "Talking");
        assert_eq!(config.experimental().avatar_parameters, parameters);
        config.close();
    }

    #[test]
    fn a_message_format_reads_its_texts_and_writes_the_form_its_check_keeps() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment();
        env.state_dir = dir.path().to_path_buf();
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());

        let format = config.read(keys::SEND_MESSAGE_FORMAT_PARTS);
        assert_eq!((format.separator.as_str(), format.translation.separator.as_str(), format.translation_first), ("\n", "\n", false));
        // A text that is missing reads as empty, and only a true puts the translations first.
        let part = MessageFormat::from_stored(&json!({ "message": { "prefix": ">" }, "translation_first": "yes" }));
        assert_eq!((part.message.prefix.as_str(), part.message.suffix.as_str(), part.separator.as_str()), (">", "", ""));
        assert!(!part.translation_first);
        // The check keeps a format in its own order, and that form is the type's too.
        let reordered = json!({
            "translation_first": true,
            "translation": { "suffix": "]", "separator": " / ", "prefix": "[" },
            "separator": " ",
            "message": { "suffix": "", "prefix": "" },
        });
        assert!(MessageFormat::holds(&reordered));
        assert_eq!(config.write_json(keys::RECEIVED_MESSAGE_FORMAT_PARTS, reordered.clone()).map(|kept| kept.to_string()), Ok(reordered.to_string()));
        let received = config.read(keys::RECEIVED_MESSAGE_FORMAT_PARTS);
        assert_eq!((received.translation.prefix.as_str(), received.translation_first), ("[", true));
        assert!(!MessageFormat::holds(&json!({ "message": { "prefix": "", "suffix": "" }, "separator": "\n" })), "a part of a format");
        let mut extra = reordered.clone();
        extra["emoji"] = json!(true);
        assert!(!MessageFormat::holds(&extra));
        // A format the core writes comes in the order of the default.
        let mut sent = format.clone();
        sent.translation.prefix = "(".into();
        assert_eq!(config.write(keys::SEND_MESSAGE_FORMAT_PARTS, sent.clone()), Ok(sent.clone()));
        assert_eq!(config.read_json(keys::SEND_MESSAGE_FORMAT_PARTS).to_string(), sent.to_stored().to_string());
        assert_eq!(config.messages().send_format, sent);
        config.close();
    }

    #[test]
    fn the_proxy_conversations_names_and_options_read_and_write_through_their_checks() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment();
        env.state_dir = dir.path().to_path_buf();
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());

        assert!(config.read(keys::TALK_AI_PROXY_NAMES).is_empty());
        let names = vec!["みお".to_string(), "Mio".to_string()];
        assert_eq!(config.write(keys::TALK_AI_PROXY_NAMES, names.clone()), Ok(names.clone()));
        assert_eq!(config.read_json(keys::TALK_AI_PROXY_NAMES), json!(["みお", "Mio"]));
        // Six names are more than the check takes, and the names stay.
        assert!(config.write(keys::TALK_AI_PROXY_NAMES, ["a", "b", "c", "d", "e", "f"].map(String::from).to_vec()).is_err());
        assert_eq!(config.talk_ai().proxy_names, names);

        let mut options = config.read(keys::TALK_AI_PROXY_OPTIONS);
        assert_eq!((options.resume_seconds, options.chatbox), (20, false));
        options.chatbox = true;
        options.resume_seconds = 45;
        assert_eq!(config.write(keys::TALK_AI_PROXY_OPTIONS, options), Ok(options));
        assert_eq!(config.read_json(keys::TALK_AI_PROXY_OPTIONS).to_string(), options.to_stored().to_string());
        options.per_minute = 0;
        assert!(config.write(keys::TALK_AI_PROXY_OPTIONS, options).is_err(), "out of its range");
        assert_eq!(config.talk_ai().proxy_options.per_minute, 6);
        config.close();
    }

    #[test]
    fn the_direct_voice_settings_read_field_by_field_and_keep_their_numbers_as_written() {
        use crate::voice_settings::DirectMode;
        let dir = tempfile::tempdir().unwrap();
        let mut env = environment();
        env.state_dir = dir.path().to_path_buf();
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());

        let stored = config.read_json(keys::DIRECT_VOICE_SETTINGS);
        assert!(DirectSettings::holds(&stored));
        assert_eq!(config.read(keys::DIRECT_VOICE_SETTINGS), DirectSettings::default());
        assert_eq!(DirectSettings::default().to_stored().to_string(), stored.to_string());
        // A field that is missing or of another type reads as its default; only "converted"
        // converts.
        let odd = DirectSettings::from_stored(&json!({ "mode": "original", "rvc_model": 1, "rvc_pitch": "3", "rvc_threads": -1, "rvc_highpass": "no" }));
        assert_eq!(odd, DirectSettings::default());
        assert_eq!(DirectSettings::from_stored(&json!({ "mode": "converted" })).mode, DirectMode::Converted);
        assert_eq!(DirectSettings::from_stored(&json!([])), DirectSettings::default());

        // The check keeps the numbers as they were written, and so does the type.
        let written: Value = serde_json::from_str(r#"{"mode": "converted", "rvc_model": "/m/voice.pth", "rvc_pitch": -0, "rvc_index_rate": 0.50, "rvc_threads": 8}"#).unwrap();
        let kept = config.write_json(keys::DIRECT_VOICE_SETTINGS, written).unwrap();
        assert!(DirectSettings::holds(&kept));
        let direct = config.read(keys::DIRECT_VOICE_SETTINGS);
        assert_eq!((direct.mode, direct.rvc_model.as_str(), direct.rvc_threads), (DirectMode::Converted, "/m/voice.pth", 8));
        assert_eq!((direct.rvc_pitch.to_string(), direct.rvc_index_rate.to_string()), ("-0".to_owned(), "0.50".to_owned()));
        assert_eq!(direct.to_stored().to_string(), kept.to_string());
        // A part of the value, or a field it does not have, is not the form the check keeps.
        assert!(!DirectSettings::holds(&json!({ "mode": "converted" })));
        let mut extra = kept.clone();
        extra["beatrice_model"] = json!("/b.bin");
        assert!(!DirectSettings::holds(&extra));

        // Written through the type, the check keeps it as it is.
        let mut changed = direct.clone();
        changed.rvc_index = "/m/voice.index".into();
        assert_eq!(config.write(keys::DIRECT_VOICE_SETTINGS, changed.clone()), Ok(changed.clone()));
        assert_eq!(config.read_json(keys::DIRECT_VOICE_SETTINGS).to_string(), changed.to_stored().to_string());
        assert_eq!(config.voice().direct, changed);
        // A path the check refuses is not written.
        let mut refused = changed.clone();
        refused.rvc_model = "a\nb".into();
        assert!(config.write(keys::DIRECT_VOICE_SETTINGS, refused).is_err());
        assert_eq!(config.read(keys::DIRECT_VOICE_SETTINGS), changed);
        config.close();
    }

    fn opened(dir: &std::path::Path) -> Arc<Config> {
        let mut env = environment();
        env.state_dir = dir.to_path_buf();
        Config::open_with(env, crate::config::secrets::MemoryStore::new())
    }

    #[test]
    fn the_engines_read_each_tab_and_write_the_form_their_check_keeps() {
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());

        let stored = config.read_json(keys::SELECTED_TRANSLATION_ENGINES);
        assert!(TabEngines::holds(&stored));
        assert_eq!(TabEngines::default().to_stored().to_string(), stored.to_string());
        // A tab that is missing or not a name reads as the local translation; a tab that is not
        // one has no engine.
        let odd = TabEngines::from_stored(&json!({ "2": "DeepL_API", "3": 3, "4": "Gemini_API" }));
        assert_eq!((odd.engine("1"), odd.engine("2"), odd.engine("3"), odd.engine("4")), ("CTranslate2", "DeepL_API", "CTranslate2", ""));
        assert!(!TabEngines::holds(&json!({ "1": "CTranslate2" })), "a part of the tabs");
        assert!(!TabEngines::holds(&json!({ "1": "CTranslate2", "2": "CTranslate2", "3": "CTranslate2", "4": "CTranslate2" })));

        let mut engines = config.read(keys::SELECTED_TRANSLATION_ENGINES);
        engines.set("2", "DeepL_API");
        engines.set("4", "Gemini_API");
        assert_eq!(config.write(keys::SELECTED_TRANSLATION_ENGINES, engines.clone()), Ok(engines.clone()));
        assert_eq!(config.read_json(keys::SELECTED_TRANSLATION_ENGINES).to_string(), r#"{"1":"CTranslate2","2":"DeepL_API","3":"CTranslate2"}"#);
        assert_eq!(engines.iter().map(|(_, engine)| engine).collect::<Vec<_>>(), ["CTranslate2", "DeepL_API", "CTranslate2"]);
        // An engine the check does not know is not written.
        engines.set("1", "NoSuchEngine");
        assert_eq!(config.write(keys::SELECTED_TRANSLATION_ENGINES, engines).map(|kept| kept.engine("1").to_owned()), Ok("CTranslate2".to_owned()));
        assert_eq!(config.translation().engines.engine("2"), "DeepL_API");
        config.close();
    }

    #[test]
    fn a_language_slot_reads_field_by_field_and_keeps_the_order_of_its_fields() {
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());

        for stored in [config.read_json(keys::SELECTED_YOUR_LANGUAGES), config.read_json(keys::SELECTED_TARGET_LANGUAGES)] {
            assert!(YourLanguages::holds(&stored) != TargetLanguages::holds(&stored), "each holds its own slots: {stored}");
        }
        assert_eq!(YourLanguages::default().to_stored(), config.read_json(keys::SELECTED_YOUR_LANGUAGES));
        let targets = TargetLanguages::default();
        let first = targets.tab("1");
        assert_eq!(first.iter().map(|(slot, target)| (slot, target.language.as_str(), target.enable)).collect::<Vec<_>>(), [("1", "English", true), ("2", "English", false), ("3", "English", false)]);
        assert!(targets.tab("4").first().is_none(), "a tab that is not one has no slots");

        // A field that is missing or of another type reads as the slot's default; the fields that
        // are there keep their order, and the missing ones follow.
        let odd = TargetLanguages::from_stored(&json!({ "2": { "3": { "enable": "yes", "country": "France", "language": "French" }, "1": { "country": 1 } } }));
        let slot = odd.tab("2").get("3").unwrap();
        assert_eq!((slot.language.as_str(), slot.country.as_str(), slot.enable), ("French", "France", false));
        assert_eq!(odd.tab("2").to_value()["3"].to_string(), r#"{"enable":false,"country":"France","language":"French"}"#);
        assert_eq!(odd.tab("2").to_value()["1"].to_string(), r#"{"country":"United States","language":"English","enable":true}"#);
        // Two slots that hold the same are equal whatever the order of their fields, and differ
        // when any field does.
        let english = LanguageChoice::new("English", "United States", true);
        assert_eq!(*odd.tab("2").get("1").unwrap(), english);
        for other in [("German", "United States", true), ("English", "United Kingdom", true), ("English", "United States", false)] {
            assert_ne!(LanguageChoice::new(other.0, other.1, other.2), english, "{other:?}");
        }
        assert!(!TargetLanguages::holds(&json!({ "1": {} })), "a part of the tabs");
        let mut extra = config.read_json(keys::SELECTED_YOUR_LANGUAGES);
        extra["1"]["1"]["voice"] = json!("ono_anna");
        assert!(!YourLanguages::holds(&extra));

        // The check keeps a slot as it was written, and the type writes it back in that order.
        let mut written = config.read_json(keys::SELECTED_TARGET_LANGUAGES);
        written["2"]["2"] = json!({ "country": "Germany", "enable": true, "language": "German" });
        let kept = config.write_json(keys::SELECTED_TARGET_LANGUAGES, written).unwrap();
        assert!(TargetLanguages::holds(&kept));
        let mut targets = config.read(keys::SELECTED_TARGET_LANGUAGES);
        assert_eq!(targets.to_stored().to_string(), kept.to_string());
        let german = targets.tab_mut("2").unwrap().get_mut("2").unwrap();
        german.language = "French".into();
        german.country = "France".into();
        assert_eq!(config.write(keys::SELECTED_TARGET_LANGUAGES, targets.clone()), Ok(targets.clone()));
        assert_eq!(config.read_json(keys::SELECTED_TARGET_LANGUAGES)["2"]["2"].to_string(), r#"{"country":"France","enable":true,"language":"French"}"#);
        assert_eq!(config.translation().target_languages, targets);
        assert_eq!(config.read(keys::SELECTED_TARGET_LANGUAGES).tab("2").enabled().map(|(slot, _)| slot).collect::<Vec<_>>(), ["1", "2"]);
        // A language the check does not know is not written.
        let mut unknown = targets.clone();
        unknown.tab_mut("1").unwrap().first_mut().unwrap().language = "Klingon".into();
        assert_eq!(config.write(keys::SELECTED_TARGET_LANGUAGES, unknown), Ok(targets));
        config.close();
    }

    #[test]
    fn the_translation_keys_read_by_service_and_never_show_in_debug() {
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());

        let stored = config.read_json(keys::AUTH_KEYS);
        assert!(AuthKeys::holds(&stored));
        assert_eq!(AuthKeys::default().to_stored().to_string(), stored.to_string());
        let keys = AuthKeys::from_stored(&json!({ "DeepL_API": "deepl-secret", "Gemini_API": "", "OpenAI_API": 1, "Unknown_API": "x" }));
        assert_eq!((keys.get("DeepL_API"), keys.get("Gemini_API"), keys.get("OpenAI_API"), keys.get("Unknown_API")), (Some("deepl-secret"), Some(""), None, None));
        assert!(keys.has("DeepL_API") && !keys.has("Gemini_API") && !keys.has("OpenAI_API"), "an empty key is no key");
        let shown = format!("{keys:?}");
        assert!(!shown.contains("deepl-secret") && shown.contains("DeepL_API"), "{shown}");
        assert!(!AuthKeys::holds(&json!({ "DeepL_API": null })), "a part of the services");

        assert_eq!(config.update_key(keys::AUTH_KEYS, "Gemini_API", Some("gemini-secret")), Ok(()));
        assert_eq!(config.read_json(keys::AUTH_KEYS)["Gemini_API"], "gemini-secret");
        assert_eq!(config.read(keys::AUTH_KEYS).get("Gemini_API"), Some("gemini-secret"));
        assert_eq!(config.update_key(keys::AUTH_KEYS, "Gemini_API", None), Ok(()));
        assert_eq!(config.translation().auth_keys, AuthKeys::default());
        assert!(config.update_key(keys::AUTH_KEYS, "Unknown_API", Some("x")).is_err(), "a service that takes no key here");
        assert!(config.update_key(keys::AUTH_KEYS, "Deepgram", Some("x")).is_err(), "a recognition service");
        assert_eq!(config.read(keys::TRANSCRIPTION_AUTH_KEYS), TranscriptionKeys::default(), "nothing changed");
        config.close();
    }

    #[test]
    fn the_recognition_keys_read_by_service_and_never_show_in_debug() {
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());

        let stored = config.read_json(keys::TRANSCRIPTION_AUTH_KEYS);
        assert!(TranscriptionKeys::holds(&stored));
        assert_eq!(stored.to_string(), r#"{"Groq_Whisper":null,"OpenAI_Whisper":null,"Custom_Whisper":null,"Deepgram":null}"#);
        let keys = TranscriptionKeys::from_stored(&json!({ "Deepgram": "dg-secret", "Custom_Whisper": "", "Groq_Whisper": 1, "DeepL_API": "x" }));
        assert_eq!((keys.get("Deepgram"), keys.get("Custom_Whisper"), keys.get("Groq_Whisper"), keys.get("DeepL_API")), (Some("dg-secret"), Some(""), None, None));
        assert!(keys.has("Deepgram") && !keys.has("Custom_Whisper") && !keys.has("Groq_Whisper"), "an empty key is no key");
        let shown = format!("{keys:?}");
        assert_eq!(shown, r#"TranscriptionKeys { kept: ["Custom_Whisper", "Deepgram"] }"#);
        assert!(!TranscriptionKeys::holds(&json!({ "Deepgram": null })), "a part of the services");
        // The services in their order, whatever order they were read in.
        assert_eq!(keys.to_stored().to_string(), r#"{"Groq_Whisper":null,"OpenAI_Whisper":null,"Custom_Whisper":"","Deepgram":"dg-secret"}"#);

        assert_eq!(config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "OpenAI_Whisper", Some("sk-secret")), Ok(()));
        assert_eq!(config.read_json(keys::TRANSCRIPTION_AUTH_KEYS)["OpenAI_Whisper"], "sk-secret");
        assert!(config.transcription().auth_keys.has("OpenAI_Whisper"));
        assert_eq!(config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "OpenAI_Whisper", None), Ok(()));
        assert_eq!(config.read(keys::TRANSCRIPTION_AUTH_KEYS), TranscriptionKeys::default());
        assert!(config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "DeepL_API", Some("x")).is_err(), "a translation service");
        assert_eq!(config.read(keys::AUTH_KEYS), AuthKeys::default(), "nothing changed");
        config.close();
    }

    #[test]
    fn the_realtime_settings_read_field_by_field_and_write_the_form_their_check_keeps() {
        use crate::voice_settings::{RealtimeServer, normalize_realtime};
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());

        // A new install's: the bundled server, nothing chosen.
        let stored = config.read_json(keys::REALTIME_ASR_SETTINGS);
        assert!(RealtimeAsrSettings::holds(&stored));
        let settings = config.read(keys::REALTIME_ASR_SETTINGS);
        assert_eq!(settings.to_stored().to_string(), stored.to_string());
        assert!(settings.bundled());
        assert_eq!((settings.mic.language.as_str(), settings.speaker.language.as_str()), ("ja", "auto"));
        assert!(settings.mic.follow_devices && settings.mic.endpoint.is_none() && settings.vocabulary.builtin);
        // The defaults are those of a value that chose nothing, the external server among them.
        assert_eq!(RealtimeAsrSettings::default().to_stored().to_string(), normalize_realtime(&json!({})).unwrap().to_string());
        assert_eq!(RealtimeAsrSettings::default().server, RealtimeServer::External);
        // A field that is missing or of another type reads as its default.
        let odd = RealtimeAsrSettings::from_stored(&json!({
            "server": "cloud", "model": 3, "silence_duration_ms": "600", "vad_threshold": 0.333,
            "vocabulary": { "builtin": "no", "terms": ["猫丸", 1] }, "mic": { "endpoint": { "cookie": 1 }, "follow_default": "no" },
        }));
        assert_eq!((odd.server, odd.model.as_str(), odd.silence_duration_ms, odd.vad_threshold_percent), (RealtimeServer::External, "", None, None));
        assert_eq!((odd.vocabulary.builtin, odd.vocabulary.terms.as_slice()), (true, ["猫丸".to_owned()].as_slice()));
        assert_eq!((odd.mic.endpoint.as_ref(), odd.mic.follow_default), (None, true));

        // The check's form of a value with every field chosen, and the type's, are the same bytes.
        let chosen = normalize_realtime(&json!({
            "server": "external", "base_url": "http://localhost:8081/", "model": "large v3",
            "vocabulary": { "terms": ["Avatar Name=あ,い"], "removed": ["Friends+"], "builtin": false },
            "silence_duration_ms": 600, "vad_threshold": 0.3,
            "mic": { "language": "en", "follow_devices": false },
            "speaker": { "endpoint": { "cookie": "42", "serial": "18446744073709551615", "name": "alsa_output.usb", "media_class": "Audio/Sink" }, "follow_default": false },
        }))
        .unwrap();
        let kept = config.write_json(keys::REALTIME_ASR_SETTINGS, chosen.clone()).unwrap();
        assert!(RealtimeAsrSettings::holds(&kept));
        let settings = config.read(keys::REALTIME_ASR_SETTINGS);
        assert_eq!(settings.to_stored().to_string(), chosen.to_string());
        assert_eq!((settings.base_url.as_str(), settings.silence_duration_ms, settings.vad_threshold_percent), ("http://127.0.0.1:8081", Some(600), Some(30)));
        assert_eq!((settings.vocabulary.terms.as_slice(), settings.vocabulary.removed.as_slice()), (["Avatar Name=あ,い".to_owned()].as_slice(), ["Friends+".to_owned()].as_slice()));
        assert!(!settings.mic.follow_devices && settings.mic.follow_default);
        let pinned = settings.speaker.endpoint.clone().unwrap();
        assert_eq!((pinned.cookie, pinned.serial, pinned.media_class.as_str()), (42, u64::MAX, "Audio/Sink"));
        assert!(!settings.speaker.follow_devices && !settings.speaker.follow_default);
        // A part of the value, or a field it does not have, is not the form the check keeps.
        assert!(!RealtimeAsrSettings::holds(&json!({ "server": "bundled" })));
        let mut extra = kept.clone();
        extra["start_server"] = json!(true);
        assert!(!RealtimeAsrSettings::holds(&extra));

        // Written through the type, the check keeps it as it is.
        let mut changed = settings.clone();
        changed.server = RealtimeServer::Bundled;
        changed.vad_threshold_percent = Some(5);
        changed.silence_duration_ms = None;
        changed.vocabulary.removed.clear();
        changed.speaker.follow_devices = true;
        assert_eq!(config.write(keys::REALTIME_ASR_SETTINGS, changed.clone()), Ok(changed.clone()));
        let written = config.read_json(keys::REALTIME_ASR_SETTINGS);
        assert_eq!(written.to_string(), changed.to_stored().to_string());
        assert_eq!((written["vad_threshold"].to_string(), written["vocabulary"].get("removed")), ("0.05".to_owned(), None));
        assert_eq!(written["speaker"]["follow_devices"], true, "kept where it says otherwise than the pinned device");
        assert_eq!(config.transcription().realtime, changed);
        // A value the check refuses is not written.
        let mut refused = changed.clone();
        refused.silence_duration_ms = Some(50);
        assert!(config.write(keys::REALTIME_ASR_SETTINGS, refused).is_err());
        assert_eq!(config.read(keys::REALTIME_ASR_SETTINGS), changed);
        config.close();
    }

    #[test]
    fn the_compute_device_reads_the_list_s_entry_and_writes_it_as_the_list_gives_it() {
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());

        let stored = config.read_json(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE);
        assert!(ComputeDevice::holds(&stored));
        assert_eq!(config.read(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE), ComputeDevice::cpu());
        assert_eq!(Environment::cpu_device().to_string(), r#"{"device":"cpu","device_index":0,"device_name":"cpu","compute_types":["auto","float32","int8","int8_float32"]}"#);
        // A field that is missing or of another type is the CPU's.
        let odd = ComputeDevice::from_stored(&json!({ "device": "cuda", "device_index": -1, "compute_types": "float16", "restart_required": "yes" }));
        assert_eq!((odd.device.as_str(), odd.device_index, odd.device_name.as_str()), ("cuda", 0, "cpu"));
        assert_eq!((odd.compute_types, odd.restart_required), (ComputeDevice::cpu().compute_types, false));
        // The mark of a device that needs the app started again is written only when it is set.
        let waiting = json!({ "device": "cuda", "device_index": 1, "device_name": "GPU", "compute_types": ["auto"], "restart_required": true });
        let device = ComputeDevice::from_stored(&waiting);
        assert!(device.restart_required && ComputeDevice::holds(&waiting));
        assert_eq!(device.to_stored().to_string(), waiting.to_string());
        let loaded = ComputeDevice { restart_required: false, ..device };
        assert!(loaded.to_stored().get("restart_required").is_none());
        assert!(!ComputeDevice::holds(&json!({ "device": "cpu", "device_index": 0, "device_name": "cpu" })), "without its compute types");
        config.close();
    }

    #[test]
    fn a_write_from_the_saved_value_reads_the_value_as_it_is_and_goes_through_the_check() {
        let dir = tempfile::tempdir().unwrap();
        let config = opened(dir.path());
        // Another write first: the change reads it, and the slot it leaves keeps it.
        let mut targets = config.read(keys::SELECTED_TARGET_LANGUAGES);
        *targets.tab_mut("2").unwrap().first_mut().unwrap() = LanguageChoice::new("Korean", "South Korea", true);
        config.write(keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
        let stored = config.write_json_from(keys::SELECTED_TARGET_LANGUAGES, |saved| {
            let mut value = saved.clone();
            value["1"]["2"] = json!({ "language": "French", "country": "France", "enable": true });
            value
        });
        let stored = stored.expect("a value the check passes");
        assert_eq!((&stored["1"]["2"]["language"], &stored["2"]["1"]["language"]), (&json!("French"), &json!("Korean")));
        assert_eq!(config.read_json(keys::SELECTED_TARGET_LANGUAGES), stored);
        // A value the check refuses is not stored.
        assert!(config.write_json_from(keys::SELECTED_TARGET_LANGUAGES, |_| json!("French")).is_err());
        assert_eq!(config.read_json(keys::SELECTED_TARGET_LANGUAGES), stored);
        config.close();
    }
}
