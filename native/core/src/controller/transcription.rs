//! Speech recognition (#278): the microphone and speaker switches, the volume meters, the cloud
//! engines' keys and their start-up check, mic mute sync and device changes.
//!
//! Port of the recorder parts of [`src-python/controller.py`] (`setEnable/DisableTranscription*`,
//! `setEnable/DisableCheck*Threshold`, `_start*Locked`, `micMessage`, `speakerMessage`,
//! `progressBar*Energy`, `_audioPipelineFailed*`, `_disableAudioAfterDeviceLossLocked`,
//! `_setTranscriptionCredential`, `_setEndpointCredential` for the custom server, the engine
//! check of `init`) and of [`model.py`] (`_AudioDeviceSession`). The recorder, the engines and
//! realtime recognition are in `native/transcription`; realtime recognition is wired in
//! [`super::realtime_asr`].
//!
//! Locks: a source's lock is the audio devices' (`_audioLock`); the recorder of a source is
//! changed only under it. Nothing here logs recognised text, audio or a key.
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

use super::audio_devices::{CaptureOwner, Reopened, Source, SourceGuard};
use super::messages::{Guard, Recognized};
use super::routes::{Builder, OPEN, WAIT};
use super::{Core, ok};
use crate::errors::{ErrorReply, UiErrorCode};
use crate::protocol::Reply;
use crate::protocol::input::{TranscriptionOff, TranscriptionOn, Trimmed};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, TryLockError, Weak};
use astarot_audio_routing::identity::{Device, capture_key};
use astarot_transcription::providers::{self, Candidate, Engine, Recognizer};
use astarot_transcription::diagnostics::{Diagnostics, Event as Diagnosed, Stage};
use astarot_transcription::recorder::{Event, Failure, Hold, Recorder, Settings};
use crate::config::{Setting, keys};

/// The Whisper APIs whose models come from `/models` (`TRANSCRIPTION_API_ENGINES`).
const COMPATIBLE_ENGINES: [&str; 3] = ["Groq_Whisper", "OpenAI_Whisper", "Custom_Whisper"];

pub(crate) fn index(source: Source) -> usize {
    match source {
        Source::Mic => 0,
        Source::Speaker => 1,
    }
}

pub(crate) fn direction(source: Source) -> &'static str {
    match source {
        Source::Mic => "send",
        Source::Speaker => "receive",
    }
}

/// `_audioFlags`.
pub(crate) fn flags(source: Source) -> (Setting<bool>, Setting<bool>) {
    match source {
        Source::Mic => (keys::ENABLE_TRANSCRIPTION_SEND, keys::ENABLE_CHECK_ENERGY_SEND),
        Source::Speaker => (keys::ENABLE_TRANSCRIPTION_RECEIVE, keys::ENABLE_CHECK_ENERGY_RECEIVE),
    }
}

/// The recorder's settings of a source (`MIC_*`, `SPEAKER_*`).
struct RecorderKeys {
    threshold: Setting<i64>,
    automatic_threshold: Setting<bool>,
    record_timeout: Setting<i64>,
    phrase_timeout: Setting<i64>,
    max_phrases: Setting<i64>,
    avg_logprob: Setting<f64>,
    no_speech_prob: Setting<f64>,
    enable_vad: Setting<bool>,
}

fn recorder_keys(source: Source) -> RecorderKeys {
    match source {
        Source::Mic => RecorderKeys {
            threshold: keys::MIC_THRESHOLD,
            automatic_threshold: keys::MIC_AUTOMATIC_THRESHOLD,
            record_timeout: keys::MIC_RECORD_TIMEOUT,
            phrase_timeout: keys::MIC_PHRASE_TIMEOUT,
            max_phrases: keys::MIC_MAX_PHRASES,
            avg_logprob: keys::MIC_AVG_LOGPROB,
            no_speech_prob: keys::MIC_NO_SPEECH_PROB,
            enable_vad: keys::MIC_ENABLE_VAD,
        },
        Source::Speaker => RecorderKeys {
            threshold: keys::SPEAKER_THRESHOLD,
            automatic_threshold: keys::SPEAKER_AUTOMATIC_THRESHOLD,
            record_timeout: keys::SPEAKER_RECORD_TIMEOUT,
            phrase_timeout: keys::SPEAKER_PHRASE_TIMEOUT,
            max_phrases: keys::SPEAKER_MAX_PHRASES,
            avg_logprob: keys::SPEAKER_AVG_LOGPROB,
            no_speech_prob: keys::SPEAKER_NO_SPEECH_PROB,
            enable_vad: keys::SPEAKER_ENABLE_VAD,
        },
    }
}

/// The model list and the chosen model of a recognition service (`SELECTABLE_<ENGINE>_MODEL_LIST`,
/// `SELECTED_<ENGINE>_MODEL`); `None` for an engine without models.
pub(crate) fn model_keys(engine: &str) -> Option<(Setting<Vec<Value>>, Setting<Option<String>>)> {
    match engine {
        "Groq_Whisper" => Some((keys::SELECTABLE_GROQ_WHISPER_MODEL_LIST, keys::SELECTED_GROQ_WHISPER_MODEL)),
        "OpenAI_Whisper" => Some((keys::SELECTABLE_OPENAI_WHISPER_MODEL_LIST, keys::SELECTED_OPENAI_WHISPER_MODEL)),
        "Custom_Whisper" => Some((keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, keys::SELECTED_CUSTOM_WHISPER_MODEL)),
        "Deepgram" => Some((keys::SELECTABLE_DEEPGRAM_MODEL_LIST, keys::SELECTED_DEEPGRAM_MODEL)),
        _ => None,
    }
}

/// The recognition language table as one value, for the engines.
fn table() -> &'static Value {
    static TABLE: OnceLock<Value> = OnceLock::new();
    TABLE.get_or_init(|| Value::Object(crate::languages::transcription().clone()))
}

/// The recorder of one source (`_AudioDeviceSession`).
#[derive(Default)]
struct Legacy {
    recorder: Option<Recorder>,
    transcript: bool,
    energy: bool,
    /// The device the running capture has open.
    active: Option<Device>,
    /// Stopped recorders whose engine request ran past the stop's wait (`_cleanup_workers`):
    /// a handoff waits for them.
    lingering: Vec<Recorder>,
}

/// Why the recorder could not start.
enum StartError {
    /// `TranscriptionStartError`: the engine could not be made (`/set/enable/transcription_*`).
    Engine(UiErrorCode),
    /// The device could not be opened, or there was none.
    Device,
}

/// What a reconfiguration did.
#[allow(clippy::large_enum_variant)]
enum Reconfigured {
    Unchanged,
    /// Running on this device; `previous` is what to tell the UI it moved from.
    Running { device: Device, previous: Option<Device> },
    Off,
}

/// The recognition area.
pub struct Transcription {
    core: OnceLock<Weak<Core>>,
    legacy: [Mutex<Legacy>; 2],
    /// The capture revision of each source's recorder: events of an older one are dropped.
    revisions: [AtomicU64; 2],
    /// `message_delivery`: a revoked epoch refuses what was admitted before. Each source's
    /// recorder reads its epoch too, and drops what it heard before a revocation (RR-02).
    epochs: [Arc<AtomicU64>; 2],
    /// Whether mic mute sync holds the microphone back now.
    mic_paused: Arc<AtomicBool>,
    /// Even while open, odd while muted. A connection belongs to just one value.
    pub(super) mic_boundary: Arc<astarot_transcription::realtime::session::MuteBoundary>,
    /// How many times mute sync has been lost. Mic input's ON carries the count it arrived with
    /// (`_mute_sync_losses`), so a loss that comes while it waits makes it stale (RR-03).
    mute_sync_losses: AtomicU64,
    /// How many times mute sync had been lost when Mic input last started: a loss since then
    /// stopped Mic input, and Settings does not turn it on again as it closes (#1999). Only a
    /// start that turned it on counts, not one that failed or found it on.
    mic_on_losses: AtomicU64,
    pub(crate) realtime: super::realtime_asr::Realtime,
    /// `utterance_diagnostics`: the speech timings of both paths, summed up in `process.log`
    /// (decision 15).
    pub(crate) diagnostics: Diagnostics,
}

impl Transcription {
    pub(crate) fn new(config: &crate::config::Config) -> Arc<Transcription> {
        Arc::new_cyclic(|area: &Weak<Transcription>| {
            let area = area.clone();
            let log = Arc::new(move |line: &str| {
                if let Some(core) = area.upgrade().and_then(|area| area.core()) {
                    core.step(line);
                }
            });
            Transcription {
                core: OnceLock::new(),
                legacy: [Mutex::default(), Mutex::default()],
                revisions: [AtomicU64::new(0), AtomicU64::new(0)],
                epochs: [Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0))],
                mic_paused: Arc::new(AtomicBool::new(false)),
                mic_boundary: Arc::default(),
                mute_sync_losses: AtomicU64::new(0),
                mic_on_losses: AtomicU64::new(0),
                realtime: super::realtime_asr::Realtime::new(config),
                diagnostics: Diagnostics::new(log),
            }
        })
    }

    /// How many times mute sync has been lost ([`Core::lose_mute_sync`]).
    pub(crate) fn mute_sync_losses(&self) -> u64 {
        self.mute_sync_losses.load(Ordering::SeqCst)
    }

    /// Whether mute sync was lost after a start of `source` took `losses`: only Mic input follows
    /// it (RR-03).
    fn mute_sync_lost_since(&self, source: Source, losses: u64) -> bool {
        source == Source::Mic && self.mute_sync_losses() != losses
    }

    /// Whether an ON of `source` that arrived when mute sync had been lost `losses` times is
    /// Settings' resume as it closes, after a loss since Mic input last started: the loss stopped
    /// Mic input, and only the user turns it on again (#1999).
    pub(crate) fn resume_declined(&self, source: Source, settings_resume: bool, losses: u64) -> bool {
        source == Source::Mic && settings_resume && self.mic_on_losses.load(Ordering::SeqCst) < losses
    }

    /// Mic input started, from a request that took `losses` when it came and turned it on: its
    /// switch's ON, or on the realtime path Settings' start too. A resume that comes after it is not declined until
    /// mute sync is lost again ([`Self::resume_declined`]).
    pub(crate) fn mic_started(&self, source: Source, losses: u64) {
        if source == Source::Mic {
            self.mic_on_losses.fetch_max(losses, Ordering::SeqCst);
        }
    }

    /// What mic mute sync tells the microphone's recognition (#1355): the core gives these to the
    /// adapters when it makes them.
    pub(crate) fn mic_mute_hooks(self: &Arc<Self>) -> super::MicMuteHooks {
        let area = Arc::downgrade(self);
        let held_back = Arc::new(move |held| {
            if let Some(area) = area.upgrade() {
                // Decision 55 (`_applyMuteStatusLocked`): when VRChat starts holding the
                // microphone back, what it had admitted is not delivered, even once the mute is
                // lifted. Called on the first report and on each change, under the mute lock. The
                // recorder is paused before the epoch moves, and when VRChat lets go after a mute
                // the epoch moves again before the pause is lifted (RR-02, `Hold::epoch`). Audio
                // whose epoch the recorder read before that second move then carries an epoch
                // that is no longer current, even with the pause read after VRChat let go. A
                // microphone message is refused while VRChat holds the microphone back, so the
                // second move drops nothing admitted in the mute. A first report that VRChat
                // holds nothing back follows no pause, and nothing moves.
                if held {
                    if !area.mic_paused.swap(true, Ordering::SeqCst) {
                        area.mic_boundary.advance();
                    }
                    area.revoke(Source::Mic);
                } else if area.mic_paused.load(Ordering::SeqCst) {
                    area.revoke(Source::Mic);
                    area.mic_paused.store(false, Ordering::SeqCst);
                    area.mic_boundary.advance();
                }
            }
        });
        let area = Arc::downgrade(self);
        let sync_lost = Arc::new(move || {
            // Called under the mute lock: the stop runs on its own thread.
            if let Some(core) = area.upgrade().and_then(|area| area.core()) {
                core.lose_mute_sync();
                std::thread::spawn(move || core.after_mute_sync_lost());
            }
        });
        super::MicMuteHooks { held_back, sync_lost }
    }

    fn core(&self) -> Option<Arc<Core>> {
        self.core.get().and_then(Weak::upgrade)
    }

    fn legacy(&self, source: Source) -> std::sync::MutexGuard<'_, Legacy> {
        self.legacy[index(source)].lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `message_delivery.revoke`.
    pub(crate) fn revoke(&self, source: Source) {
        self.epochs[index(source)].fetch_add(1, Ordering::SeqCst);
    }

    /// Makes the running recorder's revision old while `recognising` says the switch is on, so
    /// what it hands in from then on is dropped (RR-01, #1999). The revision moves only from the
    /// value read before the switch was found on. When something moved it in between, such as
    /// another off that has left a volume meter running with the newer revision, the switch is
    /// read again, and that meter keeps its revision once the switch is off.
    fn cut_off_recognition(&self, source: Source, recognising: impl Fn() -> bool) {
        let revision = &self.revisions[index(source)];
        let mut seen = revision.load(Ordering::SeqCst);
        while recognising() {
            match revision.compare_exchange(seen, seen + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return,
                Err(now) => seen = now,
            }
        }
    }

    /// `_messagePublicationGuard`: still current while the epoch holds (the mute is checked by
    /// the message pipeline itself).
    pub(crate) fn publication_guard(self: &Arc<Self>, source: Source) -> Guard {
        self.guard_for(source, self.epochs[index(source)].load(Ordering::SeqCst))
    }

    /// Current while `epoch` is still the source's: the batch guard of a recorder's transcript,
    /// made from the epoch its audio was heard in (the `_publication_guard` a batch carried).
    fn guard_for(self: &Arc<Self>, source: Source, epoch: u64) -> Guard {
        let area = Arc::downgrade(self);
        Arc::new(move || area.upgrade().is_some_and(|area| area.epochs[index(source)].load(Ordering::SeqCst) == epoch))
    }

    /// How loud a source's recorder hears its device while it recognises (#1622): the loudest
    /// piece of audio in the last half second ([`Recorder::level`]). `None` while it does not
    /// recognise (off, the volume meter alone, or realtime captions in its place), and while it is
    /// being changed: a start or a stop can wait seconds for an engine, and the screens do not.
    fn recorder_level(&self, source: Source) -> Option<u32> {
        let legacy = match self.legacy[index(source)].try_lock() {
            Ok(legacy) => legacy,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        let recorder = legacy.recorder.as_ref().filter(|recorder| legacy.transcript && recorder.running())?;
        Some(recorder.level())
    }

    /// `stop_for_handoff`: stops the recorder; false when its device was not confirmed released
    /// or an engine request of a stopped recorder still runs.
    pub(crate) fn stop_legacy(&self, source: Source) -> bool {
        let mut legacy = self.legacy(source);
        legacy.transcript = false;
        legacy.energy = false;
        legacy.active = None;
        self.revisions[index(source)].fetch_add(1, Ordering::SeqCst);
        self.stop_recorder(source, &mut legacy)
    }

    /// `_stop`: stops the recorder and waits up to `TranscriptionPorts::recorder_stop_wait` (15 s) for an
    /// engine request in flight (decision 15 (1)); its result is dropped. A request still running
    /// is kept until it ends, and the answer is false until then, as it is when the device was not
    /// confirmed released.
    fn stop_recorder(&self, source: Source, legacy: &mut Legacy) -> bool {
        let core = self.core();
        let stopped = match legacy.recorder.take() {
            Some(mut recorder) => {
                let wait = core.as_ref().map_or(astarot_transcription::recorder::STOP_WAIT, |core| core.services().transcription.recorder_stop_wait);
                let stopped = recorder.stop_within(wait);
                if !recorder.settled() {
                    if let Some(core) = &core {
                        core.step(&format!("{}: an engine request did not end within the stop's wait", source.as_str()));
                    }
                    legacy.lingering.push(recorder);
                }
                stopped
            }
            None => true,
        };
        legacy.lingering.retain(|recorder| !recorder.settled());
        stopped && legacy.lingering.is_empty()
    }
}

impl CaptureOwner for Transcription {
    fn reconfigure(&self, source: Source, target: &astarot_audio_routing::identity::Device, previous: Option<&Device>) -> Reopened {
        let Some(core) = self.core() else { return Reopened::Unchanged };
        let (transcript, energy) = flags(source);
        let (transcript, energy) = (core.config().read(transcript), core.config().read(energy));
        match core.reconfigure(source, Some(transcript), Some(energy), Some(Some(target.clone())), previous.cloned()) {
            Ok(Reconfigured::Running { device, previous }) => match previous {
                Some(previous) if capture_key(Some(&previous)) != capture_key(Some(&device)) => {
                    Reopened::Moved(Box::new(device), Box::new(previous))
                }
                _ => Reopened::On(Box::new(device)),
            },
            Ok(Reconfigured::Unchanged) => match self.legacy(source).active.clone() {
                Some(device) => Reopened::On(Box::new(device)),
                None => Reopened::Unchanged,
            },
            Ok(Reconfigured::Off) | Err(_) => {
                core.terminal_failure(source);
                Reopened::Off
            }
        }
    }

    fn device_lost(&self, source: Source) {
        if let Some(core) = self.core() {
            core.disable_after_device_loss(source);
        }
    }

    fn active_device(&self, source: Source) -> Option<Device> {
        self.legacy(source).active.clone()
    }
}

impl Core {
    pub(crate) fn transcription(&self) -> &Arc<Transcription> {
        &self.transcription
    }

    /// The device the recorder of `source` has open, while its capture runs: for recognition or
    /// for the meter, which share it. `None` while the recorder is being moved, which has none
    /// open then; the caller does not wait for the move, which can wait for an engine's answer.
    pub(crate) fn recorder_device(&self, source: Source) -> Option<Device> {
        match self.transcription.legacy[index(source)].try_lock() {
            Ok(legacy) => legacy.active.clone(),
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner().active.clone(),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// `_realtimeToggles`: the main switches start realtime recognition (Linux always, Windows
    /// with the local engine) instead of the recorder.
    pub(crate) fn realtime_toggles(&self) -> bool {
        match self.config().environment().platform {
            crate::config::Platform::Linux => true,
            crate::config::Platform::Windows => {
                self.config().read(keys::SELECTED_TRANSCRIPTION_ENGINE).unwrap_or_default() == crate::languages::LOCAL_SPEECH_ENGINE
            }
        }
    }

    /// `_disableTranscriptionAfterPipelineErrorLocked`: both switches off, told to the UI.
    pub(crate) fn disable_after_pipeline_error(&self, source: Source) {
        // What the recorder still reports is stale from here on.
        self.transcription.revisions[index(source)].fetch_add(1, Ordering::SeqCst);
        let (transcript_key, energy_key) = flags(source);
        let config = self.config();
        let (transcript, energy) = (config.read(transcript_key), config.read(energy_key));
        let _ = config.write_json(transcript_key, json!(false));
        let _ = config.write_json(energy_key, json!(false));
        if transcript {
            self.transcription.revoke(source);
        }
        self.run(200, &format!("/set/disable/transcription_{}", direction(source)), json!(false));
        if energy {
            self.run(200, &format!("/set/disable/check_{}_threshold", source.as_str()), json!(false));
            self.run(200, &format!("/run/check_{}_volume", source.as_str()), json!(0));
        }
    }

    /// `_audioTerminalFailureLocked`: off and told, unless already off.
    fn terminal_failure(&self, source: Source) {
        let (transcript, energy) = flags(source);
        if self.config().read(transcript) || self.config().read(energy) {
            self.disable_after_pipeline_error(source);
        }
    }

    /// `_disableAudioAfterDeviceLossLocked` (the source's lock is held).
    fn disable_after_device_loss(&self, source: Source) {
        self.audio_devices().advance_generation(source);
        self.disable_after_pipeline_error(source);
        self.transcription.stop_legacy(source);
    }

    fn notify_device_error(&self, source: Source) {
        self.audio_devices().notify_device_missing(source);
    }

    /// `AudioPipelineFailure.to_notification`, with `cause` when the engine said why it failed
    /// (`TRANSCRIPTION_API_*`). `error_code` stays what Python sent.
    fn failure_payload(source: Source, failure: Failure) -> Value {
        let message = ErrorReply::new(failure.code, Value::Null).body()["message"].clone();
        let mut payload = json!({
            "text": "",
            "language": null,
            "recognition_error": true,
            "error_code": failure.code.as_str(),
            "stage": failure.stage,
            "source": source.as_str(),
            "message": message,
            "recoverable": false,
        });
        if let Some(cause) = failure.cause {
            payload["cause"] = json!(cause.as_str());
        }
        payload
    }

    /// The candidate languages of a source (`_transcribe`): its enabled own or target slots.
    fn candidates(&self, source: Source, engine: &str) -> Vec<Candidate> {
        let config = self.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let slots = if source == Source::Mic {
            config.read(keys::SELECTED_YOUR_LANGUAGES).tab(&tab).clone()
        } else {
            config.read(keys::SELECTED_TARGET_LANGUAGES).tab(&tab).clone()
        };
        let mut candidates = Vec::new();
        for (_, slot) in slots.enabled() {
            let (language, country) = (slot.language.as_str(), slot.country.as_str());
            let entry = &table()[language][country];
            let text = |column: &str| entry[column].as_str().unwrap_or("").to_string();
            candidates.push(Candidate {
                language: language.to_string(),
                google: text("Google"),
                whisper: text("Whisper"),
                engine: text(engine),
            });
        }
        candidates
    }

    /// The configured engine (`_resolve_api_transcription_kwargs` and the checks of
    /// `AudioTranscriber.__init__`); `Err` names why it cannot start.
    fn recognizer(&self) -> Result<Recognizer, UiErrorCode> {
        let config = self.config();
        let engine = config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE);
        let Some(engine) = engine.as_str() else { return Err(UiErrorCode::TranscriptionEngineNotSelected) };
        let endpoints = &self.services().transcription.endpoints;
        let key = |name: &str| config.read(keys::TRANSCRIPTION_AUTH_KEYS).get(name).unwrap_or_default().to_owned();
        let selected = |name: Setting<Option<String>>| config.read(name).unwrap_or_default();
        let built = match engine {
            "Groq_Whisper" | "OpenAI_Whisper" | "Custom_Whisper" => {
                let _guard = self.credential_lock.lock().unwrap();
                let (base_url, model) = match engine {
                    "Groq_Whisper" => (endpoints.groq.clone(), selected(keys::SELECTED_GROQ_WHISPER_MODEL)),
                    "OpenAI_Whisper" => (endpoints.openai.clone(), selected(keys::SELECTED_OPENAI_WHISPER_MODEL)),
                    _ => (config.read(keys::TRANSCRIPTION_CUSTOM_URL), selected(keys::SELECTED_CUSTOM_WHISPER_MODEL)),
                };
                if astarot_translation::http::Url::parse(&base_url).is_err() {
                    return Err(UiErrorCode::TranscriptionEngineUnavailable);
                }
                Engine::Compatible { name: engine.to_string(), key: key(engine), base_url, model }
            }
            "Deepgram" => {
                let model = selected(keys::SELECTED_DEEPGRAM_MODEL);
                let languages = config.read_json(keys::DEEPGRAM_MODEL_LANGUAGES)[&model]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                Engine::Deepgram { key: key("Deepgram"), model, languages, base_url: endpoints.deepgram.clone() }
            }
            // The local engine listens through realtime recognition, not this recorder.
            _ => return Err(UiErrorCode::TranscriptionEngineUnavailable),
        };
        Ok(Recognizer::new(built, self.services().transcription.transport.clone()))
    }

    /// The settings of a source's recorder (`_create_recorder`, `_create_transcriber`).
    /// `transcribing` is false for a recorder that only feeds the volume meter.
    fn recorder_settings(self: &Arc<Self>, source: Source, transcribing: bool) -> Settings {
        let config = self.config();
        let recorder = recorder_keys(source);
        // Whole numbers after their checks; the recorder counts in seconds as decimals.
        let number = |key: Setting<i64>| config.read(key) as f64;
        let phrase_timeout = number(recorder.phrase_timeout);
        Settings {
            threshold: number(recorder.threshold),
            automatic_threshold: config.read(recorder.automatic_threshold),
            record_timeout: number(recorder.record_timeout).min(phrase_timeout),
            phrase_timeout,
            max_phrases: number(recorder.max_phrases).max(0.0) as usize,
            // The switch takes effect at the next start, as in Python. When the speech.cpp server
            // cannot detect speech the energy listener cuts phrases and the user is told. The
            // volume meter alone needs no detection.
            vad: (transcribing && config.read(recorder.enable_vad)).then(|| self.recorder_vad(source)).flatten(),
            diagnostics: transcribing.then(|| self.transcription.diagnostics.clone()),
        }
    }

    /// The devices to try: the chosen one, the default, then the others (`_start`).
    fn candidate_devices(&self, source: Source, chosen: &Device) -> Vec<Device> {
        let snapshot = self.audio_devices().snapshot();
        let (default, available): (Option<Device>, Vec<Device>) = match source {
            Source::Mic => (
                Some(snapshot.default_mic_device.device.clone()),
                snapshot.mic_devices.iter().flat_map(|(_, devices)| devices.iter().cloned()).collect(),
            ),
            Source::Speaker => (Some(snapshot.default_speaker_device.clone()), snapshot.speaker_devices.clone()),
        };
        let mut candidates = vec![chosen.clone()];
        for candidate in default.into_iter().chain(available) {
            if candidate.is_no_device() || candidate.node_name.is_some() {
                continue;
            }
            let key = capture_key(Some(&candidate));
            if !candidates.iter().any(|c| capture_key(Some(c)) == key) {
                candidates.push(candidate);
            }
        }
        candidates
    }

    /// `_AudioDeviceSession.reconfigure`: `None` keeps a feature as it is. `device` is the
    /// device to open (`Some(None)` for none); without it the saved choice is opened. The
    /// caller holds the source's lock and publishes what started.
    fn reconfigure(
        self: &Arc<Self>,
        source: Source,
        transcript: Option<bool>,
        energy: Option<bool>,
        device: Option<Option<Device>>,
        previous: Option<Device>,
    ) -> Result<Reconfigured, StartError> {
        let area = &self.transcription;
        let mut legacy = area.legacy(source);
        let new_transcript = transcript.unwrap_or(legacy.transcript);
        let new_energy = energy.unwrap_or(legacy.energy);
        let resolved = match device {
            Some(device) => device.filter(|d| !d.is_no_device()),
            None => self.audio_devices().selected(source).filter(|d| !d.is_no_device() && d.node_name.is_none()),
        };
        let wanted = new_transcript || new_energy;
        let running = legacy.recorder.as_ref().is_some_and(Recorder::running);
        if (new_transcript, new_energy) == (legacy.transcript, legacy.energy)
            && capture_key(resolved.as_ref()) == capture_key(legacy.active.as_ref())
            && (!wanted || running)
        {
            return Ok(Reconfigured::Unchanged);
        }
        let shown_previous = legacy.active.clone().or(previous);
        if wanted && resolved.is_none() {
            drop(legacy);
            self.disable_after_pipeline_error(source);
            legacy = area.legacy(source);
        }
        area.revisions[index(source)].fetch_add(1, Ordering::SeqCst);
        area.stop_recorder(source, &mut legacy);
        legacy.active = None;
        legacy.transcript = new_transcript;
        legacy.energy = new_energy;
        if !wanted || self.shutdown_requested() {
            legacy.transcript = false;
            legacy.energy = false;
            return Ok(Reconfigured::Off);
        }
        let Some(requested) = resolved else {
            // `_start(device=None)`: no device to listen to. Decision 15 (2): as in Python, the
            // microphone's recognition alone tells nothing here (its message came after its
            // delivery was revoked); the speaker and the volume meters say which device is missing.
            legacy.transcript = false;
            legacy.energy = false;
            drop(legacy);
            if source == Source::Speaker || new_energy {
                self.notify_device_error(source);
            }
            return Err(StartError::Device);
        };
        let recognize = if new_transcript {
            match self.recognizer() {
                Ok(recognizer) => {
                    let core = Arc::downgrade(self);
                    // `asr_attempts` and `asr_successes` of this recorder, for `[ASR-stats]`.
                    let (mut attempts, mut successes) = (0u64, 0u64);
                    let recognize: astarot_transcription::recorder::Recognize = Box::new(move |mono: &[i16], rate: u32| {
                        let Some(core) = core.upgrade() else { return Ok(None) };
                        let engine = recognizer.engine.name().to_string();
                        let candidates = core.candidates(source, &engine);
                        let recorder = recorder_keys(source);
                        let (logprob, silence) = (core.config().read(recorder.avg_logprob), core.config().read(recorder.no_speech_prob));
                        let asked = std::time::Instant::now();
                        let result = recognizer.recognize(mono, rate, &candidates, logprob, silence, table());
                        let asr_ms = asked.elapsed().as_millis();
                        let diagnostics = &core.transcription.diagnostics;
                        let name = source.as_str();
                        match &result {
                            Err(failed) => {
                                diagnostics.record(name, Diagnosed::AsrError, &[(Stage::Asr, asr_ms as f64)], None, false);
                                core.step(&format!("[ASR-error][{name}][{engine}] {}", failed.error.code()));
                            }
                            Ok(heard) => {
                                attempts += 1;
                                successes += u64::from(heard.is_some());
                                let outcome = if heard.is_some() { "success" } else { "failure" };
                                diagnostics.record(
                                    name,
                                    if heard.is_some() { Diagnosed::AsrSuccess } else { Diagnosed::AsrFailure },
                                    &[(Stage::Asr, asr_ms as f64)],
                                    Some(format!(
                                        "[ASR-stats][{name}][{engine}] this_call={outcome} attempts={attempts} successes={successes} rate={:.1}% asr={asr_ms}ms",
                                        successes as f64 * 100.0 / attempts as f64
                                    )),
                                    // A call that heard nothing is told at once, as in Python.
                                    heard.is_none(),
                                );
                            }
                        }
                        result
                    });
                    Some(recognize)
                }
                Err(code) => {
                    legacy.transcript = false;
                    legacy.energy = false;
                    drop(legacy);
                    self.disable_after_pipeline_error(source);
                    return Err(StartError::Engine(code));
                }
            }
        } else {
            None
        };
        let revision = area.revisions[index(source)].load(Ordering::SeqCst);
        let weak = Arc::downgrade(self);
        let on_event = Arc::new(move |event: Event| {
            if let Some(core) = weak.upgrade() {
                core.on_recorder_event(source, revision, event);
            }
        });
        let hold = Hold {
            paused: if source == Source::Mic { Arc::clone(&area.mic_paused) } else { Arc::default() },
            epoch: Arc::clone(&area.epochs[index(source)]),
        };
        let started = Recorder::start(
            (self.services().transcription.capture)(self.config().environment()).as_ref(),
            source,
            &self.candidate_devices(source, &requested),
            self.recorder_settings(source, new_transcript),
            recognize,
            new_energy,
            Some(hold),
            on_event,
        );
        match started {
            Ok(recorder) => {
                let device = recorder.device.clone();
                legacy.active = Some(device.clone());
                legacy.recorder = Some(recorder);
                Ok(Reconfigured::Running { device, previous: shown_previous.or(Some(requested)) })
            }
            Err(open_err) => {
                legacy.transcript = false;
                legacy.energy = false;
                drop(legacy);
                self.step(&format!("{}: the recorder could not open a device", source.as_str()));
                self.disable_after_pipeline_error(source);
                self.notify("transcription_recognition_error", Self::failure_payload(source, open_err.failure));
                open_err.report_causes();
                Err(StartError::Device)
            }
        }
    }

    /// What a recorder's thread reports (`micMessage`, `speakerMessage`, `progressBar*Energy`,
    /// `_audioPipelineFailed`).
    fn on_recorder_event(self: &Arc<Self>, source: Source, revision: u64, event: Event) {
        if self.transcription.revisions[index(source)].load(Ordering::SeqCst) != revision || self.shutdown_requested() {
            return;
        }
        match event {
            Event::Energy(value) => {
                let name = if source == Source::Mic { "check_mic_volume" } else { "check_speaker_volume" };
                self.notify(name, json!(value));
            }
            Event::Transcript(transcript, heard_in, interval) => {
                // The guard keeps the epoch the audio was heard in, for the whole batch (RR-02,
                // `_publication_guard`): a mute or another revocation while the engine was asked
                // drops it, even once the mute is lifted. It reads no epoch here, so the epoch of
                // a later run cannot pass the old recorder's text as the new run's (#278).
                let guard = self.transcription.guard_for(source, heard_in);
                let recognized = Recognized {
                    text: transcript.text,
                    language: transcript.language,
                    id: None,
                    asr_ms: Some(transcript.asr_ms),
                };
                let source = match source {
                    Source::Mic => super::messages::Source::Mic,
                    Source::Speaker => super::messages::Source::Speaker,
                };
                self.deliver_timed_transcription(source, recognized, Some(guard), Some(interval));
            }
            Event::Failed(failure) => {
                let core = Arc::clone(self);
                std::thread::spawn(move || core.recorder_failed(source, revision, failure));
            }
        }
    }

    /// `_audioPipelineFailedLocked(cleanup=True)` and `_recoverAudioDeviceLoss`.
    fn recorder_failed(self: &Arc<Self>, source: Source, revision: u64, failure: Failure) {
        let current = |core: &Arc<Core>| core.transcription.revisions[index(source)].load(Ordering::SeqCst) == revision;
        let failed_device = {
            let _guard = self.audio_devices().lock_source(source);
            if !current(self) {
                return;
            }
            self.transcription.legacy(source).active.clone()
        };
        if failure == Failure::READ
            && let Some(failed) = failed_device
        {
            // A read error can come before the device list changes: look again first.
            self.audio_devices().refresh();
            let guard = self.audio_devices().lock_source(source);
            if !current(self) {
                return;
            }
            let snapshot = self.audio_devices().snapshot();
            let listed: Vec<&Device> = match source {
                Source::Mic => snapshot.mic_devices.iter().flat_map(|(_, d)| d.iter()).collect(),
                Source::Speaker => snapshot.speaker_devices.iter().collect(),
            };
            if !listed.iter().any(|d| capture_key(Some(d)) == capture_key(Some(&failed))) {
                self.reconcile_locked(&guard, source, Some(failed));
                return;
            }
            self.disable_after_device_loss(source);
            self.notify("transcription_recognition_error", Self::failure_payload(source, failure));
            return;
        }
        let _guard = self.audio_devices().lock_source(source);
        if !current(self) {
            return;
        }
        self.disable_after_device_loss(source);
        self.notify("transcription_recognition_error", Self::failure_payload(source, failure));
    }

    /// `_reconcileAudioLocked`: the capture moves to the source's target, or stops.
    fn reconcile_locked(self: &Arc<Self>, guard: &SourceGuard<'_>, source: Source, previous: Option<Device>) {
        let (transcript_key, energy_key) = flags(source);
        let (transcript, energy) = (self.config().read(transcript_key), self.config().read(energy_key));
        let target = self.audio_devices().target(source, true).filter(|d| !d.is_no_device());
        if !transcript && !energy {
            guard.publish(target.as_ref(), None);
            return;
        }
        let Some(target) = target else {
            self.disable_after_device_loss(source);
            guard.publish(None, None);
            return;
        };
        match self.reconfigure(source, Some(transcript), Some(energy), Some(Some(target)), previous) {
            Ok(Reconfigured::Running { device, previous }) => guard.publish(Some(&device), previous.as_ref()),
            Ok(Reconfigured::Unchanged) => {}
            Ok(Reconfigured::Off) | Err(_) => {
                self.terminal_failure(source);
                guard.publish(None, None);
            }
        }
    }

    /// Starts a feature of the recorder under the source's lock (`_start*Locked`): false when
    /// it did not start.
    fn start_feature_locked(self: &Arc<Self>, guard: &SourceGuard<'_>, source: Source, transcript: bool) -> bool {
        self.stop_realtime_for_recorder(source);
        if !self.drain_realtime(source) {
            return false;
        }
        let (enable_transcript, enable_energy) = if transcript { (Some(true), None) } else { (None, Some(true)) };
        match self.reconfigure(source, enable_transcript, enable_energy, None, None) {
            Ok(Reconfigured::Running { device, previous }) => {
                guard.publish(Some(&device), previous.as_ref());
                true
            }
            Ok(Reconfigured::Unchanged) => {
                let legacy = self.transcription.legacy(source);
                legacy.recorder.is_some() && if transcript { legacy.transcript } else { legacy.energy }
            }
            Ok(Reconfigured::Off) => false,
            Err(StartError::Engine(code)) if transcript => {
                let endpoint = format!("/set/enable/transcription_{}", direction(source));
                self.notify_error(&endpoint, ErrorReply::new(code, json!(false)));
                false
            }
            Err(_) => false,
        }
    }

    /// `setEnableTranscriptionSend` / `setEnableTranscriptionReceive`.
    pub(crate) fn set_enable_transcription(self: &Arc<Self>, source: Source, on: TranscriptionOn) -> Reply {
        // A Talk AI conversation holds the microphone alone (#1344); nothing waits for it here.
        let Ok(microphone) = self.microphone.recognition(source) else {
            return Reply::conflict(super::microphone::IN_USE.as_str());
        };
        // Mic input's ON counts the losses of mute sync from when it was received; one that did
        // not come through the queue counts from here. A loss since then stops a start on the
        // recorder (RR-03), and a loss since Mic input last started declines Settings' resume
        // (#1999). The switches' requests take turns (`/lock/set/transcription_*`).
        let losses = on.mute_sync_losses.unwrap_or_else(|| self.transcription.mute_sync_losses());
        // Safe mode counts it as on while its start waits for the server and the device (#1971),
        // and a realtime session it starts as listening through the bundled server.
        let realtime = self.realtime_toggles();
        let _start = if realtime { self.budget_realtime_start(source) } else { self.budget_start(super::readiness::Feature::transcription(source)) };
        if realtime {
            return self.enable_realtime_toggle(source, on, losses, &microphone);
        }
        let key = flags(source).0;
        let guard = self.audio_devices().lock_source(source);
        // Talk AI may have claimed the microphone while this start waited for the source. Its stop
        // of the recorder takes the source's lock after its claim: it comes after this start
        // otherwise.
        if !microphone.current() {
            return Reply::conflict(super::microphone::IN_USE.as_str());
        }
        if self.transcription.resume_declined(source, on.settings_resume, losses) {
            return ok(self.config().read_json(key));
        }
        if self.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE).is_null() {
            return Reply::error(ErrorReply::new(UiErrorCode::TranscriptionEngineNotSelected, json!(false)));
        }
        // Only a start that turned Mic input on counts as its start (#1999). An ON that found it on
        // may have come between a loss's count and its write of the switch, and the loss stops
        // Mic input then.
        let mut turned_on = false;
        if !self.config().read(key) {
            guard.advance();
            // A recorder that lost mute sync cut off does not pass for running (RR-03).
            self.end_recognition_left_on(source);
            if !self.transcription.mute_sync_lost_since(source, losses) {
                let _ = self.config().write_json(key, json!(true));
                let mut started = self.start_feature_locked(&guard, source, true);
                // Losing mute sync writes the switch off without the source's lock. When it came
                // during this start, it wins as well: what this start opened stops, and the answer
                // says off. A loss after this check finds the switch on and cuts the recorder off
                // itself, so the key is not written on again.
                if started && self.transcription.mute_sync_lost_since(source, losses) {
                    // The loss may still be on its way to its cut-off, which reads the switch. The
                    // recorder this start opened is cut off here first, while the switch is on,
                    // and the switch goes off before a volume meter takes a new revision, so
                    // that cut-off cannot make the meter's revision old.
                    self.transcription.revisions[index(source)].fetch_add(1, Ordering::SeqCst);
                    let _ = self.config().write_json(key, json!(false));
                    let _ = self.reconfigure(source, Some(false), None, None, None);
                    started = false;
                }
                if !started {
                    self.transcription.revoke(source);
                    let _ = self.config().write_json(key, json!(false));
                }
                turned_on = started;
            }
        }
        let answer = self.config().read_json(key);
        if turned_on && answer == json!(true) {
            self.transcription.mic_started(source, losses);
        }
        ok(answer)
    }

    /// `setDisableTranscriptionSend` / `setDisableTranscriptionReceive`.
    pub(crate) fn set_disable_transcription(self: &Arc<Self>, source: Source, off: TranscriptionOff) -> Reply {
        let key = flags(source).0;
        if !off.settings_pause {
            // RR-01 (#1999): what the recorder hands in from here on is dropped at once, not only
            // once the source's lock below is free. The revision moves before the epoch, so a
            // transcript either finds its revision old or made its guard before the revocation.
            // Only a recognising recorder, which the reconfiguration below replaces, is cut off: a
            // volume meter alone would keep the old revision and lose its levels.
            self.transcription.cut_off_recognition(source, || self.config().read(key));
            self.transcription.revoke(source);
            if source == Source::Mic && self.services().transcription.caption_plan {
                self.cancel_mic_return();
            }
        }
        if self.realtime_toggles() {
            self.note_realtime_pause(source, off.settings_pause);
            if !self.config().read(key) {
                return self.disable_realtime_toggle(source);
            }
        }
        let guard = self.audio_devices().lock_source(source);
        guard.advance();
        let _ = self.config().write_json(key, json!(false));
        let _ = self.reconfigure(source, Some(false), None, None, None);
        ok(json!(false))
    }

    /// Mute sync was lost (`sync_lost`, under the mute lock, so nothing here waits): Mic input
    /// turns off at once, and its recorder stops later under the source's lock
    /// ([`Self::after_mute_sync_lost`]). As the user's off does (RR-01), the revision moves on
    /// before the delivery epoch is revoked while the switch is on, so what the recorder hands in
    /// from here on is dropped (RR-03). Then the switch is written off. A start received before
    /// the loss, or still under way, loses to it ([`Self::stamp_mute_sync`]).
    fn lose_mute_sync(&self) {
        let key = flags(Source::Mic).0;
        self.transcription.mute_sync_losses.fetch_add(1, Ordering::SeqCst);
        self.transcription.cut_off_recognition(Source::Mic, || self.config().read(key));
        self.transcription.revoke(Source::Mic);
        let _ = self.config().write(key, false);
    }

    /// Stamps Mic input's ON with how many times mute sync has been lost as it arrives
    /// (`_mute_sync_losses`), over any count the request held: a loss that comes while it waits
    /// makes it stale (RR-03).
    pub(crate) fn stamp_mute_sync(&self, endpoint: &str, data: &mut Value) {
        if endpoint == "/set/enable/transcription_send" {
            let losses = json!(self.transcription.mute_sync_losses());
            match data.as_object_mut() {
                Some(object) => {
                    object.insert("_mute_sync_losses".into(), losses);
                }
                None => *data = json!({ "_mute_sync_losses": losses }),
            }
        }
    }

    /// The stop that losing mute sync leaves for the source's lock, on a thread of its own
    /// (RR-03). Realtime recognition stops as when the user turns it off. A recorder still
    /// recognising Mic input while its switch is off is the one the loss cut off: it stops, and
    /// the UI hears the switch off again, since a start that ran meanwhile may have answered on.
    /// When a switch request turned Mic input on after the loss, its recorder stays.
    fn after_mute_sync_lost(self: &Arc<Self>) {
        if self.realtime_toggles() {
            self.set_disable_transcription(Source::Mic, TranscriptionOff { settings_pause: false });
        }
        let _guard = self.audio_devices().lock_source(Source::Mic);
        if self.end_recognition_left_on(Source::Mic) {
            self.run(200, "/set/disable/transcription_send", json!(false));
        }
    }

    /// Stops the recognition of a recorder whose switch losing mute sync wrote off without the
    /// source's lock (RR-03). The loss made its revision old, so it hands in nothing, and a
    /// reconfiguration must neither take it for running nor keep it when it changes the meter
    /// alone. The caller holds the source's lock. True when one was stopped.
    fn end_recognition_left_on(self: &Arc<Self>, source: Source) -> bool {
        if self.config().read(flags(source).0) || !self.transcription.legacy(source).transcript {
            return false;
        }
        let _ = self.reconfigure(source, Some(false), None, None, None);
        true
    }

    /// `setEnableCheck*Threshold`.
    fn set_enable_check(self: &Arc<Self>, source: Source) -> Reply {
        let key = flags(source).1;
        let guard = self.audio_devices().lock_source(source);
        if !self.config().read(key) {
            guard.advance();
            self.end_recognition_left_on(source);
            let _ = self.config().write_json(key, json!(true));
            let started = !self.realtime_requested(source) && self.start_feature_locked(&guard, source, false);
            let _ = self.config().write_json(key, json!(started));
        }
        ok(self.config().read_json(key))
    }

    /// `setDisableCheck*Threshold`.
    fn set_disable_check(self: &Arc<Self>, source: Source) -> Reply {
        let key = flags(source).1;
        let guard = self.audio_devices().lock_source(source);
        guard.advance();
        self.end_recognition_left_on(source);
        let _ = self.config().write_json(key, json!(false));
        let _ = self.reconfigure(source, None, Some(false), None, None);
        ok(json!(false))
    }

    /// `_leaveTranscriptionRoute` and an engine change on the recorder: what listens through
    /// the engine that was selected stops, and the switches show off. Turning one on again
    /// starts the newly selected engine. `realtime` is the route of the previous engine.
    pub(crate) fn leave_transcription_route(&self, realtime: bool) {
        let Some(core) = self.transcription.core() else { return };
        if realtime {
            for source in [Source::Mic, Source::Speaker] {
                core.transcription.revoke(source);
                core.stop_realtime_for_recorder(source);
            }
            return;
        }
        for source in [Source::Mic, Source::Speaker] {
            if core.config().read(flags(source).0) {
                // The recorder stops as one, whatever the engine now is.
                core.set_disable_transcription(source, TranscriptionOff { settings_pause: false });
                core.run(200, &format!("/set/disable/transcription_{}", direction(source)), json!(false));
            }
        }
    }

    /// Stops both recorders and realtime recognition at the end of the run.
    pub(crate) fn stop_transcription(&self) {
        if !self.close_realtime() {
            self.step("[asr] realtime shutdown unconfirmed");
        }
        for source in [Source::Mic, Source::Speaker] {
            self.transcription.revoke(source);
            if !self.transcription.stop_legacy(source) {
                self.step("shutdown: a recorder did not stop in time");
            }
        }
        self.transcription.diagnostics.flush(None, "shutdown");
    }

    // ------------------------------------------------------------------------- keys

    /// `_setTranscriptionCredential`: checks a key with its service, then saves it with the
    /// models it lists.
    fn set_transcription_key(self: &Arc<Self>, engine: &'static str, Trimmed(key): Trimmed, base_url: String) -> Reply {
        self.step(&format!("Set {engine} Auth Key"));
        let refused = |core: &Core| {
            Reply::error(ErrorReply::new(
                UiErrorCode::TranscriptionApiAuthFailed,
                core.config().read_json(keys::TRANSCRIPTION_AUTH_KEYS)[engine].clone(),
            ))
        };
        if key.is_empty() {
            return refused(self);
        }
        let transport = &self.services().transcription.transport;
        let (models, languages) = if engine == "Deepgram" {
            if !providers::deepgram_key_valid(transport, &base_url, &key) {
                return refused(self);
            }
            let detailed = providers::deepgram_models(transport, &base_url, &key);
            let languages: Map<String, Value> = detailed.iter().map(|(name, codes)| (name.clone(), json!(codes))).collect();
            (detailed.into_iter().map(|(name, _)| name).collect::<Vec<_>>(), Some(languages))
        } else {
            match providers::compatible_models(transport, &base_url, &key, engine != "Custom_Whisper") {
                Ok(models) => (models, None),
                Err(_) => return refused(self),
            }
        };
        if models.is_empty() || models.iter().any(|m| m.trim().is_empty()) {
            return refused(self);
        }
        let Some((_, selected_key)) = model_keys(engine) else { return refused(self) };
        {
            let _guard = self.credential_lock.lock().unwrap();
            if engine == "Custom_Whisper" && self.config().read(keys::TRANSCRIPTION_CUSTOM_URL) != base_url {
                return refused(self);
            }
            // The choice as it is now: the first check of an engine and the use of a catalog
            // entry write it under this lock without the key's lock key, and one that ended while
            // the service was asked is kept when the new list has it (`docs/spec/atomicity.md`,
            // AR-01, RV-16).
            let saved = self.config().read(selected_key);
            let selected = saved.as_deref().filter(|s| models.iter().any(|m| m == s)).unwrap_or(&models[0]).to_string();
            self.commit_transcription_key(engine, &key, &models, &selected, languages);
        }
        ok(json!(key))
    }

    /// Saves a checked key, its models and the choice, and tells the UI (under the credential lock).
    fn commit_transcription_key(&self, engine: &str, key: &str, models: &[String], selected: &str, languages: Option<Map<String, Value>>) {
        let config = self.config();
        let Some((list, selected_key)) = model_keys(engine) else { return };
        if config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, engine, Some(key)).is_err() {
            return;
        }
        config.store_json(list, json!(models));
        let _ = config.write_json(selected_key, json!(selected));
        if let Some(languages) = languages {
            config.store_json(keys::DEEPGRAM_MODEL_LANGUAGES, Value::Object(languages));
        }
        self.set_status_entry(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, engine, true);
        let lower = engine.to_lowercase();
        self.notify(&format!("selectable_{lower}_model_list"), json!(models));
        self.notify(&format!("selected_{lower}_model"), json!(selected));
        self.update_transcription_engine(None);
    }

    /// `_setEndpointCredential("Custom_Whisper")`: a URL and a key, checked together first.
    pub(super) fn set_custom_whisper_key_and_url(self: &Arc<Self>, data: &Value) -> Reply {
        let config = self.config();
        let refused = |core: &Core| {
            Reply::error(ErrorReply::new(
                UiErrorCode::TranscriptionApiAuthFailed,
                core.config().read_json(keys::TRANSCRIPTION_AUTH_KEYS)["Custom_Whisper"].clone(),
            ))
        };
        let Some(object) = data.as_object().filter(|o| o.len() == 2 && o.contains_key("url") && o.contains_key("auth_key")) else {
            return refused(self);
        };
        let url = match &object["url"] {
            Value::String(text) => text.trim().to_string(),
            _ => String::new(),
        };
        if crate::net_policy::validate_api_url(&url, false).is_err() {
            return Reply::error(ErrorReply::new(UiErrorCode::ConnectionTranscriptionCustomUrlInvalid, config.read_json(keys::TRANSCRIPTION_CUSTOM_URL)));
        }
        let key = match &object["auth_key"] {
            Value::Null => None,
            Value::String(text) => Some(text.trim().to_string()).filter(|k| !k.is_empty()),
            _ => return refused(self),
        };
        let previous = {
            let _guard = self.credential_lock.lock().unwrap();
            (
                config.read_json(keys::TRANSCRIPTION_CUSTOM_URL),
                config.read(keys::TRANSCRIPTION_AUTH_KEYS).get("Custom_Whisper").map(str::to_owned),
                config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL),
            )
        };
        let checked = match &key {
            Some(key) => {
                let Ok(models) = providers::compatible_models(&self.services().transcription.transport, &url, key, false) else {
                    return refused(self);
                };
                if models.is_empty() || models.iter().any(|m| m.trim().is_empty()) {
                    return refused(self);
                }
                let selected = previous.2.as_str().filter(|s| models.iter().any(|m| m == s)).unwrap_or(&models[0]).to_string();
                Some((models, selected))
            }
            None => None,
        };
        let _guard = self.credential_lock.lock().unwrap();
        let now = (
            config.read_json(keys::TRANSCRIPTION_CUSTOM_URL),
            config.read(keys::TRANSCRIPTION_AUTH_KEYS).get("Custom_Whisper").map(str::to_owned),
            config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL),
        );
        if now != previous {
            return refused(self);
        }
        if config.write_json(keys::TRANSCRIPTION_CUSTOM_URL, json!(url)).is_err() {
            return Reply::error(ErrorReply::new(UiErrorCode::ConnectionTranscriptionCustomUrlInvalid, config.read_json(keys::TRANSCRIPTION_CUSTOM_URL)));
        }
        match (&key, checked) {
            (Some(key), Some((models, selected))) => self.commit_transcription_key("Custom_Whisper", key, &models, &selected, None),
            _ => {
                // `delCustomWhisperAuthKey` (the lock is already held).
                let _ = config.update_key(keys::TRANSCRIPTION_AUTH_KEYS, "Custom_Whisper", None);
                config.store_json(keys::SELECTABLE_CUSTOM_WHISPER_MODEL_LIST, json!([]));
                config.store_json(keys::SELECTED_CUSTOM_WHISPER_MODEL, Value::Null);
                self.notify("selectable_custom_whisper_model_list", json!([]));
                self.notify("selected_custom_whisper_model", Value::Null);
                self.set_status_entry(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, "Custom_Whisper", false);
                self.update_transcription_engine(None);
            }
        }
        ok(json!({ "url": url, "auth_key": key }))
    }

    // ------------------------------------------------------------------------- start-up

    /// The start-up check of the recognition engines (`check_transcription_engine` in
    /// `init`), at the same time. Keys stay, as in Python. Only the selected engine, and a
    /// custom server at a loopback address, are contacted (#457): another engine with a saved
    /// key stays selectable and is checked when it is selected
    /// ([`Core::ensure_transcription_engine`]). Its model list stays empty until then.
    pub(crate) fn check_transcription_engines(&self) -> Map<String, Value> {
        let config = self.config();
        let engines: Vec<String> = config
            .read_json(keys::SELECTABLE_TRANSCRIPTION_ENGINE_LIST)
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().map(str::to_string))
            .collect();
        let selected = config.read(keys::SELECTED_TRANSCRIPTION_ENGINE).unwrap_or_default();
        let custom_url = config.read(keys::TRANSCRIPTION_CUSTOM_URL);
        let results: Vec<(String, TranscriptionCheck)> = std::thread::scope(|scope| {
            let handles: Vec<_> = engines
                .iter()
                .map(|engine| {
                    let check_now = *engine == selected
                        || (engine == "Custom_Whisper" && crate::net_policy::is_loopback_url(&custom_url));
                    scope.spawn(move || {
                        let checked = if check_now { self.check_transcription_engine(engine) } else { self.deferred_transcription_engine(engine) };
                        (engine.clone(), checked)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut status = Map::new();
        for engine in &engines {
            let checked = results.iter().find(|(e, _)| e == engine).map(|(_, c)| c.clone()).unwrap_or_default();
            status.insert(engine.clone(), json!(checked.available));
            self.apply_transcription_check(engine, checked);
        }
        status
    }

    /// Asks one engine's service for its models with the saved key.
    fn check_transcription_engine(&self, engine: &str) -> TranscriptionCheck {
        self.check_transcription_engine_with(engine, &self.transcription_credentials(engine))
    }

    /// An engine's saved key and, for the custom server, its address: what a check is made
    /// with.
    fn transcription_credentials(&self, engine: &str) -> (String, String) {
        let config = self.config();
        let key = config.read(keys::TRANSCRIPTION_AUTH_KEYS).get(engine).unwrap_or_default().to_owned();
        let url = if engine == "Custom_Whisper" { config.read(keys::TRANSCRIPTION_CUSTOM_URL) } else { String::new() };
        (key, url)
    }

    /// Asks one engine's service for its models with `(key, custom server's address)`.
    fn check_transcription_engine_with(&self, engine: &str, (key, custom_url): &(String, String)) -> TranscriptionCheck {
        let key = key.as_str();
        let transport = &self.services().transcription.transport;
        let endpoints = &self.services().transcription.endpoints;
        let none = TranscriptionCheck::default();
        match engine {
            "Groq_Whisper" | "OpenAI_Whisper" | "Custom_Whisper" => {
                let base = match engine {
                    "Groq_Whisper" => endpoints.groq.clone(),
                    "OpenAI_Whisper" => endpoints.openai.clone(),
                    _ => custom_url.clone(),
                };
                if key.is_empty() || base.is_empty() {
                    return none;
                }
                match providers::compatible_models(transport, &base, key, engine != "Custom_Whisper") {
                    Ok(models) if !models.is_empty() => TranscriptionCheck { available: true, models: Some(models), ..none },
                    _ => none,
                }
            }
            "Deepgram" => {
                if key.is_empty() || !providers::deepgram_key_valid(transport, &endpoints.deepgram, key) {
                    return none;
                }
                let detailed = providers::deepgram_models(transport, &endpoints.deepgram, key);
                let languages = detailed.iter().map(|(name, codes)| (name.clone(), json!(codes))).collect();
                let models: Vec<String> = detailed.into_iter().map(|(name, _)| name).collect();
                if models.is_empty() {
                    none
                } else {
                    TranscriptionCheck { available: true, models: Some(models), languages: Some(languages), deferred: false }
                }
            }
            // speech.cpp: established by its server, not a probe.
            crate::languages::LOCAL_SPEECH_ENGINE => TranscriptionCheck { available: true, ..none },
            _ => none,
        }
    }

    /// An engine left unchecked at start-up: selectable when its key (and the custom server's
    /// address) is saved.
    fn deferred_transcription_engine(&self, engine: &str) -> TranscriptionCheck {
        let config = self.config();
        let key = config.read(keys::TRANSCRIPTION_AUTH_KEYS).has(engine);
        let available = match engine {
            "Groq_Whisper" | "OpenAI_Whisper" | "Deepgram" => key,
            "Custom_Whisper" => key && !config.read(keys::TRANSCRIPTION_CUSTOM_URL).is_empty(),
            crate::languages::LOCAL_SPEECH_ENGINE => true,
            _ => false,
        };
        TranscriptionCheck { available, deferred: true, ..TranscriptionCheck::default() }
    }

    /// Keeps the models and the choice an engine's check found.
    fn apply_transcription_check(&self, engine: &str, checked: TranscriptionCheck) {
        if checked.deferred || !checked.available {
            return;
        }
        if !COMPATIBLE_ENGINES.contains(&engine) && engine != "Deepgram" {
            return;
        }
        let config = self.config();
        let Some((list, selected_key)) = model_keys(engine) else { return };
        if let Some(models) = checked.models {
            let saved = config.read(selected_key);
            let selected = saved.as_deref().filter(|s| models.iter().any(|m| m == s)).unwrap_or(&models[0]).to_string();
            config.store_json(list, json!(models));
            let _ = config.write_json(selected_key, json!(selected));
            if let Some(languages) = checked.languages {
                config.store_json(keys::DEEPGRAM_MODEL_LANGUAGES, Value::Object(languages));
            }
            self.step(&format!("{engine} transcription engine is valid/available"));
        }
    }

    /// Checks an engine the start-up left unchecked, before it is selected (#457). An engine
    /// that has listed its models this run, or has no saved key, is not asked. `false` when it cannot be used:
    /// it is then no longer selectable, and its model list and choice are forgotten as at
    /// start-up.
    ///
    /// The key (and the custom server's address) is read under the credential lock, the service
    /// is asked outside it, and what it found is kept under the lock again only while the same
    /// key and address are saved and the engine has no models yet. A key deleted or saved, or an
    /// address changed, while the service was asked was put back, or overwritten with the old
    /// key's models, before (`docs/spec/atomicity.md`, AR-02, RV-06). Such a newer change has
    /// decided what the engine offers: the check is dropped, and the selection is taken as for an
    /// engine without a key to check.
    pub(crate) fn ensure_transcription_engine(&self, engine: &str) -> bool {
        if !COMPATIBLE_ENGINES.contains(&engine) && engine != "Deepgram" {
            return true;
        }
        let config = self.config();
        let Some((list, selected)) = model_keys(engine) else { return true };
        let checked_with = {
            let _guard = self.credential_lock.lock().unwrap();
            if !config.read(list).is_empty() {
                return true;
            }
            // Without a saved key there is nothing to check: the selection is taken as before, and a
            // switch then says the engine cannot be used.
            if !self.deferred_transcription_engine(engine).available {
                return true;
            }
            self.transcription_credentials(engine)
        };
        let checked = self.check_transcription_engine_with(engine, &checked_with);
        let available = checked.available;
        {
            let _guard = self.credential_lock.lock().unwrap();
            if self.transcription_credentials(engine) != checked_with || !config.read(list).is_empty() {
                return true;
            }
            self.apply_transcription_check(engine, checked);
            self.set_status_entry(keys::SELECTABLE_TRANSCRIPTION_ENGINE_STATUS, engine, available);
            if !available {
                self.forget_failed_engine(engine);
            }
        }
        let lower = engine.to_lowercase();
        self.notify(&format!("selectable_{lower}_model_list"), config.read_json(list));
        self.notify(&format!("selected_{lower}_model"), config.read_json(selected));
        available
    }
}

/// What a recognition engine's check found.
#[derive(Clone, Default)]
struct TranscriptionCheck {
    available: bool,
    models: Option<Vec<String>>,
    languages: Option<Map<String, Value>>,
    /// Not checked at start-up (#457); `available` then only says that its key is saved.
    deferred: bool,
}

/// The endpoints that only answer from the settings (`getGroqWhisperAuthKey` and the like are
/// in `credentials`).
pub(crate) fn add(b: &mut Builder<'_>) {
    let _ = b.core.transcription.core.set(Arc::downgrade(b.core));
    b.core.audio_devices().set_capture_owner(Arc::clone(&b.core.transcription) as Arc<dyn CaptureOwner>);
    astarot_transcription::set_failure_reporter(Box::new(crate::errors::report_failure));

    for source in [Source::Mic, Source::Speaker] {
        let dir = direction(source);
        b.command(&format!("/set/enable/transcription_{dir}"), super::routes::WAIT, move |core, on| {
            core.set_enable_transcription(source, on)
        });
        b.command(&format!("/set/disable/transcription_{dir}"), super::routes::WAIT, move |core, off| {
            core.set_disable_transcription(source, off)
        });
        let s = source.as_str();
        b.with(&format!("/set/enable/check_{s}_threshold"), OPEN, move |core, _| core.set_enable_check(source));
        b.with(&format!("/set/disable/check_{s}_threshold"), OPEN, move |core, _| core.set_disable_check(source));
    }
    // Mic input's meter while the recorder recognises the microphone (#1622), read every 500 ms as
    // realtime captions' `level` is.
    b.with("/get/data/recorder_level", OPEN, |core, _| {
        let area = &core.transcription;
        ok(json!({ "mic": area.recorder_level(Source::Mic), "speaker": area.recorder_level(Source::Speaker) }))
    });
    // A key saved during start-up was overwritten by start-up's check of the one before, so the
    // saves wait for it to end (RV-14 in `docs/spec/atomicity.md`, #2056).
    b.command("/set/data/groq_whisper_auth_key", WAIT, |core, key| {
        let base = core.services().transcription.endpoints.groq.clone();
        core.set_transcription_key("Groq_Whisper", key, base)
    });
    b.command("/set/data/openai_whisper_auth_key", WAIT, |core, key| {
        let base = core.services().transcription.endpoints.openai.clone();
        core.set_transcription_key("OpenAI_Whisper", key, base)
    });
    b.command("/set/data/custom_whisper_auth_key", WAIT, |core, key| {
        let base = core.config().read(keys::TRANSCRIPTION_CUSTOM_URL);
        core.set_transcription_key("Custom_Whisper", key, base)
    });
    b.with("/set/data/custom_whisper_auth_key_and_url", WAIT, |core, data| core.set_custom_whisper_key_and_url(data));
    b.command("/set/data/deepgram_auth_key", WAIT, |core, key| {
        let base = core.services().transcription.endpoints.deepgram.clone();
        core.set_transcription_key("Deepgram", key, base)
    });
    super::realtime_asr::add(b);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Environment, Platform};
    use crate::protocol::input::FromRequest;
    use astarot_audio_routing::graph::OutputOption;
    use astarot_audio_routing::manager::{DeviceBackend, NullBackend, Topology, Watch};
    use astarot_audio_routing::platform::AudioPlatform;
    use astarot_audio_routing::report::Reporter;
    use astarot_audio_routing::snapshot::{DefaultMic, Host, RawLists};
    use astarot_audio_routing::tracker::MeterFactory;
    use astarot_audio_routing::virtual_mic::CableDevices;
    use astarot_test_fakes::transcription_capture::FakeCapture;
    use astarot_transcription::Transcript;
    use astarot_transcription::capture::CapturePlatform;
    use std::time::{Duration, Instant};

    /// The endpoints the core told the UI.
    #[derive(Default)]
    struct Told(Mutex<Vec<String>>);

    impl crate::dispatch::Output for Told {
        fn answer(&self, _: u16, endpoint: Option<&str>, _: &Value) {
            self.0.lock().unwrap().extend(endpoint.map(str::to_string));
        }
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    /// No audio devices: the off's reconfiguration lists nothing from this PC.
    struct NoDevices;

    impl AudioPlatform for NoDevices {
        fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
            Arc::new(NullBackend)
        }
        fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
            Ok(Vec::new())
        }
        fn cables(&self) -> Option<Arc<dyn CableDevices>> {
            None
        }
    }

    /// Microphones as WASAPI lists them.
    #[derive(Clone, Copy)]
    struct Microphones { second: bool }

    impl DeviceBackend for Microphones {
        fn enumerate(&self) -> RawLists {
            let mic = Device {
                index: 0,
                name: "Mic A".into(),
                host_api: Some("2".into()),
                default_sample_rate: Some(48000.0),
                max_input_channels: Some(2),
                is_loopback: Some(false),
                endpoint_id: Some("{a}".into()),
                ..Device::default()
            };
            let host = "Windows WASAPI";
            let mut devices = vec![mic.clone()];
            if self.second {
                devices.push(Device { index: 1, name: "Mic B".into(), endpoint_id: Some("{b}".into()), ..mic.clone() });
            }
            RawLists {
                default_mic_device: DefaultMic { host: Host { index: 2, name: host.into() }, device: mic.clone() },
                default_speaker_device: Device::no_device(),
                mic_devices: vec![(host.into(), devices)],
                speaker_devices: Vec::new(),
            }
        }
        fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn Watch>> {
            None
        }
        fn meters(&self) -> Arc<dyn MeterFactory> {
            NullBackend.meters()
        }
    }

    impl AudioPlatform for Microphones {
        fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
            Arc::new(*self)
        }
        fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
            Ok(Vec::new())
        }
        fn cables(&self) -> Option<Arc<dyn CableDevices>> {
            None
        }
    }

    #[test]
    fn choosing_b_then_a_during_talk_cancels_the_return_to_a() {
        let dir = tempfile::tempdir().unwrap();
        let asr = astarot_test_fakes::asr::FakeAsr::start();
        let capture = Arc::new(FakeCapture::new());
        capture.add_endpoint(Source::Mic, "a", "Mic A");
        capture.add_endpoint(Source::Mic, "b", "Mic B");
        let services = crate::controller::Services::default().with(|s| {
            s.audio = Arc::new(Microphones { second: true });
            let capture = capture.clone();
            s.transcription.capture = Arc::new(move |_| capture.clone());
        });
        let core = crate::controller::test_support::core(dir.path(), services);
        let routes = crate::controller::routes(&core);
        core.audio_devices().refresh();
        core.config().store_json(keys::SELECTED_MIC_HOST, json!("Windows WASAPI"));
        core.config().store_json(keys::AUTO_MIC_SELECT, json!(false));
        core.config().store_json(keys::SEND_MESSAGE_TO_VRC, json!(false));
        let call = |endpoint: &str, mut data: Value| {
            core.stamp(endpoint, &mut data);
            let reply = (routes.get(endpoint).unwrap().handler)(&data);
            assert_eq!(reply.status, 200, "{endpoint}: {:?}", reply.result);
            reply.result
        };
        let choose = |name: &str| assert_eq!(call("/set/data/selected_mic_device", json!(name)), name);
        choose("Mic A");
        call("/set/data/realtime_asr_settings", json!({
            "server": "external", "base_url": asr.base(), "model": "haas-ja",
            "mic": {"language": "ja", "follow_devices": true}
        }));
        let start = || {
            call("/run/start_realtime_asr", json!({"source": "mic"}));
            let deadline = Instant::now() + Duration::from_secs(5);
            while call("/get/data/realtime_asr_state", Value::Null)["mic"]["state"] != "ready" {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        };
        start();
        let mut lease = Some(core.microphone.claim_for_talk().unwrap());
        let handover = core.pause_planned_mic(&mut lease).unwrap();
        assert!(core.drain_realtime(Source::Mic));
        choose("Mic B");
        choose("Mic A");
        // Dropping the worker's last reference completes any return synchronously.
        drop(handover);
        assert!(!core.realtime_requested(Source::Mic));
        assert_eq!(asr.requested("GET /v1/models"), 1);
        assert_eq!(capture.opened().len(), 1);
        start();
        assert_eq!(capture.opened().len(), 2);
        assert!(core.close_realtime());
    }

    /// A Windows core with a cloud engine, made and never started, with its settings in `dir`.
    fn core(dir: &std::path::Path, told: Arc<Told>) -> Arc<Core> {
        core_with(dir, told, |_| {})
    }

    /// [`core`] with one microphone that `capture` records. It hears nothing unless told, so the
    /// engine is never asked.
    fn core_with_microphone(dir: &std::path::Path, told: Arc<Told>, capture: &FakeCapture) -> Arc<Core> {
        let capture = capture.clone();
        let core = core_with(dir, told, move |services| {
            services.audio = Arc::new(Microphones { second: false });
            services.transcription.capture = Arc::new(move |_| Arc::new(capture.clone()) as Arc<dyn CapturePlatform>);
        });
        core.audio_devices().refresh();
        // The choice the device page saves once it lists the microphone.
        core.config().store_json(keys::SELECTED_MIC_HOST, json!("Windows WASAPI"));
        core.config().store_json(keys::SELECTED_MIC_DEVICE, json!("Mic A"));
        core
    }

    /// The switch from the main screen.
    fn turn_on(core: &Arc<Core>, source: Source) -> Value {
        core.set_enable_transcription(source, TranscriptionOn::from_request(&json!({}))).result
    }

    fn core_with(dir: &std::path::Path, told: Arc<Told>, services_with: impl FnOnce(&mut super::super::Services)) -> Arc<Core> {
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform: Platform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        let mut services = super::super::Services::default();
        services.audio = Arc::new(NoDevices);
        services_with(&mut services);
        let core = Core::new(config, Arc::new(crate::log::Log::disabled()), told, services);
        // The areas find the core, as they do once its routes are made.
        let _ = crate::controller::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some("OpenAI_Whisper".to_string())).unwrap();
        // Nothing goes to VRChat from a test.
        core.config().write(keys::SEND_MESSAGE_TO_VRC, false).unwrap();
        core
    }

    // RR-01 (#1999): turning Mic input off revoked the delivery epoch, then waited for the
    // source's lock, and moved the recorder's revision on only once it had the lock. A transcript
    // the recorder handed in between made its guard with the new epoch and found its revision
    // current, so the text heard before the switch went off reached every output. The gap is the
    // off's own steps up to the revision, and longer while another request holds the lock before
    // it moves the revision, as realtime captions' start on the same source does while it looks
    // the device up. Nothing outside can hand a transcript in there at a chosen moment, so the test
    // holds the source's lock as that start does, and hands the transcript in as the recorder's
    // transcription thread does, with the recorder's revision. Since RR-02 a transcript carries the
    // epoch its audio was heard in, so what was heard before the off is dropped by that epoch as
    // well; the revision is what still drops audio the recorder heard after the revocation, while
    // the off waits for the lock, and that is the transcript handed in here.
    #[test]
    fn a_transcript_handed_in_while_turning_off_waits_for_the_source_reaches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let core = core(dir.path(), Arc::clone(&told));
        let source = Source::Mic;
        let i = index(source);
        // Mic input is on: its recorder runs with the current revision.
        core.config().write(keys::ENABLE_TRANSCRIPTION_SEND, true).unwrap();
        let revision = core.transcription.revisions[i].load(Ordering::SeqCst);
        let epoch = core.transcription.epochs[i].load(Ordering::SeqCst);

        // Another request holds the source's lock and has not stopped the recorder yet.
        let held = core.audio_devices().lock_source(source);
        let off = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.set_disable_transcription(source, TranscriptionOff { settings_pause: false })
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.transcription.epochs[i].load(Ordering::SeqCst) == epoch {
            assert!(Instant::now() < deadline, "turning off never revoked the delivery");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The recorder hands in what it heard after the switch went off, in the epoch it found.
        let heard = Transcript { text: "こんにちは".into(), language: None, asr_ms: 300 };
        let heard_in = core.transcription.epochs[i].load(Ordering::SeqCst);
        core.on_recorder_event(source, revision, Event::Transcript(heard, heard_in, (Instant::now(), Instant::now())));
        drop(held);
        let answer = off.join().unwrap();
        assert_eq!(answer.result, json!(false));

        let message = super::super::run_endpoint("transcription_mic");
        let told = told.0.lock().unwrap();
        assert!(!told.iter().any(|endpoint| endpoint == message), "the text heard before the switch went off reached the UI: {told:?}");
    }

    // RR-01 (#1999): the user's off and Talk AI taking the microphone do not share a lock, so both
    // can find the switch on. When the other one finishes in between and leaves the volume meter
    // running with a newer revision, this one must not make that revision old: the meter's own
    // reconfiguration would keep it, and its levels would be dropped until the next one.
    #[test]
    fn an_off_spares_the_volume_meter_another_off_started_after_it_found_the_switch_on() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Arc::new(Told::default()));
        let revisions = &core.transcription.revisions[index(Source::Mic)];
        let other_off_done = std::cell::Cell::new(false);
        let meter = std::cell::Cell::new(None);
        core.transcription.cut_off_recognition(Source::Mic, || {
            if other_off_done.replace(true) {
                // The other off has written the switch off.
                return false;
            }
            // This off finds the switch on. The other off then moves the revision before it
            // waits for the lock, and again when it starts the meter alone.
            revisions.fetch_add(2, Ordering::SeqCst);
            meter.set(Some(revisions.load(Ordering::SeqCst)));
            true
        });
        assert_eq!(Some(revisions.load(Ordering::SeqCst)), meter.get(), "the meter's revision was made old");
    }

    #[test]
    fn an_off_moves_the_revision_once_while_the_switch_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Arc::new(Told::default()));
        let revisions = &core.transcription.revisions[index(Source::Mic)];
        let before = revisions.load(Ordering::SeqCst);
        core.transcription.cut_off_recognition(Source::Mic, || false);
        assert_eq!(revisions.load(Ordering::SeqCst), before, "a switch already off moved the revision");
        core.transcription.cut_off_recognition(Source::Mic, || true);
        assert_eq!(revisions.load(Ordering::SeqCst), before + 1);
        // A recognising recorder started in between, with the switch still on, is cut off too.
        let started = std::cell::Cell::new(false);
        core.transcription.cut_off_recognition(Source::Mic, || {
            if !started.replace(true) {
                revisions.fetch_add(1, Ordering::SeqCst);
            }
            true
        });
        assert_eq!(revisions.load(Ordering::SeqCst), before + 3);
    }

    // RR-02 (#1999): the recorder marks each piece of audio with the delivery epoch, then the
    // pause, when the capture hands it over. When VRChat let go between those two reads, a piece
    // handed over while VRChat held the microphone back was marked with the mute's epoch and no
    // pause, so the recorder heard it and its transcript reached the outputs. Nothing outside can
    // stop the capture between its reads, so the test reads the epoch and the pause as the capture
    // does, with VRChat letting go between them, and hands the transcript in as the recorder's
    // transcription thread does.
    #[test]
    fn audio_marked_as_vrchat_lets_the_microphone_go_reaches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let core = core(dir.path(), Arc::clone(&told));
        let source = Source::Mic;
        let i = index(source);
        core.config().write(keys::ENABLE_TRANSCRIPTION_SEND, true).unwrap();
        let revision = core.transcription.revisions[i].load(Ordering::SeqCst);
        let hooks = core.transcription.mic_mute_hooks();

        (hooks.held_back)(true);
        // The capture reads the epoch while VRChat holds the microphone back.
        let heard_in = core.transcription.epochs[i].load(Ordering::SeqCst);
        (hooks.held_back)(false);
        // It reads the pause after VRChat let go, and finds none.
        assert!(!core.transcription.mic_paused.load(Ordering::SeqCst));

        let heard = Transcript { text: "こんにちは".into(), language: None, asr_ms: 300 };
        core.on_recorder_event(source, revision, Event::Transcript(heard, heard_in, (Instant::now(), Instant::now())));

        let message = super::super::run_endpoint("transcription_mic");
        let told = told.0.lock().unwrap();
        assert!(!told.iter().any(|endpoint| endpoint == message), "audio from the mute reached the UI: {told:?}");
    }

    // RR-02 (#1999): the OSC adapter's first report says whether VRChat holds the microphone back,
    // also when it does not. That report lets nothing go, so what the recorder has heard and asked
    // about is still delivered.
    #[test]
    fn only_letting_the_microphone_go_after_a_mute_moves_the_epoch() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Arc::new(Told::default()));
        let epoch = &core.transcription.epochs[index(Source::Mic)];
        let hooks = core.transcription.mic_mute_hooks();
        let before = epoch.load(Ordering::SeqCst);

        (hooks.held_back)(false);
        assert_eq!(
            epoch.load(Ordering::SeqCst),
            before,
            "the first report that VRChat holds nothing back moved the epoch"
        );
        assert!(!core.transcription.mic_paused.load(Ordering::SeqCst));

        (hooks.held_back)(true);
        assert!(core.transcription.mic_paused.load(Ordering::SeqCst));
        (hooks.held_back)(false);
        assert_eq!(epoch.load(Ordering::SeqCst), before + 2, "a mute and its end each move the epoch once");
        assert!(!core.transcription.mic_paused.load(Ordering::SeqCst));
    }

    // RR-03 (#1999): losing mute sync writes Mic input off under the mute lock and leaves the
    // recorder's stop to a thread that waits for the source's lock. That stop found the switch
    // already off, so it did not move the revision before it waited, as the user's off does
    // (RR-01), and a transcript the recorder handed in meanwhile reached every output. The test
    // holds the source's lock as another request would, loses sync through the hook, and hands
    // the transcript in as the recorder's transcription thread does, in the epoch it finds.
    #[test]
    fn a_transcript_handed_in_after_mute_sync_is_lost_reaches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let core = core(dir.path(), Arc::clone(&told));
        let source = Source::Mic;
        let i = index(source);
        core.config().write(keys::ENABLE_TRANSCRIPTION_SEND, true).unwrap();
        let revision = core.transcription.revisions[i].load(Ordering::SeqCst);

        let held = core.audio_devices().lock_source(source);
        (core.transcription.mic_mute_hooks().sync_lost)();
        assert!(!core.config().read(keys::ENABLE_TRANSCRIPTION_SEND), "losing mute sync left Mic input on");
        assert_ne!(
            core.transcription.revisions[i].load(Ordering::SeqCst),
            revision,
            "the recorder's revision stayed current while its stop waited for the source"
        );
        let heard = Transcript { text: "こんにちは".into(), language: None, asr_ms: 300 };
        let heard_in = core.transcription.epochs[i].load(Ordering::SeqCst);
        core.on_recorder_event(source, revision, Event::Transcript(heard, heard_in, (Instant::now(), Instant::now())));
        drop(held);

        let message = super::super::run_endpoint("transcription_mic");
        let told = told.0.lock().unwrap();
        assert!(!told.iter().any(|endpoint| endpoint == message), "what the recorder heard after mute sync was lost reached the UI: {told:?}");
    }

    // RR-03 (#1999): with nothing between them, the stop that losing mute sync leaves for the
    // source's lock closes the recorder the loss cut off, keeps the switch off and says so: a
    // start that ran meanwhile may have answered on.
    #[test]
    fn the_stop_of_lost_mute_sync_closes_the_recorder_it_cut_off_and_says_the_switch_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let capture = FakeCapture::new();
        let core = core_with_microphone(dir.path(), Arc::clone(&told), &capture);
        assert_eq!(turn_on(&core, Source::Mic), json!(true));

        core.lose_mute_sync();
        assert_eq!(capture.running(Source::Mic), 1, "the hook waited for the recorder");
        let mark = told.0.lock().unwrap().len();
        core.after_mute_sync_lost();
        assert_eq!(capture.running(Source::Mic), 0);
        assert!(!core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        assert_eq!(told.0.lock().unwrap()[mark..], ["/set/disable/transcription_send".to_string()]);
    }

    // RR-03 (#1999): Mic input turned on again before the stop that losing mute sync left for the
    // source's lock took it found the recorder still recognising, took it for running and answered
    // on. The stop then closed it and told nothing: the switch showed on with nothing recording. A
    // switch request after the loss now decides: the stop leaves what it turned on. The loss also
    // makes that recorder's revision old, so the start must not keep it either, or its text would
    // be dropped. Nothing outside can put the start between the hook and its thread, so the test
    // runs the hook's two steps with the start between them.
    #[test]
    fn mic_input_turned_on_before_the_stop_of_lost_mute_sync_stays_on() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let capture = FakeCapture::new();
        let core = core_with_microphone(dir.path(), Arc::clone(&told), &capture);
        assert_eq!(turn_on(&core, Source::Mic), json!(true));
        assert_eq!(capture.running(Source::Mic), 1);

        core.lose_mute_sync();
        let mark = told.0.lock().unwrap().len();
        assert_eq!(turn_on(&core, Source::Mic), json!(true));
        core.after_mute_sync_lost();

        assert_eq!(capture.running(Source::Mic), 1, "the stop closed the microphone turned on again");
        assert!(core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        assert!(core.transcription.recorder_level(Source::Mic).is_some(), "the recorder does not recognise");
        assert_eq!(capture.opened().len(), 2, "the start kept the recorder whose revision the loss made old");
        let told = told.0.lock().unwrap();
        assert!(
            !told[mark..].iter().any(|endpoint| endpoint == "/set/disable/transcription_send"),
            "the switch was told off after it was turned on again: {:?}",
            &told[mark..]
        );
        drop(told);
        core.transcription.stop_legacy(Source::Mic);
    }

    // RR-03 (#1999): a start that waited in the queue, or for the source's lock, while mute sync
    // was lost took the switch the loss had written off for one it may turn on, and its recorder
    // stayed: the loss's stop found the switch on. The loss came after the user asked for Mic
    // input, so it wins, and nothing opens the microphone. A start received after the loss turns
    // Mic input on and stays. The test stamps the requests as the queue does when they arrive.
    #[test]
    fn a_start_received_before_mute_sync_is_lost_answers_off_and_one_received_after_stays_on() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let capture = FakeCapture::new();
        let core = core_with_microphone(dir.path(), Arc::clone(&told), &capture);
        let received = || {
            let mut data = json!({});
            core.stamp("/set/enable/transcription_send", &mut data);
            TranscriptionOn::from_request(&data)
        };

        let before = received();
        core.lose_mute_sync();
        let after = received();
        assert_eq!(core.set_enable_transcription(Source::Mic, before).result, json!(false));
        assert!(capture.opened().is_empty(), "the start received before the loss opened the microphone");
        assert!(!core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        let mark = told.0.lock().unwrap().len();
        core.after_mute_sync_lost();
        assert!(told.0.lock().unwrap()[mark..].is_empty(), "the stop found something to stop");

        assert_eq!(core.set_enable_transcription(Source::Mic, after).result, json!(true));
        assert_eq!(capture.running(Source::Mic), 1);
        assert!(core.transcription.recorder_level(Source::Mic).is_some(), "the recorder does not recognise");
        core.transcription.stop_legacy(Source::Mic);
    }

    // #1999 (decision set 242, item 5): Settings pauses Mic input while it is open and resumes it
    // as it closes. A loss of mute sync since Mic input was last turned on stopped it, whether the
    // loss came while Settings had it paused or before the pause ran: the resume answers off and
    // opens nothing. Mic input that the user turned on after a loss is resumed. The test stamps
    // the requests as the queue does when they arrive.
    #[test]
    fn settings_resume_after_a_loss_of_mute_sync_answers_off() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let capture = FakeCapture::new();
        let core = core_with_microphone(dir.path(), Arc::clone(&told), &capture);
        let on = |data: Value| {
            let mut data = data;
            core.stamp("/set/enable/transcription_send", &mut data);
            TranscriptionOn::from_request(&data)
        };
        let user = || on(json!({}));
        let resume = || on(json!({ "reason": "settings_resume" }));
        let pause = || {
            let answer = core.set_disable_transcription(Source::Mic, TranscriptionOff { settings_pause: true });
            assert_eq!(answer.result, json!(false));
        };
        let lose = || {
            core.lose_mute_sync();
            core.after_mute_sync_lost();
        };

        // Without a loss, the resume turns Mic input on again.
        assert_eq!(core.set_enable_transcription(Source::Mic, user()).result, json!(true));
        pause();
        assert_eq!(core.set_enable_transcription(Source::Mic, resume()).result, json!(true));
        assert_eq!(capture.running(Source::Mic), 1);

        // Lost while Settings has it paused.
        pause();
        lose();
        let opened = capture.opened().len();
        assert_eq!(core.set_enable_transcription(Source::Mic, resume()).result, json!(false));
        assert_eq!(capture.opened().len(), opened, "the resume opened the microphone");
        assert!(!core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));

        // The user's ON after the loss failed: Mic input did not start, and the resume is still
        // declined once the ON could start.
        let engine = core.config().read_json(keys::SELECTED_TRANSCRIPTION_ENGINE);
        let _ = core.config().write_json(keys::SELECTED_TRANSCRIPTION_ENGINE, Value::Null);
        assert_eq!(core.set_enable_transcription(Source::Mic, user()).status, 400);
        let _ = core.config().write_json(keys::SELECTED_TRANSCRIPTION_ENGINE, engine);
        pause();
        assert_eq!(core.set_enable_transcription(Source::Mic, resume()).result, json!(false), "a failed ON lifted the decline");
        assert_eq!(capture.opened().len(), opened, "the resume opened the microphone");

        // Turned on by the user after the loss: resumed.
        assert_eq!(core.set_enable_transcription(Source::Mic, user()).result, json!(true));
        pause();
        assert_eq!(core.set_enable_transcription(Source::Mic, resume()).result, json!(true));
        assert_eq!(capture.running(Source::Mic), 1);

        // Lost while Mic input runs, before Settings' pause ran: Settings asked for it as it
        // opened, while the switch still showed on.
        lose();
        pause();
        let opened = capture.opened().len();
        assert_eq!(core.set_enable_transcription(Source::Mic, resume()).result, json!(false));
        assert_eq!(capture.opened().len(), opened, "the resume opened the microphone");
        assert_eq!(core.set_enable_transcription(Source::Mic, user()).result, json!(true));
        core.transcription.stop_legacy(Source::Mic);
    }

    // #1999: an ON that found Mic input on started nothing. Coming between a loss's count and its
    // write of the switch, it answered on, and the loss then stopped Mic input: it does not count
    // as Mic input's start, so Settings' resume stays declined. The test takes the loss's steps
    // itself, to put the ON between them.
    #[test]
    fn an_on_that_found_mic_input_on_as_mute_sync_was_lost_does_not_let_settings_resume_it() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let capture = FakeCapture::new();
        let core = core_with_microphone(dir.path(), Arc::clone(&told), &capture);
        let key = flags(Source::Mic).0;
        let on = |data: Value| {
            let mut data = data;
            core.stamp("/set/enable/transcription_send", &mut data);
            TranscriptionOn::from_request(&data)
        };
        assert_eq!(core.set_enable_transcription(Source::Mic, on(json!({}))).result, json!(true));

        // The loss has counted itself and not yet written the switch off.
        core.transcription.mute_sync_losses.fetch_add(1, Ordering::SeqCst);
        let opened = capture.opened().len();
        assert_eq!(core.set_enable_transcription(Source::Mic, on(json!({}))).result, json!(true));
        assert_eq!(capture.opened().len(), opened, "the ON opened the microphone again");
        core.transcription.cut_off_recognition(Source::Mic, || core.config().read(key));
        core.transcription.revoke(Source::Mic);
        let _ = core.config().write(key, false);
        core.after_mute_sync_lost();

        // Settings paused it as it opened, while the switch still showed on.
        let paused = core.set_disable_transcription(Source::Mic, TranscriptionOff { settings_pause: true });
        assert_eq!(paused.result, json!(false));
        let opened = capture.opened().len();
        let resumed = core.set_enable_transcription(Source::Mic, on(json!({ "reason": "settings_resume" })));
        assert_eq!(resumed.result, json!(false), "the ON that found Mic input on lifted the decline");
        assert_eq!(capture.opened().len(), opened, "the resume opened the microphone");
        assert!(!core.config().read(key));
    }

    // RR-03 (#1999): turning the volume meter on or off before that stop kept the recognition as
    // it was. The recorder started again recognising, with a current revision, so what it heard
    // reached the outputs until the stop had the lock, while the switch showed off.
    #[test]
    fn the_meter_changed_before_the_stop_of_lost_mute_sync_does_not_recognise_again() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let capture = FakeCapture::new();
        let core = core_with_microphone(dir.path(), Arc::clone(&told), &capture);
        let recognising = || core.transcription.legacy(Source::Mic).transcript;

        // The meter turned on.
        assert_eq!(turn_on(&core, Source::Mic), json!(true));
        core.lose_mute_sync();
        assert_eq!(core.set_enable_check(Source::Mic).result, json!(true));
        assert!(!recognising(), "turning the meter on recognised the microphone again");
        assert_eq!(capture.running(Source::Mic), 1, "the meter does not run");
        let mark = told.0.lock().unwrap().len();
        core.after_mute_sync_lost();
        assert!(told.0.lock().unwrap()[mark..].is_empty(), "the stop found something to stop");

        // The meter turned off.
        assert_eq!(turn_on(&core, Source::Mic), json!(true));
        assert!(recognising());
        core.lose_mute_sync();
        assert_eq!(core.set_disable_check(Source::Mic).result, json!(false));
        assert!(!recognising(), "turning the meter off recognised the microphone again");
        assert_eq!(capture.running(Source::Mic), 0);
        let mark = told.0.lock().unwrap().len();
        core.after_mute_sync_lost();
        assert!(told.0.lock().unwrap()[mark..].is_empty(), "the stop found something to stop");
    }

    // RV-16 (`docs/spec/atomicity.md`): saving a key asks the service for its models outside the
    // credential lock. A model chosen under that lock meanwhile, as an entry of the catalog
    // chooses its model (RW-29), is in the choice the save keeps when the new list has it: the
    // save reads the choice under the lock, not before it.
    #[test]
    fn a_key_s_save_keeps_a_model_chosen_while_it_waited_for_the_credential_lock() {
        let dir = tempfile::tempdir().unwrap();
        let listed = br#"{"data": [{"id": "whisper-large-v3"}, {"id": "distil-whisper"}]}"#;
        let core = core_with(dir.path(), Arc::default(), |services| {
            services.transcription.transport =
                Arc::new(|_, _| Ok(astarot_translation::http::Response::new(200, listed.to_vec())));
        });
        let config = core.config();
        let url = "http://127.0.0.1:9/v1";
        config.write_json(keys::TRANSCRIPTION_CUSTOM_URL, json!(url)).unwrap();
        config.store_json(keys::SELECTED_CUSTOM_WHISPER_MODEL, json!("whisper-large-v3"));

        let guard = core.credential_lock.lock().unwrap();
        let saver = {
            let core = Arc::clone(&core);
            std::thread::spawn(move || core.set_transcription_key("Custom_Whisper", Trimmed("new-key".into()), url.into()))
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.credential_lock.waiting() == 0 {
            assert!(!saver.is_finished(), "the save ended without asking for the credential lock");
            assert!(Instant::now() < deadline, "the save did not ask for the credential lock within 10 s");
            std::thread::sleep(Duration::from_millis(1));
        }
        config.store_json(keys::SELECTED_CUSTOM_WHISPER_MODEL, json!("distil-whisper"));
        drop(guard);
        let saved = saver.join().unwrap();
        assert_eq!(saved.status, 200, "{:?}", saved.result);
        assert_eq!(config.read_json(keys::SELECTED_CUSTOM_WHISPER_MODEL), json!("distil-whisper"), "the save put back the choice it read before");
        assert_eq!(config.read(keys::TRANSCRIPTION_AUTH_KEYS).get("Custom_Whisper"), Some("new-key"));
    }
}
