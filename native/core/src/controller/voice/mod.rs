//! TTS, direct voice, voice conversion and the voice route ([`controller.py`]: `getVoice*`,
//! `setVoiceSettings`, `enableTts`, `disableTts`, `stopVoice`, `muteVoice`, `resumeVoice`,
//! `get/set/start/stopDirectVoice*`, `getVcRuntime*`, `getIoFlow`, `_publishChatVoice`,
//! `_publishMicVoice` and `_speechServerEnded` for the TTS profiles).
//!
//! The speech bus is `astarot-tts`; direct voice, the RVC worker's owner and its runtime setup
//! are `astarot-voice-conversion`; the route's mute and the devices are `astarot-audio-routing`.
//! What reaches the PC's devices is behind [`VoicePlatform`].
//!
//! Nothing here writes text, audio, device names or paths to the log.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

mod audition;
mod flow;
pub mod platform;
mod recording;
mod voicevox;

pub use platform::{NativeVoice, NoGate, VoicePlatform};

use super::messages::{SpeechStage, SpokenMessage};
use super::resource_budget;
use super::routes::{Builder, OPEN};
use super::{Core, ok};
use crate::config::{Platform, TabSlots};
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use crate::protocol::input::{DirectVoiceSettings, ObjectSetting, VoiceSettingsChange};
use flow::{FlowState, IoTrace, IoTraces};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use astarot_audio_routing::Code as RouteCode;
use astarot_audio_routing::graph::{Source, SourceId};
use astarot_audio_routing::monitor::{MonitorOptions, MonitorSpec, MonitorTee};
use astarot_audio_routing::mute_state::MuteState;
use astarot_audio_routing::router::{Output, PlaybackToken};
use astarot_audio_routing::voice_route::{MuteBus, RouteOptions, VoiceRoute};
use astarot_audio_routing::volume::{UNITY, VolumeLevel, VolumeStage};
use astarot_speech_server::{Code as SpeechCode, Profile};
use astarot_tts::Code as TtsCode;
use astarot_tts::converted::{Chunks, ConversionSpeaker, ConvertedSpeechRouter, SpeakError};
use astarot_tts::engines::EngineClient;
use astarot_tts::in_app_voicevox::{InAppVoicevox, Placement, Released};
use astarot_tts::listener::{ListenerMonitor, ListenerMonitors, ProcessExit};
use astarot_tts::message_hook::{TranscriptUpdate, TranslationTarget, chat_event, microphone_event, microphone_original_event};
use astarot_tts::playback::{AudioRouter, FirstAudio, Frames, Monitor, OutputSink, SpeechRouter};
use astarot_tts::scheduler::{BusOptions, MonitorRequest, Synthesizer};
use astarot_tts::settings::{self as tts_settings, VoiceSettings, VoicevoxAsk};
use astarot_tts::{AudioFrame, CancelToken, SpeechCppTts, SpeechError, TtsError, VoiceEventBus};
use astarot_voice_conversion::direct::{ConvertedFactory, PassthroughFactory};
use astarot_voice_conversion::runtime::{RuntimeSetup, SetupOptions, SetupRequest};
use astarot_voice_conversion::{Code as VcCode, DeviceRoute, DirectVoice, ManagedRoute, MicrophoneTap, SpeakFailure, VcProcess, VcRoute};
use crate::config::{Config, Setting, SettingValue, keys};
use crate::protocol::input::{DirectStart, EngineVoicesQuery, RvcAudition, TtsModelQuery, TtsOn, VcRuntimeCancel, VoiceAudition};
use crate::voice_settings::{DirectMode, DirectSettings};

const SETTINGS_KEY: Setting<VoiceSettings> = keys::VOICE_SETTINGS;
const DIRECT_KEY: Setting<DirectSettings> = keys::DIRECT_VOICE_SETTINGS;
/// The notice that the Linux virtual microphone has a new name (ADR-014, 2.8).
const RENAME_NOTICE_KEY: Setting<bool> = keys::MANAGED_ROUTE_RENAME_NOTICE_PENDING;
/// A started server enforces its own start timeout; this only bounds the toggle's wait.
const TTS_SERVER_WAIT: Duration = Duration::from_secs(astarot_speech_server::server::START_TIMEOUT.as_secs() + 5);
/// Server failures with their own next step; the rest share a generic code.
const TTS_START_FAILURES: [SpeechCode; 8] = [
    SpeechCode::SpeechServerOutOfMemory,
    // #517: a model file speech.cpp could not read; the end of the server marks its download.
    SpeechCode::SpeechServerModelUnreadable,
    // #2006: a model file a later speech.cpp reads, or of a kind this one does not run: not
    // damaged, so no download is marked, and the words say what fixes it.
    SpeechCode::SpeechServerModelTooNew,
    SpeechCode::SpeechServerModelUnsupported,
    SpeechCode::SpeechServerStartTimeout,
    SpeechCode::SpeechServerLowLatencyRequiresGpuIrodori,
    SpeechCode::SpeechServerVulkanMissing,
    SpeechCode::SpeechServerDeviceFailed,
];

/// The code a failed server start is told by: the server's own when it has its own next step
/// ([`TTS_START_FAILURES`]), else the generic one.
fn tts_start_failure(code: Option<SpeechCode>) -> &'static str {
    code.filter(|code| TTS_START_FAILURES.contains(code)).map_or(UiErrorCode::SpeechServerStartFailed.as_str(), SpeechCode::as_str)
}
const ENGINE_VOICE_LIMIT: usize = 500;

fn profile(role: &str) -> Profile {
    if role == "japanese" { Profile::Japanese } else { Profile::Multilingual }
}

fn refused(status: u16, code: &str) -> Reply {
    Reply::status(status, json!({ "error_code": code }))
}

/// The bundled server a TTS voice audition reads with (#415): run `run` of `role`'s profile, ready
/// at the press or not, and the audition's hold on it when an audition started it (#1398 ★2).
struct AuditionServer {
    role: &'static str,
    run: u64,
    ready: bool,
    lease: Option<AuditionLease>,
}

impl AuditionServer {
    /// The server's address once its run is ready, waited for on the audition's thread. A start
    /// that fails gives the start's code, as the switch's ON does; a server stopped meanwhile
    /// `voice_audition_server_not_ready`; an audition that ends first its token's reason.
    fn ready_url(&self, core: &Weak<Core>, token: &CancelToken) -> Result<String, String> {
        let deadline = Instant::now() + TTS_SERVER_WAIT;
        loop {
            let core = core.upgrade().ok_or(UiErrorCode::VoiceAuditionClosed.as_str())?;
            let hub = core.speech_servers().hub();
            // The run, unlike the public generation, stays when a server ends by itself.
            if hub.current_run(profile(self.role)) != Some(self.run) {
                return Err(UiErrorCode::VoiceAuditionServerNotReady.as_str().into());
            }
            let row = hub.profile_state(profile(self.role));
            match row.health.state {
                astarot_speech_server::State::Failed => {
                    return Err(tts_start_failure(row.health.error_code).into());
                }
                astarot_speech_server::State::Ready => {
                    return hub.binding(profile(self.role)).map_err(|_| UiErrorCode::VoiceAuditionServerNotReady.as_str().into());
                }
                astarot_speech_server::State::Preparing => {}
                // Stopped meanwhile, by the switch's OFF.
                _ => return Err(UiErrorCode::VoiceAuditionServerNotReady.as_str().into()),
            }
            drop(core);
            if Instant::now() >= deadline {
                return Err(UiErrorCode::SpeechServerStartTimeout.as_str().into());
            }
            if token.wait(Duration::from_millis(50)) {
                return Err(token.reason().code().to_owned());
            }
        }
    }
}

/// An audition's hold on the bundled server it started (#1398 ★2), let go of as the audition
/// ends: the server stops then, unless TTS uses it or a newer press holds it.
struct AuditionLease {
    core: Weak<Core>,
    role: &'static str,
    run: u64,
    lease: u64,
}

impl Drop for AuditionLease {
    fn drop(&mut self) {
        if let Some(core) = self.core.upgrade()
            && let Some(voice) = core.voice()
        {
            voice.release_audition_server(&core, self.role, self.run, self.lease);
        }
    }
}

/// The TTS servers the main toggle started, as role → run; a server started by
/// `/run/start_speech_server` is never adopted or stopped by the toggle. A server the launch
/// started for the toggle (#1154) is `held` until the toggle first uses it and takes it over.
/// A server a voice audition started (#1398 ★2) is `auditioned`, as role → (run, the hold of the
/// last press that uses it): an ON shares it, and the last of the two to let go stops it.
#[derive(Default)]
struct TtsOwner {
    owned: HashMap<&'static str, u64>,
    held: HashMap<&'static str, u64>,
    auditioned: HashMap<&'static str, (u64, u64)>,
    /// The last hold given to an audition.
    leases: u64,
    released: HashMap<&'static str, u64>,
    ended: HashMap<&'static str, u64>,
    attempts: Vec<Arc<AtomicBool>>,
    /// The roles whose bundled servers an ON waits for, once for each ON that waits.
    waiting: Vec<&'static str>,
}

/// The speech bus as the route's software mute. A mute also ends a voice audition.
struct BusMute(Arc<VoiceEventBus>, Arc<audition::Audition>);

impl MuteBus for BusMute {
    fn set_muted(&self, muted: bool) {
        self.0.set_muted(muted);
        if muted {
            self.1.stop();
        }
    }
}

/// What speech and direct voice keep between requests.
pub struct Voice {
    core: Weak<Core>,
    platform: Arc<dyn VoicePlatform>,
    windows: bool,
    linux: bool,
    bus: Arc<VoiceEventBus>,
    /// `_voice_settings_lock`: voice settings, direct voice settings and their effects.
    settings_lock: Mutex<()>,
    owner: Mutex<TtsOwner>,
    direct: Arc<DirectVoice>,
    route: VoiceRoute,
    direct_closed: AtomicBool,
    direct_engine: Mutex<Option<String>>,
    traces: IoTraces,
    runtimes: RuntimeSetup,
    monitor_logged: Mutex<Option<String>>,
    realtime_mic: Mutex<Option<Arc<dyn Fn() -> bool + Send + Sync>>>,
    /// A Seed-VC conversion saved by an earlier version was moved to RVC at this start; the
    /// direct voice state says so until the settings are saved again (#391).
    seed_vc_moved: AtomicBool,
    /// The voice audition of the TTS catalog, on the monitor output only (#415).
    audition: Arc<audition::Audition>,
    /// In-app VOICEVOX (ADR-019): its worker, measured and started for the chosen voice.
    voicevox: InAppVoicevox,
    /// Where in-app VOICEVOX finds its worker, runtime and voice models.
    voicevox_places: VoicevoxPlaces,
    /// The saved phrases being sent whose audio plays in place of reading them aloud (#1746): the
    /// slot by the message's id, from the send's admission to its answer.
    saved_phrases: Mutex<HashMap<String, &'static str>>,
    /// A saved phrase's speech being recorded into its audio (#1746).
    recorder: Arc<recording::Recorder>,
    /// Who hears the microphone through the running conversion's capture (#1563): every
    /// conversion passes what it captures here ([`Voice::hear_microphone`]).
    microphone_tap: Arc<Mutex<Option<MicrophoneTap>>>,
}

/// A hold on the microphone as the conversion captures it ([`Voice::hear_microphone`]). Dropping
/// it stops the hearing.
pub(crate) struct MicrophoneHold {
    slot: Arc<Mutex<Option<MicrophoneTap>>>,
    tap: MicrophoneTap,
}

impl Drop for MicrophoneHold {
    fn drop(&mut self) {
        let mut slot = self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A later hold keeps its own tap.
        if slot.as_ref().is_some_and(|tap| Arc::ptr_eq(tap, &self.tap)) {
            *slot = None;
        }
    }
}

/// The places in-app VOICEVOX looks in at each start.
#[derive(Clone)]
struct VoicevoxPlaces {
    /// The shipped worker, or `None` in a package without it.
    worker: Option<PathBuf>,
    runtimes_root: PathBuf,
    models_root: PathBuf,
    target: Option<astarot_voice_conversion::runtime::Target>,
}

// ---------------------------------------------------------------- devices

/// The speech bus's token as an output's.
struct Token<'a>(&'a CancelToken);

fn speech_error(error: SpeechError) -> astarot_audio_routing::Error {
    astarot_audio_routing::Error::reported_speech(error.code())
}

impl PlaybackToken for Token<'_> {
    fn check(&self) -> astarot_audio_routing::Result<()> {
        self.0.check().map_err(speech_error)
    }
    fn is_set(&self) -> bool {
        self.0.is_set()
    }
    fn wait(&self, timeout: Duration) -> bool {
        self.0.wait(timeout)
    }
    fn begin_playback(&self) -> astarot_audio_routing::Result<()> {
        self.0.begin_playback().map_err(speech_error)
    }
    fn commit_audio_write(&self, pcm: &[u8], write: &mut dyn FnMut() -> std::io::Result<usize>) -> astarot_audio_routing::Result<std::io::Result<usize>> {
        let mut failure = None;
        match self.0.commit_audio_write(pcm, || write().map_err(|error| failure.insert(error).kind())) {
            Ok(count) => Ok(Ok(count)),
            Err(astarot_tts::cancel::CommitError::Write(kind)) => Ok(Err(failure.take().unwrap_or_else(|| kind.into()))),
            Err(astarot_tts::cancel::CommitError::Speech(error)) => Err(speech_error(error)),
        }
    }
}

fn tts_error(error: astarot_audio_routing::Error) -> TtsError {
    if error.kind() == astarot_audio_routing::Kind::Speech { TtsError::Speech(SpeechError::from_code(error.code())) } else { TtsError::Output }
}

/// A device output as the speech bus's sink.
struct Sink(Box<dyn Output>);

impl OutputSink for Sink {
    fn write(&mut self, pcm: &[u8], token: &CancelToken) -> Result<(), TtsError> {
        self.0.write(pcm, &Token(token)).map_err(tts_error)
    }
    fn close(&mut self, drain: bool, token: &CancelToken) -> Result<(), TtsError> {
        self.0.close(drain, &Token(token)).map_err(tts_error)
    }
}

/// The audio routing's monitor as the speech bus's.
struct TeeMonitor(MonitorTee);

impl Monitor for TeeMonitor {
    fn offer(&self, pcm: &[u8], sample_rate: u32, channels: u16) {
        self.0.offer(pcm, sample_rate, channels);
    }
    fn close(&self, drain: bool) {
        self.0.close(drain);
    }
    fn join(&self, timeout: Duration) -> bool {
        self.0.join(timeout)
    }
}

/// The volume `key` holds now (`TTS_OUTPUT_VOLUME` or `RVC_OUTPUT_VOLUME`, #1835): the voice
/// reads it at each block, so a change is heard at once. 100 once the settings are gone.
fn volume_of(config: &Arc<Config>, key: Setting<i64>) -> VolumeLevel {
    let config = Arc::downgrade(config);
    Arc::new(move || config.upgrade().and_then(|config| u16::try_from(config.read(key)).ok()).unwrap_or(UNITY))
}

/// The speech the TTS output plays, at the volume of `TTS_OUTPUT_VOLUME` (#1835, decision 2 (a) of
/// 2026-12-04): the output and its monitor hear it at that volume, a saved phrase's audio too.
/// Speech through the conversion does not come here: the conversion plays it at its own volume
/// (`RVC_OUTPUT_VOLUME`).
struct LeveledSpeech {
    router: AudioRouter,
    volume: VolumeLevel,
}

impl SpeechRouter for LeveledSpeech {
    fn play(&self, frames: Frames, device: &str, token: &CancelToken, on_first_audio: FirstAudio<'_>, monitor: Option<Arc<dyn Monitor>>) -> Result<(), TtsError> {
        self.router.play(Box::new(Leveled::new(frames, self.volume.clone())), device, token, on_first_audio, monitor)
    }
}

/// `frames` cut into the 10 ms blocks the output writes, each at the volume read just before it is
/// handed on, so that a change is heard within 10 ms also in a frame that holds a whole sentence or
/// a saved phrase's whole audio. An empty frame goes on as it is.
struct Leveled {
    frames: Frames,
    volume: VolumeLevel,
    stage: Option<VolumeStage>,
    /// The frame being cut, and how many of its bytes have gone on.
    current: Option<(AudioFrame, usize)>,
}

impl Leveled {
    fn new(frames: Frames, volume: VolumeLevel) -> Self {
        Self { frames, volume, stage: None, current: None }
    }
}

impl Iterator for Leveled {
    type Item = Result<AudioFrame, SpeechError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((frame, sent)) = &mut self.current {
                let (rate, channels, pcm) = (frame.sample_rate(), frame.channels(), frame.pcm());
                if *sent < pcm.len() {
                    // As `AudioRouter` writes them: 10 ms, whole frames of samples.
                    let block = (rate as usize / 100).max(1) * usize::from(channels) * 2;
                    let end = (*sent + block).min(pcm.len());
                    let stage = self.stage.get_or_insert_with(|| VolumeStage::new(rate));
                    let leveled = stage.apply(&pcm[*sent..end], channels, (self.volume)()).into_owned();
                    *sent = end;
                    // Whole samples of the frame's own format, which it had passed.
                    return Some(Ok(AudioFrame::new(leveled, rate, channels).expect("a part of a frame is a frame")));
                }
                self.current = None;
            }
            match self.frames.next()? {
                Ok(frame) if frame.pcm().is_empty() => return Some(Ok(frame)),
                Ok(frame) => self.current = Some((frame, 0)),
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

/// Direct voice as the conversion speech goes through (ADR-007).
struct Speaker(Arc<DirectVoice>);

impl ConversionSpeaker for Speaker {
    fn speaking_available(&self) -> bool {
        self.0.speaking_available()
    }

    fn speak(&self, chunks: Chunks<'_>, token: &CancelToken, on_first_audio: FirstAudio<'_>) -> Result<(), SpeakError> {
        let mut pcm = chunks.map(|chunk| chunk.map_err(|error| error.code().to_owned()));
        let check = || token.check().map_err(|error| error.code().to_owned());
        let mut first = |at: i64, rate: u32| on_first_audio(at, rate).map_err(|error| error.code().to_owned());
        match self.0.speak(&mut pcm, &check, &mut first) {
            Ok(()) => Ok(()),
            Err(SpeakFailure::Unavailable) => Err(SpeakError::Unavailable),
            Err(SpeakFailure::Caller(code)) => Err(SpeakError::Speech(SpeechError::from_code(&code))),
        }
    }
}

// ---------------------------------------------------------------- construction

impl Voice {
    fn new(core: &Arc<Core>) -> Arc<Voice> {
        let config = core.config();
        let env = config.environment();
        let platform = core.services().voice.clone();
        let windows = env.platform == Platform::Windows;
        let linux = env.platform == Platform::Linux;
        let tts_platform = if windows { tts_settings::Platform::Windows } else { tts_settings::Platform::Other };
        let mut saved = config.read(SETTINGS_KEY);
        if saved.routing == "managed" && !linux {
            // Carried over from Linux. No such route exists here, and its mute could never be
            // confirmed, so the setting could not be left afterwards.
            saved.routing = "external".into();
            saved.mode = "off".into();
            saved.mic_mode = "off".into();
            let _ = config.write(SETTINGS_KEY, saved.clone());
        }
        let settings = VoiceSettings::from_value_on(&saved.to_value(), tts_platform).unwrap_or_default();
        // The settings load moved a saved Seed-VC engine to RVC (`voice_settings::load_direct`).
        // Only a conversion the user had chosen is worth a word: Seed-VC was also Python's default.
        let started_direct = config.saved_at_start(DIRECT_KEY);
        let seed_vc_moved = started_direct["engine"] == crate::voice_settings::RETIRED_ENGINE && started_direct["mode"] == "converted";
        if seed_vc_moved {
            core.step("[voice] a saved Seed-VC conversion moved to RVC");
        }

        let weak = Arc::downgrade(core);
        let app_dir = env.app_dir.clone();
        let passthrough: PassthroughFactory = {
            let (platform, app_dir) = (platform.clone(), app_dir.clone());
            Arc::new(move |output| platform.passthrough(&app_dir, output))
        };
        let microphone_tap: Arc<Mutex<Option<MicrophoneTap>>> = Arc::default();
        let converted: ConvertedFactory = {
            let platform = platform.clone();
            let worker = platform.rvc_worker(&app_dir);
            let settings = weak.clone();
            let runtimes_root = env.state_dir.join("vc_runtimes");
            let taps = microphone_tap.clone();
            let volume = volume_of(config, keys::RVC_OUTPUT_VOLUME);
            Arc::new(move |options, monitor, output| {
                // Seed-VC ran on Python and ended with it; a start of it fails as one whose
                // runtime is missing did.
                if options.get("engine").and_then(Value::as_str) != Some("rvc") {
                    return Err(VcCode::VcEngineUnavailable.into());
                }
                let route: Arc<dyn VcRoute> = match output {
                    // Windows: the chosen output device.
                    Some(output) => {
                        let devices = platform.route_devices().ok_or(VcCode::VcEngineUnavailable)?;
                        Arc::new(DeviceRoute::new(output, devices, platform.monitor_output()))
                    }
                    // Linux: the managed VC input, captured from PipeWire (decision 11).
                    None => {
                        let devices = platform.managed_vc_devices().ok_or(VcCode::VcEngineUnavailable)?;
                        Arc::new(ManagedRoute::new(devices, platform.monitor_output()))
                    }
                };
                let options = with_block(options, settings.upgrade().map(|core| core.config().read_json(keys::RVC_BLOCK_MS)));
                // The DirectML runtime (shared with the translation), looked up at each start: it
                // may have been set up since the app started.
                let directml = astarot_voice_conversion::runtime::directml_libraries(&runtimes_root).map(|found| found.lib);
                let process = VcProcess::rvc(&options, &worker, directml.as_deref(), route, monitor)?;
                // The converted voice at its own volume (#1835), speech through it too.
                process.set_output_volume(volume.clone());
                // Whoever holds the microphone's hearing now hears what this conversion captures.
                let taps = taps.clone();
                process.set_microphone_tap(Some(Arc::new(move |pcm: &[u8]| {
                    let tap = taps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                    if let Some(tap) = tap {
                        tap(pcm);
                    }
                })));
                Ok(Box::new(process) as Box<dyn astarot_voice_conversion::DirectBackend>)
            })
        };
        let direct = Arc::new(DirectVoice::new(passthrough, Some(converted)));

        let output_platform = platform.clone();
        let factory = move |device: &str, rate: u32, channels: u16| -> Result<Box<dyn OutputSink>, TtsError> {
            Ok(Box::new(Sink(output_platform.speech_output(device, rate, channels).map_err(tts_error)?)))
        };
        let speech = LeveledSpeech { router: AudioRouter::new(Arc::new(factory)), volume: volume_of(config, keys::TTS_OUTPUT_VOLUME) };
        let mut options = BusOptions::new(Arc::new(speech));
        let owner = Arc::downgrade(core);
        options.audio_tap = Some(Arc::new(move |event, frame| {
            if let Some(core) = owner.upgrade() {
                core.file_audio(event.source.as_str(), event.timestamp_ns, event.file_run, frame);
            }
        }));
        let voicevox_places = VoicevoxPlaces {
            worker: platform.voicevox_worker(&app_dir),
            runtimes_root: env.state_dir.join("vc_runtimes"),
            models_root: env.state_dir.join("downloaded_models"),
            target: platform.runtime_target(),
        };
        let voicevox = {
            let places = voicevox_places.clone();
            InAppVoicevox::new(
                platform.voicevox_launcher(),
                Arc::new(move |style| voicevox::files(places.worker.as_deref(), &places.runtimes_root, &places.models_root, places.target, style)),
            )
        };
        // A worker's process that a stop left running is in use until it ends (#2136): the
        // switches' answer follows as one joins the list and as one ends, with no line of its own.
        let readiness = Arc::clone(core.readiness_watch());
        voicevox.on_left_change(Arc::new(move || readiness.poke()));
        // Japanese from an installed engine (ADR-008), or from in-app VOICEVOX (ADR-019).
        let installed = astarot_tts::engines::engine_factory();
        let in_app = voicevox.clone();
        options.engine_factory = Some(Arc::new(move |engine: &str, url: &str| -> Result<Box<dyn Synthesizer>, TtsError> {
            if engine == tts_settings::VOICEVOX_CORE {
                return Ok(Box::new(in_app.clone()));
            }
            installed(engine, url)
        }));
        options.enabled = false;
        let servers = weak.clone();
        options.resolve_server = Some(Arc::new(move |role: &str| {
            let core = servers.upgrade().ok_or(TtsError::Speech(SpeechError::new(astarot_tts::Code::SpeechServerNotReady)))?;
            core.speech_servers().hub().binding(profile(role)).map_err(|_| TtsError::Speech(SpeechError::new(astarot_tts::Code::SpeechServerNotReady)))
        }));
        let monitor_platform = platform.clone();
        options.monitor_factory = Some(Arc::new(move |request: MonitorRequest| -> Result<Arc<dyn Monitor>, TtsError> {
            let on_error = request.on_error.clone();
            let on_ready = request.on_ready.clone();
            let tee = MonitorTee::new(
                &request.device,
                request.volume,
                MonitorOptions {
                    exclude: request.exclude.clone(),
                    factory: monitor_platform.monitor_output(),
                    on_error: Some(Arc::new(move |code: &str| on_error(code))),
                    on_ready: Some(Arc::new(move || on_ready())),
                    max_buffer_ms: 500,
                },
            );
            Ok(Arc::new(TeeMonitor(tee)))
        }));
        let logger = weak.clone();
        options.on_monitor_error = Some(Arc::new(move |code: &str| {
            if let Some(core) = logger.upgrade() {
                // A fixed identifier, never a device name.
                core.step(&format!("[voice] monitor output unavailable {code}"));
            }
        }));
        options.on_failure = Some(Arc::new(|code: &str| crate::errors::report_failure(crate::errors::Area::Tts, code)));
        options.converted_router = Some(Arc::new(ConvertedSpeechRouter::new(Arc::new(Speaker(direct.clone())))));
        let started = weak.clone();
        options.on_first_audio = Some(Arc::new(move |event, timestamp, converted, asked| {
            // The flow panel: when this message became audible, how long its synthesis took,
            // and by which path.
            if let Some(core) = started.upgrade() {
                // The avatar link (#382): speech is heard now.
                core.avatar_speech_heard();
                if let Some(voice) = core.voice().cloned() {
                    let conversion = if converted { voice.direct.health().round_trip_ms } else { None };
                    voice.traces.speech_started(&event.event_id, timestamp, converted, conversion, Some(timestamp - asked));
                }
            }
        }));
        let bus = Arc::new(VoiceEventBus::new(settings.clone(), options));

        let muted_direct = direct.clone();
        let store = MuteState::new(config.path().with_file_name("voice_mute_state.json"));
        let audition = audition::Audition::new();
        // The units of the route's old names stopped: the microphone VRChat had chosen is gone.
        // Kept until the user closes the notice, so that a start that ends first still shows it.
        let renamed = weak.clone();
        let on_retired = Arc::new(move || {
            if let Some(core) = renamed.upgrade() {
                let _ = core.config().write_json(RENAME_NOTICE_KEY, json!(true));
                core.step("[voice] the managed route retired its legacy units");
            }
        });
        let route = VoiceRoute::new(
            Arc::new(BusMute(bus.clone(), audition.clone())),
            platform.gate(&app_dir),
            Arc::new(store),
            RouteOptions {
                poll_interval: Duration::from_millis(100),
                on_muted: Some(Arc::new(move |muted| muted_direct.set_monitor_muted(muted))),
                on_retired: Some(on_retired),
            },
        );
        let emitter = weak.clone();
        let traces = IoTraces::new(Arc::new(move |payload| {
            if let Some(core) = emitter.upgrade() {
                // A readout never stops the message it describes.
                core.run(200, "/run/io_trace", payload);
            }
        }));
        let runtimes = RuntimeSetup::new(SetupOptions {
            root: env.state_dir.join("vc_runtimes"),
            target: platform.runtime_target(),
            transport: platform.runtime_transport(),
            gpu_check: {
                let platform = platform.clone();
                Arc::new(move || platform.nvidia_driver())
            },
            worker: platform.rvc_worker(&app_dir),
            voicevox_worker: platform.voicevox_worker(&app_dir),
            free_space: Arc::new(|path: &Path| astarot_ops::downloads::free_space(path).ok()),
            entries: platform.runtime_entries(),
            loaded: {
                let platform = platform.clone();
                Arc::new(move || platform.loaded_libraries())
            },
        });
        let voice = Arc::new(Voice {
            core: weak,
            platform,
            windows,
            linux,
            bus,
            settings_lock: Mutex::new(()),
            owner: Mutex::new(TtsOwner::default()),
            direct,
            route,
            direct_closed: AtomicBool::new(false),
            direct_engine: Mutex::new(None),
            traces,
            runtimes,
            monitor_logged: Mutex::new(None),
            realtime_mic: Mutex::new(None),
            seed_vc_moved: AtomicBool::new(seed_vc_moved),
            audition,
            voicevox,
            voicevox_places,
            saved_phrases: Mutex::new(HashMap::new()),
            recorder: recording::Recorder::new(),
            microphone_tap,
        });
        let _ = voice.route.configure(settings.routing == "managed", Duration::from_secs(3), voice.gate_suppresses_direct(&settings));
        voice.apply_direct_policy(&settings);
        voice
    }

    fn core(&self) -> Option<Arc<Core>> {
        self.core.upgrade()
    }

    fn tts_platform(&self) -> tts_settings::Platform {
        if self.windows { tts_settings::Platform::Windows } else { tts_settings::Platform::Other }
    }

    // ------------------------------------------------------------ policies

    fn suppresses_direct(settings: &VoiceSettings) -> bool {
        settings.mic_mode != "off" && settings.direct_policy == "suppress"
    }

    /// Speech through the conversion leaves by the conversion's sink, so the OS gate cannot
    /// silence that sink; the conversion silences the microphone's blocks itself.
    fn gate_suppresses_direct(&self, settings: &VoiceSettings) -> bool {
        Self::suppresses_direct(settings) && settings.conversion != "on"
    }

    fn apply_direct_policy(&self, settings: &VoiceSettings) {
        let (suppress, through) = (Self::suppresses_direct(settings), settings.conversion == "on");
        // The managed route does this with an OS gate; a device route has none.
        self.direct.set_suppressed(self.windows && suppress && !through);
        // Block by block, on either route, while speech goes through the conversion (ADR-007).
        self.direct.set_direct_suppressed(suppress && through);
    }

    // ------------------------------------------------------------ status

    /// The servers an ON waits for, if one waits.
    fn waiting(&self) -> Vec<Profile> {
        let mut roles = self.owner.lock().unwrap().waiting.clone();
        roles.sort_unstable();
        roles.dedup();
        roles.into_iter().map(profile).collect()
    }

    /// A speech is in progress (made or heard): the avatar link's `speaking` (#382).
    pub(crate) fn speech_active(&self) -> bool {
        self.bus.status().active
    }

    /// The voice changer converts the microphone now: the avatar link's `rvc` (#382).
    pub(crate) fn conversion_active(&self) -> bool {
        converts(&self.direct.health())
    }

    fn status(&self) -> Value {
        let mut status = serde_json::to_value(self.bus.status()).expect("the status serializes");
        // An ON request is waiting for a bundled server to load, and how far it has come (#1393).
        let waiting = self.waiting();
        let stage = self.core().filter(|_| !waiting.is_empty()).map(|core| core.speech_servers().wait_stage(&waiting));
        status["tts_server_starting"] = json!(!waiting.is_empty());
        status["tts_server_stage"] = json!(stage);
        status
    }

    fn route_status(&self) -> Value {
        let status = self.route.status();
        let mut reply = json!({
            // The state of the mute control as one value (RoutePhase, #1670): the UI reads whether the
            // route has settled and whether a resume may be asked for from it.
            "phase": status.phase().name(),
            "managed": status.managed, "requested_muted": status.requested_muted, "observed_muted": status.observed_muted,
            "ready": status.ready, "pending": status.pending, "error": status.error, "preparing": status.preparing,
            "generation": status.generation, "closed": status.closed,
            "requested_direct_suppressed": status.requested_direct_suppressed,
            "observed_direct_suppressed": status.observed_direct_suppressed,
            "observation_id": status.observation_id, "covers_direct": self.windows,
        });
        // The virtual microphone has a new name: VRChat has to be pointed at it once (ADR-014, 2.8).
        if self.core().is_some_and(|core| core.config().read(RENAME_NOTICE_KEY)) {
            reply["notice"] = json!("managed_route_renamed");
        }
        reply
    }

    /// The user closed the notice of the virtual microphone's new name.
    fn close_rename_notice(&self, core: &Core) -> Reply {
        let _ = core.config().write_json(RENAME_NOTICE_KEY, json!(false));
        ok(self.route_status())
    }

    /// Whether direct voice goes to the chosen output device (Windows) rather than the managed
    /// route: `output_route` of the direct voice state.
    pub(crate) fn output_route_is_device(&self) -> bool {
        self.windows
    }

    fn direct_state(&self) -> Value {
        let health = self.direct.health();
        // The conversion's errors are not kept elsewhere: log each new monitor code once.
        {
            let mut logged = self.monitor_logged.lock().unwrap();
            if let Some(code) = health.monitor_error.as_ref().filter(|code| logged.as_ref() != Some(*code))
                && let Some(core) = self.core()
            {
                core.step(&format!("[voice] monitor output unavailable {code}"));
            }
            *logged = health.monitor_error.clone();
        }
        let mut state = health.to_json();
        let settings = self.core().map(|core| core.config().read_json(DIRECT_KEY)).unwrap_or(Value::Null);
        state.insert("settings".into(), settings);
        state.insert("output_route".into(), json!(if self.output_route_is_device() { "device" } else { "managed" }));
        if self.seed_vc_moved.load(Ordering::SeqCst) {
            state.insert("notice".into(), json!("seed_vc_moved_to_rvc"));
        }
        Value::Object(state)
    }
}

// ---------------------------------------------------------------- TTS

impl Voice {
    /// The selected roles at an epoch; mute is allowed only for the end-dependency check.
    fn tts_roles(&self, core: &Core, generation: u64, allow_muted: bool) -> Result<Vec<&'static str>, &'static str> {
        let state = self.bus.status();
        if generation != state.tts_generation {
            return Err(UiErrorCode::TtsStateChanged.as_str());
        }
        // Name the blocking condition: the UI turns each code into its next step.
        if state.closed {
            return Err(RouteCode::VoiceRouteClosed.as_str());
        }
        if state.muted && !allow_muted {
            return Err(UiErrorCode::VoiceRouteMuted.as_str());
        }
        Self::roles_of(core, &self.bus.settings(), core.config().read(keys::ENABLE_TRANSLATION))
    }

    /// The roles TTS reads in with `settings`, `translating` or not: the languages of the
    /// selected tab that the modes read, each as its server's role.
    fn roles_of(core: &Core, settings: &VoiceSettings, translating: bool) -> Result<Vec<&'static str>, &'static str> {
        if settings.mode == "off" && settings.mic_mode == "off" {
            return Err(UiErrorCode::TtsSourceNotSelected.as_str());
        }
        let inputs = core.delivery_inputs();
        let your_language = inputs.your.first().map(|own| own.language.clone());
        let mut languages = Vec::new();
        if settings.mode == "original" {
            languages.push(your_language.clone().ok_or(UiErrorCode::SpeechServerOrSettingsNotReady.as_str())?);
        }
        if settings.mic_mode == "original" {
            languages.push(core.mic_speech_language(your_language.as_deref()).ok_or(UiErrorCode::SpeechServerOrSettingsNotReady.as_str())?);
        }
        if settings.mode == "translated" || settings.mic_mode == "translated" {
            let target = inputs.target.get(&settings.target_slot);
            if target.is_none() && settings.mic_mode != "original" {
                return Err(UiErrorCode::SpeechServerOrSettingsNotReady.as_str());
            }
            match target.filter(|target| translating && target.enable) {
                Some(target) => languages.push(target.language.clone()),
                None if settings.mic_mode != "original" => return Err(UiErrorCode::TtsTranslationNotReady.as_str()),
                None => {}
            }
        }
        let mut roles = Vec::new();
        for language in languages {
            let tag = tts_settings::language_tag(&language).map_err(|_| UiErrorCode::TtsLanguageUnsupported.as_str())?;
            let role = if tag == "ja" { "japanese" } else { "multilingual" };
            if !roles.contains(&role) {
                roles.push(role);
            }
        }
        // Checked before any server starts, so this never costs a model load.
        if settings.playback_device().chars().all(char::is_whitespace) {
            return Err(UiErrorCode::TtsOutputMissing.as_str());
        }
        Ok(roles)
    }

    fn role_server<'a>(settings: &'a VoiceSettings, role: &str) -> &'a str {
        if role == "japanese" { &settings.japanese_server } else { &settings.multilingual_server }
    }

    fn role_url<'a>(settings: &'a VoiceSettings, role: &str) -> &'a str {
        if role == "japanese" { &settings.japanese_url } else { &settings.multilingual_url }
    }

    /// TTS's switch turned on, read at the boundary ([`crate::protocol::input`]): `None` when it
    /// was refused there.
    fn enable_tts(&self, core: &Core, on: Option<TtsOn>) -> Reply {
        let Some(TtsOn { generation }) = on else { return refused(400, UiErrorCode::InvalidTtsToggle.as_str()) };
        let _admission = core.delivery.begin_start();
        let attempt = Arc::new(AtomicBool::new(false));
        self.owner.lock().unwrap().attempts.push(attempt.clone());
        // Safe mode counts a start under way (#1971): the switches' answer is worked out again
        // now, not only at the next line the core sends.
        core.readiness_watch().poke();
        let mut started: HashMap<&'static str, u64> = HashMap::new();
        let code = self.enable_tts_inner(core, generation, &attempt, &mut started);
        self.owner.lock().unwrap().attempts.retain(|a| !Arc::ptr_eq(a, &attempt));
        if let Err(code) = code {
            // A failed or cancelled ON leaves no server of its own running.
            self.release_tts_servers(core, Some(&started), false);
            // Nor in-app VOICEVOX's worker (#1971), unless another ON has turned text to speech on
            // since or is still under way: the worker may be the one that ON has prepared, and
            // the last ON to end stops it if that ON fails too.
            let released = {
                let owner = self.owner.lock().unwrap();
                if owner.attempts.is_empty() { self.stop_with_tts(&owner) } else { Released::default() }
            };
            released.end();
            // OFF during ON is the user's choice, not an error to report.
            return refused(409, if attempt.load(Ordering::SeqCst) { UiErrorCode::TtsEnableCancelled.as_str() } else { code });
        }
        ok(self.status())
    }

    fn enable_tts_inner(&self, core: &Core, generation: u64, attempt: &AtomicBool, started: &mut HashMap<&'static str, u64>) -> Result<(), &'static str> {
        let bundled: Vec<&'static str> = {
            let _settings = self.settings_lock.lock().unwrap();
            let roles = self.tts_roles(core, generation, false)?;
            let settings = self.bus.settings();
            let mut bundled: Vec<&'static str> = roles.into_iter().filter(|role| settings.uses_speechcpp(role) && Self::role_server(&settings, role) == "bundled").collect();
            bundled.sort_unstable();
            bundled
        };
        if !bundled.is_empty() {
            // Loading a model takes seconds. Wait without the settings lock; OFF cancels the wait.
            self.await_tts_servers(core, &bundled, generation, attempt, started)?;
        }
        // In-app VOICEVOX reads Japanese: its worker is measured and started now, without the
        // settings lock, so that the first message does not wait for it. OFF cancels the wait.
        let in_app = {
            let _settings = self.settings_lock.lock().unwrap();
            let roles = self.tts_roles(core, generation, false)?;
            let settings = self.bus.settings();
            (roles.contains(&"japanese") && settings.japanese_engine == tts_settings::VOICEVOX_CORE).then(|| (settings.engine_voice_id.clone(), settings.voicevox_device_on(self.tts_platform())))
        };
        if let Some((voice, device)) = in_app {
            if voice.is_empty() {
                return Err(TtsCode::TtsEngineVoiceUnset.as_str());
            }
            let style: u32 = voice.parse().map_err(|_| TtsCode::TtsEngineVoiceMissing.as_str())?;
            self.voicevox.prepare(device, style, &|| attempt.load(Ordering::SeqCst)).map_err(|error| if error.code() == "cancelled" { UiErrorCode::TtsEnableCancelled.as_str() } else { voicevox::static_code(error.code()) })?;
        }
        let _settings = self.settings_lock.lock().unwrap();
        let roles = self.tts_roles(core, generation, false)?;
        let settings = self.bus.settings();
        if !roles.iter().all(|role| settings.uses_speechcpp(role)) && settings.japanese_engine != tts_settings::VOICEVOX_CORE {
            // Japanese is read by an engine the user installed and runs (ADR-008): it must
            // answer and have a voice chosen. The app never starts it.
            if settings.engine_voice_id.is_empty() {
                return Err(TtsCode::TtsEngineVoiceUnset.as_str());
            }
            let engine = settings.japanese_engine.as_str();
            let client = EngineClient::new(engine, settings.engine_url(engine)).map_err(|_| UiErrorCode::SpeechServerOrSettingsNotReady.as_str())?;
            client.check_health(None).map_err(|_| TtsCode::TtsEngineNotReady.as_str())?;
        }
        let mut urls = Vec::new();
        for role in roles.iter().filter(|role| settings.uses_speechcpp(role)) {
            let url = if Self::role_server(&settings, role) == "bundled" {
                core.speech_servers().hub().binding(profile(role)).map_err(|_| UiErrorCode::SpeechServerNotReady.as_str())?
            } else {
                Self::role_url(&settings, role).to_owned()
            };
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
        for url in urls {
            // A stopped bundled server and an unreachable external URL both need the user to
            // start (or fix) the server for that language.
            let client = SpeechCppTts::new(&url).map_err(|_| UiErrorCode::SpeechServerOrSettingsNotReady.as_str())?;
            client.check_health().map_err(|_| UiErrorCode::SpeechServerNotReady.as_str())?;
        }
        // OFF bypasses the settings lock: the epoch is checked again under the owner's.
        let owner = self.owner.lock().unwrap();
        for role in roles.iter().filter(|role| settings.uses_speechcpp(role) && Self::role_server(&settings, role) == "bundled") {
            core.speech_servers().hub().binding(profile(role)).map_err(|_| UiErrorCode::SpeechServerNotReady.as_str())?;
        }
        let enabled = self.bus.set_enabled(true, Some(generation));
        drop(owner);
        if !enabled {
            return Err(UiErrorCode::TtsStateChanged.as_str());
        }
        Ok(())
    }

    /// Start the stopped bundled servers of `roles`, then wait until all are ready.
    fn await_tts_servers(&self, core: &Core, roles: &[&'static str], generation: u64, attempt: &AtomicBool, started: &mut HashMap<&'static str, u64>) -> Result<(), &'static str> {
        let hub = core.speech_servers().hub();
        let row = |role: &str| hub.state().into_iter().find(|(p, _)| *p == profile(role)).map(|(_, s)| s).expect("every profile");
        for role in roles {
            let current = row(role);
            match current.health.state {
                // Started from Settings: wait for it, but never own it. One the launch started for
                // the toggle is the toggle's from now on.
                astarot_speech_server::State::Ready | astarot_speech_server::State::Preparing => {
                    Self::take_held(&mut self.owner.lock().unwrap(), role, current.generation, started);
                    continue;
                }
                astarot_speech_server::State::Stopping => return Err(SpeechCode::SpeechServerBusy.as_str()),
                _ => {}
            }
            let _settings = core.speech_servers().settings_guard();
            let options = core.speech_servers().start_options(core, profile(role)).map_err(|code| if code == SpeechCode::SpeechServerModelInvalid { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() })?;
            let mut owner = self.owner.lock().unwrap();
            // OFF takes this lock too: it either cancels first or sees ownership.
            if attempt.load(Ordering::SeqCst) {
                return Err(UiErrorCode::TtsEnableCancelled.as_str());
            }
            // The launch starts its servers under this lock (#1154): read the server again.
            let current = row(role);
            match current.health.state {
                astarot_speech_server::State::Ready | astarot_speech_server::State::Preparing => {
                    Self::take_held(&mut owner, role, current.generation, started);
                    continue;
                }
                astarot_speech_server::State::Stopping => return Err(SpeechCode::SpeechServerBusy.as_str()),
                _ => {}
            }
            hub.start(profile(role), options, current.generation).map_err(|code| if code == SpeechCode::SpeechServerBusy { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() })?;
            // A start succeeds only from this generation and takes the next one.
            started.insert(role, current.generation + 1);
            owner.owned.insert(role, current.generation + 1);
        }
        self.owner.lock().unwrap().waiting.extend_from_slice(roles);
        let result = (|| {
            let deadline = Instant::now() + TTS_SERVER_WAIT;
            while !attempt.load(Ordering::SeqCst) {
                let state = hub.state();
                let rows: Vec<(&str, astarot_speech_server::servers::ProfileState)> = roles.iter().map(|role| (*role, state.iter().find(|(p, _)| *p == profile(role)).map(|(_, s)| s.clone()).expect("every profile"))).collect();
                // Report a failure before the TTS epoch change that it causes.
                if let Some((_, failed)) = rows.iter().find(|(_, row)| row.health.state == astarot_speech_server::State::Failed) {
                    return Err(tts_start_failure(failed.health.error_code));
                }
                if rows.iter().any(|(role, row)| matches!(row.health.state, astarot_speech_server::State::Stopped | astarot_speech_server::State::Stopping) || started.get(role).is_some_and(|run| *run != row.generation)) {
                    // Stopped from Settings meanwhile.
                    return Err(UiErrorCode::SpeechServerNotReady.as_str());
                }
                if rows.iter().all(|(_, row)| row.health.state == astarot_speech_server::State::Ready) {
                    return Ok(());
                }
                if self.bus.generation() != generation {
                    return Err(UiErrorCode::TtsStateChanged.as_str());
                }
                if Instant::now() >= deadline {
                    return Err(UiErrorCode::SpeechServerStartTimeout.as_str());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(UiErrorCode::TtsEnableCancelled.as_str())
        })();
        let mut owner = self.owner.lock().unwrap();
        for role in roles {
            if let Some(at) = owner.waiting.iter().position(|waits| waits == role) {
                owner.waiting.swap_remove(at);
            }
        }
        drop(owner);
        result
    }

    /// The toggle takes over run `run` of `role` when the launch started it for the toggle
    /// (#1154): it stops with the toggle from now on, and with an ON that fails. One a voice
    /// audition started is shared (#1398 ★2): it stops once both the toggle and the audition have
    /// let go of it.
    fn take_held(owner: &mut TtsOwner, role: &'static str, run: u64, started: &mut HashMap<&'static str, u64>) {
        if owner.held.get(role) == Some(&run) {
            owner.held.remove(role);
            owner.owned.insert(role, run);
            started.insert(role, run);
        } else if owner.auditioned.get(role).is_some_and(|(held, _)| *held == run) {
            owner.owned.insert(role, run);
            started.insert(role, run);
        }
    }

    /// The bundled TTS servers the launch starts before the toggle (#1154): those the toggle
    /// would start if it were turned on now, with translation counted as on, since it starts off
    /// too. None while TTS has nothing to read or no output to play on.
    pub(crate) fn servers_at_launch(&self, core: &Core) -> Result<Vec<Profile>, &'static str> {
        let _settings = self.settings_lock.lock().unwrap();
        let settings = self.bus.settings();
        let roles = Self::roles_of(core, &settings, true)?;
        Ok(roles.into_iter().filter(|role| settings.uses_speechcpp(role) && Self::role_server(&settings, role) == "bundled").map(profile).collect())
    }

    /// Starts the bundled TTS server `server` at launch, held until the toggle uses it
    /// (#1154). `Ok(None)`: it was up already, and is left to whoever started it.
    pub(crate) fn start_server_at_launch(&self, core: &Core, server: Profile) -> Result<Option<u64>, &'static str> {
        // A speech server's role is its profile's name (`TtsRole` in `protocol::input`).
        if server.recognizes() {
            return Ok(None);
        }
        let role = server.name();
        let _settings = core.speech_servers().settings_guard();
        let options = core.speech_servers().start_options(core, server).map_err(|code| if code == SpeechCode::SpeechServerModelInvalid { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() })?;
        let hub = core.speech_servers().hub();
        let mut owner = self.owner.lock().unwrap();
        let current = hub.state().into_iter().find(|(p, _)| *p == server).map(|(_, s)| s).expect("every profile");
        if !matches!(current.health.state, astarot_speech_server::State::Stopped | astarot_speech_server::State::Failed) {
            return Ok(None);
        }
        hub.start(server, options, current.generation).map_err(|code| if code == SpeechCode::SpeechServerBusy { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() })?;
        owner.held.insert(role, current.generation + 1);
        Ok(Some(current.generation + 1))
    }

    /// Stop TTS servers the main toggle started; servers started from Settings stay up.
    fn release_tts_servers(&self, core: &Core, only: Option<&HashMap<&'static str, u64>>, cancel: bool) {
        let owned: Vec<(&'static str, u64)> = {
            let mut owner = self.owner.lock().unwrap();
            if cancel {
                for attempt in &owner.attempts {
                    attempt.store(true, Ordering::SeqCst);
                }
            }
            let owned: Vec<(&'static str, u64)> = owner.owned.iter().filter(|(role, run)| only.is_none_or(|only| only.get(*role) == Some(*run))).map(|(role, run)| (*role, *run)).collect();
            let mut stopped = Vec::new();
            for (role, run) in owned {
                owner.owned.remove(role);
                // A voice audition still reads with it (#1398 ★2): the audition stops it as it ends.
                if owner.auditioned.get(role).is_some_and(|(held, _)| *held == run) {
                    continue;
                }
                // Match the run, not the public generation: its late end must not
                // invalidate a quick OFF then ON.
                owner.released.insert(role, run);
                stopped.push((role, run));
            }
            stopped
        };
        for (role, run) in owned {
            // Not joined, as a Stop from Settings; a newer run is left alone.
            if !core.speech_servers().hub().stop(profile(role), Some(run), None) {
                let mut owner = self.owner.lock().unwrap();
                if owner.released.get(role) == Some(&run) {
                    owner.released.remove(role);
                }
            }
        }
    }

    fn disable_tts(&self, core: &Core) -> Reply {
        {
            // OFF cancels the ONs under way as it turns speech off, under the lock an ON
            // registers under (#1971): an ON that comes after reads the generation this moves on,
            // so it keeps no worker of in-app VOICEVOX before the ONs under way are cancelled,
            // and their starts of the worker leave its worker alone (`InAppVoicevox::prepare`).
            let owner = self.owner.lock().unwrap();
            for attempt in &owner.attempts {
                attempt.store(true, Ordering::SeqCst);
            }
            self.bus.set_enabled(false, None);
        }
        // OFF also cancels an ON that is still waiting for its server.
        self.release_tts_servers(core, None, true);
        let released = {
            let owner = self.owner.lock().unwrap();
            self.stop_with_tts(&owner)
        };
        released.end();
        ok(self.status())
    }

    /// What goes when text to speech turns off, by its switch or as a server it reads with ends
    /// (#1971, decided on 2026-12-11): a saved phrase's recording, which reads with the voice TTS
    /// reads with, and in-app VOICEVOX's worker, which holds its voice model in memory (and on the
    /// GPU). Neither waits; a worker that is starting ends itself.
    ///
    /// Only while text to speech is off, under the owner's lock (`_owner`): an ON turns it on under
    /// that lock, and a recording starts under it only while it is on, so what this stops is never
    /// what reads after another ON has turned it on again. The worker's process ends as the
    /// returned [`Released`] ends, once the lock is free: the end may wait a moment for it.
    fn stop_with_tts(&self, _owner: &TtsOwner) -> Released {
        if self.bus.status().tts_enabled {
            return Released::default();
        }
        self.recorder.stop();
        self.voicevox.release()
    }

    /// The TTS epoch that uses this exact bundled run (`_speechTtsDependency`).
    fn tts_dependency(&self, core: &Core, role: &'static str, run: u64) -> Option<u64> {
        loop {
            let state = self.bus.status();
            let settings = self.bus.settings();
            if !state.tts_enabled
                || state.closed
                || core.speech_servers().hub().current_run(profile(role)) != Some(run)
                || Self::role_server(&settings, role) != "bundled"
                || !settings.uses_speechcpp(role)
            {
                return None;
            }
            // Saves and language changes can alter the roles while TTS stays on.
            match self.tts_roles(core, state.tts_generation, true) {
                Err(code) if code == UiErrorCode::TtsStateChanged.as_str() => continue,
                Ok(roles) if roles.contains(&role) => return Some(state.tts_generation),
                _ => return None,
            }
        }
    }

    /// A speech server ended (a Stop from Settings, or by itself): TTS that used that run
    /// turns off, and servers the toggle started for it go too.
    fn server_ended(&self, core: &Core, ended: super::speech::Ended) {
        if ended.profile.recognizes() {
            return;
        }
        let role: &'static str = ended.profile.name();
        let Some(run) = ended.run else { return };
        let (owned, released) = {
            let mut owner = self.owner.lock().unwrap();
            if owner.ended.get(role).is_some_and(|last| run <= *last) {
                return;
            }
            owner.ended.insert(role, run);
            if owner.held.get(role) == Some(&run) {
                // A run the launch started, before the toggle used it.
                owner.held.remove(role);
            }
            if owner.auditioned.get(role).is_some_and(|(held, _)| *held == run) {
                // A run a voice audition started: the audition fails on its own.
                owner.auditioned.remove(role);
            }
            if owner.released.get(role) == Some(&run) {
                // The end of a run the toggle's own OFF stopped.
                owner.released.remove(role);
                return;
            }
            loop {
                let Some(generation) = self.tts_dependency(core, role, run) else { return };
                // Settings, Stop and Mute can change the epoch without this lock.
                if self.bus.set_enabled(false, Some(generation)) {
                    break;
                }
            }
            // Before the lock goes, so that no ON turns text to speech on in between: what stops
            // is what read with the speech that went off.
            (owner.owned.clone(), self.stop_with_tts(&owner))
        };
        // TTS is off now; a waiting ON is not cancelled here: it reports this failure itself.
        self.release_tts_servers(core, Some(&owned), false);
        released.end();
    }

    /// The options of a role's model, asked for at the boundary ([`crate::protocol::input`]):
    /// `None` when the request was refused there.
    fn model_options(&self, core: &Core, query: Option<TtsModelQuery>) -> Reply {
        let Some(TtsModelQuery { role, request_id }) = query else { return refused(400, UiErrorCode::TtsRoleInvalid.as_str()) };
        let role = role.name();
        let (server, configured_url, generation) = {
            let _settings = self.settings_lock.lock().unwrap();
            let settings = self.bus.settings();
            let server = Self::role_server(&settings, role).to_owned();
            let generation = (server == "bundled").then(|| core.speech_servers().hub().state().iter().find(|(p, _)| *p == profile(role)).map(|(_, s)| s.generation).unwrap_or(0));
            (server, Self::role_url(&settings, role).to_owned(), generation)
        };
        let mut result = Map::new();
        result.insert("role".into(), json!(role));
        result.insert("server".into(), json!(server));
        result.insert("configured_url".into(), json!(configured_url));
        result.insert("server_generation".into(), json!(generation));
        result.insert("base_url".into(), Value::Null);
        result.insert("options".into(), Value::Null);
        result.insert("error_code".into(), Value::Null);
        if let Some(id) = request_id {
            result.insert("request_id".into(), json!(id));
        }
        // The base is set before the server is asked, so it stays when the asking fails.
        let base = if server == "bundled" { core.speech_servers().hub().binding(profile(role)).map_err(|_| UiErrorCode::SpeechServerNotReady.as_str().to_owned()) } else { Ok(configured_url.clone()) };
        let outcome = base.and_then(|base| {
            result.insert("base_url".into(), json!(base));
            let client = SpeechCppTts::new(&base).map_err(|_| TtsCode::TtsModelOptionsUnavailable.as_str().to_owned())?;
            let options = client.get_model_options(None).map_err(|e| e.code().to_owned())?;
            let current = core.speech_servers().hub().state().iter().find(|(p, _)| *p == profile(role)).map(|(_, s)| s.generation);
            if server == "bundled" && current != generation {
                return Err(UiErrorCode::TtsStateChanged.as_str().to_owned());
            }
            Ok(serde_json::to_value(options).expect("options serialize"))
        });
        match outcome {
            Ok(options) => {
                result.insert("options".into(), options);
            }
            Err(code) => {
                result.insert("error_code".into(), json!(code));
            }
        }
        ok(Value::Object(result))
    }

    /// Whether an engine the user installed runs, and its voices (ADR-008). No text is sent and
    /// nothing is synthesized; an engine that does not answer is reported, never started.
    /// The request is read at the boundary ([`crate::protocol::input`]): `None` when it was
    /// refused there.
    fn engine_voices(&self, query: Option<EngineVoicesQuery>) -> Reply {
        let (engine, url, id) = match query {
            None => return refused(400, UiErrorCode::TtsEngineRequestInvalid.as_str()),
            // In-app VOICEVOX has no URL: its voices are those of the downloaded voice models.
            Some(EngineVoicesQuery::InApp { request_id }) => {
                let places = &self.voicevox_places;
                return ok(voicevox::voices_answer(&request_id, places.worker.as_deref(), &places.runtimes_root, &places.models_root, places.target, self.voicevox.status()));
            }
            Some(EngineVoicesQuery::Installed { engine, url, request_id }) => (engine, url, request_id),
        };
        let mut result = Map::new();
        result.insert("request_id".into(), json!(id));
        result.insert("engine".into(), json!(engine));
        result.insert("url".into(), Value::Null);
        result.insert("connected".into(), json!(false));
        result.insert("version".into(), Value::Null);
        result.insert("voices".into(), json!([]));
        result.insert("error_code".into(), Value::Null);
        let Ok(url) = tts_settings::local_url(&url) else {
            result.insert("error_code".into(), json!(UiErrorCode::TtsEngineUrlInvalid.as_str()));
            return ok(Value::Object(result));
        };
        result.insert("url".into(), json!(url));
        let client = match EngineClient::new(engine, &url) {
            Ok(client) => client,
            Err(_) => {
                result.insert("error_code".into(), json!(TtsCode::TtsEngineNotReady.as_str()));
                return ok(Value::Object(result));
            }
        };
        let outcome = (|| -> Result<(), SpeechError> {
            let version = client.check_health(None)?;
            result.insert("connected".into(), json!(true));
            result.insert("version".into(), if version.chars().count() <= 64 { json!(version) } else { Value::Null });
            let mut voices = Vec::new();
            for voice in client.list_voices(None)? {
                // The same limits as a saved voice, so any voice offered here can be saved.
                let name_ok = |name: &str| (1..=128).contains(&name.chars().count()) && !name.chars().any(|c| (c as u32) < 32 || c as u32 == 127);
                if tts_settings::valid_engine_voice_id(&voice.id) && name_ok(&voice.speaker) && name_ok(&voice.style) {
                    voices.push(json!({ "id": voice.id, "speaker": voice.speaker, "style": voice.style }));
                }
                if voices.len() >= ENGINE_VOICE_LIMIT {
                    break;
                }
            }
            result.insert("voices".into(), Value::Array(voices));
            Ok(())
        })();
        if let Err(error) = outcome {
            let code = if error.code().is_empty() { TtsCode::TtsEngineNotReady.as_str() } else { error.code() };
            result.insert("error_code".into(), json!(code));
        }
        ok(Value::Object(result))
    }

    /// A change of the settings, read at the boundary ([`crate::protocol::input`]): `None` when
    /// it was refused there. The settings it makes pass the settings' check on this platform.
    fn set_settings(&self, core: &Core, change: Option<VoiceSettingsChange>) -> Reply {
        let invalid = || Reply::status(400, json!({ "error_code": "VOICE_SETTINGS_INVALID", "message": "Invalid voice settings; select an output and local server.", "data": null }));
        let _settings = self.settings_lock.lock().unwrap();
        let current = self.bus.settings();
        let Some(change) = change else { return invalid() };
        let Ok(settings) = VoiceSettings::from_value_on(&change.setting(&current.to_value()), self.tts_platform()) else { return invalid() };
        if settings.routing == "managed" && !self.linux {
            return invalid();
        }
        let device_route = self.windows;
        if settings.routing != current.routing || (device_route && settings.output_device != current.output_device) {
            let direct = self.direct.health();
            if direct.requested || direct.pending || direct.stopping {
                return refused(409, UiErrorCode::DirectVoiceStopRequired.as_str());
            }
        }
        // On Windows direct voice writes to the external output device.
        if settings.routing != "managed" && !device_route {
            self.direct.stop();
        }
        if let Err(error) = self.route.configure(settings.routing == "managed", Duration::from_secs(3), self.gate_suppresses_direct(&settings)) {
            return refused(409, error.code());
        }
        self.apply_direct_policy(&settings);
        let _ = core.config().write(SETTINGS_KEY, settings.clone());
        // Another engine reads Japanese now: in-app VOICEVOX's worker ends. Another voice or
        // device of it starts a measured worker again at its next message.
        let leaves_voicevox = current.japanese_engine == tts_settings::VOICEVOX_CORE && settings.japanese_engine != tts_settings::VOICEVOX_CORE;
        self.bus.configure(settings);
        if leaves_voicevox {
            self.voicevox.stop();
        }
        ok(core.config().read_json(SETTINGS_KEY))
    }

    fn output_devices(&self, core: &Core) -> Reply {
        let settings = self.bus.settings();
        match core.audio_devices().outputs(&[settings.output_device.clone(), settings.monitor_device.clone()]) {
            Ok(devices) => ok(json!({ "devices": devices.iter().map(|d| json!({ "id": d.id, "label": d.label })).collect::<Vec<_>>(), "error": null })),
            Err(_) => ok(json!({ "devices": [], "error": UiErrorCode::AudioDevicesUnavailable.as_str() })),
        }
    }

    fn stop_voice(&self, core: &Core) -> Reply {
        self.bus.cancel();
        self.audition.stop();
        core.audio_devices().stop_virtual_mic_check();
        ok(self.status())
    }

    /// Whether the voice is muted: the route's mute or the speech bus's. Talk AI's answer into the
    /// virtual microphone goes quiet with it, as speech does (#1499, decided on 2026-11-29 in PR
    /// #1497 ★5).
    pub(crate) fn muted(&self) -> bool {
        self.route.status().requested_muted || self.bus.status().muted
    }

    /// Whether speech is on: proxy conversation answers through it (#1563).
    pub(crate) fn speech_on(&self) -> bool {
        let status = self.bus.status();
        status.tts_enabled && !status.closed && status.mode != "off"
    }

    /// The output speech plays into: the device on Windows, empty for the managed route.
    pub(crate) fn speech_output(&self) -> String {
        if self.windows { self.bus.settings().output_device.clone() } else { String::new() }
    }

    /// Whether speech goes into the virtual microphone, where others hear it: a virtual cable on
    /// Windows, the managed route elsewhere.
    pub(crate) fn speaks_into_virtual_mic(&self) -> bool {
        if self.windows {
            let output = self.bus.settings().output_device.clone();
            astarot_audio_routing::naming::is_virtual_cable(&output) || astarot_audio_routing::graph::is_virtual_name(&output)
        } else {
            self.route.status().managed
        }
    }

    /// Speaks a proxy answer as typed chat is spoken, in either speech mode: the answer is the
    /// text to say whether speech says the original or the translation. Whether it was queued.
    pub(crate) fn speak_proxy_answer(&self, id: String, text: &str, japanese: bool) -> bool {
        let language = if japanese { "ja" } else { "en" };
        let event = astarot_tts::SpeechMessageEvent {
            translated_text: Some(text.to_owned()),
            source_language: Some(language.into()),
            target_language: Some(language.into()),
            ..astarot_tts::SpeechMessageEvent::new(id, astarot_tts::Source::Chat, text)
        };
        self.bus.publish(event, None, None)
    }

    /// What speech has done so far, for proxy conversation to tell when its answer ended.
    pub(crate) fn speech_counts(&self) -> SpeechCounts {
        let status = self.bus.status();
        SpeechCounts {
            completed: status.completed,
            others: status.cancelled + status.errors + status.dropped,
            active: status.active,
            queued: status.queued,
        }
    }

    /// Stops one proxy answer ([`Self::speak_proxy_answer`]), queued or speaking. Only the answer:
    /// typed text and saved phrases the user sends as it yields play on (#1746).
    pub(crate) fn cancel_proxy_answer(&self, id: &str) {
        self.bus.cancel_event(&astarot_tts::Source::Chat, id);
    }

    /// Whether a conversion captures the microphone now, so that proxy conversation hears the
    /// user's voice through it ([`Voice::hear_microphone`]) rather than through a second capture
    /// of the microphone (#1563). The microphone passed through is not heard this way.
    pub(crate) fn conversion_hears_microphone(&self) -> bool {
        self.direct.speaking_available()
    }

    /// Hears the microphone as the conversion captures it, 48 kHz mono s16le, until the hold is
    /// dropped: the conversion running now and any that starts later. The user's own voice only,
    /// never the speech that goes through the conversion in its place (ADR-007). One hold at a
    /// time: a new one takes the place of the one before.
    pub(crate) fn hear_microphone(&self, tap: MicrophoneTap) -> MicrophoneHold {
        *self.microphone_tap.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tap.clone());
        MicrophoneHold { slot: self.microphone_tap.clone(), tap }
    }

    fn mute(&self, core: &Core) -> Reply {
        // Before the route: a mute that fails to reach the OS still silences the audition.
        self.audition.stop();
        core.cancel_reply();
        if self.route.mute().is_err() {
            // Python let a closed route raise.
            return Reply::status(500, "Internal error");
        }
        core.audio_devices().stop_virtual_mic_check();
        ok(self.route_status())
    }

    /// A voice audition (#415), on the monitor output only: the fixed sentence by the profile's
    /// bundled server (TTS), or the user's voice recorded on the press and converted by a voice
    /// model (RVC). Refused while muted or without a monitor; a TTS one also while its server
    /// stops or without its model, an RVC one while a conversion runs and without the runtime or
    /// the model's files. A TTS press starts its server when it does not run (#1398 ★2, decided on
    /// 2026-11-28): Settings has no start of its own for the TTS servers.
    /// The press is read at the boundary ([`crate::protocol::input`]): `None` when it was refused
    /// there.
    fn start_audition(&self, core: &Core, request: Option<VoiceAudition>) -> Reply {
        let Some(request) = request else { return refused(400, UiErrorCode::VoiceAuditionRequestInvalid.as_str()) };
        if self.audition.closed() || self.bus.status().closed {
            return refused(409, UiErrorCode::VoiceAuditionClosed.as_str());
        }
        // As the virtual microphone check: nothing sounds while the voice is muted.
        if self.route.status().requested_muted || self.bus.status().muted {
            return refused(409, UiErrorCode::VoiceAuditionMuted.as_str());
        }
        let settings = self.bus.settings();
        let target = match audition::monitor_target(&settings, core.audio_devices().cable_playbacks(), self.platform.monitor_output()) {
            Ok(target) => target,
            Err(code) => return refused(409, code),
        };
        let started = match request {
            VoiceAudition::Tts(role) => {
                let server = match self.audition_server(core, role.name()) {
                    Ok(server) => server,
                    Err(code) => return refused(409, code),
                };
                let wait = (!server.ready).then_some(TTS_SERVER_WAIT);
                // The sentence of `role`, with that profile's saved voice (#415).
                let (voice, options) = audition::speech_options(&settings, role.name());
                let (language, text) = audition::sentence_of(role);
                let core = self.core.clone();
                let prepare: audition::Prepare = Box::new(move |token| {
                    let url = server.ready_url(&core, token)?;
                    let client = SpeechCppTts::new(&url).map_err(|_| UiErrorCode::VoiceAuditionServerNotReady.as_str().to_owned())?;
                    let _hold = server.lease.map(|lease| Box::new(lease) as Box<dyn Send>);
                    Ok(audition::Speech { client, voice, options, language, text, _hold })
                });
                self.audition.start_tts(role.name(), prepare, wait, target)
            }
            VoiceAudition::Rvc(request) => {
                let prepared = match self.rvc_audition_worker(core, &request) {
                    Ok(prepared) => prepared,
                    Err(code) => return refused(409, &code),
                };
                // The sample (`source` `recording`): the user's voice from the input chosen on
                // the RVC page, opened only now and as the live conversion captures it.
                let Some(open) = self.audition_capture() else { return refused(409, UiErrorCode::VoiceAuditionInputUnavailable.as_str()) };
                let recording = audition::Recording { open, input: request.input.clone(), seconds: request.seconds };
                self.audition.start_rvc(request.entry, prepared, recording, target)
            }
        };
        match started {
            Ok(state) => ok(state),
            Err(code) => refused(409, code),
        }
    }

    /// How an RVC audition opens the microphone: the device route's capture on Windows, the
    /// managed route's on Linux, as a live conversion captures it.
    fn audition_capture(&self) -> Option<audition::CaptureOpener> {
        if self.windows {
            let devices = self.platform.route_devices()?;
            Some(Arc::new(move |input: &astarot_audio_routing::graph::Endpoint, callbacks| devices.capture(input, callbacks)))
        } else {
            let devices = self.platform.managed_vc_devices()?;
            Some(Arc::new(move |input: &astarot_audio_routing::graph::Endpoint, callbacks| devices.capture(input, callbacks)))
        }
    }

    /// The checked worker of an RVC audition: the model's files by its id, the request's pitch and
    /// index rate, the runtime and the worker's choices of the live conversion. Refused while a
    /// conversion runs: it holds the GPU, and the audition would compete with the voice heard.
    fn rvc_audition_worker(&self, core: &Core, request: &RvcAudition) -> Result<astarot_voice_conversion::PreparedRvc, String> {
        if self.converting() {
            return Err(UiErrorCode::VoiceAuditionConversionRunning.as_str().into());
        }
        let (model, index) = core.rvc_model_files(&request.entry).ok_or(UiErrorCode::VoiceAuditionModelMissing.as_str())?;
        let direct = core.config().read(DIRECT_KEY);
        let runtime = self.rvc_runtime(&direct)?;
        self.prepare_rvc_worker(core, &audition::rvc_start_options(request, &runtime, &model, &index, &direct))
    }

    /// A live conversion runs, starts or stops: it holds the GPU, and a worker of one's own would
    /// compete with the voice heard.
    fn converting(&self) -> bool {
        let health = self.direct.health();
        self.direct_engine.lock().unwrap().is_some() && (health.requested || health.pending || health.stopping)
    }

    /// The runtime the live conversion uses, or else the one the app set up.
    fn rvc_runtime(&self, direct: &DirectSettings) -> Result<String, String> {
        let installed = self.runtimes.state()["installed"]["rvc"].as_str().unwrap_or_default().to_owned();
        [direct.rvc_runtime.clone(), installed]
            .into_iter()
            .find(|path| !path.trim().is_empty() && astarot_voice_conversion::worker::runtime_complete(Path::new(path)))
            .ok_or_else(|| VcCode::VcRuntimeMissing.as_str().to_owned())
    }

    /// An RVC worker of its own for `options`, with the saved block and the DirectML runtime. Its
    /// refusals are the voice changer's codes.
    fn prepare_rvc_worker(&self, core: &Core, options: &Value) -> Result<astarot_voice_conversion::PreparedRvc, String> {
        let options = with_block(options, Some(core.config().read_json(keys::RVC_BLOCK_MS)));
        let env = core.config().environment();
        let directml = astarot_voice_conversion::runtime::directml_libraries(&env.state_dir.join("vc_runtimes")).map(|found| found.lib);
        astarot_voice_conversion::process::prepare_rvc(&options, &self.platform.rvc_worker(&env.app_dir), directml.as_deref()).map_err(|error| error.code().to_owned())
    }

    /// The worker a saved phrase's recording converts with (#1746): the live conversion's model,
    /// index, pitch and index rate, as the voice changer page saved them. Refused while a live
    /// conversion runs (`saved_phrase_recording_conversion_running`) and without a model
    /// (`saved_phrase_recording_model_missing`).
    fn recording_worker(&self, core: &Core) -> Result<astarot_voice_conversion::PreparedRvc, String> {
        if self.converting() {
            return Err(UiErrorCode::SavedPhraseRecordingConversionRunning.as_str().into());
        }
        let direct = core.config().read(DIRECT_KEY);
        if direct.rvc_model.trim().is_empty() {
            return Err(UiErrorCode::SavedPhraseRecordingModelMissing.as_str().into());
        }
        let runtime = self.rvc_runtime(&direct)?;
        // Without an index file the rate has nothing to blend and is 0, as in the RVC audition.
        let index_rate = if direct.rvc_index.is_empty() { json!(0) } else { Value::Number(direct.rvc_index_rate.clone()) };
        let options = json!({
            "engine": "rvc", "runtime": runtime, "model": direct.rvc_model, "index": direct.rvc_index, "pitch": Value::Number(direct.rvc_pitch.clone()),
            "index_rate": index_rate, "device": direct.rvc_device, "threads": direct.rvc_threads, "highpass": direct.rvc_highpass,
        });
        self.prepare_rvc_worker(core, &options)
    }

    /// Starts recording the saved phrase `slot` (its words `text`, in `language`) into its audio
    /// (#1746, recording.rs). Refused while speech is off (`saved_phrase_recording_speech_off`): the
    /// voice is the one TTS reads with, from a server that runs. When TTS goes through the voice
    /// changer, the worker is checked first ([`Voice::recording_worker`]).
    pub(crate) fn start_saved_phrase_recording(&self, core: &Core, slot: &'static str, text: String, language: Option<String>) -> Reply {
        let _admission = core.delivery.begin_start();
        let status = self.bus.status();
        if status.closed || !status.tts_enabled {
            return refused(409, UiErrorCode::SavedPhraseRecordingSpeechOff.as_str());
        }
        // The voice of the phrase's language must be there now (its bundled server running), so
        // that a recording is not started only to fail.
        if let Err(error) = self.bus.can_synthesize(&text, language.as_deref()) {
            return refused(409, error.failure_code());
        }
        let prepared = if self.bus.settings().conversion == "on" {
            match self.recording_worker(core) {
                Ok(prepared) => Some(prepared),
                Err(code) => return refused(409, &code),
            }
        } else {
            None
        };
        let bus = self.bus.clone();
        let owner = self.core.clone();
        let job: recording::Job = Box::new(move |token, stage| {
            let (frames, convertible) = bus.synthesize(&text, language.as_deref(), token).map_err(|error| error.failure_code().to_owned())?;
            let speech = recording::collect(frames, token)?;
            let (clip, converted) = match prepared.filter(|_| convertible) {
                Some(prepared) => {
                    stage.set("converting");
                    (recording::convert(&prepared, &speech, token)?, true)
                }
                None => (speech, false),
            };
            token.check().map_err(|error| error.code().to_owned())?;
            stage.set("saving");
            let core = owner.upgrade().ok_or(UiErrorCode::SavedPhraseRecordingClosed.as_str())?;
            core.keep_recorded_saved_phrase(slot, &clip, &text, converted, &|| token.check().map_err(|error| error.code().to_owned()))
        });
        // Speech may have gone off as the worker got ready. Asked again under the owner's lock,
        // which a stop as it goes off takes too (`stop_with_tts`): the stop either finds this
        // recording or comes first, and this one is refused.
        let _owner = self.owner.lock().unwrap();
        let status = self.bus.status();
        if status.closed || !status.tts_enabled {
            return refused(409, UiErrorCode::SavedPhraseRecordingSpeechOff.as_str());
        }
        match self.recorder.start(slot, recording::TIMEOUT, job) {
            Ok(state) => ok(state),
            Err(code) => refused(409, code),
        }
    }

    pub(crate) fn saved_phrase_recording(&self) -> Value {
        self.recorder.status()
    }

    pub(crate) fn stop_saved_phrase_recording(&self) -> Value {
        self.recorder.stop();
        self.recorder.status()
    }

    /// The bundled server of `role` for a TTS audition (#1398 ★2, decided on 2026-11-28): the one
    /// that runs or prepares, whoever started it, or one started now. A server an audition started
    /// is the audition's (`auditioned`) until it ends, and the last press of that profile holds
    /// it. The model is checked before anything starts, as the switch's ON does.
    fn audition_server(&self, core: &Core, role: &'static str) -> Result<AuditionServer, &'static str> {
        let server = profile(role);
        let hub = core.speech_servers().hub();
        let row = || hub.state().into_iter().find(|(p, _)| *p == server).map(|(_, s)| s).expect("every profile");
        let startable = |state: astarot_speech_server::State| matches!(state, astarot_speech_server::State::Stopped | astarot_speech_server::State::Failed);
        let _settings = core.speech_servers().settings_guard();
        let start_options = || core.speech_servers().start_options(core, server).map_err(|code| if code == SpeechCode::SpeechServerModelInvalid { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() });
        let mut options = if startable(row().health.state) { Some(start_options()?) } else { None };
        // The switch's ON and the launch start servers under this lock too: read the server again.
        let mut owner = self.owner.lock().unwrap();
        let current = row();
        let (run, ready, held) = match current.health.state {
            astarot_speech_server::State::Ready | astarot_speech_server::State::Preparing => {
                // One an earlier press started is this press's to let go of from now on.
                let held = owner.auditioned.get(role).is_some_and(|(held, _)| *held == current.generation);
                (current.generation, current.health.state == astarot_speech_server::State::Ready, held)
            }
            astarot_speech_server::State::Stopping => return Err(SpeechCode::SpeechServerBusy.as_str()),
            _ => {
                let options = match options.take() {
                    Some(options) => options,
                    None => start_options()?,
                };
                hub.start(server, options, current.generation).map_err(|code| if code == SpeechCode::SpeechServerBusy { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() })?;
                // A start succeeds only from this generation and takes the next one.
                (current.generation + 1, false, true)
            }
        };
        drop(_settings);
        let lease = held.then(|| {
            owner.leases += 1;
            let lease = owner.leases;
            owner.auditioned.insert(role, (run, lease));
            AuditionLease { core: self.core.clone(), role, run, lease }
        });
        drop(owner);
        Ok(AuditionServer { role, run, ready, lease })
    }

    /// An audition that held run `run` of `role` ended (#1398 ★2). Unless a newer press holds it,
    /// it stops, except while TTS uses it: the switch shares it or reads with it, and it stops with
    /// the switch from then on.
    fn release_audition_server(&self, core: &Core, role: &'static str, run: u64, lease: u64) {
        {
            let mut owner = self.owner.lock().unwrap();
            if owner.auditioned.get(role) != Some(&(run, lease)) {
                return;
            }
            owner.auditioned.remove(role);
            if owner.owned.get(role) == Some(&run) {
                return;
            }
            if self.tts_dependency(core, role, run).is_some() {
                owner.owned.insert(role, run);
                return;
            }
            owner.released.insert(role, run);
        }
        if !core.speech_servers().hub().stop(profile(role), Some(run), None) {
            let mut owner = self.owner.lock().unwrap();
            if owner.released.get(role) == Some(&run) {
                owner.released.remove(role);
            }
        }
    }

    fn stop_audition(&self) -> Reply {
        // Answered as it arrives: it only cancels.
        self.audition.stop();
        ok(self.audition.status())
    }

    fn resume(&self) -> Reply {
        match self.route.resume() {
            Ok(()) => ok(self.route_status()),
            Err(error) => refused(409, error.code()),
        }
    }
}

// ---------------------------------------------------------------- direct voice

// Direct audio has its own lifetime. Only the conversion branch can
// connect the monitor or take the worker away from an audition.
enum DirectPlan {
    Passthrough,
    Rvc { monitor: Option<MonitorSpec>, engine: Option<String> },
}

impl DirectPlan {
    fn resolve(mode: DirectMode, options: &Value, settings: &VoiceSettings) -> Self {
        match mode {
            DirectMode::Passthrough => Self::Passthrough,
            DirectMode::Converted => Self::Rvc {
                monitor: conversion_monitor(settings),
                engine: options.get("engine").and_then(Value::as_str).map(str::to_owned),
            },
        }
    }
}

fn conversion_monitor(settings: &VoiceSettings) -> Option<MonitorSpec> {
    settings.monitor_choice().map(|(device, volume)| MonitorSpec { device: device.to_owned(), volume })
}

impl Voice {
    fn sources(&self, core: &Core) -> Reply {
        let (sources, error) = match self.platform.direct_sources() {
            Ok(sources) => (sources, Value::Null),
            Err(_) => (Vec::new(), json!(if self.windows { UiErrorCode::SourceBridgeDevicesUnavailable.as_str() } else { RouteCode::SourceBridgeGraphUnavailable.as_str() })),
        };
        let preferred = self.preferred_source(core, &sources);
        let rows: Vec<Value> = sources.iter().map(|s| json!({ "id": s.id.to_json(), "label": s.label })).collect();
        ok(json!({ "sources": rows, "error": error, "preferred": preferred.map(|id| id.to_json()) }))
    }

    /// The Device page's microphone is the RVC input's default; the UI applies it only while
    /// the user has not picked another input on the RVC page.
    fn preferred_source(&self, core: &Core, sources: &[Source]) -> Option<SourceId> {
        let config = core.config();
        let selected = config.read_json(keys::SELECTED_MIC_DEVICE);
        let names = astarot_audio_routing::graph::microphone_names(sources);
        if !self.windows {
            if config.read_json(keys::SELECTED_MIC_HOST) != "PipeWire" {
                return None;
            }
            return sources.iter().zip(&names).find(|(_, name)| selected == **name).map(|(s, _)| s.id.clone());
        }
        // The Device page's choice is the same hardware under a possibly cut name.
        let found = selected.as_str().and_then(|selected| sources.iter().zip(&names).find(|(_, name)| astarot_audio_routing::naming::same_output(name, selected)).map(|(s, _)| s.id.clone()));
        if found.is_some() || sources.is_empty() {
            return found;
        }
        let default = self.platform.default_microphone()?;
        sources.iter().find(|s| s.id.name == default).map(|s| s.id.clone())
    }

    /// The settings, read at the boundary ([`crate::protocol::input`]): `None` when they were
    /// refused there.
    fn set_direct_settings(&self, core: &Core, request: Option<DirectVoiceSettings>) -> Reply {
        let change = match request {
            Some(DirectVoiceSettings::Change(change)) => change,
            // Seed-VC ran on Python and ended with it (decision 10): nothing is saved.
            Some(DirectVoiceSettings::Retired) => {
                return Reply::status(400, json!({ "error_code": VcCode::VcEngineUnavailable.as_str(), "settings": core.config().read_json(DIRECT_KEY) }));
            }
            None => return refused(400, VcCode::VcSettingsInvalid.as_str()),
        };
        {
            let _settings = self.settings_lock.lock().unwrap();
            let state = self.direct.health();
            if self.direct_closed.load(Ordering::SeqCst) || state.requested || state.pending {
                return refused(409, VcCode::VcStopRequired.as_str());
            }
            // The change goes over the settings saved now, under the lock an RVC model's apply
            // writes them under: the model and index it put in meanwhile stay (AR-07 in
            // `docs/spec/atomicity.md`).
            let Some(settings) = change.settings(&core.config().read_json(DIRECT_KEY)) else {
                return refused(400, VcCode::VcSettingsInvalid.as_str());
            };
            // Saving new intent invalidates any start queued before the change.
            self.direct.stop();
            let _ = core.config().write_json(DIRECT_KEY, settings);
            self.seed_vc_moved.store(false, Ordering::SeqCst);
        }
        ok(self.direct_state())
    }

    /// A start a request asked for, read at the boundary ([`crate::protocol::input`]): `None`
    /// when it was refused there.
    fn start_direct(&self, core: &Core, start: Option<DirectStart>) -> Reply {
        let Some(DirectStart { source, generation, mode, options }) = start else { return refused(400, RouteCode::SourceBridgeSourceInvalid.as_str()) };
        let converted = mode == DirectMode::Converted;
        // Safe mode counts a conversion as on while its worker is made (#1971).
        let _start = converted.then(|| core.budget_start(super::readiness::Feature::Rvc));
        let _passthrough = (!converted).then(|| core.delivery.begin_start());
        let _settings = self.settings_lock.lock().unwrap();
        let outcome = (|| -> astarot_voice_conversion::Result<()> {
            if self.direct_closed.load(Ordering::SeqCst) {
                return Err(VcCode::SourceBridgeClosed.into());
            }
            let (output, monitor, engine) = if core.services().transcription.caption_plan {
                // Resolve the main output and monitor from one settings snapshot
                // before displacing an audition or a recording.
                let settings = self.bus.settings();
                let output = self.direct_output(&settings)?;
                match DirectPlan::resolve(mode, &options, &settings) {
                    DirectPlan::Passthrough => (output, None, None),
                    DirectPlan::Rvc { monitor, engine } => {
                        self.yield_to_conversion();
                        (output, monitor, engine)
                    }
                }
            } else {
                let output = self.direct_output(&self.bus.settings())?;
                if converted {
                    self.yield_to_conversion();
                }
                let monitor = if converted { conversion_monitor(&self.bus.settings()) } else { None };
                let engine = if converted { options.get("engine").and_then(Value::as_str).map(str::to_owned) } else { None };
                (output, monitor, engine)
            };
            self.direct.start(source, generation, mode.as_str(), options, monitor, output.as_deref())?;
            *self.direct_engine.lock().unwrap() = engine;
            Ok(())
        })();
        match outcome {
            Ok(()) => ok(self.direct_state()),
            Err(error) => refused(409, error.code()),
        }
    }

    fn yield_to_conversion(&self) {
        // A live conversion takes precedence over an RVC audition (#415)
        // and a saved phrase that may be recording through RVC (#1746).
        self.audition.stop_rvc();
        self.recorder.stop();
    }

    /// The device of a Windows start; `None` on Linux, where the managed route decides.
    fn direct_output(&self, settings: &VoiceSettings) -> astarot_voice_conversion::Result<Option<String>> {
        if !self.windows {
            if !self.linux {
                return Err(astarot_audio_routing::Code::SourceBridgeLinuxOnly.into());
            }
            if settings.routing != "managed" {
                return Err(VcCode::SourceBridgeManagedRequired.into());
            }
            return Ok(None);
        }
        if settings.output_device.is_empty() {
            return Err(VcCode::SourceBridgeOutputRequired.into());
        }
        Ok(Some(settings.output_device.clone()))
    }

    fn stop_direct(&self) -> Reply {
        // Answered as it arrives: no settings lock, device query or join.
        self.direct.stop();
        ok(self.direct_state())
    }

    /// Whether nothing of the conversion runs (`model_target_busy` otherwise).
    fn direct_idle(&self) -> bool {
        let state = self.direct.health();
        !(self.direct_closed.load(Ordering::SeqCst) || state.requested || state.pending || state.stopping)
    }
}

/// An RVC start with the block of the settings (`RVC_BLOCK_MS`, #531) when the start does not
/// name one. The Advanced settings keep it, not the start options the UI sends.
fn with_block(options: &Value, saved: Option<Value>) -> Value {
    let mut options = options.clone();
    if let (Some(object), Some(ms)) = (options.as_object_mut(), saved.filter(crate::config::schema::is_valid_rvc_block_ms)) {
        object.entry("block_ms").or_insert(ms);
    }
    options
}

// ---------------------------------------------------------------- the message pipeline

impl Voice {
    /// The message `id` being sent is the phrase of `slot`, whose audio plays in place of reading
    /// it aloud (#1746), until [`Voice::forget_saved_phrase`].
    pub(crate) fn expect_saved_phrase(&self, id: &str, slot: &'static str) {
        self.saved_phrases.lock().unwrap().insert(id.to_owned(), slot);
    }

    pub(crate) fn forget_saved_phrase(&self, id: &str) {
        self.saved_phrases.lock().unwrap().remove(id);
    }

    /// Plays a saved phrase's audio alone (#1746), as typed chat would be read aloud: refused
    /// while the voice is muted (`saved_phrase_audio_muted`) and while speech is off or does not
    /// read chat (`saved_phrase_audio_speech_off`), and not queued when speech was stopped since
    /// `generation`, the request's admission (`saved_phrase_audio_stopped`).
    pub(crate) fn play_saved_phrase(&self, clip: astarot_tts::Clip, generation: u64) -> Result<(), &'static str> {
        let status = self.bus.status();
        if status.tts_generation != generation {
            return Err(UiErrorCode::SavedPhraseAudioStopped.as_str());
        }
        if status.muted || self.route.status().requested_muted {
            return Err(UiErrorCode::SavedPhraseAudioMuted.as_str());
        }
        if status.closed || !status.tts_enabled || status.mode == "off" {
            return Err(UiErrorCode::SavedPhraseAudioSpeechOff.as_str());
        }
        let id = format!("saved-phrase-{}", super::saved_phrases::random_hex());
        let event = astarot_tts::SpeechMessageEvent::new(id, astarot_tts::Source::Chat, "");
        if self.bus.publish_clip(event, Arc::new(clip), Some(generation)) {
            return Ok(());
        }
        // Refused after the checks above: a Stop speech came between (the generation moved on), or
        // speech was turned off or muted meanwhile.
        let now = self.bus.status();
        Err(if now.tts_generation != generation && now.tts_enabled && !now.muted { UiErrorCode::SavedPhraseAudioStopped.as_str() } else if now.muted { UiErrorCode::SavedPhraseAudioMuted.as_str() } else { UiErrorCode::SavedPhraseAudioSpeechOff.as_str() })
    }

    /// The audio of the saved phrase `slot` for a message about to be read aloud: queued in place
    /// of the reading, past the voice conversion. `None` when the slot has no audio now, so the
    /// phrase is read aloud as typed text is; `Some(Err)` when it could not be read, which the
    /// message reports as its speech's failure.
    fn speak_saved_phrase(&self, event: &SpokenMessage, slot: &str) -> Option<Result<(), ()>> {
        let core = self.core.upgrade()?;
        let status = self.bus.status();
        if status.closed || status.muted || !status.tts_enabled {
            // Not read aloud now, as typed text would not be: nothing failed.
            return Some(Ok(()));
        }
        let clip = match core.saved_phrase_clip(slot)? {
            Ok(clip) => clip,
            Err(error) => {
                core.step(&format!("[saved phrases] the audio could not be read ({})", error.code()));
                return Some(Err(()));
            }
        };
        let _settings = self.settings_lock.lock().unwrap();
        let generation = event.voice_generation.unwrap_or_else(|| self.bus.generation());
        let id = event.id.clone().unwrap_or_else(|| format!("saved-phrase-{}", super::saved_phrases::random_hex()));
        let message = astarot_tts::SpeechMessageEvent {
            timestamp_ns: event.started_ns,
            file_run: event.file_run,
            source_language: event.source_language.clone(),
            ..astarot_tts::SpeechMessageEvent::new(id, astarot_tts::Source::Chat, &event.message)
        };
        let queued = self.bus.publish_clip(message, Arc::new(clip), Some(generation));
        if let Some(trace) = event.id.as_deref().and_then(|id| self.traces.get(id)) {
            trace.speech_queued(queued);
        }
        Some(Ok(()))
    }

    /// A chat message for speech (`_publishChatVoice`), at the stage its voice mode speaks.
    fn spoken(&self, event: &SpokenMessage) -> Result<(), ()> {
        if event.kind != "chat" {
            // The microphone speaks only realtime finals: `Core::publish_mic_voice`.
            return Ok(());
        }
        let settings = self.bus.settings();
        let speaks = matches!((event.stage, settings.mode.as_str()), (SpeechStage::Original, "original") | (SpeechStage::Translated, "translated"));
        if !speaks {
            return Ok(());
        }
        // A saved phrase with audio plays it in place of its words (#1746), whatever the
        // translation gave.
        let slot = event.id.as_deref().and_then(|id| self.saved_phrases.lock().unwrap().get(id).copied());
        if let Some(spoken) = slot.and_then(|slot| self.speak_saved_phrase(event, slot)) {
            return spoken;
        }
        let _settings = self.settings_lock.lock().unwrap();
        let generation = event.voice_generation.unwrap_or_else(|| self.bus.generation());
        let targets = targets_of(&event.destinations);
        let translations: Vec<Option<String>> = event.translations.iter().map(|t| Some(t.clone())).collect();
        let provenance: Vec<String> = event.provenance.iter().map(|p| (*p).to_owned()).collect();
        let mut message = chat_event(
            &event.message,
            &translations,
            &event.success,
            &provenance,
            event.id.as_deref(),
            event.started_ns,
            event.source_language.as_deref(),
            &targets,
            &event.target_slots,
            &settings.target_slot,
        );
        message.file_run = event.file_run;
        if let Some(core) = self.core.upgrade() {
            super::terms::read_terms(&mut message, &core.term_dictionary());
        }
        let queued = (settings.mode == "original" || message.translated_text.is_some()) && self.bus.publish(message, Some(generation), None);
        if let Some(trace) = event.id.as_deref().and_then(|id| self.traces.get(id)) {
            trace.speech_queued(queued);
        }
        Ok(())
    }
}

fn targets_of(destinations: &TabSlots) -> Vec<TranslationTarget> {
    destinations
        .iter()
        .map(|(slot, row)| TranslationTarget { slot: slot.to_owned(), enable: row.enable, language: Some(row.language.clone()) })
        .collect()
}

/// Speech's counts, as [`Voice::speech_counts`] reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpeechCounts {
    pub(crate) completed: u64,
    /// Cancelled, failed and dropped.
    pub(crate) others: u64,
    pub(crate) active: bool,
    pub(crate) queued: usize,
}

impl SpeechCounts {
    /// Messages that ended one way or another.
    pub(crate) fn settled(&self) -> u64 {
        self.completed + self.others
    }
}

/// What a microphone final carries for speech from its arrival (`update.voice_snapshot`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicVoiceSnapshot {
    pub generation: u64,
    pub source_generation: u64,
    settings: Arc<VoiceSettings>,
}

impl MicVoiceSnapshot {
    pub(crate) fn speaks_original(&self) -> bool {
        self.settings.mic_mode == "original"
    }
}

impl Core {
    pub fn recording_phrase(&self) -> bool {
        self.voice().is_some_and(|voice| voice.recorder.busy())
    }

    pub(crate) fn voice(&self) -> Option<&Arc<Voice>> {
        self.voice.get()
    }

    /// What the resource budget (#1971) reads of the voice, without touching the states the UI
    /// observes: whether text to speech is on or a start of it is under way (its servers may be
    /// loading their models), the roles a start reads in as it would choose them now, where
    /// in-app VOICEVOX is saved to run, where its worker runs and where its processes that a stop
    /// left running compute, and whether the voice changer is asked to convert, with the options
    /// its start took. Everything off and no role before the voice is made.
    pub(crate) fn voice_budget(&self) -> VoiceBudget {
        let Some(voice) = self.voice() else { return VoiceBudget::default() };
        let settings = voice.bus.settings();
        let starting = !voice.owner.lock().unwrap().attempts.is_empty();
        let enabled = voice.bus.tts_enabled();
        let conversion = voice.direct.converting_options().map(|options| resource_budget::Conversion {
            rvc: options.get("engine").and_then(Value::as_str) == Some("rvc"),
            device: options.get("device").and_then(Value::as_str).unwrap_or("auto").to_owned(),
        });
        // A start that would be refused reads in no role, and loads nothing.
        let roles = Voice::roles_of(self, &settings, self.config().read(keys::ENABLE_TRANSLATION)).unwrap_or_default();
        // Where in-app VOICEVOX's worker runs, what its start asked for and the voice model it
        // loads (of the same worker), where its processes that a stop left running compute
        // (#2136), and what the speech accepted asks it for, read as one state.
        let ((placement, left), asked) = read_together(|| (voice.voicevox.placement(), voice.voicevox.left_running()), || voice.bus.voicevox_asks());
        let (voicevox_other_model, voicevox_asked) =
            voicevox_reads(placement.as_ref(), settings.engine_voice_id.parse().ok(), &asked, |style| voice.voicevox.model_of(style));
        VoiceBudget {
            tts_on: enabled || starting,
            // Text to speech that is on starts no server when the tab changes: only a start reads
            // the roles in.
            tts_roles: if enabled && !starting { Vec::new() } else { roles.clone() },
            // While it is on, a message read now starts in-app VOICEVOX's worker: one in the roles
            // it reads, and a proxy answer, in Japanese or English whatever they are.
            spoken_roles: if enabled { spoken_roles(roles, self.talk_proxy_open()) } else { Vec::new() },
            voicevox_on_gpu: matches!(settings.voicevox_device_on(voice.tts_platform()), astarot_tts::settings::Device::Gpu),
            voicevox_other_model,
            voicevox_running: placement.map(|placement| resource_budget::VoicevoxWorker {
                on_gpu: placement.runs == astarot_voicevox::protocol::Device::Gpu,
                asked_gpu: placement.asked == astarot_voicevox::protocol::Device::Gpu,
            }),
            voicevox_left: left.into_iter().map(|runs| resource_budget::VoicevoxLeft { on_gpu: runs == astarot_voicevox::protocol::Device::Gpu }).collect(),
            // Chat queued in Japanese stays when the tab changes, with the device and the voice it
            // was accepted with: the settings' change that would change them empties the queue.
            voicevox_asked,
            rvc_on: conversion.is_some(),
            conversion,
        }
    }

    /// The speech bus's generation, stamped on a message at its admission.
    pub(crate) fn voice_generation(&self) -> Option<u64> {
        self.voice().map(|voice| voice.bus.generation())
    }

    /// Stamps a request before it waits in the queue: a stop meanwhile invalidates its speech
    /// (`_voice_generation`) or its direct voice start (`_direct_generation`).
    pub(crate) fn stamp_voice(&self, endpoint: &str, data: &mut Value) {
        let Some(voice) = self.voice() else { return };
        let Some(object) = data.as_object_mut() else { return };
        match endpoint {
            // A saved phrase's audio played alone too (#1746): a stop meanwhile refuses it.
            "/run/send_message_box" | "/run/play_saved_phrases_audio" => {
                object.insert("_voice_generation".into(), json!(voice.bus.generation()));
            }
            "/run/start_direct_voice" => {
                object.insert("_direct_generation".into(), json!(voice.direct.health().generation));
            }
            _ => {}
        }
    }

    /// Queued and active microphone speech goes (a stop of the recognition, a change of the
    /// languages or of translation).
    pub fn cancel_mic_voice(&self) {
        if let Some(voice) = self.voice() {
            voice.bus.cancel_source(&astarot_tts::Source::Mic);
        }
    }

    /// Translation being turned off only revokes microphone speech of translations.
    pub(crate) fn cancel_translated_mic_voice(&self) {
        if let Some(voice) = self.voice() {
            let _settings = voice.settings_lock.lock().unwrap();
            if voice.bus.settings().mic_mode != "original" {
                voice.bus.cancel_source(&astarot_tts::Source::Mic);
            }
        }
    }

    /// Taken when a microphone final arrives: the speech it may become is refused once the
    /// settings or the microphone's session change.
    /// Translated microphone speech additionally requires translation to be on.
    pub fn mic_voice_snapshot(&self) -> Option<MicVoiceSnapshot> {
        let voice = self.voice()?;
        let _settings = voice.settings_lock.lock().unwrap();
        let settings = voice.bus.settings();
        if settings.mic_mode == "off" || (settings.mic_mode == "translated" && !self.config().read(keys::ENABLE_TRANSLATION)) {
            return None;
        }
        Some(MicVoiceSnapshot { generation: voice.bus.generation(), source_generation: voice.bus.source_generation(&astarot_tts::Source::Mic), settings })
    }

    /// Readies the speech server that will speak a message's translation while it is translated
    /// (#556): the speech of `mic` (the microphone's translated voice) or of a typed or
    /// recognised message, in the language of the speech's target slot among `destinations`.
    pub(crate) fn warm_speech(&self, mic: bool, destinations: &TabSlots) {
        let Some(voice) = self.voice() else { return };
        let settings = voice.bus.settings();
        let Some(target) = destinations.get(&settings.target_slot) else { return };
        let source = if mic { astarot_tts::events::Source::Mic } else { astarot_tts::events::Source::Chat };
        voice.bus.warm(&source, &target.language);
    }

    /// Queue a realtime microphone final. Translated mode requires a successful translation
    /// of the selected target captured at admission.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_mic_voice(
        &self,
        snapshot: &MicVoiceSnapshot,
        update: &TranscriptUpdate,
        tab: &str,
        source_language: Option<&str>,
        targets: &TabSlots,
        translations: &[String],
        success: &[bool],
        provenance: &[&str],
        current: &dyn Fn() -> bool,
    ) -> bool {
        let Some(voice) = self.voice() else { return false };
        let _settings = voice.settings_lock.lock().unwrap();
        let config = self.config();
        let inputs = self.delivery_inputs();
        if !current() || *voice.bus.settings() != *snapshot.settings || inputs.tab != tab {
            return false;
        }
        let event = if snapshot.speaks_original() {
            microphone_original_event(update, source_language)
        } else {
            // Text keeps its snapshot; translated speech also requires the target to remain current.
            let slot = &snapshot.settings.target_slot;
            if !config.read(keys::ENABLE_TRANSLATION) || inputs.target.get(slot) != targets.get(slot) {
                return false;
            }
            let usable: Vec<bool> = success.iter().zip(provenance).map(|(ok, origin)| *ok && *origin == "translated").collect();
            let translations: Vec<Option<String>> = translations.iter().map(|t| Some(t.clone())).collect();
            microphone_event(update, &translations, &usable, source_language, &targets_of(targets), slot)
        };
        let Some(mut event) = event else { return false };
        super::terms::read_terms(&mut event, &self.term_dictionary());
        voice.bus.publish(event, Some(snapshot.generation), Some(snapshot.source_generation))
    }

    /// Whether a recognition endpoint is the virtual cable the voice plays into
    /// (`_carriesOwnVoice`): listening to it would caption the app's own speech. Only Windows
    /// plays the voice to a chosen output device.
    pub(crate) fn carries_own_voice(&self, endpoint: &str) -> bool {
        if !cfg!(windows) {
            return false;
        }
        let Some(voice) = self.voice() else { return false };
        let output = voice.bus.settings().output_device.clone();
        astarot_audio_routing::naming::carries_own_voice(endpoint, &output)
    }

    /// Tells the flow panel whether the microphone's realtime recognition is requested (the
    /// recognition area sets it; until then only the transcription switch counts).
    pub fn set_realtime_mic_probe(&self, probe: Arc<dyn Fn() -> bool + Send + Sync>) {
        if let Some(voice) = self.voice() {
            *voice.realtime_mic.lock().unwrap() = Some(probe);
        }
    }

    /// Puts a downloaded RVC model (and index) into the direct voice settings
    /// (`applyModelDownload` for the `rvc` target): refused while a conversion runs.
    pub(crate) fn apply_rvc_download(&self, expected: &Value, model: &str, index: &str) -> Result<(), &'static str> {
        let Some(voice) = self.voice() else { return Err(UiErrorCode::ModelTargetBusy.as_str()) };
        let _settings = voice.settings_lock.lock().unwrap();
        if !voice.direct_idle() {
            return Err(UiErrorCode::ModelTargetBusy.as_str());
        }
        let mut settings = self.config().read(DIRECT_KEY);
        if expected["model"] != settings.rvc_model || expected["index"] != settings.rvc_index {
            return Err(UiErrorCode::SettingsChanged.as_str());
        }
        settings.rvc_model = model.to_owned();
        settings.rvc_index = index.to_owned();
        // Paths the check refuses fail before the queued starts are given up.
        if crate::voice_settings::normalize_direct(&settings.to_stored()).is_none() {
            return Err(UiErrorCode::DownloadApplyFailed.as_str());
        }
        // Invalidate queued starts, as the settings setter does.
        voice.direct.stop();
        self.config().write(DIRECT_KEY, settings).map(|_| ()).map_err(|_| UiErrorCode::DownloadApplyFailed.as_str())
    }

    /// Whether nothing runs on a model download's target, as far as speech and conversion go:
    /// `japanese` and `multilingual` while TTS uses that server, `rvc` while a conversion is
    /// requested, pending or stopping.
    pub fn voice_target_idle(&self, target: &str) -> bool {
        let Some(voice) = self.voice() else { return true };
        match target {
            "rvc" => voice.direct_idle(),
            "japanese" | "multilingual" => {
                let status = voice.bus.status();
                let settings = voice.bus.settings();
                let in_use = status.tts_enabled && settings.uses_speechcpp(target) && Voice::role_server(&settings, target) == "bundled";
                !in_use || !self.speech_servers().is_running(profile(target))
            }
            _ => true,
        }
    }

    // ------------------------------------------------------------ the flow panel

    /// Begins a message's trace (`_beginIoTrace`): the microphone's and typed chat.
    /// The flow panel's trace of a message (`_beginIoTrace`). A realtime microphone final is
    /// timed from when it arrived (`received_ns`), with its wait before the message pipeline
    /// took it; a recorder's from the start of its recognition (`asr_ms`).
    pub(crate) fn io_trace_begin(
        &self,
        kind: &str,
        message: &str,
        id: Option<&str>,
        started_ns: i64,
        asr_ms: Option<u64>,
        received_ns: Option<i64>,
    ) -> Option<Arc<IoTrace>> {
        let voice = self.voice()?;
        let trace_id = id.map(str::to_owned).unwrap_or_else(uuid_text);
        match kind {
            "chat" => Some(voice.traces.begin(&trace_id, "chat", message, "send", started_ns)),
            "mic" => Some(match (received_ns.filter(|received| (1..=started_ns).contains(received)), asr_ms) {
                (Some(received), _) => {
                    let trace = voice.traces.begin(&trace_id, "voice", message, "final", received);
                    trace.stage("wait", Some((started_ns - received) as f64 / 1e6));
                    trace
                }
                (None, Some(asr)) => {
                    let trace = voice.traces.begin(&trace_id, "voice", message, "recognition", started_ns - (asr as i64) * 1_000_000);
                    trace.stage("recognition", Some(asr as f64));
                    trace
                }
                (None, None) => voice.traces.begin(&trace_id, "voice", message, "received", started_ns),
            }),
            _ => None,
        }
    }

    /// The chatbox's outcome on a trace: sent, superseded, or off.
    pub(crate) fn io_trace_chatbox(trace: Option<&Arc<IoTrace>>, sent: Option<bool>) {
        if let Some(trace) = trace {
            let state = match sent {
                Some(true) => "sent",
                Some(false) => "superseded",
                None => "off",
            };
            trace.output("chatbox", state, (state == "sent").then(astarot_tts::clock::monotonic_ns), &[]);
        }
    }

    /// Publishes a trace at the end of its message (`_publishIoTrace`).
    pub(crate) fn io_trace_publish(&self, trace: Option<Arc<IoTrace>>, translations: Option<&[String]>, translate_ms: u128, deliver_ms: u128, failures: &[Value]) {
        let (Some(trace), Some(voice)) = (trace, self.voice()) else { return };
        if let Some(translations) = translations {
            trace.stage("translate", Some(translate_ms as f64));
            trace.set_translation(translations.iter().find(|t| !t.is_empty()).map(String::as_str).unwrap_or(""));
        }
        trace.stage("deliver", Some(deliver_ms as f64));
        for failure in failures {
            let name = match failure["output"].as_str() {
                Some("osc") => "chatbox",
                Some("tts") => "speech",
                _ => continue,
            };
            trace.output(name, "failed", None, &[]);
        }
        voice.traces.publish(&trace);
    }

    fn io_flow(&self) -> Reply {
        let Some(voice) = self.voice() else { return ok(Value::Null) };
        let config = self.config();
        let super::messages::plan::DeliveryInputs { routes, your: own, target: targets, available, .. } = self.delivery_inputs();
        let enabled: Vec<Value> = targets.enabled().map(|(_, row)| json!(row.language)).collect();
        let settings = voice.bus.settings();
        let selected = targets.get(&settings.target_slot);
        let status = voice.bus.status();
        let direct = voice.direct.health();
        let realtime_requested = voice.realtime_mic.lock().unwrap().clone().is_some_and(|probe| probe());
        let realtime = !voice.windows || config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE) == "SpeechCpp";
        let source_language = own.first().map_or(Value::Null, |own| json!(own.language));
        let state = FlowState {
            mic_on: config.read(keys::ENABLE_TRANSCRIPTION_SEND) || realtime_requested,
            realtime,
            engine: config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE),
            translation: available && config.read(keys::ENABLE_TRANSLATION),
            mic_language: json!(self.mic_speech_language(source_language.as_str())),
            source_language,
            targets: enabled,
            speech_language: selected.filter(|target| target.enable).map_or(Value::Null, |target| json!(target.language)),
            send_to_vrc: config.read(keys::SEND_MESSAGE_TO_VRC),
            routes,
            only_translated: config.read(keys::SEND_ONLY_TRANSLATED_MESSAGES),
            desktop: config.read(keys::OVERLAY_DESKTOP),
            large_log: config.read(keys::OVERLAY_LARGE_LOG),
            clipboard: config.read(keys::ENABLE_CLIPBOARD),
            websocket: self.websocket_alive(),
            voice: settings.to_value(),
            tts_enabled: status.tts_enabled,
            muted: status.muted,
            direct_engine: if direct.mode == "converted" { voice.direct_engine.lock().unwrap().clone() } else { None },
            direct_mode: direct.mode.clone(),
            direct_active: direct.active,
            round_trip_ms: direct.round_trip_ms,
        };
        ok(flow::describe(&state))
    }

    // ------------------------------------------------------------ the end

    /// Stops speech, direct voice and the route at the end of the run (`Controller.shutdown`):
    /// before the speech servers close.
    pub(crate) fn close_voice(&self) {
        let Some(voice) = self.voice() else { return };
        if !voice.audition.close(Duration::from_secs(2)) {
            self.step("[voice] audition shutdown pending");
        }
        if !voice.recorder.close(Duration::from_secs(2)) {
            self.step("[voice] saved phrase recording shutdown pending");
        }
        voice.runtimes.request_close();
        if !voice.runtimes.close(Duration::from_secs(2)) {
            self.step("[voice] runtime setup shutdown pending");
        }
        {
            let _settings = voice.settings_lock.lock().unwrap();
            voice.direct_closed.store(true, Ordering::SeqCst);
            voice.direct.stop();
        }
        // One gate operation in flight plus the final mute.
        if !voice.route.close(Duration::from_secs(10)) {
            self.step("[voice] shutdown mute unconfirmed; check the virtual microphone");
        }
        if !voice.direct.close(Duration::from_secs(3)) {
            self.step("[voice] input forwarding shutdown unconfirmed");
        }
        if !voice.bus.close(Duration::from_secs(5)) {
            self.step("shutdown: TTS did not stop within 5s");
        }
        voice.voicevox.stop();
    }
}

fn uuid_text() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The end of a server run, as the speech server reports it: the run's listener is gone when
/// its child has exited or is being stopped.
struct RunEnd(astarot_tts::sync::Event);

impl ProcessExit for RunEnd {
    fn wait(&self) -> std::io::Result<()> {
        self.0.wait(None);
        Ok(())
    }
}

/// The TTS servers this app started, each with the monitor its requests subscribe to.
#[derive(Default)]
struct ServerOwners(Mutex<HashMap<Profile, (ListenerMonitor, astarot_tts::sync::Event)>>);

impl ServerOwners {
    /// A server of `profile` listens on `(port, pid)`, or no longer does (`None`).
    fn heard(&self, registry: &ListenerMonitors, profile: Profile, listener: Option<(u16, u32)>) {
        let mut owners = self.0.lock().unwrap();
        // A new run replaces an older one whose end was not told; that end is told now.
        if let Some((monitor, end)) = owners.remove(&profile) {
            end.set();
            registry.forget(&monitor);
        }
        if let Some((port, _pid)) = listener {
            let end = astarot_tts::sync::Event::new();
            let monitor = registry.own(("127.0.0.1".to_owned(), port), Arc::new(RunEnd(end.clone())));
            owners.insert(profile, (monitor, end));
        }
    }
}

/// Direct voice runs and converts: a microphone passed through is not converted, so the avatar's
/// `ASTAROT/RVC` stays false then (#382).
fn converts(health: &astarot_voice_conversion::direct::DirectHealth) -> bool {
    health.active && health.mode == "converted"
}

fn with_voice(core: &Arc<Core>, handler: impl FnOnce(&Voice) -> Reply) -> Reply {
    match core.voice() {
        Some(voice) => handler(voice),
        None => Reply::status(500, "Internal error"),
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    let core = b.core;
    let voice = Voice::new(core);
    let _ = core.voice.set(voice.clone());

    // Speech of typed chat (and the microphone's finals through `publish_mic_voice`).
    let speaker = Arc::downgrade(&voice);
    core.set_message_hooks(None, Some(Arc::new(move |event: &SpokenMessage| speaker.upgrade().map_or(Ok(()), |voice| voice.spoken(event)))));
    // The flow panel reads whether the microphone's realtime recognition is requested.
    let realtime = Arc::downgrade(core);
    core.set_realtime_mic_probe(Arc::new(move || {
        realtime.upgrade().is_some_and(|core| core.realtime_requested(super::audio_devices::Source::Mic))
    }));
    // A request to a TTS server this app started ends when the server does, and its port is not
    // probed while it speaks (`listener_monitors.own` in [`runtime.py`]).
    //
    // [`runtime.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py
    let owners = ServerOwners::default();
    core.speech_servers().on_listener(Arc::new(move |profile, listener| owners.heard(astarot_tts::listener::listener_monitors(), profile, listener)));
    // A TTS server that ends turns TTS off.
    let ended = Arc::downgrade(core);
    core.speech_servers().on_end(Arc::new(move |end| {
        if let Some(core) = ended.upgrade()
            && let Some(voice) = core.voice().cloned()
        {
            voice.server_ended(&core, end);
        }
    }));
    // The virtual microphone check is refused while the voice is muted.
    let route = Arc::downgrade(&voice);
    core.audio_devices().set_voice_muted(Arc::new(move || route.upgrade().is_none_or(|voice| voice.route.status().requested_muted)));

    b.command("/set/data/voice_settings", OPEN, |core, change| with_voice(core, |voice| voice.set_settings(core, change)));
    b.with("/get/data/voice_status", OPEN, |core, _| with_voice(core, |voice| ok(voice.status())));
    b.command("/get/data/tts_model_options", OPEN, |core, query| with_voice(core, |voice| voice.model_options(core, query)));
    b.command("/get/data/tts_engine_voices", OPEN, |core, query| with_voice(core, |voice| voice.engine_voices(query)));
    b.with("/get/data/voice_output_devices", OPEN, |core, _| with_voice(core, |voice| voice.output_devices(core)));
    // The stop requests are answered as they arrive (`IMMEDIATE_ENDPOINTS`).
    b.with("/run/stop_voice", OPEN, |core, _| with_voice(core, |voice| voice.stop_voice(core)));
    b.command("/run/enable_tts", OPEN, |core, on| with_voice(core, |voice| voice.enable_tts(core, on)));
    b.with("/run/disable_tts", OPEN, |core, _| with_voice(core, |voice| voice.disable_tts(core)));
    b.with("/get/data/voice_route", OPEN, |core, _| with_voice(core, |voice| ok(voice.route_status())));
    b.with("/set/disable/managed_route_rename_notice", OPEN, |core, _| with_voice(core, |voice| voice.close_rename_notice(core)));
    b.with("/run/mute_voice", OPEN, |core, _| with_voice(core, |voice| voice.mute(core)));
    b.with("/run/resume_voice", OPEN, |core, _| with_voice(core, Voice::resume));
    b.with("/get/data/direct_voice_sources", OPEN, |core, _| with_voice(core, |voice| voice.sources(core)));
    b.command("/set/data/direct_voice_settings", OPEN, |core, settings| with_voice(core, |voice| voice.set_direct_settings(core, settings)));
    b.with("/get/data/direct_voice_state", OPEN, |core, _| with_voice(core, |voice| ok(voice.direct_state())));
    b.with("/get/data/io_flow", OPEN, |core, _| core.io_flow());
    b.command("/run/start_direct_voice", OPEN, |core, start| with_voice(core, |voice| voice.start_direct(core, start)));
    b.with("/run/stop_direct_voice", OPEN, |core, _| with_voice(core, Voice::stop_direct));
    // The voice audition of the TTS catalog (#415).
    b.with("/get/data/voice_audition_state", OPEN, |core, _| with_voice(core, |voice| ok(voice.audition.status())));
    b.command("/run/start_voice_audition", OPEN, |core, request| with_voice(core, |voice| voice.start_audition(core, request)));
    b.with("/run/stop_voice_audition", OPEN, |core, _| with_voice(core, Voice::stop_audition));

    // The RVC worker's runtime (decision 6 in core-integration.md): set up after consent.
    b.with("/get/data/vc_runtime_catalog", OPEN, |core, _| with_voice(core, |voice| ok(voice.runtimes.catalog())));
    b.with("/get/data/vc_runtime_state", OPEN, |core, _| with_voice(core, |voice| ok(voice.runtimes.state())));
    b.command("/run/start_vc_runtime_setup", OPEN, |core, request: Option<SetupRequest>| {
        with_voice(core, |voice| {
            let Some(request) = request else { return runtime_refused(VcCode::VcRuntimeRequestInvalid) };
            match voice.runtimes.start(&request) {
                Ok(state) => ok(state),
                Err(code) => runtime_refused(code),
            }
        })
    });
    b.command("/run/cancel_vc_runtime_setup", OPEN, |core, cancel| {
        with_voice(core, |voice| {
            let Some(VcRuntimeCancel { id, job_id }) = cancel else { return refused(400, UiErrorCode::DownloadRequestInvalid.as_str()) };
            match voice.runtimes.cancel(&id, &job_id) {
                Ok(state) => ok(state),
                Err(code) => runtime_refused(code),
            }
        })
    });
}

/// A refused setup of a runtime (`_vcRuntimeFailure`): 409 for a refusal the table of codes holds
/// (another setup runs, the app closes, a stale job), 400 for the rest.
fn runtime_refused(code: VcCode) -> Reply {
    refused(crate::errors::refusal_status(code.as_str()), code.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_tts::listener::{Address, Probe};
    use astarot_tts::sync::Event;

    /// A probe that must never run: an owned server's port is not probed.
    fn no_probe() -> Probe {
        Arc::new(|_: &Address, _: &Event| panic!("an owned server's port was probed"))
    }

    #[test]
    fn a_volume_changed_in_the_middle_of_a_long_frame_is_heard_from_the_next_10_ms() {
        // #1835 decision 2 (a): a saved phrase's audio comes as one frame. The speech is cut into
        // the 10 ms blocks the output writes, and the volume is read for each.
        use std::sync::atomic::AtomicU16;
        let percent = Arc::new(AtomicU16::new(100));
        let read = percent.clone();
        let tone = |samples: &[i16]| -> Vec<u8> { samples.iter().flat_map(|s| s.to_le_bytes()).collect() };
        // 25 ms at 8 kHz: two blocks of 80 samples and one of 40, then an empty frame.
        let frames: Frames = Box::new(vec![Ok(AudioFrame::mono(tone(&[1000; 200]), 8000).unwrap()), Ok(AudioFrame::mono(Vec::new(), 8000).unwrap())].into_iter());
        let mut leveled = Leveled::new(frames, Arc::new(move || read.load(Ordering::SeqCst)));
        let mut block = || leveled.next().expect("a block").expect("no error").pcm().to_vec();
        assert_eq!(block(), tone(&[1000; 80]), "the first 10 ms at 100");
        percent.store(50, Ordering::SeqCst);
        let turned = block();
        assert_eq!((turned.len(), &turned[turned.len() - 2..]), (160, &500i16.to_le_bytes()[..]), "turned down over the next 10 ms");
        assert_eq!(block(), tone(&[500; 40]));
        assert!(block().is_empty(), "the empty frame goes on as it is");
        assert!(leveled.next().is_none());
        // A stereo frame is cut into 10 ms of both channels.
        let stereo: Frames = Box::new(std::iter::once(Ok(AudioFrame::new(tone(&[1000; 200]), 8000, 2).unwrap())));
        let lengths: Vec<usize> = Leveled::new(stereo, Arc::new(|| 100)).map(|block| block.unwrap().pcm().len()).collect();
        assert_eq!(lengths, [320, 80]);
    }

    #[test]
    fn the_avatar_hears_of_the_voice_changer_only_while_it_converts() {
        let health = |active: bool, mode: &str| astarot_voice_conversion::direct::DirectHealth {
            requested: true, active, pending: false, stopping: false, mode: mode.into(), source: None, generation: 1,
            observation_id: "1".into(), error: None, conversion_state: None, conversion_verified: false, monitor_error: None,
            round_trip_ms: None, conversion_device: None, conversion_latency_ms: None, conversion_block_ms: None,
        };
        assert!(converts(&health(true, "converted")));
        assert!(!converts(&health(true, "passthrough")), "a microphone passed through is not converted");
        assert!(!converts(&health(false, "converted")), "a conversion that does not run yet");
    }

    #[test]
    fn each_speech_server_is_the_profile_of_the_role_of_its_name() {
        // The roles TTS starts a bundled server for are the speech profiles, by name (#1349).
        let speech: Vec<Profile> = Profile::ALL.into_iter().filter(|server| !server.recognizes()).collect();
        let roles = [crate::protocol::input::TtsRole::Japanese, crate::protocol::input::TtsRole::Multilingual].map(|role| role.name());
        assert_eq!(speech.iter().map(|server| server.name()).collect::<Vec<_>>(), roles);
        for server in speech {
            assert_eq!(profile(server.name()), server);
        }
    }

    #[test]
    fn a_request_to_a_started_server_ends_with_its_run_and_never_probes() {
        // `test_tts_listener_monitor.py::test_owned_exit_interrupts_suspended_stream_without_connects`
        // and `test_runtime_registers_owner_before_standby_uses_synthesis`, at the hook the
        // speech server calls when its run listens and when it ends.
        let registry = ListenerMonitors::new();
        let owners = ServerOwners::default();
        let address: Address = ("127.0.0.1".into(), 4321);
        owners.heard(&registry, Profile::Japanese, Some((4321, 7)));
        let owner = registry.owned(&address).expect("the started server is owned");
        let tokens = [CancelToken::new(), CancelToken::new()];
        let watches: Vec<_> = tokens.iter().map(|token| registry.watch(&address, token, Event::new(), no_probe(), Some(owner.clone()))).collect();
        // The other profile's server is someone else's.
        owners.heard(&registry, Profile::Multilingual, Some((4322, 8)));
        owners.heard(&registry, Profile::Multilingual, None);
        assert!(!tokens[0].wait(Duration::from_millis(50)), "another server's end cancelled the request");
        assert!(registry.owned(&address).is_some());

        owners.heard(&registry, Profile::Japanese, None);
        for token in &tokens {
            assert!(token.wait(Duration::from_secs(2)), "the server's end did not reach the request");
            assert_eq!(token.reason().code(), "server_unavailable");
        }
        assert!(owner.join(Duration::from_secs(2)), "the run's waiter is left behind");
        assert!(registry.owned(&address).is_none() && registry.external_count() == 0);
        drop(watches);
    }

    // #1971: text to speech that is on starts no server when the tab or the settings change: only a
    // start reads the roles in. The memories count what is on by what runs, and what a start of
    // it would read in while it is off or a start is under way.
    #[test]
    fn text_to_speech_that_is_on_reads_in_no_role_until_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        let voice = Arc::clone(core.voice().expect("the voice is made"));
        let settings = VoiceSettings::read_fields(&json!({ "mode": "original", "mic_mode": "off", "output_device": "Speakers" })).unwrap();
        voice.bus.configure(settings.clone());
        let roles = Voice::roles_of(&core, &settings, false).expect("your language is read");
        assert!(!roles.is_empty());

        let off = core.voice_budget();
        assert_eq!((off.tts_on, off.tts_roles.clone(), off.voicevox_running, off.conversion.clone(), off.rvc_on), (false, roles.clone(), None, None, false));
        assert_eq!(off.spoken_roles, Vec::<&str>::new(), "off, no message is read");

        assert!(voice.bus.set_enabled(true, None));
        let on = core.voice_budget();
        assert_eq!((on.tts_on, on.tts_roles), (true, Vec::new()), "the tab or settings changed while it is on start nothing");
        assert_eq!(on.spoken_roles, roles, "a message read now: in-app VOICEVOX starts its worker for it");

        let attempt = Arc::new(AtomicBool::new(false));
        voice.owner.lock().unwrap().attempts.push(Arc::clone(&attempt));
        let starting = core.voice_budget();
        assert_eq!((starting.tts_on, starting.tts_roles), (true, roles.clone()), "a start under way reads its roles in");

        assert!(voice.bus.set_enabled(false, None));
        assert_eq!(core.voice_budget().tts_on, true, "off with a start under way: it counts until the start ends");
        voice.owner.lock().unwrap().attempts.clear();
        assert_eq!(core.voice_budget().tts_on, false);
    }

    // #1971: text to speech going off as a saved phrase's recording gets ready, after the
    // recording found it on: the OFF's stop, under the owner's lock, finds no recording yet, and
    // the recording, which starts under that lock, finds speech off and is refused.
    #[test]
    fn a_recording_does_not_start_once_speech_went_off_as_it_got_ready() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        let voice = Arc::clone(core.voice().expect("the voice is made"));
        let settings = json!({ "mode": "original", "output_device": "Speakers", "japanese_server": "external", "japanese_url": "http://127.0.0.1:9" });
        voice.bus.configure(VoiceSettings::read_fields(&settings).unwrap());
        assert!(voice.bus.set_enabled(true, None));
        // The OFF's stop holds the owner's lock.
        let stopping = voice.owner.lock().unwrap();
        let recording = std::thread::spawn({
            let (core, voice) = (Arc::clone(&core), Arc::clone(&voice));
            move || voice.start_saved_phrase_recording(&core, "saved_phrase_1", "こんにちは".into(), Some("ja".into()))
        });
        // Time for it to find speech on and reach the lock.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(voice.recorder.status()["state"], "idle", "it started before the lock");
        assert!(voice.bus.set_enabled(false, None));
        drop(stopping);
        let answer = recording.join().unwrap();
        assert_eq!((answer.status, answer.result["error_code"].as_str()), (409, Some(UiErrorCode::SavedPhraseRecordingSpeechOff.as_str())));
        assert_eq!(voice.recorder.status()["state"], "idle");
    }

    // #1971: an ON that fails while another ON is under way stops nothing of what reads with
    // speech off: in-app VOICEVOX's worker may be the one the other ON has prepared, and that ON
    // stops it if it fails too. What `stop_with_tts` stops is shown here by a recording, which it
    // stops with the worker.
    #[test]
    fn a_failed_on_leaves_what_reads_to_an_on_under_way() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        let voice = Arc::clone(core.voice().expect("the voice is made"));
        let settings = json!({ "mode": "original", "output_device": "Speakers", "japanese_server": "external", "japanese_url": "http://127.0.0.1:9" });
        voice.bus.configure(VoiceSettings::read_fields(&settings).unwrap());
        let waits: recording::Job = Box::new(|token: &CancelToken, _: &recording::Stage| {
            token.wait(Duration::from_secs(30));
            Err("cancelled".to_owned())
        });
        voice.recorder.start("saved_phrase_1", Duration::from_secs(30), waits).unwrap();
        let stale = TtsOn { generation: voice.bus.generation() + 100 };

        let under_way = Arc::new(AtomicBool::new(false));
        voice.owner.lock().unwrap().attempts.push(Arc::clone(&under_way));
        let answer = voice.enable_tts(&core, Some(stale));
        assert_eq!((answer.status, answer.result["error_code"].as_str()), (409, Some(UiErrorCode::TtsStateChanged.as_str())));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(voice.recorder.status()["state"], "recording", "left to the ON under way");

        // That ON ends too: the last to end stops it.
        voice.owner.lock().unwrap().attempts.clear();
        let answer = voice.enable_tts(&core, Some(stale));
        assert_eq!(answer.status, 409);
        let deadline = Instant::now() + Duration::from_secs(5);
        while voice.recorder.status()["state"] != "idle" {
            assert!(Instant::now() < deadline, "the recording is stopped");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(voice.recorder.status()["outcome"], "stopped");
    }

    // #1971: the switch's OFF cancels the ONs under way as it turns speech off, under the lock an
    // ON registers under: speech does not go off, which lets another ON start, before the ONs
    // under way are cancelled (CodeRabbit's 10th review).
    #[test]
    fn an_off_cancels_the_ons_under_way_as_speech_goes_off() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        let voice = Arc::clone(core.voice().expect("the voice is made"));
        let settings = json!({ "mode": "original", "output_device": "Speakers", "japanese_server": "external", "japanese_url": "http://127.0.0.1:9" });
        voice.bus.configure(VoiceSettings::read_fields(&settings).unwrap());
        assert!(voice.bus.set_enabled(true, None));
        let under_way = Arc::new(AtomicBool::new(false));
        // The ON under way holds the lock, as it registers or checks under it.
        let mut owner = voice.owner.lock().unwrap();
        owner.attempts.push(Arc::clone(&under_way));
        let generation = voice.bus.generation();
        let off = std::thread::spawn({
            let (core, voice) = (Arc::clone(&core), Arc::clone(&voice));
            move || voice.disable_tts(&core)
        });
        // Time for the OFF to reach the lock.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!((voice.bus.status().tts_enabled, voice.bus.generation()), (true, generation), "speech goes off under the lock");
        drop(owner);
        assert_eq!(off.join().unwrap().status, 200);
        assert!(under_way.load(Ordering::SeqCst), "the ON under way is cancelled");
        assert!(!voice.bus.status().tts_enabled);
        voice.owner.lock().unwrap().attempts.clear();
    }

    // #1971: where in-app VOICEVOX's worker runs and what the speech asks it for are read as one
    // state: a worker started and its message ended between the two reads are not both missed.
    #[test]
    fn the_worker_and_the_speech_are_read_as_one_state() {
        use std::cell::RefCell;
        let script = |placements: Vec<Option<u8>>, asked: Vec<Vec<u8>>| {
            let placements = RefCell::new(placements.into_iter());
            let asked = RefCell::new(asked.into_iter());
            read_together(|| placements.borrow_mut().next().expect("read once more"), || asked.borrow_mut().next().expect("read once more"))
        };
        // No worker when it is read; a message waiting then started one and ended before the
        // speech was read: the worker is read again, and both while it changed.
        assert_eq!(script(vec![None, Some(1), Some(1)], vec![vec![], vec![]]), (Some(1), vec![]));
        // A message waiting when the speech is read starts a worker before the worker is read
        // again: both are read again, the message ended by then.
        assert_eq!(script(vec![None, Some(1), Some(1)], vec![vec![1], vec![]]), (Some(1), vec![]));
        // Nothing changed: read once.
        assert_eq!(script(vec![Some(0), Some(0)], vec![vec![1]]), (Some(0), vec![1]));
        // A change at every read: the last reads after the tries.
        let last = u8::try_from(READ_TOGETHER_TRIES).unwrap();
        assert_eq!(script((0..=last).map(Some).collect(), vec![vec![]; READ_TOGETHER_TRIES]), (Some(last), vec![]));
    }

    // #1971: a read of a voice whose voice model is not the worker's starts the worker again, as
    // `InAppVoicevox` compares the models; one whose files are missing starts nothing, and with no
    // worker the model changes nothing.
    #[test]
    fn a_voice_of_another_voice_model_is_told_apart() {
        use astarot_tts::settings::Device;
        use resource_budget::VoicevoxRead;
        let model_of = |style: u32| match style {
            3 | 1 => Some(PathBuf::from("/models/0.vvm")),
            10 => Some(PathBuf::from("/models/5.vvm")),
            _ => None,
        };
        let worker = Placement { runs: Device::Cpu, asked: Device::Gpu, model: PathBuf::from("/models/0.vvm") };
        let asked = [VoicevoxAsk { device: Device::Gpu, style: 1 }, VoicevoxAsk { device: Device::Gpu, style: 10 }, VoicevoxAsk { device: Device::Cpu, style: 99 }];
        let reads = |gpu: bool, other_model: bool| VoicevoxRead { gpu, other_model };
        assert_eq!(
            voicevox_reads(Some(&worker), Some(3), &asked, model_of),
            (false, vec![reads(true, false), reads(true, true), reads(false, false)]),
            "another voice of the worker's model, a voice of another model, a voice without its files"
        );
        assert!(voicevox_reads(Some(&worker), Some(10), &[], model_of).0, "the saved voice of another model");
        assert!(!voicevox_reads(Some(&worker), None, &[], model_of).0, "no saved voice");
        assert_eq!(voicevox_reads(None, Some(10), &asked, model_of), (false, vec![reads(true, false), reads(true, false), reads(false, false)]), "no worker");
    }

    #[test]
    fn translated_speech_prepares_the_applied_plans_language() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), Default::default());
        let config = core.config();
        let mut targets = config.read(keys::SELECTED_TARGET_LANGUAGES);
        for (tab, language, country) in [("1", "English", "United States"), ("2", "Japanese", "Japan")] {
            *targets.tab_mut(tab).unwrap().get_mut("1").unwrap() = crate::config::LanguageChoice::new(language, country, true);
        }
        config.write(keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
        let settings = VoiceSettings::read_fields(&json!({"mode":"translated", "mic_mode":"off", "output_device":"Speakers"})).unwrap();
        assert_eq!(Voice::roles_of(&core, &settings, true).unwrap(), ["multilingual"]);
        let mut plan = core.default_project().duplicate("Japanese".into());
        plan.tab = "2".into();
        assert!(core.select_project(core.save_project(plan).unwrap(), core.delivery_epoch()));
        assert_eq!(Voice::roles_of(&core, &settings, true).unwrap(), ["japanese"]);
    }

    // #1971: a proxy answer is spoken in Japanese or English whatever languages text to speech
    // reads in (`speak_proxy_answer`): while a proxy session is open, a message read now may be in
    // Japanese, which starts in-app VOICEVOX's worker. The test reads your language in English.
    #[test]
    fn a_proxy_session_may_speak_japanese_whatever_the_roles() {
        assert_eq!(spoken_roles(vec!["multilingual"], false), ["multilingual"]);
        assert_eq!(spoken_roles(vec!["multilingual"], true), ["multilingual", "japanese"]);
        assert_eq!(spoken_roles(vec!["japanese", "multilingual"], true), ["japanese", "multilingual"]);
        assert_eq!(spoken_roles(Vec::new(), true), ["japanese"]);

        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        let voice = Arc::clone(core.voice().expect("the voice is made"));
        let config = core.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let mut your = config.read(keys::SELECTED_YOUR_LANGUAGES);
        *your.tab_mut(&tab).and_then(crate::config::TabSlots::first_mut).expect("your language") = crate::config::LanguageChoice::new("English", "United States", true);
        config.write(keys::SELECTED_YOUR_LANGUAGES, your).unwrap();
        let settings = VoiceSettings::read_fields(&json!({ "mode": "original", "mic_mode": "off", "output_device": "Speakers" })).unwrap();
        voice.bus.configure(settings);
        assert!(voice.bus.set_enabled(true, None));
        assert_eq!(core.voice_budget().spoken_roles, ["multilingual"]);
        core.set_talk_proxy_open_for_test(true);
        assert_eq!(core.voice_budget().spoken_roles, ["multilingual", "japanese"], "a proxy answer may be in Japanese");
        core.set_talk_proxy_open_for_test(false);
        assert_eq!(core.voice_budget().spoken_roles, ["multilingual"]);
    }

    #[test]
    fn a_new_run_on_the_same_port_belongs_to_its_own_process() {
        // `test_owned_exit_before_first_pcm_and_port_reuse_keep_process_identity`: a request
        // sent to the new run is not cancelled by the old run's end.
        let registry = ListenerMonitors::new();
        let owners = ServerOwners::default();
        let address: Address = ("127.0.0.1".into(), 4323);
        owners.heard(&registry, Profile::Japanese, Some((4323, 7)));
        let old = registry.owned(&address).unwrap();
        // A restart whose old end was not told: the old run ends as the new one listens.
        owners.heard(&registry, Profile::Japanese, Some((4323, 9)));
        assert!(old.join(Duration::from_secs(2)));
        let new = registry.owned(&address).expect("the new run is owned");
        let token = CancelToken::new();
        let _watch = registry.watch(&address, &token, Event::new(), no_probe(), Some(new.clone()));
        assert!(!token.wait(Duration::from_millis(50)), "the old run's end cancelled a request to the new one");
        owners.heard(&registry, Profile::Japanese, None);
        assert!(token.wait(Duration::from_secs(2)));
        assert!(new.join(Duration::from_secs(2)));
    }
}

/// What the speech accepted asks in-app VOICEVOX for, as the resource budget reads it (#1971), and
/// whether the saved voice (`saved_style`) is of another voice model than the worker's that runs.
/// `model_of` looks a voice's model up as a start does: a read whose model is not the worker's
/// starts the worker again, and one whose files are missing starts nothing.
fn voicevox_reads(
    placement: Option<&Placement>,
    saved_style: Option<u32>,
    asked: &[VoicevoxAsk],
    model_of: impl Fn(u32) -> Option<PathBuf>,
) -> (bool, Vec<resource_budget::VoicevoxRead>) {
    let other_model = |style: u32| placement.is_some_and(|placement| model_of(style).is_some_and(|model| model != placement.model));
    let reads = asked
        .iter()
        .map(|ask| resource_budget::VoicevoxRead { gpu: ask.device == astarot_tts::settings::Device::Gpu, other_model: other_model(ask.style) })
        .collect();
    (saved_style.is_some_and(other_model), reads)
}

/// How many times [`read_together`] reads again while the worker changes between its reads.
const READ_TOGETHER_TRIES: usize = 4;

/// Reads `placement` and `asked` as one state ([`Core::voice_budget`]): in-app VOICEVOX's worker
/// and the speech bus keep them under locks of their own. The worker's is read again after the
/// speech's, and both again while it changed meanwhile, so that a message that starts a worker
/// and ends between the two reads is not missed by both. After [`READ_TOGETHER_TRIES`] changes in
/// a row the last reads count: a worker takes milliseconds to change, the reads microseconds.
fn read_together<P: PartialEq, A>(placement: impl Fn() -> P, asked: impl Fn() -> A) -> (P, A) {
    let mut before = placement();
    let mut tries = 0;
    loop {
        let devices = asked();
        let after = placement();
        tries += 1;
        if after == before || tries == READ_TOGETHER_TRIES {
            return (after, devices);
        }
        before = after;
    }
}

/// The roles a message read now is read in while text to speech is on: the roles it reads, and
/// Japanese while a proxy session is open, whose answers are spoken in Japanese or English
/// whatever those roles are (`speak_proxy_answer`). Only Japanese starts something for a message:
/// in-app VOICEVOX's worker.
fn spoken_roles(mut roles: Vec<&'static str>, proxy_open: bool) -> Vec<&'static str> {
    if proxy_open && !roles.contains(&"japanese") {
        roles.push("japanese");
    }
    roles
}

/// The voice as the resource budget reads it ([`Core::voice_budget`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VoiceBudget {
    /// Text to speech is on, or a start of it is under way.
    pub tts_on: bool,
    /// The roles a start reads in, while text to speech is off or starting; none while it is on.
    pub tts_roles: Vec<&'static str>,
    /// The roles a message read now is read in, while text to speech is on ([`spoken_roles`]).
    pub spoken_roles: Vec<&'static str>,
    /// In-app VOICEVOX is saved to run on the GPU.
    pub voicevox_on_gpu: bool,
    /// The saved voice is of another voice model than in-app VOICEVOX's worker that runs.
    pub voicevox_other_model: bool,
    /// In-app VOICEVOX's worker, starting or ready.
    pub voicevox_running: Option<resource_budget::VoicevoxWorker>,
    /// The processes of in-app VOICEVOX's worker that a stop left running, until they end
    /// (`InAppVoicevox::left_running`, #2136).
    pub voicevox_left: Vec<resource_budget::VoicevoxLeft>,
    /// What in-app VOICEVOX is asked for by speech accepted and not ended
    /// ([`astarot_tts::VoiceEventBus::voicevox_asks`]).
    pub voicevox_asked: Vec<resource_budget::VoicevoxRead>,
    pub rvc_on: bool,
    /// The conversion asked for, by the options its start took.
    pub conversion: Option<resource_budget::Conversion>,
}