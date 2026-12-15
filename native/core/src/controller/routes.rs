//! The endpoints, in the order of Python's `mapping` ([`mainloop.py`]). An endpoint whose feature
//! is not wired yet is not listed and answers 404; `docs/internals/core-integration.md` keeps
//! the list of what is left.
//!
//! [`mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py

use super::settings::{
    compute_device, get, integer, integer_or_message, store, store_expected, store_object, store_text, switch, threshold, transcription_model,
    vad_switch, vr_panel_font_size,
};
use super::{Core, languages, ok, ok_true};
use crate::config::Setting;
use crate::errors::UiErrorCode;
use crate::dispatch::Routes;
use crate::protocol::Reply;
use crate::protocol::input::{
    DesktopCaptions, DesktopPlacement, EnginesChoice, FromRequest, Int, IoFlowOverlay, TargetLanguagesChoice, Text, YourLanguagesChoice,
};
use serde_json::{Value, json};
use std::sync::Arc;
use crate::config::keys;

/// The endpoint waits for start-up to end (`"status": False` in Python's `mapping`).
pub(crate) const WAIT: bool = true;
/// The endpoint answers from the start.
pub(crate) const OPEN: bool = false;

/// Adds endpoints; each area of the controller adds its own through it.
pub(crate) struct Builder<'a> {
    pub(crate) routes: Routes,
    pub(crate) core: &'a Arc<Core>,
}

impl Builder<'_> {
    pub(crate) fn add(&mut self, endpoint: &str, wait: bool, handler: impl Fn(&Value) -> Reply + Send + Sync + 'static) {
        self.routes.add(endpoint, wait, handler);
    }

    /// A handler that needs the core.
    pub(crate) fn with(&mut self, endpoint: &str, wait: bool, handler: impl Fn(&Arc<Core>, &Value) -> Reply + Send + Sync + 'static) {
        let core = Arc::clone(self.core);
        self.routes.add(endpoint, wait, move |data| handler(&core, data));
    }

    /// A handler that takes its request's value as `I`, decoded at the boundary
    /// ([`crate::protocol::input`]).
    pub(crate) fn command<I: FromRequest>(
        &mut self,
        endpoint: &str,
        wait: bool,
        handler: impl Fn(&Arc<Core>, I) -> Reply + Send + Sync + 'static,
    ) {
        let core = Arc::clone(self.core);
        self.routes.add(endpoint, wait, move |data| handler(&core, I::from_request(data)));
    }

    pub(crate) fn get<T: 'static>(&mut self, endpoint: &str, wait: bool, key: Setting<T>) {
        let handler = get(self.core, key);
        self.add(endpoint, wait, handler);
    }

    /// `/get/data/x`, `/set/enable/x` and `/set/disable/x` of a plain switch.
    pub(crate) fn switch(&mut self, name: &str, key: Setting<bool>, with_get: bool) {
        if with_get {
            self.get(&format!("/get/data/{name}"), OPEN, key);
        }
        let on = switch(self.core, key, true);
        let off = switch(self.core, key, false);
        self.add(&format!("/set/enable/{name}"), OPEN, on);
        self.add(&format!("/set/disable/{name}"), OPEN, off);
    }

    /// The VAD switch of a source: [`vad_switch`].
    fn vad_switch(&mut self, name: &str, key: Setting<bool>) {
        self.get(&format!("/get/data/{name}"), OPEN, key);
        let on = vad_switch(self.core, key, true);
        let off = vad_switch(self.core, key, false);
        self.add(&format!("/set/enable/{name}"), OPEN, on);
        self.add(&format!("/set/disable/{name}"), OPEN, off);
    }
}

pub fn routes(core: &Arc<Core>) -> Routes {
    let mut b = Builder { routes: Routes::new(), core };

    // Main window
    b.switch("foreground", keys::ENABLE_FOREGROUND, true);
    b.get("/get/data/selected_tab_no", OPEN, keys::SELECTED_TAB_NO);
    b.with("/set/data/selected_tab_no", OPEN, |core, data| languages::set_tab(core, data));
    b.switch("main_window_sidebar_compact_mode", keys::MAIN_WINDOW_SIDEBAR_COMPACT_MODE, true);
    b.with("/get/data/selectable_translation_engines", OPEN, |core, _| ok(json!(core.selectable_translation_engines())));
    b.with("/get/data/selectable_language_list", OPEN, |core, _| ok(json!(core.language_and_country_list())));
    b.get("/get/data/selected_translation_engines", WAIT, keys::SELECTED_TRANSLATION_ENGINES);
    b.command("/set/data/selected_translation_engines", OPEN, |core, engines: Option<EnginesChoice>| languages::set_engines(core, engines));
    b.get("/get/data/selected_your_languages", OPEN, keys::SELECTED_YOUR_LANGUAGES);
    b.command("/set/data/selected_your_languages", OPEN, |core, own: Option<YourLanguagesChoice>| {
        languages::set_languages(core, keys::SELECTED_YOUR_LANGUAGES, own)
    });
    b.get("/get/data/selected_target_languages", OPEN, keys::SELECTED_TARGET_LANGUAGES);
    b.command("/set/data/selected_target_languages", OPEN, |core, targets: Option<TargetLanguagesChoice>| {
        languages::set_languages(core, keys::SELECTED_TARGET_LANGUAGES, targets)
    });
    b.with("/get/data/selectable_transcription_engines", WAIT, |core, _| ok(json!(core.selectable_transcription_engines())));
    b.get("/get/data/selected_transcription_engine", WAIT, keys::SELECTED_TRANSCRIPTION_ENGINE);
    b.command("/set/data/selected_transcription_engine", WAIT, |core, Text(engine)| {
        // Only an engine of the list can be chosen. Anything else (the retired Whisper and
        // Google, an unknown name, a value that is not a name) is refused and nothing stops:
        // Python's setter raised and the request answered 500 (#278).
        let listed = core.config().read_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_LIST);
        if !listed.as_array().is_some_and(|engines| engines.contains(&json!(engine))) {
            return super::error(UiErrorCode::ValidationConfigValueInvalid, core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE));
        }
        // An engine the start-up left unchecked is checked first (#457); one that fails is
        // not selected.
        if !core.ensure_transcription_engine(&engine) {
            return ok(core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE));
        }
        core.update_transcription_engine(Some(json!(engine)));
        ok(core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE))
    });

    for (provider, list, key) in [
        ("groq_whisper", keys::SELECTABLE_GROQ_WHISPER_MODEL_LIST, keys::SELECTED_GROQ_WHISPER_MODEL),
        ("openai_whisper", keys::SELECTABLE_OPENAI_WHISPER_MODEL_LIST, keys::SELECTED_OPENAI_WHISPER_MODEL),
        ("custom_whisper", keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, keys::SELECTED_CUSTOM_WHISPER_MODEL),
        ("deepgram", keys::SELECTABLE_DEEPGRAM_MODEL_LIST, keys::SELECTED_DEEPGRAM_MODEL),
    ] {
        if provider == "custom_whisper" {
            b.get("/get/data/custom_whisper_url", OPEN, keys::TRANSCRIPTION_CUSTOM_URL);
        }
        b.get(&format!("/get/data/selectable_{provider}_model_list"), OPEN, list);
        b.get(&format!("/get/data/selected_{provider}_model"), OPEN, key);
        let set = transcription_model(core, list, key);
        // Start-up keeps the models it found without the credential lock, so a choice waits for
        // it to end (RV-14 in `docs/spec/atomicity.md`, #2056).
        b.add(&format!("/set/data/selected_{provider}_model"), WAIT, set);
    }

    b.get("/get/data/selectable_release_channels", OPEN, keys::SELECTABLE_RELEASE_CHANNEL_LIST);
    b.get("/get/data/release_channel", OPEN, keys::SELECTED_RELEASE_CHANNEL);
    // A channel the user sets is theirs from then on: it no longer follows the version (#466).
    // Another channel than before is checked for updates again (#1017).
    b.command("/set/data/release_channel", OPEN, |core, Text(channel)| {
        let channel = json!(channel);
        let config = core.config();
        let before = config.read_json(keys::SELECTED_RELEASE_CHANNEL);
        match config.set_many(&[(keys::SELECTED_RELEASE_CHANNEL.name(), channel), (keys::RELEASE_CHANNEL_CHOSEN.name(), json!(true))]) {
            Ok(()) => {
                let now = config.read_json(keys::SELECTED_RELEASE_CHANNEL);
                if now != before {
                    core.release_channel_set();
                }
                ok(now)
            }
            Err(_) => super::error(UiErrorCode::ValidationConfigValueInvalid, config.read_json(keys::SELECTED_RELEASE_CHANNEL)),
        }
    });

    b.get("/get/data/telemetry", OPEN, keys::ENABLE_TELEMETRY);
    b.switch("auto_download_models", keys::AUTO_DOWNLOAD_MODELS, true);
    // Safe mode and its budget line (#1971, #1925): the switches follow through
    // /get/data/feature_readiness, which is sent again when either changes.
    b.switch("safe_mode", keys::SAFE_MODE, true);
    b.get("/get/data/resource_budget_deduction_gib", OPEN, keys::RESOURCE_BUDGET_DEDUCTION_GIB);
    let deduction = integer(core, keys::RESOURCE_BUDGET_DEDUCTION_GIB, UiErrorCode::ValidationConfigValueInvalid, |v, _| {
        (0..=crate::config::schema::MAX_BUDGET_DEDUCTION_GIB).contains(&v)
    });
    b.add("/set/data/resource_budget_deduction_gib", OPEN, deduction);
    b.with("/run/shutdown", OPEN, |core, _| {
        core.shutdown();
        ok_true()
    });
    b.with("/run/swap_your_language_and_target_language", OPEN, |core, _| languages::swap_languages(core));
    // Turning translation on loads the local model and waits for the translation pipeline;
    // turning it off clears the switch and the microphone's queued speech of translations.
    b.with("/set/disable/translation", WAIT, |core, _| {
        core.cancel_translated_mic_voice();
        let _ = core.config().write(keys::ENABLE_TRANSLATION, false);
        ok(core.config().read_json(keys::ENABLE_TRANSLATION))
    });

    // Audio devices: the saved choices (the lists and the changes are in `audio_devices`)
    for (name, key) in [
        ("auto_mic_select", keys::AUTO_MIC_SELECT.as_json()),
        ("auto_speaker_select", keys::AUTO_SPEAKER_SELECT.as_json()),
        ("selected_mic_host", keys::SELECTED_MIC_HOST.as_json()),
        ("selected_mic_device", keys::SELECTED_MIC_DEVICE.as_json()),
        ("selected_mic_device_id", keys::SELECTED_MIC_DEVICE_ID.as_json()),
        ("selected_speaker_device", keys::SELECTED_SPEAKER_DEVICE.as_json()),
        ("selected_speaker_device_id", keys::SELECTED_SPEAKER_DEVICE_ID.as_json()),
    ] {
        b.get(&format!("/get/data/{name}"), OPEN, key);
    }
    b.get("/get/data/voice_settings", OPEN, keys::VOICE_SETTINGS);
    // Core only (#531): the block an RVC conversion cuts the microphone into, read when one
    // starts: 0 (the default) lets the worker choose. Refused unless 0 or 20 to 200 ms in
    // steps of 20; the saved value stays.
    b.get("/get/data/rvc_block_ms", OPEN, keys::RVC_BLOCK_MS);
    let rvc_block = integer(core, keys::RVC_BLOCK_MS, UiErrorCode::ValidationRvcBlockMs, |v, _| u32::try_from(v).is_ok_and(crate::config::schema::is_valid_rvc_block));
    // Choosing Automatic, again or not, has the GPU timed again at the next start instead of
    // using the length kept for that voice model and GPU (decided 2026-11-21).
    let asking = Arc::clone(core);
    b.add("/set/data/rvc_block_ms", OPEN, move |data: &Value| {
        let reply = rvc_block(data);
        let automatic = json!(astarot_voice_conversion::worker::AUTO_BLOCK_MS);
        if Int::from_request(data).0 == Some(0) && asking.config().read_json(keys::RVC_BLOCK_MS) == automatic {
            // Unwritten (a full disk), the kept length is used as before; the choice is saved.
            let runtimes = asking.config().environment().state_dir.join(crate::shipped_libraries::RUNTIMES_FOLDER);
            let _ = astarot_voice_conversion::worker::ask_block_timing(&runtimes);
        }
        reply
    });
    // Core only (#1835, decision 2 (a) of 2026-12-04): the volume of the speech the TTS output
    // plays and of the converted voice, in percent: 50, 100 or 200, the VR panel's small, medium
    // and large. The voice reads it at each block, so a change is heard at once, also in the
    // middle of a sentence. Anything else is refused, and the saved volume stays.
    for (name, key) in [("tts_output_volume", keys::TTS_OUTPUT_VOLUME), ("rvc_output_volume", keys::RVC_OUTPUT_VOLUME)] {
        b.get(&format!("/get/data/{name}"), OPEN, key);
        let volume = integer(core, key, UiErrorCode::ValidationConfigValueInvalid, |v, _| u16::try_from(v).is_ok_and(|v| crate::config::schema::OUTPUT_VOLUMES.contains(&v)));
        b.add(&format!("/set/data/{name}"), OPEN, volume);
    }

    // Appearance
    b.get("/get/data/version", OPEN, keys::VERSION);
    b.get("/get/data/transparency", OPEN, keys::TRANSPARENCY);
    let transparency = integer_or_message(core, keys::TRANSPARENCY, "Transparency must be a number");
    b.add("/set/data/transparency", OPEN, transparency);
    b.get("/get/data/ui_scaling", OPEN, keys::UI_SCALING);
    let ui_scaling = integer_or_message(core, keys::UI_SCALING, "UI scaling must be a number");
    b.add("/set/data/ui_scaling", OPEN, ui_scaling);
    b.get("/get/data/textbox_ui_scaling", OPEN, keys::TEXTBOX_UI_SCALING);
    let textbox = integer_or_message(core, keys::TEXTBOX_UI_SCALING, "Textbox UI scaling must be a number");
    b.add("/set/data/textbox_ui_scaling", OPEN, textbox);
    b.get("/get/data/message_box_ratio", OPEN, keys::MESSAGE_BOX_RATIO);
    let ratio = store(core, keys::MESSAGE_BOX_RATIO, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/message_box_ratio", OPEN, ratio);
    b.get("/get/data/send_message_button_type", OPEN, keys::SEND_MESSAGE_BUTTON_TYPE);
    let button = store(core, keys::SEND_MESSAGE_BUTTON_TYPE, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/send_message_button_type", OPEN, button);
    b.switch("show_resend_button", keys::SHOW_RESEND_BUTTON, true);
    b.get("/get/data/font_family", OPEN, keys::FONT_FAMILY);
    let font = store(core, keys::FONT_FAMILY, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/font_family", OPEN, font);
    b.get("/get/data/ui_language", OPEN, keys::UI_LANGUAGE);
    let ui_language = store(core, keys::UI_LANGUAGE, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/ui_language", OPEN, ui_language);
    b.get("/get/data/main_window_geometry", OPEN, keys::MAIN_WINDOW_GEOMETRY);
    let geometry = store(core, keys::MAIN_WINDOW_GEOMETRY, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/main_window_geometry", OPEN, geometry);
    // The settings window's own (#1236), applied by the app before the window shows.
    b.get("/get/data/settings_window_geometry", OPEN, keys::SETTINGS_WINDOW_GEOMETRY);
    let geometry = store(core, keys::SETTINGS_WINDOW_GEOMETRY, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/settings_window_geometry", OPEN, geometry);

    // Compute device and the local translation
    b.get("/get/data/compute_mode", OPEN, keys::COMPUTE_MODE);
    b.with("/get/data/selectable_translation_compute_device_list", OPEN, |core, _| {
        // A GPU build of ONNX Runtime set up during the run joins the list, for the next start.
        let config = core.config();
        let listed = config.read_json(keys::SELECTABLE_COMPUTE_DEVICE_LIST).as_array().cloned().unwrap_or_default();
        let devices = super::translation::with_gpu_builds(listed.clone(), &config.environment().state_dir);
        if devices != listed {
            config.store_json(keys::SELECTABLE_COMPUTE_DEVICE_LIST, Value::Array(devices));
        }
        ok(config.read_json(keys::SELECTABLE_COMPUTE_DEVICE_LIST))
    });
    b.get("/get/data/selected_translation_compute_device", OPEN, keys::SELECTED_TRANSLATION_COMPUTE_DEVICE);
    let device = compute_device(core);
    b.add("/set/data/selected_translation_compute_device", OPEN, device);
    b.get("/get/data/selectable_ctranslate2_weight_type_dict", OPEN, keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT);
    b.get("/get/data/selected_ctranslate2_weight_type", OPEN, keys::CTRANSLATE2_WEIGHT_TYPE);
    b.get("/get/data/selected_translation_compute_type", OPEN, keys::SELECTED_TRANSLATION_COMPUTE_TYPE);
    b.command("/set/data/selected_translation_compute_type", OPEN, |core, Text(compute_type)| {
        // Python let a refused type raise: 500.
        match core.config().write_json(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, json!(compute_type)) {
            Ok(value) => ok(value),
            Err(_) => Reply::status(500, "Internal error"),
        }
    });

    // Transliteration (the conversion itself runs with the message pipeline)
    b.switch("convert_message_to_romaji", keys::CONVERT_MESSAGE_TO_ROMAJI, true);
    b.switch("convert_message_to_hiragana", keys::CONVERT_MESSAGE_TO_HIRAGANA, true);

    // Transcription settings
    b.get("/get/data/mic_threshold", OPEN, keys::MIC_THRESHOLD);
    let mic_threshold = integer(core, keys::MIC_THRESHOLD, UiErrorCode::ValidationMicThreshold, |v, c| {
        v >= 0 && v <= c.config().read_json(keys::MAX_MIC_THRESHOLD).as_i64().unwrap_or(0)
    });
    b.add("/set/data/mic_threshold", OPEN, mic_threshold);
    b.switch("mic_automatic_threshold", keys::MIC_AUTOMATIC_THRESHOLD, true);
    b.get("/get/data/mic_record_timeout", OPEN, keys::MIC_RECORD_TIMEOUT);
    let record = integer(core, keys::MIC_RECORD_TIMEOUT, UiErrorCode::ValidationMicRecordTimeout, |v, c| {
        v >= 0 && v <= c.config().read_json(keys::MIC_PHRASE_TIMEOUT).as_i64().unwrap_or(0)
    });
    b.add("/set/data/mic_record_timeout", OPEN, record);
    b.get("/get/data/mic_phrase_timeout", OPEN, keys::MIC_PHRASE_TIMEOUT);
    let phrase = integer(core, keys::MIC_PHRASE_TIMEOUT, UiErrorCode::ValidationMicPhraseTimeout, |v, c| {
        v >= c.config().read_json(keys::MIC_RECORD_TIMEOUT).as_i64().unwrap_or(0)
    });
    b.add("/set/data/mic_phrase_timeout", OPEN, phrase);
    b.get("/get/data/mic_max_phrases", OPEN, keys::MIC_MAX_PHRASES);
    let phrases = integer(core, keys::MIC_MAX_PHRASES, UiErrorCode::ValidationMicMaxPhrases, |v, _| v >= 0);
    b.add("/set/data/mic_max_phrases", OPEN, phrases);
    b.get("/get/data/hotkeys", OPEN, keys::HOTKEYS);
    let hotkeys = store(core, keys::HOTKEYS, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/hotkeys", OPEN, hotkeys);
    // The avatar link (#382, controller/avatar.rs): it reads the setting as it runs.
    b.get("/get/data/avatar_parameters", OPEN, keys::AVATAR_PARAMETERS);
    let avatar = store(core, keys::AVATAR_PARAMETERS, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/avatar_parameters", OPEN, avatar);
    // The saved phrases (#445): the UI sends a slot's phrase as typed text when its hotkey or the
    // tray companion's control panel asks for it. A slot's audio (#1746) has its own endpoints
    // (controller/saved_phrases.rs).
    b.get("/get/data/saved_phrases", OPEN, keys::SAVED_PHRASES);
    let saved_phrases = store(core, keys::SAVED_PHRASES, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/saved_phrases", OPEN, saved_phrases);
    b.get("/get/data/experimental_features", OPEN, keys::EXPERIMENTAL_FEATURES);
    let experimental = store(core, keys::EXPERIMENTAL_FEATURES, UiErrorCode::ValidationConfigValueInvalid);
    // Turning off Talk AI also ends an open proxy conversation.
    b.with("/set/data/experimental_features", OPEN, move |core, data| {
        let reply = experimental(data);
        if core.config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled() {
            core.stop_talk_proxy_unless_enabled();
        } else {
            core.stop_talk_ai();
        }
        reply
    });
    // The route switches the VR panel turns (#1077): which outputs take their input, and whether
    // with the translation. A request may give some routes and some fields; the rest keep theirs.
    b.get("/get/data/route_switches", OPEN, keys::ROUTE_SWITCHES);
    let route_switches = store(core, keys::ROUTE_SWITCHES, UiErrorCode::ValidationConfigValueInvalid);
    // The other party's voice route to the subtitles turned off drops their captions still being
    // recognised from the large log, so that none stays until its utterance ends.
    b.with("/set/data/route_switches", OPEN, move |core, data| {
        let reply = route_switches(data);
        if !core.config().read(keys::ROUTE_SWITCHES).get("speaker_caption").on {
            core.discard_overlay_source_captions("speaker");
        }
        reply
    });
    b.get("/get/data/usage_presets", OPEN, keys::USAGE_PRESETS);
    // A change of the presets is made against the list the UI read (AR-07): a list another window
    // saved meanwhile is not overwritten.
    let presets = store_expected(core, keys::USAGE_PRESETS, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/usage_presets", OPEN, presets);
    // Where the app is used (#1569): the usage presets' other axis.
    b.get("/get/data/usage_environment", OPEN, keys::USAGE_ENVIRONMENT);
    let environment = store(core, keys::USAGE_ENVIRONMENT, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/usage_environment", OPEN, environment);
    b.get("/get/data/catalog_layout", OPEN, keys::CATALOG_LAYOUT);
    let layout = store(core, keys::CATALOG_LAYOUT, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/catalog_layout", OPEN, layout);
    b.get("/get/data/theme", OPEN, keys::THEME);
    let theme = store(core, keys::THEME, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/theme", OPEN, theme);
    // What the AI translation providers are asked besides the text (#392).
    b.get("/get/data/llm_translation_temperature", OPEN, keys::LLM_TRANSLATION_TEMPERATURE);
    let temperature = store(core, keys::LLM_TRANSLATION_TEMPERATURE, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/llm_translation_temperature", OPEN, temperature);
    b.get("/get/data/llm_translation_instructions", OPEN, keys::LLM_TRANSLATION_INSTRUCTIONS);
    let instructions = store(core, keys::LLM_TRANSLATION_INSTRUCTIONS, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/llm_translation_instructions", OPEN, instructions);
    // The tray companion's hexagram (#355), the one switch it kept when it left the experimental
    // features.
    b.switch("tray_companion_hexagram", keys::TRAY_COMPANION_HEXAGRAM, true);
    b.get("/get/data/tray_companion_edge", OPEN, keys::TRAY_COMPANION_EDGE);
    let edge = store(core, keys::TRAY_COMPANION_EDGE, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/tray_companion_edge", OPEN, edge);
    b.get("/get/data/tray_companion_monitor", OPEN, keys::TRAY_COMPANION_MONITOR);
    let monitor = store(core, keys::TRAY_COMPANION_MONITOR, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/tray_companion_monitor", OPEN, monitor);
    b.get("/get/data/tray_companion_wheel_hint_shown", OPEN, keys::TRAY_COMPANION_WHEEL_HINT_SHOWN);
    let hinted = store(core, keys::TRAY_COMPANION_WHEEL_HINT_SHOWN, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/tray_companion_wheel_hint_shown", OPEN, hinted);
    // Where along its edge the hexagram is, and how far it was turned (#1502).
    b.get("/get/data/tray_companion_position", OPEN, keys::TRAY_COMPANION_POSITION);
    let position = store(core, keys::TRAY_COMPANION_POSITION, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/tray_companion_position", OPEN, position);
    b.get("/get/data/tray_companion_rotation", OPEN, keys::TRAY_COMPANION_ROTATION);
    let rotation = store(core, keys::TRAY_COMPANION_ROTATION, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/tray_companion_rotation", OPEN, rotation);
    b.get("/get/data/mic_avg_logprob", OPEN, keys::MIC_AVG_LOGPROB);
    let logprob = threshold(core, keys::MIC_AVG_LOGPROB, "Mic average logprob must be finite and between -2 and 0");
    b.add("/set/data/mic_avg_logprob", OPEN, logprob);
    b.get("/get/data/mic_no_speech_prob", OPEN, keys::MIC_NO_SPEECH_PROB);
    let no_speech = threshold(core, keys::MIC_NO_SPEECH_PROB, "Mic no-speech probability must be finite and between 0 and 1");
    b.add("/set/data/mic_no_speech_prob", OPEN, no_speech);
    b.vad_switch("mic_vad_filter", keys::MIC_ENABLE_VAD);
    b.get("/get/data/mic_word_filter", OPEN, keys::MIC_WORD_FILTER);
    // The filter is applied by the recognition, which reads the stored words when it starts.
    b.with("/set/data/mic_word_filter", OPEN, |core, data| {
        // Python let anything but a list of words raise: 500.
        if !data.is_array() {
            return Reply::status(500, "Internal error");
        }
        match core.config().write_json(keys::MIC_WORD_FILTER, data.clone()) {
            Ok(value) => ok(value),
            Err(_) => Reply::status(500, "Internal error"),
        }
    });
    // Read as each line is recognized (#1622).
    b.switch("mic_confirm_before_send", keys::MIC_CONFIRM_BEFORE_SEND, true);

    b.get("/get/data/speaker_threshold", OPEN, keys::SPEAKER_THRESHOLD);
    let speaker_threshold = integer(core, keys::SPEAKER_THRESHOLD, UiErrorCode::ValidationSpeakerThreshold, |v, c| {
        v >= 0 && v <= c.config().read_json(keys::MAX_SPEAKER_THRESHOLD).as_i64().unwrap_or(0)
    });
    b.add("/set/data/speaker_threshold", OPEN, speaker_threshold);
    b.switch("speaker_automatic_threshold", keys::SPEAKER_AUTOMATIC_THRESHOLD, true);
    b.get("/get/data/speaker_record_timeout", OPEN, keys::SPEAKER_RECORD_TIMEOUT);
    let speaker_record = integer(core, keys::SPEAKER_RECORD_TIMEOUT, UiErrorCode::ValidationSpeakerRecordTimeout, |v, c| {
        v >= 0 && v <= c.config().read_json(keys::SPEAKER_PHRASE_TIMEOUT).as_i64().unwrap_or(0)
    });
    b.add("/set/data/speaker_record_timeout", OPEN, speaker_record);
    b.get("/get/data/speaker_phrase_timeout", OPEN, keys::SPEAKER_PHRASE_TIMEOUT);
    let speaker_phrase = integer(core, keys::SPEAKER_PHRASE_TIMEOUT, UiErrorCode::ValidationSpeakerPhraseTimeout, |v, c| {
        v >= 0 && v >= c.config().read_json(keys::SPEAKER_RECORD_TIMEOUT).as_i64().unwrap_or(0)
    });
    b.add("/set/data/speaker_phrase_timeout", OPEN, speaker_phrase);
    b.get("/get/data/speaker_max_phrases", OPEN, keys::SPEAKER_MAX_PHRASES);
    let speaker_phrases = integer(core, keys::SPEAKER_MAX_PHRASES, UiErrorCode::ValidationSpeakerMaxPhrases, |v, _| v >= 0);
    b.add("/set/data/speaker_max_phrases", OPEN, speaker_phrases);
    b.get("/get/data/speaker_avg_logprob", OPEN, keys::SPEAKER_AVG_LOGPROB);
    let speaker_logprob = threshold(core, keys::SPEAKER_AVG_LOGPROB, "Speaker average logprob must be finite and between -2 and 0");
    b.add("/set/data/speaker_avg_logprob", OPEN, speaker_logprob);
    b.get("/get/data/speaker_no_speech_prob", OPEN, keys::SPEAKER_NO_SPEECH_PROB);
    let speaker_no_speech =
        threshold(core, keys::SPEAKER_NO_SPEECH_PROB, "Speaker no-speech probability must be finite and between 0 and 1");
    b.add("/set/data/speaker_no_speech_prob", OPEN, speaker_no_speech);
    b.vad_switch("speaker_vad_filter", keys::SPEAKER_ENABLE_VAD);
    // Whether the VAD switches can be turned on: the speech.cpp server is set up for Silero VAD
    // (decision 13).
    b.with("/get/data/vad_available", OPEN, |core, _| ok(json!(core.vad_available())));

    // The notice of the move from the removed Whisper engine to speech.cpp
    // (`/get/data/local_asr_notice`, `/set/disable/local_asr_notice`) went in 0.6.0 (#288).

    // The virtual microphone guide (#321); finding the cables and the check are in `audio_devices`.
    b.get("/get/data/virtual_mic_notice", OPEN, keys::VIRTUAL_MIC_NOTICE_PENDING);
    b.with("/set/disable/virtual_mic_notice", OPEN, |core, _| {
        let _ = core.config().write(keys::VIRTUAL_MIC_NOTICE_PENDING, false);
        ok(core.config().read_json(keys::VIRTUAL_MIC_NOTICE_PENDING))
    });

    // The first-run setup (#557): whether it may still open by itself. It downloads nothing
    // without the user's consent in its own dialog.
    b.get("/get/data/first_run_setup", OPEN, keys::FIRST_RUN_SETUP_PENDING);
    b.with("/set/disable/first_run_setup", OPEN, |core, _| {
        let _ = core.config().write(keys::FIRST_RUN_SETUP_PENDING, false);
        ok(core.config().read_json(keys::FIRST_RUN_SETUP_PENDING))
    });
    // Whether it still opens by itself once, after the usage data notice (#1572): a new install
    // until the UI has opened it.
    b.get("/get/data/first_run_setup_auto_open", OPEN, keys::FIRST_RUN_SETUP_AUTO_OPEN);
    b.with("/set/disable/first_run_setup_auto_open", OPEN, |core, _| {
        let _ = core.config().write(keys::FIRST_RUN_SETUP_AUTO_OPEN, false);
        ok(core.config().read_json(keys::FIRST_RUN_SETUP_AUTO_OPEN))
    });

    // VR: the values the VR UI reads; the overlay itself is not wired yet (#282)
    b.with("/get/data/overlay_vr_panel_opacity", OPEN, |core, _| ok(core.config().read_json(keys::OVERLAY_VR_PANEL_SETTINGS)["opacity"].clone()));
    b.with("/get/data/overlay_vr_panel_anchor", OPEN, |core, _| ok(core.config().read_json(keys::OVERLAY_VR_PANEL_SETTINGS)["tracker"].clone()));
    b.get("/get/data/overlay_vr_panel_locked", OPEN, keys::OVERLAY_VR_PANEL_LOCKED);
    b.get("/get/data/overlay_vr_panel_font_size", OPEN, keys::OVERLAY_VR_PANEL_FONT_SIZE);
    b.with("/get/data/overlay_vr_launcher_hand", OPEN, |core, _| ok(core.config().read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS)["tracker"].clone()));
    b.get("/get/data/overlay_vr_launcher_auto_hide", OPEN, keys::OVERLAY_VR_LAUNCHER_AUTO_HIDE);
    b.switch("overlay_vr_tooltip", keys::OVERLAY_VR_TOOLTIP, true);
    let font_size = vr_panel_font_size(core);
    b.add("/set/data/overlay_vr_panel_font_size", OPEN, font_size);
    b.get("/get/data/overlay_small_log", OPEN, keys::OVERLAY_SMALL_LOG);
    b.get("/get/data/overlay_small_log_settings", OPEN, keys::OVERLAY_SMALL_LOG_SETTINGS);
    b.get("/get/data/overlay_large_log", OPEN, keys::OVERLAY_LARGE_LOG);
    b.get("/get/data/overlay_vr_panel", OPEN, keys::OVERLAY_VR_PANEL);
    b.get("/get/data/overlay_large_log_settings", OPEN, keys::OVERLAY_LARGE_LOG_SETTINGS);

    // Captions over the desktop (drawn by the UI in its own window)
    b.switch("overlay_desktop", keys::OVERLAY_DESKTOP, true);
    b.get("/get/data/overlay_desktop_settings", OPEN, keys::OVERLAY_DESKTOP_SETTINGS);
    // Each of these objects has one writer in the core, its endpoint, whose requests run one at a
    // time. The UI sends the desktop captions' settings from two windows; each request gives the
    // fields it changes and null for the others, which keep their saved values (AR-07, RX-01).
    b.command("/set/data/overlay_desktop_settings", OPEN, |core, settings: Option<DesktopCaptions>| {
        store_object(core, keys::OVERLAY_DESKTOP_SETTINGS, settings)
    });
    b.get("/get/data/overlay_desktop_placement", OPEN, keys::OVERLAY_DESKTOP_PLACEMENT);
    b.command("/set/data/overlay_desktop_placement", OPEN, |core, placement: Option<DesktopPlacement>| {
        store_object(core, keys::OVERLAY_DESKTOP_PLACEMENT, placement)
    });
    b.get("/get/data/io_flow_overlay_settings", OPEN, keys::IO_FLOW_OVERLAY_SETTINGS);
    b.command("/set/data/io_flow_overlay_settings", OPEN, |core, flow: Option<IoFlowOverlay>| {
        store_object(core, keys::IO_FLOW_OVERLAY_SETTINGS, flow)
    });
    b.switch("overlay_show_only_translated_messages", keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES, true);

    // Others
    b.get("/get/data/send_message_format_parts", OPEN, keys::SEND_MESSAGE_FORMAT_PARTS);
    let send_format = store(core, keys::SEND_MESSAGE_FORMAT_PARTS, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/send_message_format_parts", OPEN, send_format);
    b.get("/get/data/received_message_format_parts", OPEN, keys::RECEIVED_MESSAGE_FORMAT_PARTS);
    let received_format = store(core, keys::RECEIVED_MESSAGE_FORMAT_PARTS, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/received_message_format_parts", OPEN, received_format);
    b.switch("auto_clear_message_box", keys::AUTO_CLEAR_MESSAGE_BOX, true);
    b.switch("send_only_translated_messages", keys::SEND_ONLY_TRANSLATED_MESSAGES, true);
    // The conversation log switch opens and closes the log file: `messages::add`.
    b.switch("check_software_updates", keys::CHECK_SOFTWARE_UPDATES, true);
    b.get("/get/data/vrc_mic_mute_sync", OPEN, keys::VRC_MIC_MUTE_SYNC);
    b.get("/get/data/send_message_to_vrc", OPEN, keys::SEND_MESSAGE_TO_VRC);
    b.switch("send_received_message_to_vrc", keys::SEND_RECEIVED_MESSAGE_TO_VRC, true);

    // WebSocket and OBS: the values (the servers are wired with the adapters)
    b.get("/get/data/websocket_host", OPEN, keys::WEBSOCKET_HOST);
    b.get("/get/data/websocket_port", OPEN, keys::WEBSOCKET_PORT);
    b.get("/get/data/websocket_auth_token", OPEN, keys::WEBSOCKET_AUTH_TOKEN);
    b.with("/get/data/websocket_tls", OPEN, |core, _| {
        ok(json!({ "cert_file": core.config().read_json(keys::WEBSOCKET_TLS_CERT_FILE), "key_file": core.config().read_json(keys::WEBSOCKET_TLS_KEY_FILE) }))
    });
    b.get("/get/data/websocket_server", OPEN, keys::WEBSOCKET_SERVER);
    // The names the user gave the voices, in the WebSocket messages (#1035; off by default).
    b.switch("websocket_speaker_names", keys::WEBSOCKET_SPEAKER_NAMES, true);
    b.get("/get/data/obs_browser_source", OPEN, keys::OBS_BROWSER_SOURCE);
    for (name, key) in [
        ("port", keys::OBS_BROWSER_SOURCE_PORT.as_json()),
        ("max_messages", keys::OBS_BROWSER_SOURCE_MAX_MESSAGES.as_json()),
        ("display_duration", keys::OBS_BROWSER_SOURCE_DISPLAY_DURATION.as_json()),
        ("fadeout_duration", keys::OBS_BROWSER_SOURCE_FADEOUT_DURATION.as_json()),
        ("font_size", keys::OBS_BROWSER_SOURCE_FONT_SIZE.as_json()),
        ("font_color", keys::OBS_BROWSER_SOURCE_FONT_COLOR.as_json()),
        ("font_outline_thickness", keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_THICKNESS.as_json()),
        ("font_outline_color", keys::OBS_BROWSER_SOURCE_FONT_OUTLINE_COLOR.as_json()),
    ] {
        b.get(&format!("/get/data/obs_browser_source_{name}"), OPEN, key);
    }

    // Clipboard
    b.switch("clipboard", keys::ENABLE_CLIPBOARD, true);

    // OCR settings (the capture is wired with the OCR runtime)
    b.get("/get/data/selectable_ocr_source_languages", OPEN, keys::SELECTABLE_OCR_SOURCE_LANGUAGE_LIST);
    b.get("/get/data/ocr_source_language", OPEN, keys::OCR_SOURCE_LANGUAGE);
    b.get("/get/data/ocr_window_title", OPEN, keys::OCR_WINDOW_TITLE);
    b.get("/get/data/ocr_poll_interval_ms", OPEN, keys::OCR_POLL_INTERVAL_MS);
    b.get("/get/data/ocr_min_confidence", OPEN, keys::OCR_MIN_CONFIDENCE);
    b.get("/get/data/ocr_bubble_min_text_length", OPEN, keys::OCR_BUBBLE_MIN_TEXT_LENGTH);
    b.get("/get/data/ocr_capture_region", OPEN, keys::OCR_CAPTURE_REGION);
    b.get("/get/data/ocr_vr_capture_region", OPEN, keys::OCR_VR_CAPTURE_REGION);
    b.get("/get/data/ocr_chatbox_filter", OPEN, keys::OCR_CHATBOX_FILTER);
    b.get("/get/data/ocr_use_chatbox_detector", OPEN, keys::OCR_USE_CHATBOX_DETECTOR);
    b.get("/get/data/ocr_portal_restore_token", OPEN, keys::OCR_PORTAL_RESTORE_TOKEN);
    let portal = store(core, keys::OCR_PORTAL_RESTORE_TOKEN, UiErrorCode::ValidationConfigValueInvalid);
    b.add("/set/data/ocr_portal_restore_token", OPEN, portal);

    // Advanced settings
    b.get("/get/data/osc_ip_address", OPEN, keys::OSC_IP_ADDRESS);
    b.get("/get/data/osc_port", OPEN, keys::OSC_PORT);
    // Turned on and off with the OSC link (`adapters::osc`, #559).
    b.get("/get/data/osc_query", OPEN, keys::OSC_QUERY);
    b.switch("notification_vrc_sfx", keys::NOTIFICATION_VRC_SFX, true);
    b.with("/run/feed_watchdog", OPEN, |core, _| {
        core.feed_watchdog();
        ok_true()
    });

    // Each wired area adds its endpoints here, in its own module. The settings window, opened after
    // the start-up, reads what the start-up told the main window through the core's snapshot
    // (`ui_snapshot`, `Backend::ui_snapshot`, #1352), not through an endpoint.
    for add in AREAS {
        add(&mut b);
    }
    b.routes
}

/// The areas wired to their crates, each with an `add(&mut Builder)`.
const AREAS: &[fn(&mut Builder<'_>)] = &[
    super::speech::add,
    super::telemetry::add,
    super::downloads::add,
    super::adapters::add,
    super::credentials::add,
    super::talk_ai::add,
    super::ocr::add,
    super::overlay::add,
    super::steamvr::add,
    super::avatar::add,
    super::speakers::add,
    super::files::add,
    super::gpu_check::add,
    super::translation::add,
    super::translation_catalog::add,
    super::transcription_catalog::add,
    super::messages::add,
    super::saved_phrases::add,
    super::audio_devices::add,
    super::updates::add,
    super::transcription::add,
    super::voice::add,
    super::gpu_memory::add,
    super::resource_usage::add,
    super::resource_forecast::add,
    super::readiness::add,
];
