//! Whether each of the main window's six switches may be turned on now, and when one may not, why
//! and where it is provided (`/get/data/feature_readiness`, #1333).
//!
//! The UI greys a switch out while something it needs is missing, says why, and leads to the
//! place that provides it. Before #1333 it worked this out itself from the settings it held
//! (`switchBlocks.ts`). The core holds those settings and the files, so it answers: [`blocks`] is
//! the rule, a pure function of [`Inputs`]; [`Core::feature_readiness`] reads the inputs from the
//! same settings and files the endpoints answer from; and the answer goes out again whenever it
//! changes ([`Watch`]).
//!
//! The rule is the start's own as far as it can be known before the start: a switch the answer
//! does not block may still be refused when it is turned on (a device that went, a server that
//! does not answer), and that refusal says why. What is not known blocks nothing.

use super::Core;
use super::resource_budget::{self, Budget, OverBudget};
use crate::config::keys;
use crate::voice_settings::{DirectMode, DirectSettings, RealtimeAsrSettings};
use astarot_speech_server::Profile;
use astarot_speech_server::settings::{ProfileSettings, Settings as SpeechServerSettings};
use astarot_tts::settings::VoiceSettings;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

/// The endpoint that answers, and that the core sends again when the answer changes.
pub const ENDPOINT: &str = "/get/data/feature_readiness";

/// A main switch, by its id on the wire (`switch_id` in the UI's feature catalog).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Translation,
    TranscriptionSend,
    TranscriptionReceive,
    Ocr,
    Tts,
    Rvc,
}

impl Feature {
    /// Every switch, in the order of the main window.
    pub const ALL: [Feature; 6] =
        [Feature::Translation, Feature::TranscriptionSend, Feature::TranscriptionReceive, Feature::Ocr, Feature::Tts, Feature::Rvc];

    /// The recognition switch of a source: Mic input or Listening.
    pub(crate) fn transcription(source: super::audio_devices::Source) -> Feature {
        match source {
            super::audio_devices::Source::Mic => Feature::TranscriptionSend,
            super::audio_devices::Source::Speaker => Feature::TranscriptionReceive,
        }
    }

    /// The id on the wire.
    pub fn id(self) -> &'static str {
        match self {
            Feature::Translation => "translation",
            Feature::TranscriptionSend => "transcription_send",
            Feature::TranscriptionReceive => "transcription_receive",
            Feature::Ocr => "ocr",
            Feature::Tts => "tts",
            Feature::Rvc => "rvc",
        }
    }
}

/// Why a switch cannot be turned on yet. The UI words each as `main_page.switch_blocked.<reason>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The local translation model is not on this PC.
    TranslationModel,
    /// ...and cannot be downloaded: another translator is the way forward.
    TranslationUnavailable,
    /// ...and is being downloaded.
    TranslationDownloading,
    /// The bundled speech recognition server lacks its model or its voice activity model.
    AsrModels,
    /// Chat reading's language is not one it reads.
    OcrLanguage,
    /// The models of chat reading's language are not on this PC.
    OcrModels,
    /// Text to speech is set to read nothing.
    TtsSource,
    /// Text to speech has no output device on a route other than the managed one.
    TtsOutputDevice,
    /// No language has a voice to read with.
    TtsModel,
    /// The voice changer's model or runtime is not chosen.
    RvcModel,
    /// The voice changer has no output device (Windows).
    RvcOutputDevice,
    /// The voice changer's route is not the managed one.
    RvcRoute,
    /// Safe mode: with the switch on, the memory the switches are predicted to use would pass the
    /// budget line (#1971, [`super::resource_budget`]).
    ResourceBudget,
}

/// Where the UI leads to provide what is missing: a settings page by its id, or one of the setup
/// steps ("translation" the translation model's review, "translator" the translator list,
/// "recognition_setup" the first-run setup's speech recognition models, "ocr_models" and
/// "tts_models" a section of their page).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Translation,
    Translator,
    Transcription,
    RecognitionSetup,
    Ocr,
    OcrModels,
    Tts,
    TtsModels,
    Rvc,
    Device,
    /// The advanced settings, where safe mode and its line are set.
    AdvancedSettings,
}

/// One switch that cannot be turned on yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The first thing missing.
    pub reason: Reason,
    /// Where it is provided; `None` when there is nothing to do but wait.
    pub action: Option<Action>,
    /// Everything missing, in the order of its settings page, when more than one thing is
    /// (text to speech only, #1314); empty otherwise.
    pub missing: Vec<Reason>,
    /// The memory and the predicted total over the line, for [`Reason::ResourceBudget`] only.
    pub over_budget: Option<OverBudget>,
}

impl Block {
    fn one(reason: Reason, action: Option<Action>) -> Self {
        Self { reason, action, missing: Vec::new(), over_budget: None }
    }
}

/// The selected local translation model, as far as the rule reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LocalTranslation {
    /// The local translator is not selected, or its model is on this PC, or the model is not one
    /// the app lists.
    #[default]
    Ready,
    /// The model is missing: whether it is being downloaded, and whether the download catalog has
    /// it (`None` while the catalog is not known).
    Missing { downloading: bool, downloadable: Option<bool> },
}

/// Chat reading's language, as far as the rule reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatReading {
    /// Supported, with its models on this PC.
    #[default]
    Ready,
    /// Not a language chat reading reads.
    Unsupported,
    /// Supported, with some of its models missing.
    ModelsMissing,
}

/// Text to speech's saved settings, as far as the rule reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speech {
    /// Both the typed text and the microphone are set to read nothing.
    pub reads_nothing: bool,
    /// The route is not the managed one and no output device is chosen.
    pub output_missing: bool,
    /// Whether some language has a voice to read with; `None` while the speech servers'
    /// settings are not known.
    pub voice_ready: Option<bool>,
}

/// The voice changer's saved settings, as far as the rule reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoiceChanger {
    /// Converted voice with RVC, a runtime and a model chosen.
    pub model_set: bool,
    /// Whether its route can carry the voice; `None` while the speech settings are not known.
    pub route_ready: Option<bool>,
    /// The voice goes to the chosen output device (Windows) rather than the managed route.
    pub uses_output_device: bool,
}

/// What the rule reads. `None` is "not known", which blocks nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    pub translation: LocalTranslation,
    /// The bundled speech recognition server lacks a model it needs.
    pub recognition_models_missing: bool,
    pub chat_reading: Option<ChatReading>,
    pub speech: Option<Speech>,
    pub voice_changer: Option<VoiceChanger>,
    /// Safe mode's line and the switches' predicted memory; None while safe mode is off or the
    /// memories' sizes are not known.
    pub budget: Option<Budget>,
}

/// The rule: the switches that cannot be turned on yet, each with its block. The order of the
/// checks within a switch is the order the start makes them in (chat reading: the language, then
/// its models) or the order of the settings page (text to speech: what to read, the output, the
/// voice).
pub fn blocks(inputs: &Inputs) -> BTreeMap<Feature, Block> {
    let mut blocks = BTreeMap::new();

    if let LocalTranslation::Missing { downloading, downloadable } = inputs.translation {
        let block = if downloading {
            Block::one(Reason::TranslationDownloading, None)
        } else if downloadable == Some(false) {
            Block::one(Reason::TranslationUnavailable, Some(Action::Translator))
        } else {
            Block::one(Reason::TranslationModel, Some(Action::Translation))
        };
        blocks.insert(Feature::Translation, block);
    }

    if inputs.recognition_models_missing {
        // The models are fixed where the switch is (#1225): the first-run setup reviews them.
        for feature in [Feature::TranscriptionSend, Feature::TranscriptionReceive] {
            blocks.insert(feature, Block::one(Reason::AsrModels, Some(Action::RecognitionSetup)));
        }
    }

    match inputs.chat_reading {
        Some(ChatReading::Unsupported) => {
            blocks.insert(Feature::Ocr, Block::one(Reason::OcrLanguage, Some(Action::Ocr)));
        }
        Some(ChatReading::ModelsMissing) => {
            blocks.insert(Feature::Ocr, Block::one(Reason::OcrModels, Some(Action::OcrModels)));
        }
        Some(ChatReading::Ready) | None => {}
    }

    if let Some(speech) = inputs.speech {
        let missing: Vec<Reason> = [
            (speech.reads_nothing, Reason::TtsSource),
            (speech.output_missing, Reason::TtsOutputDevice),
            (speech.voice_ready == Some(false), Reason::TtsModel),
        ]
        .into_iter()
        .filter_map(|(missing, reason)| missing.then_some(reason))
        .collect();
        if let Some(&reason) = missing.first() {
            let action = if reason == Reason::TtsModel { Action::TtsModels } else { Action::Tts };
            let missing = if missing.len() > 1 { missing } else { Vec::new() };
            blocks.insert(Feature::Tts, Block { reason, action: Some(action), missing, over_budget: None });
        }
    }

    if let Some(changer) = inputs.voice_changer {
        let block = if !changer.model_set {
            Some(Block::one(Reason::RvcModel, Some(Action::Rvc)))
        } else if changer.route_ready == Some(false) {
            Some(if changer.uses_output_device {
                Block::one(Reason::RvcOutputDevice, Some(Action::Tts))
            } else {
                Block::one(Reason::RvcRoute, Some(Action::Device))
            })
        } else {
            None
        };
        if let Some(block) = block {
            blocks.insert(Feature::Rvc, block);
        }
    }

    // Last: a switch that misses its setup says that first, since the setup is needed anyway.
    if let Some(budget) = &inputs.budget {
        for (feature, over) in resource_budget::over_budget(budget) {
            blocks.entry(feature).or_insert(Block { over_budget: Some(over), ..Block::one(Reason::ResourceBudget, Some(Action::AdvancedSettings)) });
        }
    }

    blocks
}

/// The answer on the wire: every switch by its id, `{"ready": true}`, or `{"ready": false,
/// "reason", "action", "missing"}` with `action` null when there is nothing to do but wait and
/// `missing` only when more than one thing is.
pub fn answer(blocks: &BTreeMap<Feature, Block>) -> Value {
    let mut answer = Map::new();
    for feature in Feature::ALL {
        let value = match blocks.get(&feature) {
            None => json!({ "ready": true }),
            Some(block) => {
                let mut value = json!({ "ready": false, "reason": block.reason, "action": block.action });
                if !block.missing.is_empty() {
                    value["missing"] = json!(block.missing);
                }
                if let Some(over) = block.over_budget {
                    value["budget"] = json!(over);
                }
                value
            }
        };
        answer.insert(feature.id().into(), value);
    }
    Value::Object(answer)
}

pub(crate) fn add(b: &mut super::routes::Builder<'_>) {
    // Reads the settings and the files only, so it answers from the start and the start-up
    // settings carry it.
    b.with(ENDPOINT, super::routes::OPEN, |core, _| super::ok(core.feature_readiness()));
}

/// The quantizations a built-in translation model is published in (`Variant::ALL` in
/// native/translate-onnx), by the names its catalog ids end with.
const TRANSLATION_VARIANTS: [&str; 4] = ["float32", "float16", "int8", "int4"];

/// The download catalog's ids of a built-in translation weight, one per variant:
/// `m2m100_418M-ct2-int8` gives `m2m100-418m-onnx-int8` and the others
/// (`translation_onnx::catalog_id`, which needs the ONNX translation; this does not). The settings
/// keep the CTranslate2 names; a model of the user's own (`user:`, and `custom:` of earlier
/// versions) has none.
pub(crate) fn translation_catalog_ids(weight: &str) -> Vec<String> {
    let Some(model) = weight.strip_suffix("-ct2-int8").filter(|_| !weight.contains(':')) else { return Vec::new() };
    let model: String = model.chars().map(|c| if c == '_' || c == '.' { '-' } else { c.to_ascii_lowercase() }).collect();
    TRANSLATION_VARIANTS.iter().map(|variant| format!("{model}-onnx-{variant}")).collect()
}

/// A text with more than white space.
fn filled(text: &str) -> bool {
    !text.trim().is_empty()
}

impl Core {
    /// The inputs of the rule, read from the settings and the files the endpoints answer from:
    /// the same values the UI used to work the blocks out from.
    pub(crate) fn readiness_inputs(&self) -> Inputs {
        let config = self.config();
        let speech_servers = config.read(keys::SPEECH_SERVER_SETTINGS);
        let voice = config.read(keys::VOICE_SETTINGS);
        Inputs {
            translation: self.local_translation_readiness(),
            recognition_models_missing: recognition_models_missing(
                &config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE),
                &config.read(keys::REALTIME_ASR_SETTINGS),
                speech_servers.profile(Profile::Asr),
            ),
            chat_reading: Some(self.chat_reading_readiness()),
            speech: Some(speech_readiness(&voice, Some(&speech_servers))),
            voice_changer: Some(voice_changer_readiness(
                &config.read(keys::DIRECT_VOICE_SETTINGS),
                Some(&voice),
                self.voice().is_some_and(|voice| voice.output_route_is_device()),
            )),
            budget: self.resource_budget(),
        }
    }

    /// `/get/data/feature_readiness`.
    pub fn feature_readiness(&self) -> Value {
        answer(&blocks(&self.readiness_inputs()))
    }

    /// The local translation model the selected translator needs, if it is missing.
    fn local_translation_readiness(&self) -> LocalTranslation {
        let config = self.config();
        if self.delivery_inputs().engine != super::languages::LOCAL_ENGINE {
            return LocalTranslation::Ready;
        }
        let weight = config.read(keys::CTRANSLATE2_WEIGHT_TYPE);
        // The models the app lists, each marked whether it is on this PC (lifecycle, downloads).
        if config.read_json(keys::SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT).get(weight.as_str()) != Some(&json!(false)) {
            return LocalTranslation::Ready;
        }
        let (downloading, downloadable) = self.translation_download_state(&weight);
        LocalTranslation::Missing { downloading, downloadable }
    }

    /// Chat reading's language and models (`/get/data/ocr_model_readiness`).
    fn chat_reading_readiness(&self) -> ChatReading {
        let readiness = self.ocr_model_readiness();
        if readiness.get("language_supported") != Some(&json!(true)) {
            return ChatReading::Unsupported;
        }
        if readiness.get("missing_models").and_then(Value::as_array).is_some_and(|missing| !missing.is_empty()) {
            return ChatReading::ModelsMissing;
        }
        ChatReading::Ready
    }
}

/// The local speech recognition on the bundled server needs the asr profile's model and its voice
/// activity model. Unknown realtime settings ask for nothing.
fn recognition_models_missing(engine: &Value, realtime: &RealtimeAsrSettings, asr: &ProfileSettings) -> bool {
    if engine.as_str() != Some(crate::languages::LOCAL_SPEECH_ENGINE) || !realtime.bundled() {
        return false;
    }
    !filled(&asr.model) || !filled(&asr.vad_model)
}

/// What text to speech misses, from its saved settings and the speech servers' profiles.
fn speech_readiness(voice: &VoiceSettings, servers: Option<&SpeechServerSettings>) -> Speech {
    Speech {
        reads_nothing: voice.mode == "off" && voice.mic_mode == "off",
        output_missing: voice.routing != "managed" && !filled(&voice.output_device),
        voice_ready: servers.map(|servers| {
            // A language reads through the bundled speech.cpp server unless its server is the
            // user's own; there it needs the profile's model. Japanese may also be read by an
            // engine the user installed, which has its own voices.
            let bundled_without_model = |profile: Profile, server: &str| server == "bundled" && !filled(&servers.profile(profile).model);
            let japanese = voice.japanese_engine != astarot_tts::settings::SPEECHCPP || !bundled_without_model(Profile::Japanese, &voice.japanese_server);
            japanese || !bundled_without_model(Profile::Multilingual, &voice.multilingual_server)
        }),
    }
}

/// What the voice changer misses, from its saved settings and the speech settings' route.
fn voice_changer_readiness(direct: &DirectSettings, voice: Option<&VoiceSettings>, uses_output_device: bool) -> VoiceChanger {
    let model_set = direct.mode == DirectMode::Converted && direct.engine == "rvc" && filled(&direct.rvc_runtime) && filled(&direct.rvc_model);
    let route_ready = voice.map(|voice| {
        if uses_output_device {
            // Windows has no managed virtual microphone: the voice goes to the chosen device.
            !voice.output_device.is_empty()
        } else {
            voice.routing == "managed"
        }
    });
    VoiceChanger { model_set, route_ready, uses_output_device }
}

/// The shortest time between two readings of the answer: a change shows within it.
const PACE: Duration = Duration::from_millis(100);

/// Sends the answer again when it changes. Every line the core sends pokes it; its own thread
/// works the answer out and sends it when it differs from the last one sent, so the switches
/// follow the settings, the downloads and the files without a request of their own. The thread
/// holds no lock of the core while it is poked, and the poke never waits.
pub(crate) struct Watch {
    state: Mutex<WatchState>,
    poked: Condvar,
}

#[derive(Default)]
struct WatchState {
    poked: bool,
    stopped: bool,
    last: Option<Value>,
}

impl Watch {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), poked: Condvar::new() })
    }

    /// Something was sent: the answer may have changed.
    pub(crate) fn poke(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.stopped {
            state.poked = true;
            self.poked.notify_one();
        }
    }

    /// The answer the UI has: the one the start-up sent. Later answers that are the same are not
    /// sent again.
    pub(crate) fn sent(&self, answer: Value) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last = Some(answer);
    }

    /// Ends the thread; pokes after it do nothing.
    pub(crate) fn stop(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stopped = true;
        self.poked.notify_all();
    }

    /// Runs the watch on a thread of its own until [`Watch::stop`] or the core is gone.
    pub(crate) fn start(self: &Arc<Self>, core: Weak<Core>) -> std::io::Result<std::thread::JoinHandle<()>> {
        let watch = Arc::clone(self);
        std::thread::Builder::new().name("feature_readiness".into()).spawn(move || watch.run(&core))
    }

    fn run(&self, core: &Weak<Core>) {
        let mut last_reading: Option<Instant> = None;
        loop {
            {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                loop {
                    if state.stopped {
                        return;
                    }
                    // The lines of a busy moment (the meters, a download's polls) are read once.
                    let wait = last_reading.map_or(Duration::ZERO, |at| PACE.saturating_sub(at.elapsed()));
                    if state.poked && wait.is_zero() {
                        break;
                    }
                    state = if state.poked {
                        self.poked.wait_timeout(state, wait).unwrap_or_else(std::sync::PoisonError::into_inner).0
                    } else {
                        self.poked.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner)
                    };
                }
                state.poked = false;
            }
            last_reading = Some(Instant::now());
            let Some(core) = core.upgrade() else { return };
            if core.shutdown_requested() {
                return;
            }
            let answer = core.feature_readiness();
            let changed = {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.stopped {
                    return;
                }
                let changed = state.last.as_ref() != Some(&answer);
                if changed {
                    state.last = Some(answer.clone());
                }
                changed
            };
            if changed {
                // The line pokes the watch again; the next answer is the same, and is not sent.
                core.run(200, ENDPOINT, answer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SettingValue;

    fn reasons(inputs: &Inputs) -> Vec<(&'static str, Reason)> {
        blocks(inputs).into_iter().map(|(feature, block)| (feature.id(), block.reason)).collect()
    }

    #[test]
    fn nothing_known_blocks_nothing() {
        assert!(blocks(&Inputs::default()).is_empty());
        let answer = answer(&blocks(&Inputs::default()));
        for feature in Feature::ALL {
            assert_eq!(answer[feature.id()], json!({ "ready": true }), "{}", feature.id());
        }
        assert_eq!(answer.as_object().unwrap().len(), 6);
    }

    #[test]
    fn a_missing_translation_model_leads_to_its_review_its_download_or_the_translators() {
        let missing = |downloading, downloadable| blocks(&Inputs { translation: LocalTranslation::Missing { downloading, downloadable }, ..Inputs::default() });
        assert_eq!(missing(false, Some(true))[&Feature::Translation], Block::one(Reason::TranslationModel, Some(Action::Translation)));
        // The catalog not known yet: the review, which says what it can.
        assert_eq!(missing(false, None)[&Feature::Translation], Block::one(Reason::TranslationModel, Some(Action::Translation)));
        assert_eq!(missing(false, Some(false))[&Feature::Translation], Block::one(Reason::TranslationUnavailable, Some(Action::Translator)));
        // On its way: nothing to press, whether or not the catalog has it.
        for downloadable in [None, Some(true), Some(false)] {
            assert_eq!(missing(true, downloadable)[&Feature::Translation], Block::one(Reason::TranslationDownloading, None));
        }
    }

    #[test]
    fn missing_recognition_models_block_both_speech_recognition_switches() {
        let inputs = Inputs { recognition_models_missing: true, ..Inputs::default() };
        assert_eq!(reasons(&inputs), [("transcription_send", Reason::AsrModels), ("transcription_receive", Reason::AsrModels)]);
        assert!(blocks(&inputs).values().all(|block| block.action == Some(Action::RecognitionSetup)));
    }

    #[test]
    fn chat_reading_follows_the_start_language_first_then_its_models() {
        let ocr = |state| blocks(&Inputs { chat_reading: Some(state), ..Inputs::default() }).remove(&Feature::Ocr);
        assert_eq!(ocr(ChatReading::Ready), None);
        assert_eq!(ocr(ChatReading::Unsupported), Some(Block::one(Reason::OcrLanguage, Some(Action::Ocr))));
        assert_eq!(ocr(ChatReading::ModelsMissing), Some(Block::one(Reason::OcrModels, Some(Action::OcrModels))));
    }

    #[test]
    fn text_to_speech_names_everything_it_misses_in_the_pages_order() {
        let tts = |speech| blocks(&Inputs { speech: Some(speech), ..Inputs::default() }).remove(&Feature::Tts);
        assert_eq!(tts(Speech { voice_ready: Some(true), ..Speech::default() }), None);
        assert_eq!(tts(Speech { voice_ready: None, ..Speech::default() }), None, "unknown voices block nothing");
        assert_eq!(tts(Speech { reads_nothing: true, voice_ready: Some(true), ..Speech::default() }), Some(Block::one(Reason::TtsSource, Some(Action::Tts))));
        assert_eq!(tts(Speech { output_missing: true, voice_ready: Some(true), ..Speech::default() }), Some(Block::one(Reason::TtsOutputDevice, Some(Action::Tts))));
        assert_eq!(tts(Speech { voice_ready: Some(false), ..Speech::default() }), Some(Block::one(Reason::TtsModel, Some(Action::TtsModels))));
        let all = tts(Speech { reads_nothing: true, output_missing: true, voice_ready: Some(false) }).unwrap();
        assert_eq!(all, Block { reason: Reason::TtsSource, action: Some(Action::Tts), missing: vec![Reason::TtsSource, Reason::TtsOutputDevice, Reason::TtsModel], over_budget: None });
        let two = tts(Speech { output_missing: true, voice_ready: Some(false), ..Speech::default() }).unwrap();
        assert_eq!((two.reason, two.action, two.missing), (Reason::TtsOutputDevice, Some(Action::Tts), vec![Reason::TtsOutputDevice, Reason::TtsModel]));
    }

    #[test]
    fn the_voice_changer_needs_its_model_then_its_route() {
        let rvc = |changer| blocks(&Inputs { voice_changer: Some(changer), ..Inputs::default() }).remove(&Feature::Rvc);
        let ready = VoiceChanger { model_set: true, route_ready: Some(true), uses_output_device: false };
        assert_eq!(rvc(ready), None);
        assert_eq!(rvc(VoiceChanger { route_ready: None, ..ready }), None, "unknown speech settings block nothing");
        assert_eq!(rvc(VoiceChanger { model_set: false, route_ready: Some(false), ..ready }), Some(Block::one(Reason::RvcModel, Some(Action::Rvc))));
        assert_eq!(rvc(VoiceChanger { route_ready: Some(false), ..ready }), Some(Block::one(Reason::RvcRoute, Some(Action::Device))));
        assert_eq!(rvc(VoiceChanger { route_ready: Some(false), uses_output_device: true, ..ready }), Some(Block::one(Reason::RvcOutputDevice, Some(Action::Tts))));
    }

    #[test]
    fn the_answer_names_each_switch_with_its_block() {
        let inputs = Inputs {
            translation: LocalTranslation::Missing { downloading: true, downloadable: None },
            speech: Some(Speech { reads_nothing: true, output_missing: true, voice_ready: Some(true) }),
            ..Inputs::default()
        };
        assert_eq!(
            answer(&blocks(&inputs)),
            json!({
                "translation": { "ready": false, "reason": "translation_downloading", "action": null },
                "transcription_send": { "ready": true },
                "transcription_receive": { "ready": true },
                "ocr": { "ready": true },
                "tts": { "ready": false, "reason": "tts_source", "action": "tts", "missing": ["tts_source", "tts_output_device"] },
                "rvc": { "ready": true },
            })
        );
    }

    #[test]
    fn safe_mode_holds_a_switch_over_the_line_after_its_setup() {
        use resource_budget::{Load, Resource, Switch};
        const GIB: u64 = 1 << 30;
        // A 5 GiB line, text to speech on with 3 GiB, the voice changer off with 2.5 GiB.
        let mut switches = [Switch::default(); 6];
        switches[4] = Switch { on: true, load: Load { vram: 3 * GIB, ram: 0 } };
        switches[5] = Switch { on: false, load: Load { vram: 5 * GIB / 2, ram: 0 } };
        let budget = Budget { vram_limit: Some(5 * GIB), ram_limit: None, switches, recognition_apart: false, left_running: Default::default() };
        let inputs = Inputs { budget: Some(budget), ..Inputs::default() };
        let over = OverBudget { resource: Resource::Vram, predicted_bytes: 11 * GIB / 2, limit_bytes: 5 * GIB };
        assert_eq!(blocks(&inputs).remove(&Feature::Rvc), Some(Block { over_budget: Some(over), ..Block::one(Reason::ResourceBudget, Some(Action::AdvancedSettings)) }));
        assert_eq!(
            answer(&blocks(&inputs))["rvc"],
            json!({ "ready": false, "reason": "resource_budget", "action": "advanced_settings",
                "budget": { "resource": "vram", "predicted_bytes": 11 * GIB / 2, "limit_bytes": 5 * GIB } })
        );
        // A missing model is said first: it is needed whatever the memory.
        let unset = Inputs { voice_changer: Some(VoiceChanger { model_set: false, route_ready: Some(true), uses_output_device: false }), ..inputs };
        assert_eq!(blocks(&unset)[&Feature::Rvc].reason, Reason::RvcModel);
        // Safe mode off (no budget): nothing is held.
        assert!(blocks(&Inputs { budget: None, ..inputs }).is_empty());
    }

    #[test]
    fn recognition_needs_both_models_of_the_bundled_server_only() {
        let asr = |model: &str, vad: &str| servers(json!({ "asr": { "model": model, "vad_model": vad } })).profile(Profile::Asr).clone();
        let realtime = |value: Value| RealtimeAsrSettings::from_stored(&value);
        let bundled = realtime(json!({ "server": "bundled" }));
        let engine = json!("SpeechCpp");
        assert!(!recognition_models_missing(&engine, &bundled, &asr("a.bin", "v.bin")));
        assert!(recognition_models_missing(&engine, &bundled, &asr("", "v.bin")));
        assert!(recognition_models_missing(&engine, &bundled, &asr("a.bin", "  ")));
        assert!(!recognition_models_missing(&engine, &realtime(json!({ "server": "external" })), &asr("", "")));
        assert!(!recognition_models_missing(&json!("Whisper"), &bundled, &asr("", "")));
        assert!(!recognition_models_missing(&engine, &realtime(json!(null)), &asr("", "")), "unknown realtime settings ask for nothing");
    }

    /// The speech servers' settings with these profiles, as their check keeps them.
    fn servers(profiles: Value) -> SpeechServerSettings {
        astarot_speech_server::settings::normalize_settings(&json!({ "profiles": profiles })).unwrap()
    }

    #[test]
    fn speech_reads_its_saved_settings_as_the_tts_page_does() {
        let voice = |values: Value| {
            let mut voice = json!({ "mode": "original", "mic_mode": "off", "routing": "managed", "output_device": "" });
            voice.as_object_mut().unwrap().extend(values.as_object().unwrap().clone());
            VoiceSettings::read_fields(&voice).unwrap()
        };
        let with_models = servers(json!({ "japanese": { "model": "ja.gguf" }, "multilingual": { "model": "m.gguf" } }));
        assert_eq!(speech_readiness(&voice(json!({})), Some(&with_models)), Speech { voice_ready: Some(true), ..Speech::default() });
        assert!(speech_readiness(&voice(json!({ "mode": "off" })), None).reads_nothing);
        for values in [json!({ "mode": "translated" }), json!({ "mode": "off", "mic_mode": "original" })] {
            assert!(!speech_readiness(&voice(values), None).reads_nothing);
        }
        assert!(speech_readiness(&voice(json!({ "routing": "external", "output_device": " " })), None).output_missing);
        assert!(!speech_readiness(&voice(json!({ "routing": "external", "output_device": "Speakers" })), None).output_missing);
        assert!(!speech_readiness(&voice(json!({ "routing": "managed" })), None).output_missing);
        assert_eq!(speech_readiness(&voice(json!({})), None).voice_ready, None);
        // No bundled voice has its model.
        let none = servers(json!({ "japanese": { "model": "" }, "multilingual": {} }));
        assert_eq!(speech_readiness(&voice(json!({})), Some(&none)).voice_ready, Some(false));
        // One language with its model is enough, as is a server of the user's own or an engine the user installed.
        assert_eq!(speech_readiness(&voice(json!({})), Some(&servers(json!({ "multilingual": { "model": "m.gguf" } })))).voice_ready, Some(true));
        assert_eq!(speech_readiness(&voice(json!({ "japanese_server": "external" })), Some(&none)).voice_ready, Some(true));
        assert_eq!(speech_readiness(&voice(json!({ "multilingual_server": "external" })), Some(&none)).voice_ready, Some(true));
        assert_eq!(speech_readiness(&voice(json!({ "japanese_engine": "voicevox" })), Some(&none)).voice_ready, Some(true));
    }

    #[test]
    fn the_voice_changer_reads_its_saved_settings_and_the_route() {
        use crate::config::SettingValue;
        let saved = json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "/r/python", "rvc_model": "/m/voice.pth" });
        let direct = DirectSettings::from_stored(&saved);
        let speech = |values: Value| VoiceSettings::read_fields(&values).unwrap();
        let managed = speech(json!({ "routing": "managed", "output_device": "" }));
        assert_eq!(voice_changer_readiness(&direct, Some(&managed), false), VoiceChanger { model_set: true, route_ready: Some(true), uses_output_device: false });
        for (key, value) in [("mode", "original"), ("engine", "seed_vc"), ("rvc_runtime", ""), ("rvc_runtime", "  "), ("rvc_model", "")] {
            let mut changed = saved.clone();
            changed[key] = json!(value);
            assert!(!voice_changer_readiness(&DirectSettings::from_stored(&changed), Some(&managed), false).model_set, "{key}: {value:?}");
        }
        assert!(!voice_changer_readiness(&DirectSettings::from_stored(&json!(null)), None, false).model_set);
        let device = speech(json!({ "routing": "external", "output_device": "Cable" }));
        assert_eq!(voice_changer_readiness(&direct, Some(&device), false).route_ready, Some(false));
        assert_eq!(voice_changer_readiness(&direct, Some(&device), true).route_ready, Some(true));
        assert_eq!(voice_changer_readiness(&direct, Some(&managed), true).route_ready, Some(false));
        assert_eq!(voice_changer_readiness(&direct, None, true).route_ready, None);
    }

    #[test]
    fn a_built_in_weight_is_listed_by_the_catalog_ids_of_its_variants() {
        assert_eq!(
            translation_catalog_ids("m2m100_418M-ct2-int8"),
            ["m2m100-418m-onnx-float32", "m2m100-418m-onnx-float16", "m2m100-418m-onnx-int8", "m2m100-418m-onnx-int4"]
        );
        assert_eq!(translation_catalog_ids("nllb-200-distilled-1.3B-ct2-int8")[2], "nllb-200-distilled-1-3b-onnx-int8");
        for weight in ["user:abc-ct2-int8", "custom:x-ct2-int8", "m2m100_418M", ""] {
            assert!(translation_catalog_ids(weight).is_empty(), "{weight}");
        }
    }

    /// The ids are the ones the ONNX translation installs.
    #[cfg(feature = "onnx-translation")]
    #[test]
    fn the_catalog_ids_are_the_onnx_translations() {
        for weight in crate::languages::TRANSLATION_WEIGHTS {
            for id in translation_catalog_ids(weight) {
                assert_eq!(super::super::translation_onnx::weight_of_catalog_id(&id).map(|(of, _)| of), Some(weight), "{id}");
            }
        }
    }

    #[test]
    fn the_watch_sends_only_what_changed_and_stops() {
        let watch = Watch::new();
        watch.sent(json!({ "a": 1 }));
        watch.poke();
        assert!(watch.state.lock().unwrap().poked);
        watch.stop();
        watch.poke();
        let state = watch.state.lock().unwrap();
        assert!(state.stopped);
        assert_eq!(state.last, Some(json!({ "a": 1 })));
    }
}
