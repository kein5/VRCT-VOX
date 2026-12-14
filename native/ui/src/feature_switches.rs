//! The six feature switches of the control panel, in the shipping app's order and under its
//! names: Translation, Mic input, Listening, Chat reading, Text to speech and Voice changer.
//!
//! The rules are the shipping app's (`MainFunctionSwitch.tsx`, `useMainFunction.ts`,
//! `useVoiceControls.ts`, `switchBlocks.ts`):
//!
//! - A switch shows the state the core reports and keeps none of its own. A press asks the
//!   core; until the core answers, the switch is pending and takes no other press, except
//!   that a start still on its way can be taken back.
//! - A switch that is off and misses something it needs is blocked: the core says why and
//!   where it is provided (`/get/data/feature_readiness`). A press then turns nothing on and
//!   says the reason instead. A switch that is on, or on its way, is never blocked, so it can
//!   always be turned off.
//! - A refusal is said with its code's words, and the switch goes back to the core's state.
//! - Mic input says what it is doing under its name, shows the level it hears, and says that
//!   it is still on while Mute is on: Mute silences the output, not the recognition.
//!
//! Nothing is sent before the core is ready, and nothing is turned on by drawing the switches:
//! only a press sends a request.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use astarot_core::config::keys;
use astarot_i18n::keys::{main_page, realtime as realtime_text, voice_ui};
use astarot_i18n::{Key, tr};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::io_flow::format_bytes;
use crate::realtime::{RealtimeController, RealtimePhase, RealtimeSnapshot};
use crate::settings_frame::PageId;

/// How often the switches' state is read while they are shown.
pub const POLL_EVERY: Duration = Duration::from_millis(1000);
/// How often Mic input's level is read while it listens.
pub const LEVEL_EVERY: Duration = Duration::from_millis(500);
/// How long a press waits for the core to report the state it asked for.
pub const SWITCH_WAITS: Duration = Duration::from_millis(5000);
/// The level at which Mic input's meter is full (`mic_threshold_max` of the shipping UI).
pub const LEVEL_MAX: f64 = 2000.0;

/// The code of a switch the core answered "off" for when it was asked to turn it on.
const NOT_TURNED_ON: &str = "switch_not_turned_on";

/// One of the six switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    Translation,
    MicInput,
    Listening,
    ChatReading,
    Tts,
    Rvc,
}

impl Feature {
    /// Every switch, in the order of the shipping app's main screen.
    pub const ALL: [Feature; 6] =
        [Feature::Translation, Feature::MicInput, Feature::Listening, Feature::ChatReading, Feature::Tts, Feature::Rvc];

    /// The switch's id in the core's answers (`/get/data/feature_readiness`).
    pub fn id(self) -> &'static str {
        match self {
            Feature::Translation => "translation",
            Feature::MicInput => "transcription_send",
            Feature::Listening => "transcription_receive",
            Feature::ChatReading => "ocr",
            Feature::Tts => "tts",
            Feature::Rvc => "rvc",
        }
    }

    /// The switch's name, as on the shipping app's main screen.
    pub fn label(self) -> Key {
        match self {
            Feature::Translation => main_page::TRANSLATION,
            Feature::MicInput => main_page::TRANSCRIPTION_SEND,
            Feature::Listening => main_page::TRANSCRIPTION_RECEIVE,
            Feature::ChatReading => main_page::OCR,
            Feature::Tts => main_page::TTS,
            Feature::Rvc => main_page::RVC,
        }
    }

    /// The settings page of the feature.
    pub fn page(self) -> PageId {
        match self {
            Feature::Translation => PageId::Translation,
            Feature::MicInput | Feature::Listening => PageId::Transcription,
            Feature::ChatReading => PageId::Ocr,
            Feature::Tts => PageId::Tts,
            Feature::Rvc => PageId::Rvc,
        }
    }
}

/// Why a switch cannot be turned on yet, as the core says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The first thing missing (`main_page.switch_blocked.<reason>`).
    pub reason: String,
    /// Where it is provided; none when there is nothing to do but wait.
    pub action: Option<String>,
    /// Everything missing, when more than one thing is.
    pub missing: Vec<String>,
    /// Safe mode's hold (`resource_budget`, #1971): the memory, the predicted total and the limit.
    pub budget: Option<Budget>,
}

/// The memory a switch held by safe mode would pass the limit of, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// `vram` or `ram`.
    pub vram: bool,
    pub predicted_bytes: u64,
    pub limit_bytes: u64,
}

impl Budget {
    fn parse(value: &Value) -> Option<Self> {
        let vram = match value.get("resource")?.as_str()? {
            "vram" => true,
            "ram" => false,
            _ => return None,
        };
        Some(Self { vram, predicted_bytes: value.get("predicted_bytes")?.as_u64()?, limit_bytes: value.get("limit_bytes")?.as_u64()? })
    }
}

impl Block {
    fn parse(value: &Value) -> Option<Self> {
        if value.get("ready").and_then(Value::as_bool) != Some(false) {
            return None;
        }
        let reason = value.get("reason")?.as_str()?.to_owned();
        let action = value.get("action").and_then(Value::as_str).map(str::to_owned);
        let missing = value
            .get("missing")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>())
            .filter(|items| items.len() > 1)
            .unwrap_or_default();
        let budget = value.get("budget").and_then(Budget::parse);
        Some(Self { reason, action, missing, budget })
    }

    /// The reason in the UI language. Text to speech names everything it misses at once.
    pub fn words(&self) -> String {
        if !self.missing.is_empty() {
            let items: Vec<String> = self
                .missing
                .iter()
                .filter_map(|item| Key::find(&format!("main_page.switch_blocked_items.{item}")))
                .map(|key| key.to_string())
                .collect();
            if items.len() == self.missing.len() {
                let separator = main_page::switch_blocked_items::SEPARATOR.to_string();
                return tr!(main_page::switch_blocked::TTS_MISSING, items = items.join(&separator)).to_string();
            }
        }
        if let (Some(budget), "resource_budget") = (self.budget, self.reason.as_str()) {
            let (predicted, limit) = (format_bytes(Some(budget.predicted_bytes)), format_bytes(Some(budget.limit_bytes)));
            return if budget.vram {
                tr!(main_page::switch_blocked::RESOURCE_BUDGET_VRAM, predicted = predicted, limit = limit).to_string()
            } else {
                tr!(main_page::switch_blocked::RESOURCE_BUDGET_RAM, predicted = predicted, limit = limit).to_string()
            };
        }
        match Key::find(&format!("main_page.switch_blocked.{}", self.reason)).filter(|key| key.variables().is_empty()) {
            Some(key) => key.to_string(),
            // A reason newer than this screen: its code, so that it can be looked up.
            None => self.reason.clone(),
        }
    }

    /// The settings page that provides what is missing, for the button under the reason.
    pub fn page(&self, feature: Feature) -> PageId {
        match self.action.as_deref() {
            Some("translation" | "translator") => PageId::Translation,
            Some("transcription" | "recognition_setup") => PageId::Transcription,
            Some("ocr" | "ocr_models") => PageId::Ocr,
            Some("tts" | "tts_models") => PageId::Tts,
            Some("rvc") => PageId::Rvc,
            Some("device") => PageId::Device,
            Some("advanced_settings") => PageId::AdvancedSettings,
            _ => feature.page(),
        }
    }
}

/// A press the core refused, or one this screen could not make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchRefusal {
    pub feature: Feature,
    /// The core's code, or the name of one of this screen's own reasons.
    pub code: String,
}

impl SwitchRefusal {
    /// The refusal in the UI language: the words of the code where it has some, otherwise the
    /// code and the settings page to check, as the shipping app's notice says it.
    pub fn words(&self) -> String {
        let names = [
            format!("voice_ui.errors.{}", self.code),
            format!("voice.input_errors.{}", self.code),
            format!("realtime_toggle.{}", self.code),
            format!("voice_ui.{}", self.code),
            format!("backend_errors.{}", self.code),
        ];
        if let Some(key) = names.iter().find_map(|name| Key::find(name)).filter(|key| key.variables().is_empty()) {
            return key.to_string();
        }
        let page = self.feature.page().label().to_string();
        format!("{} · {}", self.code, tr!(voice_ui::CHECK_SETTINGS, page = page))
    }
}

/// What one switch shows.
#[derive(Debug, Clone, PartialEq)]
pub struct SwitchView {
    pub feature: Feature,
    pub on: bool,
    /// A press is on its way to the core.
    pub pending: bool,
    /// The press on its way turns it on. A start can be taken back; a stop cannot.
    pub starting: bool,
    /// The press waits for the core's first answers and was not sent yet: a second press
    /// takes it back, whichever switch it is.
    pub waiting: bool,
    /// Why it cannot be turned on; only while it is off and nothing is on its way.
    pub block: Option<Block>,
    /// What it is doing, under its name.
    pub status: Option<Key>,
    /// How full Mic input's meter is, 0 to 1, while it hears the microphone.
    pub level: Option<f32>,
}

impl SwitchView {
    /// A press on an active or queued input stops or cancels it.
    pub fn starts_capture(&self) -> bool {
        matches!(self.feature, Feature::MicInput | Feature::Listening | Feature::ChatReading)
            && !self.on && !self.pending && self.block.is_none()
    }

    /// Whether a press does something now: turns it on or off, takes a start back, or says why
    /// it cannot be turned on. A request on its way that cannot be taken back takes no press.
    pub fn pressable(&self) -> bool {
        !self.pending || self.waiting || (self.starting && matches!(self.feature, Feature::MicInput | Feature::Tts | Feature::Rvc))
    }
}

/// A switch the core turns on and off with one answer: `true` or `false`.
#[derive(Default)]
struct CoreSwitch {
    on: bool,
    slot: RequestSlot,
    /// What the press on its way asked for.
    asked: Option<bool>,
}

/// A switch whose state arrives apart from the answer to its press.
#[derive(Debug, Default, Clone, Copy)]
struct Asked(Option<(bool, Instant)>);

impl Asked {
    fn pending(self, actual: bool, now: Instant) -> bool {
        self.0.is_some_and(|(target, at)| target != actual && now.saturating_duration_since(at) < SWITCH_WAITS)
    }

    fn target(self) -> Option<bool> {
        self.0.map(|(target, _)| target)
    }

    /// The core reports `actual`: a press that asked for it has arrived and is over. Kept
    /// longer, it would read as on its way again when the state changes for another reason.
    fn observe(&mut self, actual: bool) {
        if self.target() == Some(actual) {
            self.0 = None;
        }
    }
}

/// The voice changer, as `/get/data/direct_voice_state` reports it.
#[derive(Debug, Default, Clone, PartialEq)]
struct DirectState {
    known: bool,
    requested: bool,
    pending: bool,
    stopping: bool,
    converted: bool,
    /// The saved direct voice settings.
    settings: Value,
    /// Whether direct voice goes to a chosen output device (Windows) and not the managed route.
    to_device: bool,
    /// Why the conversion ended by itself, by its code.
    error: Option<String>,
    /// The core's number for this report, which orders the reports.
    observation: Option<u128>,
}

impl DirectState {
    fn parse(value: &Value) -> Self {
        let flag = |name: &str| value.get(name).and_then(Value::as_bool) == Some(true);
        Self {
            known: value.get("observation_id").and_then(Value::as_str).is_some_and(|id| !id.is_empty()),
            requested: flag("requested"),
            pending: flag("pending"),
            stopping: flag("stopping"),
            converted: value.get("mode").and_then(Value::as_str) == Some("converted"),
            settings: value.get("settings").cloned().unwrap_or(Value::Null),
            to_device: value.get("output_route").and_then(Value::as_str) == Some("device"),
            error: value.get("error").and_then(Value::as_str).filter(|code| !code.is_empty()).map(str::to_owned),
            observation: value.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse().ok()),
        }
    }

    fn busy(&self) -> bool {
        self.requested || self.pending || self.stopping
    }

    /// The options of a converted RVC voice from the saved settings (`rvcStartOptions.ts`), or
    /// none while its model or runtime is not chosen.
    fn rvc_options(&self) -> Option<Value> {
        let settings = &self.settings;
        let saved = |name: &str| settings.get(name).and_then(Value::as_str).filter(|text| !text.is_empty());
        if saved("mode") != Some("converted") || saved("engine") != Some("rvc") {
            return None;
        }
        let (runtime, model) = (saved("rvc_runtime")?, saved("rvc_model")?);
        Some(json!({
            "engine": "rvc",
            "runtime": runtime,
            "model": model,
            "index": settings.get("rvc_index").cloned().unwrap_or(Value::Null),
            "pitch": settings.get("rvc_pitch").cloned().unwrap_or(Value::Null),
            "index_rate": settings.get("rvc_index_rate").cloned().unwrap_or(Value::Null),
            "device": saved("rvc_device").unwrap_or("auto"),
            "threads": settings.get("rvc_threads").and_then(Value::as_u64).unwrap_or(0),
            "highpass": settings.get("rvc_highpass").and_then(Value::as_bool).unwrap_or(true),
        }))
    }
}

/// What the switches read from outside themselves each frame.
pub struct SwitchInputs<'a> {
    /// The voice pipeline's state: Translation, Mic input and Text to speech are its switches.
    pub realtime: Option<&'a RealtimeSnapshot>,
    /// Whether Mute is on.
    pub muted: bool,
}

/// The six switches over a [`CoreLink`].
#[derive(Default)]
pub struct FeatureSwitches {
    /// The blocks the core last answered, by switch id.
    blocks: HashMap<String, Block>,
    readiness: RequestSlot,
    direct: DirectState,
    direct_read: RequestSlot,
    listening: CoreSwitch,
    chat_reading: CoreSwitch,
    translation: Asked,
    tts: Asked,
    /// The voice changer's start, in two steps: the microphone to convert, then the start.
    rvc_sources: RequestSlot,
    rvc_request: RequestSlot,
    /// The input the voice changer's page chose.
    rvc_source: Option<Value>,
    /// The microphone's captions, and what the recorder hears in their place.
    captions: Value,
    captions_read: RequestSlot,
    recorder_level: Option<f64>,
    recorder_read: RequestSlot,
    asked: Option<Instant>,
    level_asked: Option<Instant>,
    /// How often the captions are read now ([`Self::poll`]).
    level_every: Duration,
    /// Whether the core has answered what the switches miss, and the voice changer's state:
    /// before both, a press that turns a switch on waits.
    readiness_known: bool,
    /// The switches a press asked to turn on before the core's answers were in, in the order
    /// they were pressed.
    queued: Vec<Feature>,
    /// The voice changer's request on its way is a stop.
    rvc_stopping: bool,
    /// Listening's answer to a press stands until the captions' state has been read after it.
    listening_held: bool,
    /// The voice pipeline's last error seen, to tell a new one.
    seen_error: Option<String>,
    was_ready: bool,
    refusal: Option<SwitchRefusal>,
    /// The blocked switch whose reason is shown: the one last pressed.
    explained: Option<Feature>,
}

impl FeatureSwitches {
    pub fn new() -> Self {
        Self::default()
    }

    fn see_readiness(&mut self, link: &CoreLink) -> bool {
        let ready = link.is_ready();
        if ready != self.was_ready {
            // The core came or went: the four switches it keeps for one run are off again, and
            // nothing asked before waits for an answer.
            *self = Self { was_ready: ready, ..Self::default() };
        }
        ready
    }

    /// Once a frame: takes the answers that came and reads the state again when it is due.
    /// Sends nothing before the core is ready.
    pub fn poll(&mut self, link: &CoreLink, now: Instant, inputs: &SwitchInputs<'_>) {
        let ready = self.see_readiness(link);
        if let Some(reply) = self.readiness.poll(link)
            && let Ok(Value::Object(answer)) = reply.outcome
        {
            self.blocks = answer.iter().filter_map(|(id, value)| Some((id.clone(), Block::parse(value)?))).collect();
            self.readiness_known = true;
        }
        if let Some(reply) = self.direct_read.poll(link)
            && let Ok(state) = reply.outcome
        {
            self.take_direct(&state);
        }
        if let Some(reply) = self.captions_read.poll(link)
            && let Ok(state) = reply.outcome
        {
            self.captions = state;
            self.listening_held = false;
        }
        // The voice pipeline's switches: a press is over once the core reports what it asked
        // for, and when the pipeline says that it failed.
        if let Some(snap) = inputs.realtime {
            self.translation.observe(snap.translation_enabled);
            self.tts.observe(snap.tts_enabled);
            if snap.last_error != self.seen_error {
                self.seen_error.clone_from(&snap.last_error);
                if snap.last_error.is_some() {
                    self.translation = Asked::default();
                    self.tts = Asked::default();
                }
            }
        }
        if let Some(reply) = self.recorder_read.poll(link)
            && let Ok(levels) = reply.outcome
        {
            self.recorder_level = levels.get("mic").and_then(Value::as_f64).filter(|level| *level >= 0.0);
        }
        for (feature, switch) in [(Feature::Listening, &mut self.listening), (Feature::ChatReading, &mut self.chat_reading)] {
            if let Some(reply) = switch.slot.poll(link) {
                let asked = switch.asked.take();
                if feature == Feature::Listening {
                    // Its answer stands until the captions are read after it. A read on its
                    // way was asked before the answer and may tell the state before the press:
                    // it is dropped, and the captions are read again.
                    self.listening_held = true;
                    self.captions_read.cancel();
                    self.level_asked = None;
                }
                match reply.outcome {
                    Ok(on) => {
                        switch.on = on.as_bool().unwrap_or(switch.on);
                        // Asked to turn on and answered "off": the core did not start it. Why
                        // it did not comes on a line of its own, which this screen does not
                        // hear yet, so the refusal names the page to check.
                        if asked == Some(true) && !switch.on {
                            self.refusal = Some(SwitchRefusal { feature, code: NOT_TURNED_ON.to_owned() });
                        }
                    }
                    Err(error) => {
                        let code = error.error_code().unwrap_or("request_failed").to_owned();
                        self.refusal = Some(SwitchRefusal { feature, code });
                    }
                }
            }
        }
        self.take_rvc_answers(link);
        if !ready {
            return;
        }
        // The core's own state of the two switches it keeps: it also turns them off by itself
        // (a changed engine stops Listening), which no answer to a press tells.
        // Listening runs on one of two paths. The recorder's keeps the setting on; realtime
        // captions turn the setting off and say in their own state that the speaker is asked for.
        let config = link.backend().core().config();
        if !self.listening.slot.is_pending() && !self.listening_held {
            let captions = self.captions.get("speaker").and_then(|speaker| speaker.get("requested")).and_then(Value::as_bool);
            self.listening.on = config.read(keys::ENABLE_TRANSCRIPTION_RECEIVE) || captions == Some(true);
        }
        if !self.chat_reading.slot.is_pending() {
            self.chat_reading.on = config.read(keys::ENABLE_OCR_CAPTURE);
        }
        if self.asked.is_none_or(|asked| now.saturating_duration_since(asked) >= POLL_EVERY) {
            self.asked = Some(now);
            if !self.readiness.is_pending() {
                self.readiness.send(link, &endpoint::get_data("feature_readiness"), None);
            }
            if !self.direct_read.is_pending() {
                self.direct_read.send(link, &endpoint::get_data("direct_voice_state"), None);
            }
        }
        // The captions' state: every second for Listening, and twice as often while Mic input
        // is on or on its way, for its words and its level. The recorder's level only then.
        let mic_runs = inputs.realtime.is_some_and(mic_on_or_pending);
        if !mic_runs {
            self.recorder_level = None;
        }
        let every = if mic_runs { LEVEL_EVERY } else { POLL_EVERY };
        self.level_every = every;
        if self.level_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= every) {
            self.level_asked = Some(now);
            if !self.captions_read.is_pending() {
                self.captions_read.send(link, &endpoint::get_data("realtime_asr_state"), None);
            }
            if mic_runs && !self.recorder_read.is_pending() {
                self.recorder_read.send(link, &endpoint::get_data("recorder_level"), None);
            }
        }
    }

    /// Takes a report of the voice changer, unless a newer one was taken already. A conversion
    /// that ended by itself says why, once.
    fn take_direct(&mut self, state: &Value) {
        let new = DirectState::parse(state);
        if let (Some(seen), Some(now)) = (self.direct.observation, new.observation)
            && now < seen
        {
            return;
        }
        if let Some(code) = new.error.clone().filter(|_| new.error != self.direct.error) {
            self.refusal = Some(SwitchRefusal { feature: Feature::Rvc, code });
        }
        self.direct = new;
    }

    /// How long until [`Self::poll`] has something to read, for a frame to be drawn then.
    pub fn next_poll(&self, now: Instant) -> Duration {
        let due = |asked: Option<Instant>, every: Duration| {
            asked.map_or(Duration::ZERO, |asked| (asked + every).saturating_duration_since(now))
        };
        // The captions are due as often as [`Self::poll`] last read them: twice a second
        // only while Mic input shows its level.
        due(self.asked, POLL_EVERY).min(due(self.level_asked, self.level_every))
    }

    fn take_rvc_answers(&mut self, link: &CoreLink) {
        if let Some(reply) = self.rvc_sources.poll(link) {
            // The input chosen on the voice changer's page, while the core lists it; else the
            // one the core prefers.
            let chosen = self.rvc_source.clone();
            let source = reply.outcome.ok().and_then(|sources| {
                let failed = sources.get("error").is_some_and(|error| !error.is_null());
                if failed {
                    return None;
                }
                let listed = |id: &Value| sources.get("sources").and_then(Value::as_array).is_some_and(|list| list.iter().any(|source| source.get("id") == Some(id)));
                chosen.filter(listed).or_else(|| sources.get("preferred").filter(|preferred| !preferred.is_null()).cloned())
            });
            match (source, self.direct.rvc_options()) {
                (Some(source), Some(options)) => {
                    let request = json!({ "source": source, "mode": "converted", "options": options });
                    self.rvc_request.send(link, &endpoint::run("start_direct_voice"), Some(&request));
                }
                _ => self.refuse_rvc_not_ready(),
            }
        }
        if let Some(reply) = self.rvc_request.poll(link) {
            self.rvc_stopping = false;
            match reply.outcome {
                Ok(state) => self.take_direct(&state),
                Err(error) => {
                    let code = error.error_code().unwrap_or("voice_request_failed").to_owned();
                    self.refusal = Some(SwitchRefusal { feature: Feature::Rvc, code });
                }
            }
        }
    }

    fn refuse_rvc_not_ready(&mut self) {
        let code = if self.direct.to_device { "rvc_not_ready_device" } else { "rvc_not_ready" };
        self.refusal = Some(SwitchRefusal { feature: Feature::Rvc, code: code.to_owned() });
    }

    /// What one switch shows now.
    pub fn view(&self, feature: Feature, inputs: &SwitchInputs<'_>, now: Instant) -> SwitchView {
        let snap = inputs.realtime;
        // On, a press on its way, and whether that press turns it on.
        let (on, pending, starting) = match feature {
            Feature::Translation => {
                let on = snap.is_some_and(|snap| snap.translation_enabled);
                let pending = self.translation.pending(on, now);
                (on, pending, pending && self.translation.target() == Some(true))
            }
            Feature::MicInput => {
                let on = snap.is_some_and(|snap| snap.mic_active);
                let stopping = snap.is_some_and(|snap| snap.phase == RealtimePhase::Stopping);
                let pending = stopping || snap.is_some_and(|snap| snap.mic_request_pending || snap.phase == RealtimePhase::Starting);
                (on, pending, pending && !stopping)
            }
            Feature::Listening | Feature::ChatReading => {
                let switch = if feature == Feature::Listening { &self.listening } else { &self.chat_reading };
                let pending = switch.slot.is_pending();
                (switch.on, pending, pending && switch.asked == Some(true))
            }
            Feature::Tts => {
                let on = snap.is_some_and(|snap| snap.tts_enabled);
                let pending = self.tts.pending(on, now);
                (on, pending, pending && self.tts.target() == Some(true))
            }
            Feature::Rvc => {
                let on = self.direct.converted && self.direct.requested;
                let asked = self.rvc_sources.is_pending() || self.rvc_request.is_pending() || self.queued.contains(&Feature::Rvc);
                let stopping = self.rvc_stopping || (self.direct.converted && self.direct.stopping);
                let pending = asked || stopping || (self.direct.converted && self.direct.pending);
                (on, pending, pending && !stopping)
            }
        };
        let waiting = self.queued.contains(&feature);
        let pending = pending || waiting;
        let starting = starting || waiting;
        let block = (!on && !pending).then(|| self.blocks.get(feature.id()).cloned()).flatten();
        let mic_runs = feature == Feature::MicInput && snap.is_some_and(mic_on_or_pending);
        let (status, level) = if mic_runs { self.mic_status(on, inputs) } else { (None, None) };
        SwitchView { feature, on, pending, starting, waiting, block, status, level }
    }

    /// Every switch, in order.
    pub fn views(&self, inputs: &SwitchInputs<'_>, now: Instant) -> Vec<SwitchView> {
        Feature::ALL.iter().map(|feature| self.view(*feature, inputs, now)).collect()
    }

    /// Mic input's words under its name and its level: from the captions while they run, and
    /// otherwise from the recorder while it recognizes the microphone.
    fn mic_status(&self, on: bool, inputs: &SwitchInputs<'_>) -> (Option<Key>, Option<f32>) {
        let session = self.captions.get("mic");
        let state = session.and_then(|session| session.get("state")).and_then(Value::as_str);
        let failed = inputs.realtime.is_some_and(|snap| snap.phase == RealtimePhase::Error);
        let words = match state {
            Some("starting") => Some(realtime_text::STATE_STARTING),
            Some("failed") => Some(realtime_text::SWITCH_FAILED),
            _ if failed => Some(realtime_text::SWITCH_FAILED),
            Some("ready") => Some(realtime_text::STATE_HEARING),
            _ if self.recorder_level.is_some() => Some(realtime_text::STATE_HEARING),
            _ => None,
        };
        let hearing = words == Some(realtime_text::STATE_HEARING);
        let level = hearing
            .then(|| {
                let captions = session.filter(|_| state == Some("ready")).and_then(|session| session.get("level"));
                captions.and_then(Value::as_f64).or(self.recorder_level)
            })
            .flatten()
            .filter(|level| level.is_finite())
            .map(|level| (level / LEVEL_MAX).clamp(0.0, 1.0) as f32);
        // Muted, it still recognizes: said in place of "hearing", not of a start or a failure.
        let words = if on && inputs.muted && (hearing || words.is_none()) { Some(main_page::MIC_INPUT_MUTED) } else { words };
        (words, if on { level } else { None })
    }

    /// A switch was pressed. Turns it on or off through the core, takes a start back, or, for
    /// a blocked switch, shows why it cannot be turned on. True when a request was sent.
    pub fn press(
        &mut self,
        feature: Feature,
        link: &CoreLink,
        realtime: Option<&RealtimeController>,
        inputs: &SwitchInputs<'_>,
        now: Instant,
    ) -> bool {
        if !self.see_readiness(link) {
            return false;
        }
        let view = self.view(feature, inputs, now);
        self.refusal = None;
        // Turning a switch on needs the core's answer of what it misses first, and the voice
        // changer its own state: before them a press would be sent where the panel would have
        // said why not. The press waits for them, and is made once they are in
        // ([`Self::take_queued`]). Turning off never waits.
        // A second press on the switch that waits takes the press back: nothing was sent yet.
        if self.queued.contains(&feature) {
            self.queued.retain(|queued| *queued != feature);
            return false;
        }
        if !view.on && !view.pending && !self.is_known() {
            // Each switch waits on its own: a press on another one takes nothing away.
            self.queued.push(feature);
            self.asked = None;
            return false;
        }
        if view.block.is_some() {
            // Blocked: nothing is turned on. The reason is shown, and hidden by a second press.
            self.explained = if self.explained == Some(feature) { None } else { Some(feature) };
            return false;
        }
        self.explained = None;
        if !view.pressable() {
            return false;
        }
        match feature {
            Feature::Translation => {
                let Some(realtime) = realtime else { return false };
                self.translation = Asked(Some((!view.on, now)));
                realtime.set_translation_enabled(!view.on);
            }
            Feature::MicInput => {
                let Some(realtime) = realtime else { return false };
                // On, or a start on its way: the press stops it. Only "stop" takes a start back.
                if view.on || view.pending {
                    realtime.stop_mic_pipeline();
                } else {
                    realtime.start_mic_pipeline();
                }
            }
            Feature::Tts => {
                let Some(realtime) = realtime else { return false };
                // A press while an "on" is on its way takes it back.
                let target = !(view.on || (view.pending && self.tts.0.is_some_and(|(target, _)| target)));
                self.tts = Asked(Some((target, now)));
                realtime.set_tts_enabled(target);
            }
            Feature::Listening | Feature::ChatReading => {
                let (switch, name) = if feature == Feature::Listening {
                    (&mut self.listening, "transcription_receive")
                } else {
                    (&mut self.chat_reading, "ocr_capture")
                };
                switch.asked = Some(!view.on);
                switch.slot.send(link, &endpoint::set_enabled(name, !view.on), None);
            }
            Feature::Rvc => {
                if view.on || view.pending {
                    self.rvc_sources.cancel();
                    self.rvc_stopping = true;
                    self.rvc_request.send(link, &endpoint::run("stop_direct_voice"), None);
                    self.take_rvc_answers(link);
                } else if self.direct.busy() {
                    // The input is busy with another direct voice.
                    self.refusal = Some(SwitchRefusal { feature, code: "input_conflict".into() });
                    return false;
                } else if !self.direct.known || self.direct.rvc_options().is_none() {
                    self.refuse_rvc_not_ready();
                    return false;
                } else {
                    self.rvc_sources.send(link, &endpoint::get_data("direct_voice_sources"), None);
                }
            }
        }
        true
    }

    /// Drop pending intents and poll the core again after a stop on either screen.
    pub(crate) fn cancel_project_starts(&mut self) {
        let source = self.rvc_source.take();
        *self = Self { rvc_source: source, was_ready: self.was_ready, ..Self::default() };
    }

    /// Whether any press waits for the core's first answers.
    pub fn has_queued(&self) -> bool {
        !self.queued.is_empty()
    }

    /// Whether a press of `feature` waits for the core's first answers.
    pub fn is_queued(&self, feature: Feature) -> bool {
        self.queued.contains(&feature)
    }

    /// Why `feature` cannot turn on, as its view would say with no press of it waiting: a press
    /// that waits counts as on its way, and the view says no reason then.
    pub fn block_unqueued(&mut self, feature: Feature, inputs: &SwitchInputs<'_>, now: Instant) -> Option<Block> {
        let queued = std::mem::take(&mut self.queued);
        let block = self.view(feature, inputs, now).block;
        self.queued = queued;
        block
    }

    /// Takes back the press of `feature` that waits for the core's first answers: it was
    /// started or stopped another way since, and the press would undo that.
    pub fn forget_queued(&mut self, feature: Feature) {
        self.queued.retain(|queued| *queued != feature);
    }

    /// Whether a press still waits for an answer of the core. While one does, the answers are
    /// taken also with no panel open ([`Self::poll`]): the voice changer starts in two steps,
    /// and the second is sent when the first is answered.
    pub fn is_waiting(&self) -> bool {
        !self.queued.is_empty()
            || self.rvc_sources.is_pending()
            || self.rvc_request.is_pending()
            || self.listening.slot.is_pending()
            || self.chat_reading.slot.is_pending()
    }

    /// Whether the core's answers a press needs are in: what each switch misses, and the voice
    /// changer's state.
    pub fn is_known(&self) -> bool {
        self.readiness_known && self.direct.known
    }

    /// The switches a press asked to turn on before the core's answers were in, once they are,
    /// in the order they were pressed: their host makes each press again, with everything it
    /// needs. A press that waited means "turn on": a switch that is on by now, or has a press
    /// on its way, is left as it is, where a press would turn it off.
    pub fn take_queued(&mut self, inputs: &SwitchInputs<'_>, now: Instant) -> Vec<Feature> {
        if !self.is_known() {
            return Vec::new();
        }
        let queued = std::mem::take(&mut self.queued);
        queued
            .into_iter()
            .filter(|feature| {
                let view = self.view(*feature, inputs, now);
                !view.on && !view.pending
            })
            .collect()
    }

    /// What the press on its way asked of Translation or Text to speech, for whatever else
    /// presses the same switch (a hotkey) to start from.
    pub fn asked_of(&self, feature: Feature) -> Option<bool> {
        match feature {
            Feature::Translation => self.translation.target(),
            Feature::Tts => self.tts.target(),
            _ => None,
        }
    }

    /// Another control asked the core to turn Translation or Text to speech on or off (a
    /// switch of the settings, a hotkey): the panel's switch waits for the same answer.
    pub fn note_asked(&mut self, feature: Feature, target: bool, now: Instant) {
        match feature {
            Feature::Translation => self.translation = Asked(Some((target, now))),
            Feature::Tts => self.tts = Asked(Some((target, now))),
            _ => {}
        }
    }

    /// Takes away the refusal of `feature`'s last press: something else says it better (the
    /// core's own notice of why Chat reading did not start).
    pub fn dismiss_refusal(&mut self, feature: Feature) {
        if self.refusal.as_ref().is_some_and(|refusal| refusal.feature == feature) {
            self.refusal = None;
        }
    }

    /// The refusal of the last press, until the next press.
    pub fn refusal(&self) -> Option<&SwitchRefusal> {
        self.refusal.as_ref()
    }

    /// The blocked switch whose reason is shown.
    pub fn explained(&self) -> Option<Feature> {
        self.explained
    }

    /// Shows why `feature` cannot turn on, as a press of the blocked switch does, without taking
    /// it away when it is shown already: for a press from the tray, which opens the panel.
    pub fn explain(&mut self, feature: Feature) {
        self.explained = Some(feature);
    }

    /// The input the voice changer's page chose, by its id; none leaves it to the one the core
    /// prefers. The switch starts the conversion with it, as the page's Start does.
    pub fn set_rvc_source(&mut self, source: Option<Value>) {
        self.rvc_source = source;
    }

    /// How many of the six are on, for the panel's state line.
    pub fn on_count(&self, inputs: &SwitchInputs<'_>, now: Instant) -> usize {
        self.views(inputs, now).iter().filter(|view| view.on).count()
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, readiness: &Value, direct: &Value, captions: &Value) {
        if let Value::Object(answer) = readiness {
            self.blocks = answer.iter().filter_map(|(id, value)| Some((id.clone(), Block::parse(value)?))).collect();
        }
        self.direct = DirectState::parse(direct);
        self.captions = captions.clone();
        self.readiness_known = true;
    }

    /// Shows or hides a blocked switch's reason, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn explain_for_test(&mut self, feature: Option<Feature>) {
        self.explained = feature;
    }
}

fn mic_on_or_pending(snap: &RealtimeSnapshot) -> bool {
    snap.backend_exit_code.is_none()
        && (snap.mic_active
            || snap.mic_request_pending
            || matches!(snap.phase, RealtimePhase::Starting | RealtimePhase::Stopping))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_inputs() -> SwitchInputs<'static> {
        SwitchInputs { realtime: None, muted: false }
    }

    #[test]
    fn the_switches_are_the_shipping_six_in_order() {
        let ids: Vec<&str> = Feature::ALL.iter().map(|feature| feature.id()).collect();
        assert_eq!(ids, ["translation", "transcription_send", "transcription_receive", "ocr", "tts", "rvc"]);
        let _language = astarot_i18n::testing::use_language("en");
        let names: Vec<String> = Feature::ALL.iter().map(|feature| feature.label().to_string()).collect();
        assert_eq!(
            names,
            ["Translation", "Mic input", "Listening", "Chat reading (OCR)", "Text to speech (TTS)", "Voice changer (RVC)"]
        );
    }

    #[test]
    fn a_switch_that_misses_something_is_blocked_only_while_it_is_off() {
        let mut switches = FeatureSwitches::new();
        let readiness = json!({
            "translation": { "ready": true },
            "ocr": { "ready": false, "reason": "ocr_models", "action": "ocr_models" },
            "rvc": { "ready": false, "reason": "rvc_model", "action": "rvc" },
        });
        let running = json!({ "observation_id": "3", "requested": true, "mode": "converted" });
        switches.set_for_test(&readiness, &running, &Value::Null);
        let now = Instant::now();
        let views = switches.views(&no_inputs(), now);
        assert_eq!(views[0].block, None);
        let ocr = views[3].block.clone().expect("chat reading is blocked");
        assert_eq!(ocr.page(Feature::ChatReading), PageId::Ocr);
        // The voice changer runs: it is on, so it is not blocked and can be turned off.
        assert!(views[5].on);
        assert_eq!(views[5].block, None);
    }

    #[test]
    fn a_block_is_said_in_the_shipping_words_and_text_to_speech_names_all_it_misses() {
        let _language = astarot_i18n::testing::use_language("en");
        let one = Block::parse(&json!({ "ready": false, "reason": "asr_models", "action": "recognition_setup" })).unwrap();
        assert_eq!(one.words(), main_page::switch_blocked::ASR_MODELS.to_string());
        assert_eq!(one.page(Feature::MicInput), PageId::Transcription);

        let several = Block::parse(&json!({
            "ready": false, "reason": "tts_source", "action": "tts", "missing": ["tts_source", "tts_model"],
        }))
        .unwrap();
        assert_eq!(
            several.words(),
            "Text to speech still needs what to read aloud, a voice model. Set them up in Settings → Text to speech (TTS)."
        );
        // One thing missing is said by its own sentence.
        let single = Block::parse(&json!({ "ready": false, "reason": "tts_model", "action": "tts_models", "missing": ["tts_model"] }))
            .unwrap();
        assert_eq!(single.words(), main_page::switch_blocked::TTS_MODEL.to_string());
        // A reason this screen does not know is shown by its code, and leads to the feature's page.
        let unknown = Block::parse(&json!({ "ready": false, "reason": "made_up", "action": null })).unwrap();
        assert_eq!(unknown.words(), "made_up");
        assert_eq!(unknown.page(Feature::Tts), PageId::Tts);
        assert_eq!(Block::parse(&json!({ "ready": true })), None);
    }

    #[test]
    fn safe_modes_hold_names_the_memory_the_predicted_use_and_the_limit() {
        let _language = astarot_i18n::testing::use_language("en");
        const GIB: u64 = 1024 * 1024 * 1024;
        let held = Block::parse(&json!({
            "ready": false, "reason": "resource_budget", "action": "advanced_settings",
            "budget": { "resource": "vram", "predicted_bytes": 11 * GIB / 2, "limit_bytes": 5 * GIB },
        }))
        .unwrap();
        assert_eq!(held.budget, Some(Budget { vram: true, predicted_bytes: 11 * GIB / 2, limit_bytes: 5 * GIB }));
        assert_eq!(held.words(), tr!(main_page::switch_blocked::RESOURCE_BUDGET_VRAM, predicted = "5.5 GB", limit = "5.0 GB").to_string());
        assert!(held.words().contains("5.5 GB") && held.words().contains("5.0 GB"), "{}", held.words());
        assert_eq!(held.page(Feature::Rvc), PageId::AdvancedSettings);
        let ram = Block::parse(&json!({
            "ready": false, "reason": "resource_budget", "action": "advanced_settings",
            "budget": { "resource": "ram", "predicted_bytes": GIB, "limit_bytes": GIB / 2 },
        }))
        .unwrap();
        assert_eq!(ram.words(), tr!(main_page::switch_blocked::RESOURCE_BUDGET_RAM, predicted = "1.0 GB", limit = "512 MB").to_string());
        // Without its numbers the hold is still said, in its general words.
        let bare = Block::parse(&json!({ "ready": false, "reason": "resource_budget", "action": "advanced_settings" })).unwrap();
        assert_eq!(bare.words(), main_page::switch_blocked::RESOURCE_BUDGET.to_string());
    }

    #[test]
    fn the_voice_changer_starts_only_with_a_saved_rvc_model_and_runtime() {
        let saved = |settings: Value| DirectState::parse(&json!({ "observation_id": "1", "settings": settings }));
        assert_eq!(saved(json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "rvc" })).rvc_options(), None);
        assert_eq!(saved(json!({ "mode": "passthrough", "engine": "rvc", "rvc_runtime": "r", "rvc_model": "m" })).rvc_options(), None);
        let options = saved(json!({
            "mode": "converted", "engine": "rvc", "rvc_runtime": "rvc", "rvc_model": "voice.pth", "rvc_pitch": 3,
        }))
        .rvc_options()
        .expect("ready");
        // The worker's own defaults stand in for what was never saved.
        assert_eq!(options["device"], "auto");
        assert_eq!(options["threads"], 0);
        assert_eq!(options["highpass"], true);
        assert_eq!(options["pitch"], 3);
        assert_eq!(options["model"], "voice.pth");
    }

    #[test]
    fn a_refusal_is_said_in_its_codes_words_or_with_the_page_to_check() {
        let _language = astarot_i18n::testing::use_language("en");
        let known = SwitchRefusal { feature: Feature::Rvc, code: "rvc_not_ready".into() };
        assert_eq!(known.words(), voice_ui::RVC_NOT_READY.to_string());
        let unknown = SwitchRefusal { feature: Feature::ChatReading, code: "made_up_code".into() };
        assert!(unknown.words().starts_with("made_up_code · "), "{}", unknown.words());
        assert!(unknown.words().contains("Chat reading"), "{}", unknown.words());
    }

    #[test]
    fn a_press_waits_for_the_state_it_asked_for_and_gives_up_after_a_while() {
        let now = Instant::now();
        let asked = Asked(Some((true, now)));
        assert!(asked.pending(false, now + Duration::from_millis(100)));
        assert!(!asked.pending(true, now + Duration::from_millis(100)), "the core reports what was asked for");
        assert!(!asked.pending(false, now + SWITCH_WAITS), "not answered in time: the switch is the core's again");
        assert!(!Asked::default().pending(false, now));
    }

    #[test]
    fn a_press_is_over_once_the_core_reports_what_it_asked_for() {
        let now = Instant::now();
        let mut asked = Asked(Some((true, now)));
        asked.observe(false);
        assert_eq!(asked.target(), Some(true), "still on its way");
        asked.observe(true);
        assert_eq!(asked.target(), None);
        // The state changing again for another reason is not a press on its way.
        assert!(!asked.pending(false, now + Duration::from_millis(100)));
    }

    #[test]
    fn an_older_report_of_the_voice_changer_is_left_out_and_a_conversion_that_ended_says_why() {
        let mut switches = FeatureSwitches::new();
        switches.take_direct(&json!({ "observation_id": "20", "requested": false, "mode": "converted" }));
        // Read before the stop, answered after it.
        switches.take_direct(&json!({ "observation_id": "19", "requested": true, "mode": "converted" }));
        assert!(!switches.view(Feature::Rvc, &no_inputs(), Instant::now()).on, "the older report changes nothing");
        assert_eq!(switches.refusal(), None);

        switches.take_direct(&json!({ "observation_id": "21", "requested": false, "mode": "converted", "error": "vc_backend_failed" }));
        let refusal = switches.refusal().expect("the conversion ended by itself").clone();
        assert_eq!((refusal.feature, refusal.code.as_str()), (Feature::Rvc, "vc_backend_failed"));
        // Said once: the same error in the next report is not a new refusal.
        switches.refusal = None;
        switches.take_direct(&json!({ "observation_id": "22", "requested": false, "mode": "converted", "error": "vc_backend_failed" }));
        assert_eq!(switches.refusal(), None);
    }

    #[test]
    fn only_a_start_on_its_way_can_be_taken_back() {
        let view = |feature, on, pending, starting| SwitchView { feature, on, pending, starting, waiting: false, block: None, status: None, level: None };
        assert!(view(Feature::MicInput, false, true, true).pressable());
        assert!(view(Feature::Tts, false, true, true).pressable());
        assert!(!view(Feature::Tts, true, true, false).pressable(), "a stop on its way takes no second press");
        assert!(!view(Feature::Listening, false, true, true).pressable(), "Listening's start cannot be taken back");
        // A press that still waits was not sent: any switch takes it back.
        assert!(SwitchView { waiting: true, ..view(Feature::Listening, false, true, true) }.pressable());
        assert!(view(Feature::Listening, true, false, false).pressable());
    }

    #[test]
    fn a_press_that_waits_hides_the_reason_but_the_reason_is_still_found() {
        let now = Instant::now();
        let mut switches = FeatureSwitches { queued: vec![Feature::MicInput], ..FeatureSwitches::default() };
        let block = Block { reason: "transcription_model".into(), action: None, missing: Vec::new(), budget: None };
        switches.blocks.insert(Feature::MicInput.id().to_owned(), block.clone());
        // The waiting press counts as on its way: the view says no reason.
        let view = switches.view(Feature::MicInput, &no_inputs(), now);
        assert!(view.waiting && view.pending && view.block.is_none());
        // Without it, the switch is blocked, and the press still waits.
        assert_eq!(switches.block_unqueued(Feature::MicInput, &no_inputs(), now), Some(block));
        assert!(switches.is_queued(Feature::MicInput));
        // Taken back, it is gone.
        switches.forget_queued(Feature::MicInput);
        assert!(!switches.is_queued(Feature::MicInput));
    }

    #[test]
    fn a_press_that_waited_only_turns_a_switch_on() {
        let now = Instant::now();
        let known = |switches: &mut FeatureSwitches, direct: Value| switches.set_for_test(&json!({}), &direct, &Value::Null);
        // Nothing is given back before the core's answers are in.
        let mut switches = FeatureSwitches { queued: vec![Feature::MicInput, Feature::Rvc], ..FeatureSwitches::default() };
        assert_eq!(switches.take_queued(&no_inputs(), now), []);
        assert_eq!(switches.queued, [Feature::MicInput, Feature::Rvc], "each switch waits on its own");
        // Still off once they are: the press is made.
        known(&mut switches, json!({ "observation_id": "1" }));
        assert_eq!(switches.take_queued(&no_inputs(), now), [Feature::MicInput, Feature::Rvc]);
        assert_eq!(switches.queued, []);
        // Turned on by something else meanwhile: a press now would turn it off, so none is made.
        let mut switches = FeatureSwitches { queued: vec![Feature::MicInput, Feature::Rvc], ..FeatureSwitches::default() };
        known(&mut switches, json!({ "observation_id": "1", "mode": "converted", "requested": true }));
        assert!(switches.view(Feature::Rvc, &no_inputs(), now).on);
        assert_eq!(switches.take_queued(&no_inputs(), now), [Feature::MicInput]);
        assert_eq!(switches.queued, []);
        // The same while its start is on its way.
        let mut switches = FeatureSwitches { queued: vec![Feature::MicInput, Feature::Rvc], ..FeatureSwitches::default() };
        known(&mut switches, json!({ "observation_id": "1", "mode": "converted", "pending": true }));
        assert_eq!(switches.take_queued(&no_inputs(), now), [Feature::MicInput]);
    }

    #[test]
    fn the_next_read_is_due_as_often_as_the_captions_are_read() {
        let now = Instant::now();
        let switches = FeatureSwitches { asked: Some(now), level_asked: Some(now), level_every: POLL_EVERY, ..FeatureSwitches::default() };
        assert_eq!(switches.next_poll(now), POLL_EVERY, "no frame twice a second while nothing shows a level");
        let switches = FeatureSwitches { level_every: LEVEL_EVERY, ..switches };
        assert_eq!(switches.next_poll(now), LEVEL_EVERY);
    }
}
