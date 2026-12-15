//! The table of every code (`UiErrorCode`) and its metadata.
//!
//! One row per code: the variant, the wire string, and its family with what the family carries.
//! The macro makes the enum, [`UiErrorCode::ALL`], the metadata and the lookup by wire string from
//! the same rows, so a code cannot be added without its metadata, and two codes cannot share a
//! wire string (the lookup's `match` would have an unreachable arm, which the crate denies).
//!
//! The rows of the full error body came from the core's `errors/table.rs`, which came from
//! `src-python/errors.py` (`ERROR_METADATA`, in its order); `docs/spec/reference/error-codes.md`
//! lists them in this order (`native/core/tests/error_codes.rs`). The voice failures came from the
//! core's `reported_failure_code` (`REPORTED_FAILURES`).

use crate::metadata::{Area, Body, Category, Family, Metadata, Severity, StatusClass};

macro_rules! codes {
    ($($(#[$doc:meta])* $variant:ident = $wire:literal => $family:ident($($args:tt)*),)*) => {
        /// A stable error code: what the UI branches on and the usage events count.
        ///
        /// The wire string ([`UiErrorCode::as_str`]) is the contract; the variant's name is only
        /// the code's. [`UiErrorCode::metadata`] gives what the table says about it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum UiErrorCode {
            $($(#[$doc])* $variant,)*
        }

        impl UiErrorCode {
            /// Every code, in the order of the table.
            pub const ALL: &'static [UiErrorCode] = &[$(UiErrorCode::$variant,)*];

            /// The code with this wire string.
            pub fn from_wire(wire: &str) -> Option<UiErrorCode> {
                match wire {
                    $($wire => Some(UiErrorCode::$variant),)*
                    _ => None,
                }
            }
        }

        /// The rows, in the order of the variants: a variant's discriminant is its row.
        static METADATA: [Metadata; UiErrorCode::ALL.len()] = [$(codes!(@row $wire, $family($($args)*)),)*];
    };
    (@row $wire:literal, reply($category:ident, $severity:ident, action: $action:literal, reported: $reported:literal, $message:literal)) => {
        Metadata {
            wire: $wire,
            status_class: StatusClass::BadRequest,
            reported_to_telemetry: $reported,
            family: Family::Reply(Body {
                category: Category::$category,
                severity: Severity::$severity,
                user_action_required: $action,
                default_message: $message,
            }),
        }
    };
    (@row $wire:literal, failure($area:ident)) => {
        Metadata { wire: $wire, status_class: StatusClass::Event, reported_to_telemetry: true, family: Family::Failure(Area::$area) }
    };
    (@row $wire:literal, refusal($status:ident)) => {
        Metadata { wire: $wire, status_class: StatusClass::$status, reported_to_telemetry: false, family: Family::Refusal }
    };
    (@row $wire:literal, state()) => {
        Metadata { wire: $wire, status_class: StatusClass::Event, reported_to_telemetry: false, family: Family::State }
    };
}

impl UiErrorCode {
    /// What the table says about the code.
    pub fn metadata(self) -> &'static Metadata {
        &METADATA[self as usize]
    }

    /// The string on the wire.
    pub fn as_str(self) -> &'static str {
        self.metadata().wire
    }

    /// The fields of the full error body, for a code answered with it.
    pub fn body(self) -> Option<&'static Body> {
        match &self.metadata().family {
            Family::Reply(body) => Some(body),
            Family::Failure(_) | Family::Refusal | Family::State => None,
        }
    }

    /// The voice feature of a failure code.
    pub fn area(self) -> Option<Area> {
        match self.metadata().family {
            Family::Failure(area) => Some(area),
            Family::Reply(_) | Family::Refusal | Family::State => None,
        }
    }
}

impl std::fmt::Display for UiErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

codes! {
    // The full error body (`ErrorReply` in the core), in the order of
    // docs/spec/reference/error-codes.md: reply(category, severity, whether the user must act,
    // whether it is a usage event, default message).
    OverlayRuntimeFailed = "OVERLAY_RUNTIME_FAILED" => reply(General, Error, action: true, reported: true, "The VR overlay stopped after a rendering or capture failure. Check SteamVR and the VR window, then enable it again."),
    OverlayVrPanelUnsupported = "OVERLAY_VR_PANEL_UNSUPPORTED" => reply(General, Error, action: false, reported: true, "The VR UI is not available in this environment. Subtitle overlays are not affected."),
    SteamvrAutoLaunchUnavailable = "STEAMVR_AUTO_LAUNCH_UNAVAILABLE" => reply(General, Warning, action: true, reported: false, "Starting with SteamVR can be changed only while SteamVR is running, in the installed app."),
    SteamvrAutoLaunchFailed = "STEAMVR_AUTO_LAUNCH_FAILED" => reply(General, Error, action: false, reported: true, "SteamVR did not accept the change to starting with SteamVR. The switch shows what SteamVR holds now."),
    MessageOutputFailed = "MESSAGE_OUTPUT_FAILED" => reply(General, Warning, action: false, reported: true, "One message output failed; other outputs continued. Resending may duplicate delivery."),
    DeviceNoMic = "DEVICE_NO_MIC" => reply(Device, Error, action: true, reported: true, "No mic device detected"),
    DeviceNoSpeaker = "DEVICE_NO_SPEAKER" => reply(Device, Error, action: true, reported: true, "No speaker device detected"),
    AudioOpenError = "AUDIO_OPEN_ERROR" => reply(Device, Error, action: true, reported: true, "Audio device could not be opened"),
    AudioReadError = "AUDIO_READ_ERROR" => reply(Device, Error, action: true, reported: true, "Audio capture failed"),
    VadInferenceError = "VAD_INFERENCE_ERROR" => reply(Transcription, Error, action: true, reported: true, "Voice activity detection failed"),
    TranscriberInitError = "TRANSCRIBER_INIT_ERROR" => reply(Transcription, Error, action: true, reported: true, "Speech recognizer initialization failed"),
    AsrError = "ASR_ERROR" => reply(Transcription, Error, action: true, reported: true, "Speech recognition failed"),
    CleanupTimeout = "CLEANUP_TIMEOUT" => reply(Transcription, Error, action: true, reported: true, "Audio transcription cleanup timed out"),
    AudioTrackerStopTimeout = "AUDIO_TRACKER_STOP_TIMEOUT" => reply(Device, Warning, action: false, reported: true, "Audio endpoint tracker cleanup timed out"),
    TranslationEngineLimit = "TRANSLATION_ENGINE_LIMIT" => reply(Translation, Warning, action: false, reported: true, "Translation engine limit error"),
    TranslationVramChat = "TRANSLATION_VRAM_CHAT" => reply(Translation, Critical, action: true, reported: true, "VRAM out of memory during translation of chat"),
    TranslationVramMic = "TRANSLATION_VRAM_MIC" => reply(Translation, Critical, action: true, reported: true, "VRAM out of memory during translation of mic"),
    TranslationVramSpeaker = "TRANSLATION_VRAM_SPEAKER" => reply(Translation, Critical, action: true, reported: true, "VRAM out of memory during translation of speaker"),
    TranslationVramEnable = "TRANSLATION_VRAM_ENABLE" => reply(Translation, Critical, action: true, reported: true, "VRAM out of memory enabling translation"),
    TranslationDisabledVram = "TRANSLATION_DISABLED_VRAM" => reply(Translation, Critical, action: true, reported: true, "Translation disabled due to VRAM overflow"),
    TranslationModelMissing = "TRANSLATION_MODEL_MISSING" => reply(Translation, Error, action: true, reported: false, "The CTranslate2 model is not downloaded; translation was not enabled"),
    TranslationModelLoadFailed = "TRANSLATION_MODEL_LOAD_FAILED" => reply(Translation, Error, action: true, reported: true, "The CTranslate2 model could not be loaded; translation was not enabled"),
    TranslationLanguageUnsupported = "TRANSLATION_LANGUAGE_UNSUPPORTED" => reply(Translation, Warning, action: false, reported: true, "The selected translation model does not support a selected language; it was reset"),
    TranscriptionSendNotReady = "TRANSCRIPTION_SEND_NOT_READY" => reply(Transcription, Error, action: true, reported: true, "Realtime microphone recognition is not ready"),
    TranscriptionReceiveNotReady = "TRANSCRIPTION_RECEIVE_NOT_READY" => reply(Transcription, Error, action: true, reported: true, "Realtime speaker recognition is not ready"),
    TranscriptionEngineNotSelected = "TRANSCRIPTION_ENGINE_NOT_SELECTED" => reply(Transcription, Warning, action: true, reported: true, "Choose a speech recognition engine before enabling transcription."),
    TranscriptionEngineUnavailable = "TRANSCRIPTION_ENGINE_UNAVAILABLE" => reply(Transcription, Error, action: true, reported: true, "The selected speech recognition engine could not start. Check its settings."),
    TranscriptionApiAuthFailed = "TRANSCRIPTION_API_AUTH_FAILED" => reply(Transcription, Error, action: true, reported: true, "Transcription API rejected the configured API key"),
    TranscriptionApiRateLimited = "TRANSCRIPTION_API_RATE_LIMITED" => reply(Transcription, Warning, action: false, reported: true, "Transcription API rate limit exceeded"),
    TranscriptionApiTimeout = "TRANSCRIPTION_API_TIMEOUT" => reply(Transcription, Warning, action: false, reported: true, "Transcription API request timed out"),
    TranscriptionApiServerError = "TRANSCRIPTION_API_SERVER_ERROR" => reply(Transcription, Warning, action: false, reported: true, "Transcription API returned a server error"),
    WeightCtranslate2LicenseConsentRequired = "WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED" => reply(Weight, Warning, action: true, reported: true, "This translation model has a non-commercial license (CC-BY-NC-4.0) and must be confirmed explicitly"),
    WeightCtranslate2Retired = "WEIGHT_CTRANSLATE2_RETIRED" => reply(Weight, Warning, action: false, reported: false, "The selected translation model is no longer offered; the default model is used"),
    WeightCtranslate2NonCommercialNotice = "WEIGHT_CTRANSLATE2_NON_COMMERCIAL_NOTICE" => reply(Weight, Warning, action: false, reported: true, "The selected translation model has a non-commercial license (CC-BY-NC-4.0)"),
    UpdateSoftwareDownload = "UPDATE_SOFTWARE_DOWNLOAD" => reply(General, Error, action: true, reported: true, "Software update download error"),
    UpdateSoftwareVerify = "UPDATE_SOFTWARE_VERIFY" => reply(General, Error, action: true, reported: true, "Software update verification error"),
    ValidationMicThreshold = "VALIDATION_MIC_THRESHOLD" => reply(Validation, Warning, action: true, reported: true, "Mic energy threshold value is out of range"),
    ValidationSpeakerThreshold = "VALIDATION_SPEAKER_THRESHOLD" => reply(Validation, Warning, action: true, reported: true, "Speaker energy threshold value is out of range"),
    ValidationMicRecordTimeout = "VALIDATION_MIC_RECORD_TIMEOUT" => reply(Validation, Warning, action: true, reported: true, "Mic record timeout value is out of range"),
    ValidationMicPhraseTimeout = "VALIDATION_MIC_PHRASE_TIMEOUT" => reply(Validation, Warning, action: true, reported: true, "Mic phrase timeout value is out of range"),
    ValidationMicMaxPhrases = "VALIDATION_MIC_MAX_PHRASES" => reply(Validation, Warning, action: true, reported: true, "Mic max phrases value is out of range"),
    ValidationSpeakerRecordTimeout = "VALIDATION_SPEAKER_RECORD_TIMEOUT" => reply(Validation, Warning, action: true, reported: true, "Speaker record timeout value is out of range"),
    ValidationSpeakerPhraseTimeout = "VALIDATION_SPEAKER_PHRASE_TIMEOUT" => reply(Validation, Warning, action: true, reported: true, "Speaker phrase timeout value is out of range"),
    ValidationSpeakerMaxPhrases = "VALIDATION_SPEAKER_MAX_PHRASES" => reply(Validation, Warning, action: true, reported: true, "Speaker max phrases value is out of range"),
    ValidationInvalidIp = "VALIDATION_INVALID_IP" => reply(Validation, Warning, action: true, reported: true, "Invalid IP address"),
    ValidationCannotSetIp = "VALIDATION_CANNOT_SET_IP" => reply(Validation, Error, action: true, reported: true, "Cannot set IP address"),
    ValidationOscPortInvalid = "VALIDATION_OSC_PORT_INVALID" => reply(Validation, Warning, action: true, reported: true, "OSC port must be a number"),
    ValidationConfigValueInvalid = "VALIDATION_CONFIG_VALUE_INVALID" => reply(Validation, Warning, action: true, reported: true, "The provided value was rejected"),
    /// A write made against a value it read found another value saved (AR-07 in
    /// `docs/spec/atomicity.md`): nothing changed, and `data` is the saved value. An expected state,
    /// not reported.
    ValidationConfigValueChanged = "VALIDATION_CONFIG_VALUE_CHANGED" => reply(Validation, Warning, action: true, reported: false, "The setting changed before this change reached it"),
    AuthDeeplLength = "AUTH_DEEPL_LENGTH" => reply(Auth, Warning, action: true, reported: true, "DeepL auth key length is not correct"),
    AuthDeeplFailed = "AUTH_DEEPL_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of deepL auth key"),
    AuthPlamoLength = "AUTH_PLAMO_LENGTH" => reply(Auth, Warning, action: true, reported: true, "Plamo auth key length is not correct"),
    AuthPlamoFailed = "AUTH_PLAMO_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of plamo auth key"),
    AuthGeminiLength = "AUTH_GEMINI_LENGTH" => reply(Auth, Warning, action: true, reported: true, "Gemini auth key length is not correct"),
    AuthGeminiFailed = "AUTH_GEMINI_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of gemini auth key"),
    AuthOpenaiInvalid = "AUTH_OPENAI_INVALID" => reply(Auth, Warning, action: true, reported: true, "OpenAI auth key is not valid"),
    AuthOpenaiFailed = "AUTH_OPENAI_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of OpenAI auth key"),
    AuthOpenaiCompatibleInvalid = "AUTH_OPENAI_COMPATIBLE_INVALID" => reply(Auth, Warning, action: true, reported: true, "OpenAI-compatible auth key is not valid"),
    AuthOpenaiCompatibleFailed = "AUTH_OPENAI_COMPATIBLE_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of OpenAI-compatible endpoint (check URL and auth key)"),
    AuthGroqInvalid = "AUTH_GROQ_INVALID" => reply(Auth, Warning, action: true, reported: true, "Groq auth key is not valid"),
    AuthGroqFailed = "AUTH_GROQ_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of Groq auth key"),
    AuthOpenrouterInvalid = "AUTH_OPENROUTER_INVALID" => reply(Auth, Warning, action: true, reported: true, "OpenRouter auth key is not valid"),
    AuthOpenrouterFailed = "AUTH_OPENROUTER_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of OpenRouter auth key"),
    ModelPlamoInvalid = "MODEL_PLAMO_INVALID" => reply(Model, Warning, action: true, reported: true, "Plamo model is not valid"),
    ModelGeminiInvalid = "MODEL_GEMINI_INVALID" => reply(Model, Warning, action: true, reported: true, "Gemini model is not valid"),
    ModelOpenaiInvalid = "MODEL_OPENAI_INVALID" => reply(Model, Warning, action: true, reported: true, "OpenAI model is not valid"),
    ModelOpenaiCompatibleInvalid = "MODEL_OPENAI_COMPATIBLE_INVALID" => reply(Model, Warning, action: true, reported: true, "OpenAI-compatible model is not valid"),
    ModelGroqInvalid = "MODEL_GROQ_INVALID" => reply(Model, Warning, action: true, reported: true, "Groq model is not valid"),
    ModelOpenrouterInvalid = "MODEL_OPENROUTER_INVALID" => reply(Model, Warning, action: true, reported: true, "OpenRouter model is not valid"),
    ModelLmstudioInvalid = "MODEL_LMSTUDIO_INVALID" => reply(Model, Warning, action: true, reported: true, "LMStudio model is not valid"),
    ModelOllamaInvalid = "MODEL_OLLAMA_INVALID" => reply(Model, Warning, action: true, reported: true, "ollama model is not valid"),
    ModelTranscriptionInvalid = "MODEL_TRANSCRIPTION_INVALID" => reply(Model, Warning, action: true, reported: true, "Transcription API model is not valid"),
    ConnectionLmstudioFailed = "CONNECTION_LMSTUDIO_FAILED" => reply(Connection, Error, action: true, reported: true, "Cannot connect to LMStudio server"),
    ConnectionOllamaFailed = "CONNECTION_OLLAMA_FAILED" => reply(Connection, Error, action: true, reported: true, "Cannot connect to ollama server"),
    ConnectionLmstudioUrlInvalid = "CONNECTION_LMSTUDIO_URL_INVALID" => reply(Connection, Warning, action: true, reported: true, "LMStudio URL is not valid"),
    ConnectionOpenaiCompatibleUrlInvalid = "CONNECTION_OPENAI_COMPATIBLE_URL_INVALID" => reply(Connection, Warning, action: true, reported: true, "OpenAI-compatible endpoint URL is not valid"),
    ConnectionTranscriptionCustomUrlInvalid = "CONNECTION_TRANSCRIPTION_CUSTOM_URL_INVALID" => reply(Connection, Warning, action: true, reported: true, "Custom transcription server URL is not valid"),
    CredentialReentryRequired = "CREDENTIAL_REENTRY_REQUIRED" => reply(Auth, Warning, action: true, reported: true, "Enter the API key again for the new URL, or delete the saved key before changing the URL for a server without a key"),
    SecretStoreFailed = "SECRET_STORE_FAILED" => reply(Auth, Error, action: true, reported: true, "The API keys could not be kept in their secure storage. They work until the app closes; check the system's credential store and the settings folder, then enter a missing key again"),
    WebsocketHostInvalid = "WEBSOCKET_HOST_INVALID" => reply(Websocket, Error, action: true, reported: true, "WebSocket server host is not available"),
    WebsocketPortUnavailable = "WEBSOCKET_PORT_UNAVAILABLE" => reply(Websocket, Error, action: true, reported: true, "WebSocket server port is not available"),
    WebsocketPortInvalid = "WEBSOCKET_PORT_INVALID" => reply(Websocket, Warning, action: true, reported: true, "WebSocket server port must be a number"),
    WebsocketServerUnavailable = "WEBSOCKET_SERVER_UNAVAILABLE" => reply(Websocket, Error, action: true, reported: true, "WebSocket server host or port is not available"),
    WebsocketHostNeedsTls = "WEBSOCKET_HOST_NEEDS_TLS" => reply(Websocket, Error, action: true, reported: true, "Listening beyond this PC needs a TLS certificate and key"),
    WebsocketHostResetWithoutTls = "WEBSOCKET_HOST_RESET_WITHOUT_TLS" => reply(Websocket, Warning, action: true, reported: true, "The WebSocket host went back to 127.0.0.1: listening beyond this PC needs a TLS certificate and key"),
    WebsocketTlsInvalid = "WEBSOCKET_TLS_INVALID" => reply(Websocket, Error, action: true, reported: true, "The TLS certificate or key cannot be used"),
    ObsBrowserSourceHostUnavailable = "OBS_BROWSER_SOURCE_HOST_UNAVAILABLE" => reply(ObsBrowserSource, Error, action: true, reported: true, "OBS Browser Source server host is not available"),
    ObsBrowserSourcePortUnavailable = "OBS_BROWSER_SOURCE_PORT_UNAVAILABLE" => reply(ObsBrowserSource, Error, action: true, reported: true, "OBS Browser Source server port is not available"),
    ObsBrowserSourcePortInvalid = "OBS_BROWSER_SOURCE_PORT_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source port must be a number"),
    ObsBrowserSourceServerUnavailable = "OBS_BROWSER_SOURCE_SERVER_UNAVAILABLE" => reply(ObsBrowserSource, Error, action: true, reported: true, "OBS Browser Source server is not available"),
    ObsBrowserSourceFontColorInvalid = "OBS_BROWSER_SOURCE_FONT_COLOR_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source font color is not valid (#RRGGBB)"),
    ObsBrowserSourceFontOutlineColorInvalid = "OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source outline color is not valid (#RRGGBB)"),
    ObsBrowserSourceMaxMessagesInvalid = "OBS_BROWSER_SOURCE_MAX_MESSAGES_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source max messages must be a number"),
    ObsBrowserSourceDisplayDurationInvalid = "OBS_BROWSER_SOURCE_DISPLAY_DURATION_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source display duration must be a number"),
    ObsBrowserSourceFadeoutDurationInvalid = "OBS_BROWSER_SOURCE_FADEOUT_DURATION_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source fadeout duration must be a number"),
    ObsBrowserSourceFontSizeInvalid = "OBS_BROWSER_SOURCE_FONT_SIZE_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source font size must be a number"),
    ObsBrowserSourceFontOutlineThicknessInvalid = "OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS_INVALID" => reply(ObsBrowserSource, Warning, action: true, reported: true, "OBS Browser Source outline thickness must be a number"),
    VrcMicMuteSyncOscDisabled = "VRC_MIC_MUTE_SYNC_OSC_DISABLED" => reply(Vrc, Warning, action: true, reported: true, "Cannot enable VRC mic mute sync while OSC query is disabled"),
    OcrDisabledEngineUnavailable = "OCR_DISABLED_ENGINE_UNAVAILABLE" => reply(Ocr, Error, action: false, reported: true, "OCR disabled: OCR engine or its dependencies are unavailable"),
    OcrDisabledModelLoadFailed = "OCR_DISABLED_MODEL_LOAD_FAILED" => reply(Ocr, Error, action: false, reported: true, "OCR disabled: failed to load OCR model"),
    OcrDisabledUnsupportedLanguage = "OCR_DISABLED_UNSUPPORTED_LANGUAGE" => reply(Ocr, Error, action: false, reported: true, "OCR disabled: source language is not supported"),
    OcrDisabledModelMissing = "OCR_DISABLED_MODEL_MISSING" => reply(Ocr, Error, action: true, reported: true, "OCR disabled: the OCR models for this language have not been downloaded"),
    OcrDisabledWindowNotFound = "OCR_DISABLED_WINDOW_NOT_FOUND" => reply(Ocr, Error, action: true, reported: true, "OCR disabled: the VRChat window was not found"),
    OcrDisabledCaptureUnavailable = "OCR_DISABLED_CAPTURE_UNAVAILABLE" => reply(Ocr, Error, action: true, reported: true, "OCR disabled: window capture is not available in this session"),
    OcrDisabledUnknown = "OCR_DISABLED_UNKNOWN" => reply(Ocr, Error, action: false, reported: true, "OCR disabled due to an unknown error"),
    GeneralException = "GENERAL_EXCEPTION" => reply(General, Error, action: false, reported: true, "An error occurred"),
    GeneralUnknown = "GENERAL_UNKNOWN" => reply(General, Error, action: false, reported: true, "Unknown error"),
    /// Core only (#277): the official translation APIs and the Ollama URL.
    AuthGoogleCloudInvalid = "AUTH_GOOGLE_CLOUD_INVALID" => reply(Auth, Warning, action: true, reported: true, "Google Cloud Translation API key is not valid"),
    AuthGoogleCloudFailed = "AUTH_GOOGLE_CLOUD_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of Google Cloud Translation API key"),
    AuthPapagoInvalid = "AUTH_PAPAGO_INVALID" => reply(Auth, Warning, action: true, reported: true, "Papago Client ID or Client Secret is not valid"),
    AuthPapagoFailed = "AUTH_PAPAGO_FAILED" => reply(Auth, Error, action: true, reported: true, "Authentication failure of Papago Client ID and Client Secret"),
    ConnectionOllamaUrlInvalid = "CONNECTION_OLLAMA_URL_INVALID" => reply(Connection, Warning, action: true, reported: true, "Ollama URL is not valid"),
    /// Core only: the subtitles' font is chosen from the system's fonts (none is bundled).
    OverlayFontNotFound = "OVERLAY_FONT_NOT_FOUND" => reply(General, Warning, action: true, reported: true, "The font is not installed on this PC"),
    /// Core only (#391, #278): Silero VAD runs on the speech.cpp server of realtime recognition;
    /// without one set up (a switch is refused) or running (a recording cuts by volume) it is told
    /// with the reason.
    VadUnavailable = "VAD_UNAVAILABLE" => reply(Transcription, Warning, action: true, reported: false, "Voice activity detection needs the speech.cpp server with a recognition model and Silero VAD; phrases are cut by volume"),
    /// Core only (#531): the RVC block length of the Advanced settings.
    ValidationRvcBlockMs = "VALIDATION_RVC_BLOCK_MS" => reply(Validation, Warning, action: true, reported: true, "RVC block length must be automatic (0) or 20 to 200 ms in steps of 20"),

    // The failures of running voice features: failure(area).
    // The speech.cpp servers of recognition and speech ([`Area::SpeechServer`]).
    SpeechServerOutOfMemory = "speech_server_out_of_memory" => failure(SpeechServer),
    SpeechServerDeviceFailed = "speech_server_device_failed" => failure(SpeechServer),
    SpeechServerVulkanMissing = "speech_server_vulkan_missing" => failure(SpeechServer),
    SpeechServerStartTimeout = "speech_server_start_timeout" => failure(SpeechServer),
    SpeechServerExited = "speech_server_exited" => failure(SpeechServer),
    SpeechServerLaunchFailed = "speech_server_launch_failed" => failure(SpeechServer),
    SpeechServerProtocol = "speech_server_protocol" => failure(SpeechServer),
    SpeechServerReadiness = "speech_server_readiness" => failure(SpeechServer),
    SpeechServerModelTasks = "speech_server_model_tasks" => failure(SpeechServer),
    /// #517: speech.cpp could not read a model file (not GGUF, or cut short).
    SpeechServerModelUnreadable = "speech_server_model_unreadable" => failure(SpeechServer),
    /// #2006: a model file that a later release of speech.cpp reads, not a damaged one.
    SpeechServerModelTooNew = "speech_server_model_too_new" => failure(SpeechServer),
    /// #2006: a model file of a kind this speech.cpp does not run (a family it lacks, or another
    /// program's GGUF file).
    SpeechServerModelUnsupported = "speech_server_model_unsupported" => failure(SpeechServer),
    SpeechServerLowLatencyRequiresGpuIrodori = "speech_server_low_latency_requires_gpu_irodori" => failure(SpeechServer),
    SpeechBundleMissingOrInvalid = "speech_bundle_missing_or_invalid" => failure(SpeechServer),
    SpeechServerCleanupUnconfirmed = "speech_server_cleanup_unconfirmed" => failure(SpeechServer),
    SpeechServerFailedOther = "speech_server_failed_other" => failure(SpeechServer),

    // The voice changer and its source bridge ([`Area::VoiceConversion`]).
    VcCaptureOverrun = "vc_capture_overrun" => failure(VoiceConversion),
    VcCaptureFailed = "vc_capture_failed" => failure(VoiceConversion),
    VcWorkerEof = "vc_worker_eof" => failure(VoiceConversion),
    VcWorkerFailed = "vc_worker_failed" => failure(VoiceConversion),
    VcGpuUnavailable = "vc_gpu_unavailable" => failure(VoiceConversion),
    VcSinkChanged = "vc_sink_changed" => failure(VoiceConversion),
    VcOutputFailed = "vc_output_failed" => failure(VoiceConversion),
    SourceBridgeOutputFailed = "source_bridge_output_failed" => failure(VoiceConversion),
    SourceBridgeCaptureFailed = "source_bridge_capture_failed" => failure(VoiceConversion),
    VoiceConversionFailedOther = "voice_conversion_failed_other" => failure(VoiceConversion),

    // Realtime speech recognition ([`Area::Realtime`]).
    RealtimeSessionFailed = "realtime_session_failed" => failure(Realtime),
    RealtimeCaptureFailed = "realtime_capture_failed" => failure(Realtime),
    RealtimeCaptureStopFailed = "realtime_capture_stop_failed" => failure(Realtime),
    RealtimeAsrTimeout = "realtime_asr_timeout" => failure(Realtime),
    AsrCaptureStartTimeout = "asr_capture_start_timeout" => failure(Realtime),
    AsrCaptureStreamCreateFailed = "asr_capture_stream_create_failed" => failure(Realtime),
    RealtimeFailedOther = "realtime_failed_other" => failure(Realtime),

    // Text to speech ([`Area::Tts`]). It has no code for other failures: they are not reported.
    FirstAudioTimeout = "first_audio_timeout" => failure(Tts),
    RequestTimeout = "request_timeout" => failure(Tts),
    TransportError = "transport_error" => failure(Tts),
    AudioOutputError = "audio_output_error" => failure(Tts),
    OutputMissing = "output_missing" => failure(Tts),
    OutputDisconnected = "output_disconnected" => failure(Tts),
    OutputStalled = "output_stalled" => failure(Tts),
    OutputFailed = "output_failed" => failure(Tts),
    OutputDrainTimeout = "output_drain_timeout" => failure(Tts),
    TruncatedPcm = "truncated_pcm" => failure(Tts),
    TruncatedHttp = "truncated_http" => failure(Tts),
    EmptyPcm = "empty_pcm" => failure(Tts),
    SpeechServerNotReady = "speech_server_not_ready" => failure(Tts),

    // The refusals answered with 409 by the model downloads (`controller/downloads.rs`), the
    // user's catalogs (`controller/translation_catalog.rs`, `controller/transcription_catalog.rs`)
    // and the setup of the RVC worker's runtime (`controller/voice`): refusal(status).
    DownloadBusy = "download_busy" => refusal(Conflict),
    DownloadsClosed = "downloads_closed" => refusal(Conflict),
    StaleJob = "stale_job" => refusal(Conflict),
    DownloadNotReady = "download_not_ready" => refusal(Conflict),
    SettingsChanged = "settings_changed" => refusal(Conflict),
    ModelTargetBusy = "model_target_busy" => refusal(Conflict),
    /// A check of a model that is not on the PC: it may pass once the model is downloaded (#1263).
    ModelNotDownloaded = "model_not_downloaded" => refusal(Conflict),
    /// The engine entry is the selected local model: choose another before removing it.
    TranslationCatalogInUse = "translation_catalog_in_use" => refusal(Conflict),
    /// The entry cannot be used now: its folder is gone or its runtime or protocol is unknown.
    TranslationCatalogUnusable = "translation_catalog_unusable" => refusal(Conflict),
    /// The secret store could not be read now (locked, not running, a file it cannot read): the
    /// key may well be there, so nothing is changed.
    TranslationCatalogKeyUnreadable = "translation_catalog_key_unreadable" => refusal(Conflict),
    TranslationCatalogExists = "translation_catalog_exists" => refusal(Conflict),
    /// The entry names a protocol this version cannot use.
    TranscriptionCatalogUnusable = "transcription_catalog_unusable" => refusal(Conflict),
    /// As `translation_catalog_key_unreadable`, for the transcription catalog.
    TranscriptionCatalogKeyUnreadable = "transcription_catalog_key_unreadable" => refusal(Conflict),
    TranscriptionCatalogExists = "transcription_catalog_exists" => refusal(Conflict),
    TranscriptionCatalogUnreadable = "transcription_catalog_unreadable" => refusal(Conflict),
    /// Another setup of a runtime runs; `stale_job` above is the setup's too.
    VcRuntimeBusy = "vc_runtime_busy" => refusal(Conflict),
    VcRuntimeClosed = "vc_runtime_closed" => refusal(Conflict),
    // The core's own refusals, written as strings until #1796, answered with the status of their
    // rows: refusal(status).
    // The speech.cpp servers' start and stop (`controller/speech.rs`). Text to speech and realtime
    // recognition answer a start of their server that failed with `speech_server_start_failed`
    // too.
    SpeechServerRequestInvalid = "speech_server_request_invalid" => refusal(BadRequest),
    SpeechServerStartFailed = "speech_server_start_failed" => refusal(Conflict),
    // The folder of the conversation log (`controller/messages.rs`). The folder's answer also
    // keeps the code of the last folder it gave up, after it went back to the default.
    LogDirectoryInvalid = "log_directory_invalid" => refusal(BadRequest),
    LogDirectoryNotAbsolute = "log_directory_not_absolute" => refusal(BadRequest),
    LogDirectoryNotDirectory = "log_directory_not_directory" => refusal(BadRequest),
    LogDirectoryMissing = "log_directory_missing" => refusal(BadRequest),
    LogDirectoryUnwritable = "log_directory_unwritable" => refusal(BadRequest),
    // The model downloads and the user's models (`controller/downloads.rs`), and the user's
    // catalogs (`controller/translation_catalog.rs`, `controller/transcription_catalog.rs`) with
    // local translation's checks of an entry (`controller/translation_llama.rs`,
    // `controller/translation_onnx.rs`). Each is answered with 400 (`errors::refusal_status`).
    /// A request to the downloads that is not of the expected shape.
    DownloadRequestInvalid = "download_request_invalid" => refusal(BadRequest),
    /// A download's start, check or cancel failed without a code of its own.
    DownloadFailed = "download_failed" => refusal(BadRequest),
    /// Putting a downloaded or registered model into the settings failed without a code of its
    /// own.
    DownloadApplyFailed = "download_apply_failed" => refusal(BadRequest),
    /// A model of the user's could not be registered or removed, without a code of its own.
    UserModelsWriteFailed = "user_models_write_failed" => refusal(BadRequest),
    /// A request to use a model of the user's that is not of the expected shape.
    UserModelInvalid = "user_model_invalid" => refusal(BadRequest),
    /// An OpenAI-compatible entry needs a key, as the engine it switches does.
    TranslationCatalogKeyRequired = "translation_catalog_key_required" => refusal(BadRequest),
    /// The entry's key is neither in memory nor in the secret store.
    TranslationCatalogKeyMissing = "translation_catalog_key_missing" => refusal(BadRequest),
    /// The address did not answer, or did not accept the key.
    TranslationCatalogConnectFailed = "translation_catalog_connect_failed" => refusal(BadRequest),
    /// Switching the local model failed.
    TranslationCatalogUseFailed = "translation_catalog_use_failed" => refusal(BadRequest),
    /// The file is not a GGUF file of Gemma 3's architecture (TranslateGemma's).
    TranslationCatalogGgufInvalid = "translation_catalog_gguf_invalid" => refusal(BadRequest),
    /// A model whose languages the app cannot name: none of the codes the entry or the model
    /// names is one its runtime knows.
    TranslationLanguagesUnknown = "translation_languages_unknown" => refusal(BadRequest),
    /// An entry needs a key, as the custom Whisper server engine does.
    TranscriptionCatalogKeyRequired = "transcription_catalog_key_required" => refusal(BadRequest),
    /// As `translation_catalog_key_missing`, for the transcription catalog.
    TranscriptionCatalogKeyMissing = "transcription_catalog_key_missing" => refusal(BadRequest),
    /// As `translation_catalog_connect_failed`, for the transcription catalog.
    TranscriptionCatalogConnectFailed = "transcription_catalog_connect_failed" => refusal(BadRequest),
    // Realtime recognition (`controller/realtime_asr.rs`) and the export of its dictionary
    // (`controller/files.rs`). A start that cannot be done as the settings ask is answered with
    // 400 by the settings page's start, as Python's `ValueError` was; any other with 409. A switch
    // that stays off says the code as its reason (`details.reason` of
    // `TRANSCRIPTION_SEND_NOT_READY` and `TRANSCRIPTION_RECEIVE_NOT_READY`).
    /// The realtime settings to save are not of the saved shape.
    RealtimeSettingsInvalid = "realtime_settings_invalid" => refusal(BadRequest),
    /// The dictionary to write out is not of the saved shape.
    RealtimeVocabularyInvalid = "realtime_vocabulary_invalid" => refusal(BadRequest),
    // A dictionary read from a URL (`/run/fetch_vocabulary`, #2049).
    /// The address is not one the dictionary may be read from: HTTPS, or HTTP on this PC and the LAN.
    RealtimeVocabularyUrlInvalid = "realtime_vocabulary_url_invalid" => refusal(BadRequest),
    /// Nothing usable came back: no connection, a time-out, or an answer other than success.
    RealtimeVocabularyFetchFailed = "realtime_vocabulary_fetch_failed" => refusal(BadRequest),
    /// The answer is larger than a dictionary file the settings page reads.
    RealtimeVocabularyTooLarge = "realtime_vocabulary_too_large" => refusal(BadRequest),
    /// The answer is not text in UTF-8, or is a web page.
    RealtimeVocabularyUnreadable = "realtime_vocabulary_unreadable" => refusal(BadRequest),
    /// A request names no source realtime recognition has.
    RealtimeSourceInvalid = "realtime_source_invalid" => refusal(BadRequest),
    /// A start names no source or no generation the core can read.
    RealtimeStartInvalid = "realtime_start_invalid" => refusal(BadRequest),
    /// The source follows no default and names no input.
    RealtimeEndpointRequired = "realtime_endpoint_required" => refusal(BadRequest),
    RealtimeEndpointInvalid = "realtime_endpoint_invalid" => refusal(BadRequest),
    /// The input carries the app's own voice.
    RealtimeEndpointFeedback = "realtime_endpoint_feedback" => refusal(BadRequest),
    /// The settings page's start has no model to ask for.
    RealtimeModelInvalid = "realtime_model_invalid" => refusal(BadRequest),
    /// The chosen language has no name the translation knows.
    RealtimeTranslationLanguageUnsupported = "realtime_translation_language_unsupported" => refusal(BadRequest),
    /// The address of the server is not one on this computer. Also the reason the recorder's VAD
    /// cannot use the server.
    RealtimeBaseUrlInvalid = "realtime_base_url_invalid" => refusal(BadRequest),
    /// A stop, a settings change or another start came first.
    RealtimeStaleStart = "realtime_stale_start" => refusal(Conflict),
    RealtimeAlreadyStarted = "realtime_already_started" => refusal(Conflict),
    /// The device the source follows on the Device page is not among the inputs (#1510).
    RealtimeDeviceMissing = "realtime_device_missing" => refusal(Conflict),
    /// The server did not list its models. Also in the answer of the model list, and the reason
    /// the recorder's VAD cannot reach an external server.
    RealtimeModelsUnavailable = "realtime_models_unavailable" => refusal(Conflict),
    /// No model is saved, and the server loads more than one.
    RealtimeModelRequired = "realtime_model_required" => refusal(Conflict),
    /// The server does not list the saved model.
    RealtimeModelUnavailable = "realtime_model_unavailable" => refusal(Conflict),
    /// The source's previous session did not end in time.
    RealtimePreviousOwnerBusy = "realtime_previous_owner_busy" => refusal(Conflict),
    /// The recorder that held the source did not stop.
    RealtimeLegacyStopFailed = "realtime_legacy_stop_failed" => refusal(Conflict),
    // Said only as a switch's reason, or as the reason the recorder's VAD cannot use the bundled
    // server (`details.reason` of `VAD_UNAVAILABLE`): 409, as the start answers a code it has no
    // other status for.
    /// The bundled server has no recognition model set.
    RealtimeAsrModelMissing = "realtime_asr_model_missing" => refusal(Conflict),
    /// The bundled server has no Silero VAD model set.
    RealtimeVadModelMissing = "realtime_vad_model_missing" => refusal(Conflict),
    /// Listening's own server ran out of memory beside Mic input's (decided on 2026-11-27).
    RealtimeAsrModelsDoNotFit = "realtime_asr_models_do_not_fit" => refusal(Conflict),
    // Text to speech (`controller/voice/mod.rs`): the requests of its settings page, answered with
    // 400, and what refuses its switch's ON, answered with 409.
    /// The switch's request has no generation the core can read.
    InvalidTtsToggle = "invalid_tts_toggle" => refusal(BadRequest),
    /// A request of a server's options names no role the core has.
    TtsRoleInvalid = "tts_role_invalid" => refusal(BadRequest),
    /// A request of an engine's voices is not of the expected shape.
    TtsEngineRequestInvalid = "tts_engine_request_invalid" => refusal(BadRequest),
    /// A stop, OFF or a change of the settings came while the ON waited.
    TtsStateChanged = "tts_state_changed" => refusal(Conflict),
    /// OFF came while the ON waited: the user's choice, not a failure.
    TtsEnableCancelled = "tts_enable_cancelled" => refusal(Conflict),
    VoiceRouteMuted = "voice_route_muted" => refusal(Conflict),
    /// Neither typed text nor the microphone is read aloud.
    TtsSourceNotSelected = "tts_source_not_selected" => refusal(Conflict),
    /// A language to read is not chosen yet, or an address or engine of the settings cannot be used.
    SpeechServerOrSettingsNotReady = "speech_server_or_settings_not_ready" => refusal(Conflict),
    /// Translated speech is chosen while translation is off.
    TtsTranslationNotReady = "tts_translation_not_ready" => refusal(Conflict),
    /// A language to read has no language tag speech knows.
    TtsLanguageUnsupported = "tts_language_unsupported" => refusal(Conflict),
    /// No output to play the speech on.
    TtsOutputMissing = "tts_output_missing" => refusal(Conflict),
    // In-app VOICEVOX (`controller/voice/voicevox.rs`, ADR-019): what is missing to read with it.
    // Refused by the switch's ON, and said in the answer of its voices.
    VoicevoxWorkerMissing = "voicevox_worker_missing" => refusal(Conflict),
    VoicevoxRuntimeMissing = "voicevox_runtime_missing" => refusal(Conflict),
    VoicevoxModelMissing = "voicevox_model_missing" => refusal(Conflict),
    /// The voice's settings would move the output while direct voice plays on it.
    DirectVoiceStopRequired = "direct_voice_stop_required" => refusal(Conflict),
    /// The output devices could not be listed: said beside the answers of the voice's outputs and
    /// of the virtual cables, and refused by the virtual microphone's check
    /// (`controller/audio_devices.rs`).
    AudioDevicesUnavailable = "audio_devices_unavailable" => refusal(Conflict),
    // The voice audition (#415, `controller/voice/audition.rs`): refused, and said as the outcome
    // of the last audition.
    VoiceAuditionRequestInvalid = "voice_audition_request_invalid" => refusal(BadRequest),
    VoiceAuditionClosed = "voice_audition_closed" => refusal(Conflict),
    VoiceAuditionMuted = "voice_audition_muted" => refusal(Conflict),
    /// The monitor is off: the user chose no local output to play on.
    VoiceAuditionMonitorOff = "voice_audition_monitor_off" => refusal(Conflict),
    /// The monitor chosen is an output the voice goes to, such as a virtual cable.
    VoiceAuditionMonitorBlocked = "voice_audition_monitor_blocked" => refusal(Conflict),
    /// The virtual cables could not be listed, so no monitor can be told apart from them.
    VoiceAuditionDevicesUnavailable = "voice_audition_devices_unavailable" => refusal(Conflict),
    VoiceAuditionConversionRunning = "voice_audition_conversion_running" => refusal(Conflict),
    VoiceAuditionModelMissing = "voice_audition_model_missing" => refusal(Conflict),
    VoiceAuditionInputUnavailable = "voice_audition_input_unavailable" => refusal(Conflict),
    VoiceAuditionFailed = "voice_audition_failed" => refusal(Conflict),
    // The saved phrases' audio (#1746, `controller/saved_phrases.rs`) and its recording
    // (`controller/voice/recording.rs`): refused, and a recording's said as the outcome of the
    // last one.
    SavedPhraseAudioRequestInvalid = "saved_phrase_audio_request_invalid" => refusal(BadRequest),
    /// The experimental feature is off (#445).
    SavedPhrasesOff = "saved_phrases_off" => refusal(Conflict),
    /// The slot has no audio to play.
    SavedPhraseAudioMissing = "saved_phrase_audio_missing" => refusal(Conflict),
    SavedPhraseAudioMuted = "saved_phrase_audio_muted" => refusal(Conflict),
    /// Speech is off, or does not read typed text.
    SavedPhraseAudioSpeechOff = "saved_phrase_audio_speech_off" => refusal(Conflict),
    /// Speech was stopped while the request waited.
    SavedPhraseAudioStopped = "saved_phrase_audio_stopped" => refusal(Conflict),
    SavedPhraseRecordingNoText = "saved_phrase_recording_no_text" => refusal(Conflict),
    SavedPhraseRecordingSpeechOff = "saved_phrase_recording_speech_off" => refusal(Conflict),
    SavedPhraseRecordingBusy = "saved_phrase_recording_busy" => refusal(Conflict),
    SavedPhraseRecordingClosed = "saved_phrase_recording_closed" => refusal(Conflict),
    SavedPhraseRecordingConversionRunning = "saved_phrase_recording_conversion_running" => refusal(Conflict),
    SavedPhraseRecordingModelMissing = "saved_phrase_recording_model_missing" => refusal(Conflict),
    SavedPhraseRecordingFailed = "saved_phrase_recording_failed" => refusal(Conflict),
    // Talk AI (`controller/talk_ai.rs`, `controller/talk_ai/`): a request it cannot take as asked,
    // answered with 400, and a state that refuses it, answered with 409. The conversation's own
    // failures are the codes of `astarot-talk-ai`.
    /// The request does not give the consent the start needs, for its destination.
    TalkConsentRequired = "talk_consent_required" => refusal(BadRequest),
    /// The sending band is not shown: nothing leaves the PC before it is (ADR-018).
    TalkIndicatorRequired = "talk_indicator_required" => refusal(BadRequest),
    TalkSettingsInvalid = "talk_settings_invalid" => refusal(BadRequest),
    /// The key to save is not one the service takes.
    TalkKeyInvalid = "talk_key_invalid" => refusal(BadRequest),
    /// Playing the answers aloud on an output needs its own consent.
    TalkOutputConsentRequired = "talk_output_consent_required" => refusal(BadRequest),
    TalkOutputInvalid = "talk_output_invalid" => refusal(BadRequest),
    /// The microphone would hear the answers played aloud.
    TalkMicrophoneFeedback = "talk_microphone_feedback" => refusal(BadRequest),
    /// The conversation takes turns by itself: a turn cannot be ended by hand.
    TalkAutomaticTurns = "talk_automatic_turns" => refusal(BadRequest),
    TalkScreenSourceInvalid = "talk_screen_source_invalid" => refusal(BadRequest),
    /// The proxy conversation's consent, for its destination and the virtual microphone.
    TalkProxyConsentRequired = "talk_proxy_consent_required" => refusal(BadRequest),
    /// The experimental feature is off, or the run ends.
    TalkDisabled = "talk_disabled" => refusal(Conflict),
    TalkAlreadyRunning = "talk_already_running" => refusal(Conflict),
    TalkNotReady = "talk_not_ready" => refusal(Conflict),
    TalkModelRequired = "talk_model_required" => refusal(Conflict),
    TalkKeyRequired = "talk_key_required" => refusal(Conflict),
    /// The secret store could not be read now: the key may well be there.
    TalkCredentialUnavailable = "talk_credential_unavailable" => refusal(Conflict),
    TalkAudioAlreadyRunning = "talk_audio_already_running" => refusal(Conflict),
    TalkScreenAlreadyRunning = "talk_screen_already_running" => refusal(Conflict),
    /// The model of the conversation does not take images.
    TalkVisionUnavailable = "talk_vision_unavailable" => refusal(Conflict),
    /// Talk AI holds the microphone (`controller/microphone.rs`): the recognition of the
    /// microphone does not start meanwhile.
    TalkMicrophoneInUse = "talk_microphone_in_use" => refusal(Conflict),
    // The proxy conversation (`controller/talk_ai/proxy.rs`): what refuses its start. The codes of
    // what it still needs are also listed in the answer of its readiness, in the order the
    // settings page shows them.
    TalkProxyDisabled = "talk_proxy_disabled" => refusal(Conflict),
    TalkProxyNoticeRequired = "talk_proxy_notice_required" => refusal(Conflict),
    TalkProxyNamesRequired = "talk_proxy_names_required" => refusal(Conflict),
    TalkProxyModelRequired = "talk_proxy_model_required" => refusal(Conflict),
    TalkProxySpeechRequired = "talk_proxy_speech_required" => refusal(Conflict),
    TalkProxyVirtualMicRequired = "talk_proxy_virtual_mic_required" => refusal(Conflict),
    TalkProxyListeningRequired = "talk_proxy_listening_required" => refusal(Conflict),
    /// What the user listens to carries the app's voice. `astarot-talk-ai` also ends a
    /// conversation with it.
    TalkProxyFeedback = "talk_proxy_feedback" => refusal(Conflict),
    /// The conversation's thread could not start.
    TalkProxyWorker = "talk_proxy_worker" => refusal(Conflict),
    // The rest: the virtual microphone's check (`controller/audio_devices.rs`), the names of a
    // session's voices (`controller/speakers.rs`), the answer to the usage events' notice
    // (`controller/telemetry.rs`) and the requests relayed for the VR panel (`dispatch.rs`).
    /// This system has no virtual cables to check.
    VirtualMicUnsupported = "virtual_mic_unsupported" => refusal(Conflict),
    /// The cable to check is not among those found.
    VirtualMicMissing = "virtual_mic_missing" => refusal(Conflict),
    /// Nothing sounds while the voice is muted.
    VirtualMicVoiceMuted = "virtual_mic_voice_muted" => refusal(Conflict),
    SpeakerNamesInvalid = "speaker_names_invalid" => refusal(BadRequest),
    /// The answer is not exactly `{"send": true}` or `{"send": false}`.
    TelemetryNoticeInvalid = "telemetry_notice_invalid" => refusal(BadRequest),
    /// The VR panel may ask only for the endpoints of its list (SEC-02).
    VrPanelRequestRefused = "vr_panel_request_refused" => refusal(Forbidden),

    // What a feature's state says, or a warning beside a successful answer: state().
    // Realtime recognition's list of inputs (`/get/data/realtime_asr_endpoints`) when it has none
    // to give.
    /// The audio graph could not be read.
    RealtimeGraphUnavailable = "realtime_graph_unavailable" => state(),
    /// This system has no input realtime recognition can record (raised by `astarot-transcription`).
    RealtimePlatformUnsupported = "realtime_platform_unsupported" => state(),
    /// An engine's address is not a server on this computer: said in the answer of its voices.
    TtsEngineUrlInvalid = "tts_engine_url_invalid" => state(),
    /// Direct voice's inputs could not be listed on Windows: said beside the answer of its list.
    SourceBridgeDevicesUnavailable = "source_bridge_devices_unavailable" => state(),
    // The outcome of the last voice audition, or of the last saved phrase recording.
    /// The bundled server the audition reads with stopped, or did not give its address.
    VoiceAuditionServerNotReady = "voice_audition_server_not_ready" => state(),
    VoiceAuditionTimeout = "voice_audition_timeout" => state(),
    /// The recording heard nothing: the microphone is off, muted or another one.
    VoiceAuditionRecordingSilent = "voice_audition_recording_silent" => state(),
    SavedPhraseRecordingTimeout = "saved_phrase_recording_timeout" => state(),
    // Talk AI's voice and screen (`controller/talk_ai/audio.rs`, `controller/talk_ai/screen.rs`):
    // why they stopped, in the conversation's state.
    /// The voice's thread could not start.
    TalkAudioWorker = "talk_audio_worker" => state(),
    TalkMicrophoneMissing = "talk_microphone_missing" => state(),
    TalkMicrophoneFailed = "talk_microphone_failed" => state(),
    TalkOutputFailed = "talk_output_failed" => state(),
    /// The answers came faster than they could be played.
    TalkPlaybackOverrun = "talk_playback_overrun" => state(),
    /// The screen's thread could not start.
    TalkScreenCancelled = "talk_screen_cancelled" => state(),
    TalkScreenWorker = "talk_screen_worker" => state(),
    TalkMonitorUnavailable = "talk_monitor_unavailable" => state(),
    TalkWindowUnavailable = "talk_window_unavailable" => state(),
    TalkVrUnavailable = "talk_vr_unavailable" => state(),
    TalkScreenEncodeFailed = "talk_screen_encode_failed" => state(),
    // The user's catalogs (`controller/translation_catalog.rs`, `controller/transcription_catalog.rs`):
    // the warning beside a successful answer (`warning`) that the entry's model is not in the
    // endpoint's list, so another model was chosen.
    TranslationCatalogModelNotListed = "translation_catalog_model_not_listed" => state(),
    TranscriptionCatalogModelNotListed = "transcription_catalog_model_not_listed" => state(),
    // The GPU check (`controller/gpu_check.rs`): why a check failed as a whole, in its state.
    /// No speech.cpp build to list the devices with.
    GpuCheckNoSpeechBuild = "gpu_check_no_speech_build" => state(),
    GpuCheckDevicesUnreadable = "gpu_check_devices_unreadable" => state(),
    GpuCheckFailed = "gpu_check_failed" => state(),
}
