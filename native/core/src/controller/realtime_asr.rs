//! Realtime recognition on speech.cpp (#288): its settings, endpoints, models, state, start and
//! stop, and the main switches where they run it (Linux always, Windows with the local engine).
//!
//! Port of the realtime parts of [`src-python/controller.py`] (`_initRealtimeASR` to
//! `_startRealtime`). The session, its transport and the delivery of captions are in
//! `astarot_transcription::realtime`. Captions go to the UI as `/run/realtime_caption` and to the
//! VR large log; finals go through the message pipeline (`REALTIME_MIC`, `REALTIME_SPEAKER`).
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use super::audio_devices::Source;
use super::messages::{MicLineCheck, REALTIME_MIC, REALTIME_SPEAKER, Snapshot};
use super::microphone::Ticket;
use super::routes::{Builder, OPEN};
use super::transcription::{direction, flags, index};
use super::{Core, ok};
use crate::errors::{ErrorReply, Family, UiErrorCode};
use crate::protocol::Reply;
use crate::protocol::input::{
    FromRequest, ModelsSource, RealtimeGeneration, RealtimeSettingsChange, RealtimeSource, RealtimeStart, TranscriptionOn,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use astarot_audio_routing::graph::{Endpoint, SourceId};
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::selection::{self, Saved};
use astarot_audio_routing::snapshot::LOOPBACK_SUFFIX;
use astarot_transcription::capture::{CaptureError, CapturePlatform, Code as CaptureCode};
use astarot_speech_server::{Code as SpeechCode, Profile};
use astarot_transcription::realtime::{Admission, Code, Delivery, Options, Session, Update};
use astarot_transcription::server_vad::{self, ServerVad, Unusable};
use astarot_transcription::speechcpp;
use astarot_transcription::vad::Vad;
use astarot_translation::http::Cancel;
use crate::config::{Setting, SettingValue, keys};
use crate::voice_settings::{RealtimeAsrSettings, RealtimeInput, RealtimeServer};

/// How long a microphone's utterance must sound as loud as the microphone threshold to be sent
/// (#1516): the energy listener's `phrase_threshold`, 0.3 s.
const QUIET_SOUND_MS: u32 = 300;

const SETTINGS_KEY: Setting<RealtimeAsrSettings> = keys::REALTIME_ASR_SETTINGS;
/// A started server enforces its own start timeout; this only bounds a switch's wait.
const ASR_SERVER_WAIT: Duration = Duration::from_secs(120 + 5);
const ASR_START_FAILURES: [SpeechCode; 8] = [SpeechCode::SpeechServerOutOfMemory, SpeechCode::SpeechServerStartTimeout,
    SpeechCode::SpeechServerVulkanMissing, SpeechCode::SpeechServerDeviceFailed, SpeechCode::SpeechBundleMissingOrInvalid,
    // #517 and #2006: the three codes of a model file speech.cpp refused, each with its own words.
    SpeechCode::SpeechServerModelUnreadable, SpeechCode::SpeechServerModelTooNew, SpeechCode::SpeechServerModelUnsupported];

/// How long realtime recognition waits ([`super::TranscriptionPorts::realtime_limits`]). The app keeps
/// [`RealtimeLimits::default`], Python's values; tests shorten them (decision 81 in
/// `docs/internals/core-integration.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RealtimeLimits {
    /// Each step of the model list request (`GET /v1/models`): connecting, writing and each
    /// read (5 s).
    pub models: Duration,
    /// How long a start waits for the previous session of its source to end, before it fails
    /// with `realtime_previous_owner_busy` (3 s).
    pub drain: Duration,
    /// The session's own ([`astarot_transcription::realtime::Limits`]).
    pub session: astarot_transcription::realtime::Limits,
}

impl Default for RealtimeLimits {
    fn default() -> RealtimeLimits {
        RealtimeLimits { models: Duration::from_secs(5), drain: Duration::from_secs(3), session: Default::default() }
    }
}

#[derive(Clone)]
struct Owner {
    starter: Starter,
    bundled: Option<AsrSelection>,
    plan: Option<caption_plan::Shared>,
    id: u64,
    session: Session,
    delivery: Delivery,
    /// The device the session records, by the name the device list shows it with (#1314, M-6):
    /// the inputs and outputs panel says which microphone and which output the captions use.
    device: String,
    /// The endpoint it records, by its name: a change of the Device page's choice starts a
    /// session that follows it again only when the choice now names another (#1510).
    endpoint: String,
}

#[derive(Clone, PartialEq, Eq)]
struct AsrSelection {
    profile: Profile,
    model: String,
}

struct Prepared {
    starter: Starter,
    resume: Option<Resume>,
    options: Options,
    bundled: Option<AsrSelection>,
}

struct State {
    grant: permission::Decision,
    manual_mic_start: bool,
    settings: RealtimeAsrSettings,
    generation: [u64; 2],
    /// Ends the model list request of a start when its source's generation moves on
    /// ([`advance`]), so that a stop does not wait behind it (decision 81).
    cancels: [Cancel; 2],
    requested: [bool; 2],
    owners: [Option<Owner>; 2],
    /// The old microphone owner until a Talk AI return commits or is cancelled.
    talk_owner: Option<u64>,
    /// The bundled server each source's session uses, and its run, with the source's
    /// generation: Mic input's, or Listening's own (#1242).
    server_runs: [Option<(u64, Profile, u64)>; 2],
    /// OFF can cancel preparation before the settings lock yields a profile. Only
    /// report the model's loading stage once the switch knows its server (#1393).
    awaiting: [Option<(u64, Option<Profile>)>; 2],
    errors: [Option<String>; 2],
    closed: bool,
    /// Stopped while Settings is open (`_realtime_settings_paused`).
    paused: [bool; 2],
    /// Not to resume when Settings closes (`_realtime_resume_refused`).
    refused: [[bool; 2]; 2],
}

/// The bundled recognition servers, each switch's own (#1242): Mic input's, which also serves
/// Listening while Listening has no model of its own, and Listening's.
const ASR_SERVERS: [Profile; 2] = [Profile::Asr, Profile::AsrListening];

/// A recognition server's place in [`ASR_SERVERS`].
fn server_slot(profile: Profile) -> usize {
    usize::from(profile == Profile::AsrListening)
}

/// Who holds a run of a bundled ASR server that the core started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AsrHold {
    /// A switch, or a recording's VAD, started the run or took it over: it stops once no source
    /// uses it ([`Core::release_asr_server`]).
    Switch(u64),
    /// The launch started the run before any switch (#1154, "B" of the model decided on
    /// 2026-11-28): it stays until the first switch that uses it takes it over.
    Launch(u64),
}

/// The bundled ASR servers the launch starts before any switch (#1154): the server each source
/// would start if its switch were turned on now, Mic input's first. A source uses the bundled
/// server when the settings choose it and the switch runs realtime recognition (`realtime`) or
/// records with the VAD (`vad`, decision 84); `profiles` are the servers each source runs on.
fn launch_servers(bundled: bool, realtime: bool, vad: [bool; 2], profiles: [Profile; 2]) -> Vec<Profile> {
    let mut servers = Vec::new();
    for (uses, profile) in vad.into_iter().zip(profiles) {
        if bundled && (realtime || uses) && !servers.contains(&profile) {
            servers.push(profile);
        }
    }
    servers
}

#[derive(Default)]
struct Toggle {
    shown: [bool; 2],
    /// A session that starts again on the Device page's new choice (#1510): the switch shows on
    /// until the new one has started or failed, so the end of the old one changes nothing. The
    /// restart lifts it under the same lock as it tells the switch its outcome.
    restarting: [bool; 2],
    /// Each bundled ASR server's run the core started, and who holds it ([`ASR_SERVERS`]).
    asr_owned: [Option<AsrHold>; 2],
    starting: usize,
    /// Recorders whose VAD may use each bundled server ([`VadUser`]): it is not stopped while
    /// one lives (decision 84).
    vad_users: [usize; 2],
}

/// A recorder's hold on the bundled ASR server of its source for its VAD (decision 84). Counted
/// while the recorder's VAD lives; the last one gone lets [`Core::release_asr_server`] stop a
/// server a switch or a VAD started.
struct VadUser(std::sync::Weak<Core>, Profile);

impl VadUser {
    fn new(core: &Arc<Core>, profile: Profile) -> VadUser {
        core.realtime().toggle().vad_users[server_slot(profile)] += 1;
        VadUser(Arc::downgrade(core), profile)
    }
}

impl Drop for VadUser {
    fn drop(&mut self) {
        let Some(core) = self.0.upgrade() else { return };
        {
            let mut toggle = core.realtime().toggle();
            let users = &mut toggle.vad_users[server_slot(self.1)];
            *users = users.saturating_sub(1);
        }
        // A recorder may go while its owner holds other locks: the release runs on its own.
        let _ = std::thread::Builder::new().name("astarot-vad-release".into()).spawn(move || core.release_asr_server());
    }
}

mod caption_plan;
mod permission;
pub use permission::CaptionPermission;
use caption_plan::Resume;

pub(crate) struct Realtime {
    state: Mutex<State>,
    settings_lock: Mutex<()>,
    toggle: Mutex<Toggle>,
    owners: AtomicU64,
    /// One look at a change of the Device page's choice at a time, for each source (#1510).
    following: [Mutex<()>; 2],
}

impl Realtime {
    pub(crate) fn new(config: &crate::config::Config) -> Realtime {
        let settings = config.read(SETTINGS_KEY);
        Realtime {
            state: Mutex::new(State {
                grant: permission::load(config.environment()),
                manual_mic_start: false,
                settings,
                generation: [0; 2],
                cancels: Default::default(),
                requested: [false; 2],
                owners: [None, None],
                talk_owner: None,
                server_runs: [None; 2],
                awaiting: [None; 2],
                errors: [None, None],
                closed: false,
                paused: [false; 2],
                refused: [[false; 2]; 2],
            }),
            settings_lock: Mutex::new(()),
            toggle: Mutex::new(Toggle::default()),
            owners: AtomicU64::new(0),
            following: Default::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn toggle(&self) -> std::sync::MutexGuard<'_, Toggle> {
        self.toggle.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Moves a source's generation on: a start of an older one is stale, and its model list
/// request ends.
fn advance(state: &mut State, i: usize) -> u64 {
    if i == index(Source::Mic) {
        state.talk_owner = None;
    }
    next_generation(state, i)
}

// A returning session needs a new delivery generation too, but its old owner
// must remain cancellable until registration and launch have finished.
fn next_generation(state: &mut State, i: usize) -> u64 {
    state.awaiting[i] = None;
    state.generation[i] += 1;
    std::mem::take(&mut state.cancels[i]).cancel();
    state.generation[i]
}

fn refused(status: u16, code: &str) -> Reply {
    Reply::status(status, json!({ "error_code": code }))
}

/// The pipeline spec of a source.
fn spec(source: Source) -> &'static super::messages::Spec {
    match source {
        Source::Mic => &REALTIME_MIC,
        Source::Speaker => &REALTIME_SPEAKER,
    }
}

/// The input of `source` in the realtime settings.
fn input(settings: &RealtimeAsrSettings, source: Source) -> &RealtimeInput {
    match source {
        Source::Mic => &settings.mic,
        Source::Speaker => &settings.speaker,
    }
}

/// `realtime_endpoint`: the pinned endpoint, `Ok(None)` to resolve the system default.
fn pinned_endpoint(input: &RealtimeInput) -> Result<Option<Endpoint>, &'static str> {
    match &input.endpoint {
        Some(endpoint) => Ok(Some(endpoint.clone())),
        None if input.follow_default => Ok(None),
        None => Err(UiErrorCode::RealtimeEndpointRequired.as_str()),
    }
}

/// The endpoint of a Device page row among those realtime recognition lists (#1510): on Linux the
/// PipeWire node the row names; on Windows the one WASAPI endpoint listed under the row's name (a
/// speaker's row ends in [`LOOPBACK_SUFFIX`]). `None` when none is, or when two are.
fn endpoint_of_device(listed: &[(Endpoint, String)], device: &Device) -> Option<Endpoint> {
    if let Some(node) = device.node_name.as_deref().filter(|node| !node.is_empty()) {
        return listed.iter().find(|(endpoint, _)| endpoint.name == node).map(|(endpoint, _)| endpoint.clone());
    }
    let label = device.name.strip_suffix(LOOPBACK_SUFFIX).unwrap_or(&device.name);
    let mut named = listed.iter().filter(|(_, listed)| listed == label);
    match (named.next(), named.next()) {
        (Some((endpoint, _)), None) => Some(endpoint.clone()),
        _ => None,
    }
}

/// What starts a session.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Starter {
    /// A main switch (`_enableRealtimeToggle`): it may start the bundled server, and takes that
    /// server's one model whatever model is saved.
    Switch,
    /// The settings page's start (`startRealtimeASR`): it needs a saved model the server lists,
    /// and a bundled server that already runs.
    Page,
}

impl Core {
    fn realtime(&self) -> &Realtime {
        &self.transcription().realtime
    }

    /// The bundled recognition server a source uses (#1242): Listening's own while Listening has a
    /// model of its own, another file than Mic input's; else Mic input's, for both.
    pub(crate) fn recognition_profile(&self, source: Source) -> Profile {
        let apart = || self.config().read(keys::SPEECH_SERVER_SETTINGS).profile(Profile::Asr).listening_apart();
        if source == Source::Speaker && apart() { Profile::AsrListening } else { Profile::Asr }
    }

    /// Why the recorder's VAD cannot be turned on, or `None` (decision 13). Silero VAD runs on
    /// the speech.cpp server of realtime recognition: the bundled one needs its recognition
    /// model and its VAD model set; an external one, an address on this computer. Whether the
    /// server runs is known only when a recording starts. A VAD engine of the services (tests)
    /// is always there.
    pub(crate) fn vad_unavailable_reason(&self) -> Option<&'static str> {
        if self.services().transcription.vad.is_some() {
            return None;
        }
        let settings = self.vad_server_settings();
        if settings.bundled() {
            let servers = self.config().read(keys::SPEECH_SERVER_SETTINGS);
            let asr = servers.profile(Profile::Asr);
            return if asr.model.trim().is_empty() {
                Some(UiErrorCode::RealtimeAsrModelMissing.as_str())
            } else if asr.vad_model.trim().is_empty() {
                Some(UiErrorCode::RealtimeVadModelMissing.as_str())
            } else {
                None
            };
        }
        match speechcpp::local_url(&settings.base_url) {
            Some(_) => None,
            None => Some(UiErrorCode::RealtimeBaseUrlInvalid.as_str()),
        }
    }

    /// Decision 88: whether an external server of the settings answers a connection, checked
    /// when a VAD switch is turned on (within a second). `None` when it does, or when the
    /// server is the bundled one (started or told when a recording starts) or the services' VAD.
    pub(crate) fn vad_server_unreachable(&self) -> Option<&'static str> {
        if self.services().transcription.vad.is_some() {
            return None;
        }
        let settings = self.vad_server_settings();
        if settings.bundled() {
            return None;
        }
        let reachable = astarot_translation::http::Url::parse(&settings.base_url)
            .ok()
            .and_then(|url| {
                use std::net::ToSocketAddrs;
                (url.host.trim_start_matches('[').trim_end_matches(']'), url.port).to_socket_addrs().ok()
            })
            .is_some_and(|mut addresses| addresses.any(|address| std::net::TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_ok()));
        (!reachable).then_some(UiErrorCode::RealtimeModelsUnavailable.as_str())
    }

    /// `/get/data/vad_available`.
    pub(crate) fn vad_available(&self) -> bool {
        self.vad_unavailable_reason().is_none()
    }

    /// Tells the UI when a save changed whether the VAD can be turned on: the UI reads it at
    /// start-up, and the realtime settings, the servers' settings and an applied download can
    /// change it later.
    pub(crate) fn vad_available_since(&self, before: bool) {
        let now = self.vad_available();
        if now != before {
            self.run(200, "/get/data/vad_available", json!(now));
        }
    }

    /// The VAD a source's recorder cuts with while its switch is on: the services' engine, else
    /// Silero VAD on the speech.cpp server ([`astarot_transcription::server_vad`]). A server that is
    /// not set up, or one the recording cannot use, is told (`/run/vad_unavailable`), and the
    /// energy listener cuts.
    pub(crate) fn recorder_vad(self: &Arc<Self>, source: Source) -> Option<Vad> {
        if let Some(vad) = self.services().transcription.vad.clone() {
            return Some(vad);
        }
        if let Some(reason) = self.vad_unavailable_reason() {
            self.vad_unavailable(source, reason);
            return None;
        }
        let weak = Arc::downgrade(self);
        let profile = self.recognition_profile(source);
        let user = VadUser::new(self, profile);
        let resolve: server_vad::Resolve = Arc::new({
            let weak = weak.clone();
            move || {
                let _holds = &user;
                let core = weak.upgrade().ok_or(Unusable::Code(UiErrorCode::RealtimeSessionFailed))?;
                core.vad_server_url(profile).map_err(|code| Unusable::from_code(&code))
            }
        });
        let report: server_vad::Report = Arc::new(move |why: &Unusable| {
            if let Some(core) = weak.upgrade() {
                core.vad_unavailable(source, why.code());
            }
        });
        Some(Vad(Arc::new(ServerVad::new(resolve, report, server_vad::PYTHON))))
    }

    /// The speech.cpp server the recorder's VAD uses: the bundled one of its source (`profile`,
    /// #1242), which a recording starts and waits for (decision 84; always since #1396), or the
    /// external one of the settings. Called where the VAD opens its session, not on the
    /// recording's thread.
    fn vad_server_url(&self, profile: Profile) -> Result<String, String> {
        let settings = self.vad_server_settings();
        let base = if settings.bundled() {
            let row = self.speech_servers().state()[profile.name()].clone();
            let ready = row["state"] == "ready";
            if ready {
                self.take_launch_server(profile, row["generation"].as_u64().unwrap_or(0));
            }
            if !ready && let Some(code) = self.ensure_asr_server(profile, &|| !self.realtime().state().closed, self.speech_servers().settings_guard()) {
                return Err(code);
            }
            self.speech_servers().hub().binding(profile).map_err(|_| UiErrorCode::SpeechServerNotReady.to_string())?
        } else {
            settings.base_url
        };
        speechcpp::local_url(&base).ok_or_else(|| UiErrorCode::RealtimeBaseUrlInvalid.to_string())
    }

    /// The realtime settings as saved. Read from the settings, not the realtime state, so that a
    /// recorder's lock is never held while the realtime lock is taken.
    fn vad_server_settings(&self) -> RealtimeAsrSettings {
        self.config().read(SETTINGS_KEY)
    }

    fn vad_unavailable(&self, source: Source, reason: &str) {
        self.step(&format!("{}: the VAD cannot use the speech.cpp server ({reason}); phrases are cut by volume", source.as_str()));
        let error = ErrorReply::new(UiErrorCode::VadUnavailable, json!({ "source": source.as_str() })).details(json!({ "reason": reason }));
        self.notify_error(super::run_endpoint("vad_unavailable"), error);
    }

    /// `_realtimeLanguage`: the language name of a speech.cpp code (Google's column first).
    fn realtime_language(code: &str) -> Option<String> {
        for engine in ["Google", "Whisper"] {
            for (name, countries) in crate::languages::transcription() {
                let found = countries.as_object().into_iter().flat_map(|c| c.values()).any(|row| {
                    row[engine].as_str().is_some_and(|value| value.eq_ignore_ascii_case(code))
                });
                if found {
                    return Some(name.clone());
                }
            }
        }
        None
    }

    /// Language to prepare for microphone speech. Auto detection uses the tab's language
    /// until the recognizer reports the language of a final.
    pub(super) fn mic_speech_language(&self, fallback: Option<&str>) -> Option<String> {
        match self.config().read(SETTINGS_KEY).mic.language.as_str() {
            "auto" => fallback.map(str::to_owned),
            code => Self::realtime_language(code),
        }
    }

    /// `_realtimeFallbackLanguage`: the language the settings have for this side.
    fn realtime_fallback_language(&self, source: Source) -> Option<String> {
        let config = self.config();
        let tab = config.read(keys::SELECTED_TAB_NO);
        let first = if source == Source::Mic {
            config.read(keys::SELECTED_YOUR_LANGUAGES).tab(&tab).first().cloned()
        } else {
            config.read(keys::SELECTED_TARGET_LANGUAGES).tab(&tab).first().cloned()
        };
        first.map(|first| first.language)
    }

    fn realtime_active(state: &State, source: Source) -> bool {
        let i = index(source);
        let owner_state = state.owners[i].as_ref().map_or("idle", |owner| owner.session.state());
        state.requested[i] && !matches!(owner_state, "closed" | "failed" | "stopping")
    }

    pub(crate) fn realtime_requested(&self, source: Source) -> bool {
        self.realtime_session_on(source)
    }

    /// Whether a source's realtime session counts as its switch on for the memories (#1971): asked
    /// for, starting or running, and not ended, failed or stopping, as the switch shows it.
    pub(crate) fn realtime_session_on(&self, source: Source) -> bool {
        Self::realtime_active(&self.realtime().state(), source)
    }

    /// The bundled server a source's realtime session listens through, while one is on and its
    /// start found the server: the one the settings named then, as a save since does not move it
    /// (the resource budget, #1971).
    pub(crate) fn realtime_server(&self, source: Source) -> Option<Profile> {
        let state = self.realtime().state();
        let i = index(source);
        let (generation, profile, _) = state.server_runs[i]?;
        (Self::realtime_active(&state, source) && generation == state.generation[i]).then_some(profile)
    }

    /// Whether a source listens, or waits for Settings to close to listen again: proxy
    /// conversation keeps its session meanwhile (#1563).
    pub(crate) fn realtime_listening(&self, source: Source) -> bool {
        let state = self.realtime().state();
        Self::realtime_active(&state, source) || state.paused[index(source)]
    }

    /// The endpoint a source's realtime recognition records, by name, as a start finds it
    /// (`capture_endpoint`): the Device page's choice while it follows it (#1510), else the pinned
    /// one or the system's default. `None` while it is not requested.
    pub(crate) fn realtime_endpoint(&self, source: Source) -> Option<String> {
        let settings = {
            let state = self.realtime().state();
            if !Self::realtime_active(&state, source) {
                return None;
            }
            input(&state.settings, source).clone()
        };
        let platform = (self.services().transcription.capture)(self.config().environment());
        self.capture_endpoint(&settings, source, platform.as_ref()).ok().map(|endpoint| endpoint.name)
    }

    /// Whether a recognition card should wait before offering a model change.
    /// The apply handler still checks the target under the settings lock.
    pub fn recognition_models_busy(&self) -> bool {
        self.realtime_uses_bundled_server() || ASR_SERVERS.iter().any(|&profile| self.speech_servers().is_running(profile))
    }

    /// Clearing Listening's override changes only its own setting.
    pub fn listening_model_busy(&self) -> bool {
        let listening = {
            let state = self.realtime().state();
            state.settings.bundled() && Self::realtime_active(&state, Source::Speaker)
        };
        listening || self.speech_servers().is_running(Profile::AsrListening)
    }

    /// Whether a source listens on the bundled server (a download may not replace its model).
    pub(crate) fn realtime_uses_bundled_server(&self) -> bool {
        let state = self.realtime().state();
        state.settings.bundled() && [Source::Mic, Source::Speaker].into_iter().any(|source| Self::realtime_active(&state, source))
    }

    /// `_invalidateRealtimeLocked`.
    fn invalidate_locked(&self, state: &mut State, source: Source) {
        let i = index(source);
        advance(state, i);
        state.requested[i] = false;
        state.server_runs[i] = None;
        if source == Source::Mic {
            self.cancel_mic_voice();
        }
        if let Some(owner) = &state.owners[i] {
            if let Some(plan) = &owner.plan {
                plan.lock().unwrap_or_else(|e| e.into_inner()).end(&owner.delivery);
            } else {
                owner.delivery.request_stop();
            }
        }
    }

    /// `getRealtimeASRState`.
    fn realtime_state(&self) -> Value {
        let mut result = serde_json::Map::new();
        let mut awaiting = Vec::new();
        let state = self.realtime().state();
        for source in [Source::Mic, Source::Speaker] {
            let i = index(source);
            let mut health = match &state.owners[i] {
                Some(owner) => {
                    let mut health = owner.session.health();
                    health["device"] = json!(owner.device);
                    health
                }
                None => json!({ "source": source.as_str(), "state": "idle", "namespace": null, "error_code": null, "device": null }),
            };
            let terminal = matches!(health["state"].as_str(), Some("closed" | "failed" | "stopping"));
            health["generation"] = json!(state.generation[i]);
            health["requested"] = json!(state.requested[i] && !terminal);
            let error = state.errors[i].clone().map(Value::String).unwrap_or_else(|| health["error_code"].clone());
            health["error_code"] = error;
            // A switch that waits for its server, until its session takes over (#1393).
            health["server_stage"] = Value::Null;
            if let Some((_, Some(profile))) = state.awaiting[i].filter(|(generation, _)| state.owners[i].is_none() && *generation == state.generation[i]) {
                awaiting.push((source, profile));
            }
            result.insert(source.as_str().into(), health);
        }
        drop(state);
        // Read without the state's lock: the servers have their own.
        for (source, profile) in awaiting {
            result[source.as_str()]["server_stage"] = json!(self.speech_servers().wait_stage(&[profile]));
        }
        Value::Object(result)
    }

    /// Stamps a request before it waits in the queue, so that a fast stop also cancels its
    /// preparation ([`mainloop.py`]).
    ///
    /// [`mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py
    pub(crate) fn stamp_realtime(&self, endpoint: &str, data: &mut Value) {
        let source = match endpoint {
            "/set/disable/transcription_send" | "/set/disable/transcription_receive" => {
                // Cancel the wait at receipt. The queued handler still performs the stop
                // in order with other requests for this switch.
                let source = if endpoint.ends_with("_send") { Source::Mic } else { Source::Speaker };
                let i = index(source);
                let mut state = self.realtime().state();
                if (source == Source::Mic && state.talk_owner.is_some())
                    || state.awaiting[i].is_some_and(|(generation, _)| generation == state.generation[i])
                {
                    self.invalidate_locked(&mut state, source);
                }
                return;
            }
            "/set/enable/transcription_send" => Some(Source::Mic),
            "/set/enable/transcription_receive" => Some(Source::Speaker),
            "/run/start_realtime_asr" => {
                if !data.is_object() {
                    return;
                }
                let source = Option::<RealtimeSource>::from_request(data);
                let generation = source.map(|RealtimeSource(s)| self.realtime().state().generation[index(s)]);
                data["_realtime_generation"] = json!(generation);
                return;
            }
            _ => None,
        };
        let Some(source) = source else { return };
        if !data.is_object() {
            *data = json!({});
        }
        data["_realtime_generation"] = json!(self.realtime().state().generation[index(source)]);
    }

    fn get_realtime_settings(&self) -> Reply {
        ok(self.realtime().state().settings.to_stored())
    }

    /// `setRealtimeASRSettings`: a change of the settings ([`RealtimeSettingsChange`]), made of
    /// the settings as they are under the lock every change of them takes, so a field it leaves
    /// out keeps what another change saved meanwhile (AR-07).
    fn set_realtime_settings(self: &Arc<Self>, change: Option<RealtimeSettingsChange>) -> Reply {
        let Some(change) = change else {
            return refused(400, UiErrorCode::RealtimeSettingsInvalid.as_str());
        };
        let vad = self.vad_available();
        {
            let _settings = self.realtime().settings_lock.lock().unwrap_or_else(|e| e.into_inner());
            let saved = self.realtime().state().settings.to_stored();
            let Some(settings) = change.settings(&saved) else {
                return refused(400, UiErrorCode::RealtimeSettingsInvalid.as_str());
            };
            let settings = RealtimeAsrSettings::from_stored(&settings);
            if !self.expire_caption_permission(&settings) {
                return refused(409, UiErrorCode::RealtimeSettingsInvalid.as_str());
            }
            {
                let mut state = self.realtime().state();
                let old = &state.settings;
                // The silence and the threshold are sent when a session starts, so a change starts
                // both again.
                let shared = settings.server != old.server
                    || settings.base_url != old.base_url
                    || settings.model != old.model
                    || settings.vocabulary != old.vocabulary
                    || settings.silence_duration_ms != old.silence_duration_ms
                    || settings.vad_threshold_percent != old.vad_threshold_percent;
                let changed = [Source::Mic, Source::Speaker].map(|source| (source, shared || input(&settings, source) != input(old, source)));
                for (source, changed) in changed {
                    if changed {
                        self.invalidate_locked(&mut state, source);
                    }
                }
                state.settings = settings.clone();
            }
            let _ = self.config().write(SETTINGS_KEY, settings);
        }
        self.vad_available_since(vad);
        for source in [Source::Mic, Source::Speaker] {
            self.publish_realtime_toggle(source, None);
        }
        self.get_realtime_settings()
    }

    /// `getRealtimeASREndpoints`.
    fn realtime_endpoints(&self, source: Option<RealtimeSource>) -> Reply {
        let Some(RealtimeSource(source)) = source else { return refused(400, UiErrorCode::RealtimeSourceInvalid.as_str()) };
        let platform = (self.services().transcription.capture)(self.config().environment());
        match platform.endpoints(source) {
            Ok(rows) => {
                let rows: Vec<Value> = rows
                    .iter()
                    .map(|(endpoint, label)| json!({ "endpoint": SourceId::from(endpoint).to_json(), "label": label }))
                    .collect();
                ok(json!({ "source": source.as_str(), "endpoints": rows, "error_code": null }))
            }
            Err(error) if error == CaptureCode::RealtimePlatformUnsupported => {
                ok(json!({ "source": source.as_str(), "endpoints": [], "error_code": UiErrorCode::RealtimePlatformUnsupported.as_str() }))
            }
            Err(_) => ok(json!({ "source": source.as_str(), "endpoints": [], "error_code": UiErrorCode::RealtimeGraphUnavailable.as_str() })),
        }
    }

    /// `getRealtimeASRModels`: the models of the server a source uses (`{"source": "speaker"}`,
    /// Mic input's without one), which is Listening's own bundled server while Listening has a
    /// model of its own (#1242).
    fn realtime_models(&self, source: Option<ModelsSource>) -> Reply {
        let Some(ModelsSource(source)) = source else { return refused(400, UiErrorCode::RealtimeSourceInvalid.as_str()) };
        let profile = self.recognition_profile(source);
        let (server, base_url) = {
            let state = self.realtime().state();
            (state.settings.server, state.settings.base_url.clone())
        };
        let mut result = json!({
            "server": server.as_str(),
            "configured_url": base_url,
            "base_url": base_url,
            "server_generation": null,
            "models": [],
            "error_code": null,
        });
        if server == RealtimeServer::Bundled {
            result["server_generation"] = self.speech_servers().state()[profile.name()]["generation"].clone();
            match self.speech_servers().hub().binding(profile) {
                Ok(url) => result["base_url"] = json!(url),
                Err(_) => {
                    result["base_url"] = Value::Null;
                    result["error_code"] = json!(UiErrorCode::SpeechServerNotReady.as_str());
                    return ok(result);
                }
            }
        }
        let base = result["base_url"].as_str().and_then(speechcpp::local_url);
        let wait = self.services().transcription.realtime_limits.models;
        let models = base.and_then(|base| speechcpp::survey(&self.services().translation.transport, &base, wait, None).ok());
        match models {
            Some((models, _)) => result["models"] = Value::Array(models.iter().map(speechcpp::Model::to_json).collect()),
            None => result["error_code"] = json!(UiErrorCode::RealtimeModelsUnavailable.as_str()),
        }
        ok(result)
    }

    /// `stopRealtimeASR`.
    fn stop_realtime(self: &Arc<Self>, source: Option<RealtimeSource>) -> Reply {
        let Some(RealtimeSource(source)) = source else { return refused(400, UiErrorCode::RealtimeSourceInvalid.as_str()) };
        self.invalidate_locked(&mut self.realtime().state(), source);
        self.publish_realtime_toggle(source, None);
        ok(self.realtime_state())
    }

    /// On platforms where the main switch controls a separate recorder,
    /// its OFF still supersedes an automatic return of the microphone.
    pub(crate) fn cancel_mic_return(&self) {
        let mut state = self.realtime().state();
        if state.talk_owner.is_some() {
            self.invalidate_locked(&mut state, Source::Mic);
        }
    }

    /// The recorder takes the source over (`stopRealtimeASR` from `_start*Locked`).
    pub(crate) fn stop_realtime_for_recorder(self: &Arc<Self>, source: Source) {
        self.invalidate_locked(&mut self.realtime().state(), source);
        self.publish_realtime_toggle(source, None);
    }

    /// `_drainRealtimeASR`: waits for the previous session of a source to end.
    pub(crate) fn drain_realtime(&self, source: Source) -> bool {
        let owner = self.realtime().state().owners[index(source)].clone();
        let Some(owner) = owner else { return true };
        let wait = self.services().transcription.realtime_limits.drain;
        let deadline = Instant::now() + wait;
        let session_done = owner.session.close(wait);
        let delivery_done = owner.delivery.close(deadline.saturating_duration_since(Instant::now()));
        if session_done && delivery_done {
            let mut state = self.realtime().state();
            if state.owners[index(source)].as_ref().is_some_and(|o| o.id == owner.id) {
                state.owners[index(source)] = None;
            }
            return true;
        }
        false
    }

    /// `_closeRealtimeASR`.
    pub(crate) fn close_realtime(&self) -> bool {
        {
            let mut state = self.realtime().state();
            state.closed = true;
            for source in [Source::Mic, Source::Speaker] {
                self.invalidate_locked(&mut state, source);
            }
        }
        let mic = self.drain_realtime(Source::Mic);
        let speaker = self.drain_realtime(Source::Speaker);
        mic && speaker
    }

    /// `_noteRealtimePause`.
    pub(crate) fn note_realtime_pause(&self, source: Source, paused: bool) {
        let mut state = self.realtime().state();
        state.paused[index(source)] = paused;
        state.refused[index(source)] = [false; 2];
    }

    /// `_refuseResumeAfterAsrStop`: Settings stopped the bundled server; closing Settings
    /// does not start it again.
    fn refuse_resume_after_asr_stop(&self, profile: Profile) {
        let mut state = self.realtime().state();
        if profile == Profile::Asr && state.settings.bundled() && state.talk_owner.is_some() {
            self.invalidate_locked(&mut state, Source::Mic);
        }
        for i in 0..state.paused.len() {
            state.refused[i][server_slot(profile)] |= state.paused[i];
        }
    }

    /// `_publishRealtimeToggle`: shows the realtime state on the main switch; `reason` says why
    /// a session stopped that nobody asked to stop.
    pub(crate) fn publish_realtime_toggle(&self, source: Source, reason: Option<String>) {
        self.publish_realtime_toggle_shown(source, reason);
    }

    /// [`Self::publish_realtime_toggle`], answering what the switch shows once it is told, read
    /// under the same lock: a later change tells the switch again.
    fn publish_realtime_toggle_shown(&self, source: Source, reason: Option<String>) -> bool {
        let toggles = self.realtime_toggles();
        let (told, shown) = {
            let mut toggle = self.realtime().toggle();
            // A restart tells the switch itself, once its new session has started or failed.
            let told = !toggle.restarting[index(source)] && self.tell_realtime_toggle(&mut toggle, toggles, source, reason);
            (told, toggle.shown[index(source)])
        };
        if told {
            self.release_asr_server();
        }
        shown
    }

    /// Shows the switch of `source` on or off as the state now is, if that changed since it was
    /// last shown, with `reason` for one that turned off. `toggles` is [`Self::realtime_toggles`],
    /// read before the lock. `false` when nothing was looked at: the switches are not shown and
    /// this one is not on.
    fn tell_realtime_toggle(&self, toggle: &mut Toggle, toggles: bool, source: Source, reason: Option<String>) -> bool {
        let i = index(source);
        if !toggles && !toggle.shown[i] {
            return false;
        }
        let dir = direction(source);
        let active = Self::realtime_active(&self.realtime().state(), source);
        if active != toggle.shown[i] {
            toggle.shown[i] = active;
            match reason.filter(|_| !active) {
                Some(reason) => self.notify_error(&format!("/set/enable/transcription_{dir}"), not_ready(source, &reason)),
                None => {
                    let state = if active { "enable" } else { "disable" };
                    self.run(200, &format!("/set/{state}/transcription_{dir}"), json!(active));
                }
            }
        }
        true
    }

    /// `_realtimeEnded`: a session's delivery stopped; if it was still wanted, it failed.
    fn realtime_ended(self: &Arc<Self>, source: Source, generation: u64) {
        if !self.realtime_toggles() {
            return;
        }
        let i = index(source);
        let (wanted, code) = {
            let mut state = self.realtime().state();
            let wanted = state.generation[i] == generation && state.requested[i];
            if wanted && state.owners[i].as_ref().is_some_and(|o| o.session.uses_caption_child()) {
                state.manual_mic_start = true;
            }
            let code = state.failure_reason(i);
            (wanted, code)
        };
        if wanted {
            self.transcription().revoke(source);
        }
        self.publish_realtime_toggle(source, wanted.then(|| code.unwrap_or_else(|| UiErrorCode::RealtimeSessionFailed.as_str().into())));
    }

    /// `_releaseAsrServer`: stops each bundled ASR server a switch started once no source uses it
    /// (#1242: Mic input's and Listening's own on their own).
    fn release_asr_server(&self) {
        // Read before the locks: the settings say which server a source starts on.
        let profiles = [Source::Mic, Source::Speaker].map(|source| self.recognition_profile(source));
        let mut toggle = self.realtime().toggle();
        for profile in ASR_SERVERS {
            let slot = server_slot(profile);
            // A server the launch started stays until a switch takes it over (#1154).
            let Some(AsrHold::Switch(owned)) = toggle.asr_owned[slot] else { continue };
            if toggle.starting > 0 || toggle.vad_users[slot] > 0 {
                continue;
            }
            {
                let state = self.realtime().state();
                // Only the microphone's bundled profile is reserved. A user stop
                // invalidates the return even when the switch already shows OFF.
                if profile == Profile::Asr && state.settings.bundled() && state.talk_owner.is_some() {
                    continue;
                }
                // A source that runs keeps the server its session is on, or the one it starts on.
                let uses = |source: Source| {
                    state.server_runs[index(source)].map_or(profiles[index(source)], |(_, used, _)| used) == profile
                };
                if [Source::Mic, Source::Speaker].iter().any(|s| Self::realtime_active(&state, *s) && uses(*s)) {
                    continue;
                }
            }
            toggle.asr_owned[slot] = None;
            self.speech_servers().hub().stop(profile, Some(owned), None);
        }
    }

    fn finish_server_wait(&self, source: Source, expected: u64) {
        let mut state = self.realtime().state();
        let waiting = &mut state.awaiting[index(source)];
        if waiting.is_some_and(|(generation, _)| generation == expected) {
            *waiting = None;
        }
    }

    fn realtime_start_current(&self, source: Source, expected: u64) -> bool {
        let state = self.realtime().state();
        !state.closed && state.generation[index(source)] == expected
    }

    fn asr_selection(&self, source: Source) -> AsrSelection {
        let settings = self.config().read(keys::SPEECH_SERVER_SETTINGS);
        let asr = settings.profile(Profile::Asr);
        if source == Source::Speaker && asr.listening_apart() {
            AsrSelection { profile: Profile::AsrListening, model: asr.listening_model.clone() }
        } else {
            AsrSelection { profile: Profile::Asr, model: asr.model.clone() }
        }
    }

    fn select_asr_server(&self, source: Source, blocked: [bool; 2]) -> Option<(AsrSelection, MutexGuard<'_, ()>)> {
        let guard = self.speech_servers().settings_guard();
        let choice = self.asr_selection(source);
        (!blocked[server_slot(choice.profile)]).then_some((choice, guard))
    }

    /// `_awaitAsrServer`: starts the bundled server of the source's switch (`profile`) and waits
    /// until it is ready.
    fn await_asr_server(&self, source: Source, choice: &AsrSelection, expected: u64, settings: MutexGuard<'_, ()>) -> Option<String> {
        {
            let mut state = self.realtime().state();
            if state.closed || state.generation[index(source)] != expected {
                return Some(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            state.awaiting[index(source)] = Some((expected, Some(choice.profile)));
        }
        let current = || self.realtime_start_current(source, expected) && self.asr_selection(source) == *choice;
        self.ensure_asr_server(choice.profile, &current, settings)
    }

    /// Starts the bundled ASR server `profile` when it is not up and waits until it is ready,
    /// while `current` holds (else `realtime_stale_start`). A server it starts is owned as a
    /// switch's ([`Core::release_asr_server`]): the switches start and stop the servers they need,
    /// and nothing turns that off (#1396, decided on 2026-11-28). A server the launch started
    /// for the switches (#1154) is taken over the same way, so it stops with them too.
    ///
    /// Listening's own server (#1242) that fails for memory while Mic input's runs is refused with
    /// `realtime_asr_models_do_not_fit` (decided on 2026-11-27): the two models do not fit
    /// together, and nothing changes without the user, who may use one model for both.
    ///
    /// A start is stale too once the run is shutting down (#1340): the end of the run does not
    /// wait for a switch whose server still loads its model. (The wait no longer holds the talk
    /// lock: Talk AI and the recognition share the microphone through [`super::microphone`],
    /// #1344.)
    fn ensure_asr_server(&self, profile: Profile, current: &dyn Fn() -> bool, settings: MutexGuard<'_, ()>) -> Option<String> {
        let current = || current() && !self.shutdown_requested();
        if !current() {
            return Some(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let name = profile.name();
        let run = match self.start_asr_server(profile, AsrHold::Switch, settings) {
            Ok((run, true)) => run,
            Ok((run, false)) => {
                self.take_launch_server(profile, run);
                run
            }
            Err(code) => return Some(code),
        };
        let deadline = Instant::now() + ASR_SERVER_WAIT;
        loop {
            if !current() {
                return Some(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            let row = self.speech_servers().state()[name].clone();
            if row["state"] == "failed" {
                let code = row["error_code"].as_str().and_then(SpeechCode::from_wire);
                let beside = self.speech_servers().state()[Profile::Asr.name()]["state"] == "ready";
                if profile == Profile::AsrListening && code == Some(SpeechCode::SpeechServerOutOfMemory) && beside {
                    return Some(UiErrorCode::RealtimeAsrModelsDoNotFit.as_str().into());
                }
                // A model file speech.cpp could not read (#517): its download is marked before the
                // refusal, so the fix that follows finds it to download again.
                if code == Some(SpeechCode::SpeechServerModelUnreadable) {
                    self.unreadable_download(profile, run);
                }
                return Some(code.filter(|code| ASR_START_FAILURES.contains(code)).map_or(UiErrorCode::SpeechServerStartFailed.as_str(), SpeechCode::as_str).into());
            }
            if row["generation"].as_u64() != Some(run) || matches!(row["state"].as_str(), Some("stopped" | "stopping")) {
                return Some(UiErrorCode::SpeechServerNotReady.as_str().into());
            }
            if row["state"] == "ready" {
                return None;
            }
            if Instant::now() >= deadline {
                return Some(UiErrorCode::SpeechServerStartTimeout.as_str().into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Starts the bundled ASR server `profile` when it is not up, held as `hold` says, and
    /// returns the run to wait for and whether this call started it. A run that is up already
    /// (or preparing) is returned as it is.
    fn start_asr_server(&self, profile: Profile, hold: fn(u64) -> AsrHold, _settings: MutexGuard<'_, ()>) -> Result<(u64, bool), String> {
        let name = profile.name();
        let row = self.speech_servers().state()[name].clone();
        if row["state"] == "stopping" {
            return Err(SpeechCode::SpeechServerBusy.as_str().into());
        }
        let up = |row: &Value| matches!(row["state"].as_str(), Some("ready" | "preparing"));
        if up(&row) {
            return Ok((row["generation"].as_u64().unwrap_or(0), false));
        }
        // Listening's own model is there whenever its server is the one to start.
        let settings = self.config().read(keys::SPEECH_SERVER_SETTINGS);
        let asr = settings.profile(Profile::Asr);
        if profile == Profile::Asr && asr.model.trim().is_empty() {
            return Err(UiErrorCode::RealtimeAsrModelMissing.as_str().into());
        }
        if asr.vad_model.trim().is_empty() {
            return Err(UiErrorCode::RealtimeVadModelMissing.as_str().into());
        }
        let Ok(options) = self.speech_servers().start_options(self, profile) else {
            return Err(SpeechCode::SpeechServerModelInvalid.as_str().into());
        };
        let mut toggle = self.realtime().toggle();
        // The other source's switch, or the launch, may have started the server while this one
        // checked the settings (both switches turned on together): read the server again under
        // the lock and wait for that run instead of starting a second one.
        let row = self.speech_servers().state()[name].clone();
        if row["state"] == "stopping" {
            return Err(SpeechCode::SpeechServerBusy.as_str().into());
        }
        let run = row["generation"].as_u64().unwrap_or(0);
        if up(&row) {
            return Ok((run, false));
        }
        if let Err(code) = self.speech_servers().hub().start(profile, options, run) {
            // A missing or broken bundle keeps its own code (#1314, M-3): its fix is to install
            // the app again, not the model or the device the general failure points to.
            return Err(match code {
                SpeechCode::SpeechServerBusy | SpeechCode::SpeechBundleMissingOrInvalid => code.as_str(),
                _ => UiErrorCode::SpeechServerStartFailed.as_str(),
            }.into());
        }
        toggle.asr_owned[server_slot(profile)] = Some(hold(run + 1));
        Ok((run + 1, true))
    }

    /// A switch, or a recording's VAD, that uses run `run` of `profile` takes it over from the
    /// launch (#1154): from then on it stops once no source uses it, as a run a switch started.
    fn take_launch_server(&self, profile: Profile, run: u64) {
        let mut toggle = self.realtime().toggle();
        let slot = &mut toggle.asr_owned[server_slot(profile)];
        if *slot == Some(AsrHold::Launch(run)) {
            *slot = Some(AsrHold::Switch(run));
        }
    }

    /// The bundled ASR servers the launch starts before any switch ([`launch_servers`]), from
    /// the saved settings.
    pub(crate) fn asr_servers_at_launch(&self) -> Vec<Profile> {
        let bundled = self.vad_server_settings().bundled();
        let config = self.config();
        let vad = [config.read(keys::MIC_ENABLE_VAD), config.read(keys::SPEAKER_ENABLE_VAD)];
        let profiles = [Source::Mic, Source::Speaker].map(|source| self.recognition_profile(source));
        launch_servers(bundled, self.realtime_toggles(), vad, profiles)
    }

    /// Starts the bundled ASR server `profile` at launch, held until a switch takes it over
    /// (#1154). `Ok(None)`: it was up already, and is left to whoever started it.
    pub(crate) fn start_asr_server_at_launch(&self, profile: Profile) -> Result<Option<u64>, String> {
        self.start_asr_server(profile, AsrHold::Launch, self.speech_servers().settings_guard()).map(|(run, started)| started.then_some(run))
    }

    /// The endpoint a source's captions open. While the source follows the Device page (#1510),
    /// the device the recorder opens there (`AudioDevices::target`): the system default while Auto
    /// Select follows it, else the chosen row's endpoint, or the system default when the page lists
    /// none for the source (a speaker on Linux). Otherwise the input chosen in the realtime
    /// settings. It asks the system for its lists: never called under the state's lock. A failure
    /// is the start's reason (`details.reason`): the capture's own code, or the core's.
    fn capture_endpoint(&self, input: &RealtimeInput, source: Source, platform: &dyn CapturePlatform) -> Result<Endpoint, String> {
        let choice = input.follow_devices.then(|| self.audio_devices().saved(source));
        self.capture_endpoint_for(input, source, platform, choice.as_ref())
    }

    fn capture_endpoint_for(
        &self,
        input: &RealtimeInput,
        source: Source,
        platform: &dyn CapturePlatform,
        choice: Option<&Saved>,
    ) -> Result<Endpoint, String> {
        let reason = |error: CaptureError| error.code().to_owned();
        if let Some(saved) = choice {
            if saved.auto {
                return platform.default_endpoint(source).map_err(reason);
            }
            return match selection::target(&self.audio_devices().snapshot(), source, saved, true) {
                Some(device) if !device.is_no_device() => endpoint_of_device(&platform.endpoints(source).map_err(reason)?, &device)
                    .ok_or_else(|| UiErrorCode::RealtimeDeviceMissing.to_string()),
                _ => platform.default_endpoint(source).map_err(reason),
            };
        }
        match pinned_endpoint(input) {
            Ok(Some(endpoint)) => Ok(endpoint),
            Ok(None) => platform.default_endpoint(source).map_err(reason),
            Err(code) => Err(code.into()),
        }
    }

    /// `_prepareRealtimeToggle`, with the list request of the session's `_preflight`: checks a
    /// start against the settings and the server, and lists the server's models for the
    /// session. The list is asked for here, where a stop of the source ends it, before the
    /// session is placed; the session does not ask again (decision 81).
    /// A resume that would start a server stopped in Settings returns `Ok(None)`.
    fn prepare_realtime(&self, source: Source, expected: u64, starter: Starter, blocked: [bool; 2]) -> Result<Option<Prepared>, Refusal> {
        let i = index(source);
        let settings = {
            let mut state = self.realtime().state();
            if state.closed || state.generation[i] != expected {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            state.external(self.config().environment(), source)?;
            let running = state.owners[i].as_ref().is_none_or(|o| !matches!(o.session.state(), "closed" | "failed"));
            if starter == Starter::Page && state.requested[i] && running {
                return Err(UiErrorCode::RealtimeAlreadyStarted.as_str().into());
            }
            if starter == Starter::Switch && state.settings.bundled() {
                state.awaiting[i] = Some((expected, None));
            }
            state.settings.clone()
        };
        // Refusal is an ordinary OFF even if the device disappeared during the pause.
        // Recheck after lookup in case a save changed the selected profile meanwhile.
        if settings.bundled() && blocked.contains(&true) {
            let refused = self.select_asr_server(source, blocked).is_none();
            if !self.realtime_start_current(source, expected) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if refused {
                return Ok(None);
            }
        }
        let platform = (self.services().transcription.capture)(self.config().environment());
        // Fail before loading a model for a missing device.
        // No owner exists yet for the device observer to restart. A stale lookup
        // (even a missing endpoint) must not decide the start for a newer choice.
        // The recorder and Talk AI need the source lock to hand off the microphone.
        // Never hold it across a preflight OS call. Resolve and compare the same saved choice.
        let selected_input = input(&settings, source);
        let devices = self.audio_devices();
        let endpoint = loop {
            let choice = selected_input.follow_devices.then(|| devices.saved(source));
            let found = self.capture_endpoint_for(selected_input, source, platform.as_ref(), choice.as_ref());
            if !self.realtime_start_current(source, expected) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if choice.is_none_or(|before| before == devices.saved(source)) {
                break found?;
            }
        };
        if self.carries_own_voice(&endpoint.name) {
            return Err(UiErrorCode::RealtimeEndpointFeedback.as_str().into());
        }
        let wanted = settings.model.as_str();
        if starter == Starter::Page && wanted.trim().is_empty() {
            return Err(UiErrorCode::RealtimeModelInvalid.as_str().into());
        }
        if !self.realtime_start_current(source, expected) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let bundled = settings.bundled();
        // Select the profile after device lookup, under the same lock as the launch
        // options. Registration releases the lock before the wait for model loading.
        let (base_url, selection) = if bundled {
            let Some((choice, guard)) = self.select_asr_server(source, blocked) else { return Ok(None) };
            if starter == Starter::Switch
                && let Some(code) = self.await_asr_server(source, &choice, expected, guard)
            {
                return Err(code.into());
            }
            let url = self.speech_servers().hub().binding(choice.profile).map_err(|_| UiErrorCode::SpeechServerNotReady.to_string())?;
            (url, Some(choice))
        } else {
            (settings.base_url.clone(), None)
        };
        let Some(base) = speechcpp::local_url(&base_url) else {
            return Err(if starter == Starter::Page { UiErrorCode::RealtimeBaseUrlInvalid.as_str() } else { UiErrorCode::RealtimeModelsUnavailable.as_str() }.into());
        };
        // A stop, a settings change or another start moves the generation on and ends the
        // request (decision 81).
        let cancel = {
            let state = self.realtime().state();
            if state.closed || state.generation[index(source)] != expected {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            state.cancels[index(source)].clone()
        };
        let limits = self.services().transcription.realtime_limits;
        let listed = speechcpp::survey(&self.services().translation.transport, &base, limits.models, Some(&cancel));
        if !self.realtime_start_current(source, expected) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let (models, diarizes) = listed.map_err(|_| UiErrorCode::RealtimeModelsUnavailable.to_string())?;
        let mut chosen = models.iter().find(|m| m.id == wanted).cloned();
        if chosen.is_none() && bundled && models.len() == 1 {
            // The bundled server loads exactly one recognizer, and Listening's own server another
            // one than the model saved for both (#1242).
            chosen = models.first().cloned();
        }
        let Some(chosen) = chosen else {
            return Err(if wanted.is_empty() { UiErrorCode::RealtimeModelRequired.as_str() } else { UiErrorCode::RealtimeModelUnavailable.as_str() }.into());
        };
        let language = input(&settings, source).language.clone();
        if !speechcpp::language_supported(&chosen, &language) {
            // The model's languages go with the answer, so the switch can offer them (#1225).
            let code = if language == "auto" { Code::RealtimeLanguageAutoUnsupported } else { Code::RealtimeLanguageUnsupported };
            return Err(Refusal { code: code.to_string(), languages: Some(chosen.languages.clone()) });
        }
        let options = Options {
            base_url,
            model: chosen,
            language,
            vocabulary: settings.vocabulary.merged_terms(),
            silence_duration_ms: settings.silence_duration_ms,
            vad_threshold_percent: settings.vad_threshold_percent,
            diarizes,
            limits: limits.session,
            diagnostics: Some(self.transcription().diagnostics.clone()),
        };
        Ok(Some(Prepared { starter, resume: None, options, bundled: selection }))
    }

    /// `_enableRealtimeToggle`. `losses`: how many times mute sync had been lost when the ON came.
    /// Settings' resume is declined after a loss since Mic input last started (#1999), as after a
    /// stop of the bundled server: it starts nothing, and answers what the switch shows once it
    /// is told the state. A start on Settings' page turns its session on before it counts as Mic
    /// input's start, and a resume that comes between finds that session running. The answer is
    /// read under the lock that tells the switch: read apart, a page's start could turn its session
    /// on in between and then fail, and the switch, which still showed off, would hear nothing.
    pub(crate) fn enable_realtime_toggle(self: &Arc<Self>, source: Source, on: TranscriptionOn, losses: u64, microphone: &Ticket<'_>) -> Reply {
        let i = index(source);
        let declined = self.transcription().resume_declined(source, on.settings_resume, losses);
        let (expected, active, blocked) = {
            let mut state = self.realtime().state();
            let expected = match on.generation {
                RealtimeGeneration::Unstamped => state.generation[i],
                RealtimeGeneration::At(generation) => generation,
                RealtimeGeneration::Unreadable => return Reply::error(not_ready(source, UiErrorCode::RealtimeStartInvalid.as_str())),
            };
            if state.closed || expected != state.generation[i] {
                return Reply::error(not_ready(source, UiErrorCode::RealtimeStaleStart.as_str()));
            }
            state.paused[i] = false;
            if source == Source::Mic && state.manual_mic_start {
                if on.settings_resume {
                    drop(state);
                    return ok(json!(self.publish_realtime_toggle_shown(source, None)));
                }
                state.manual_mic_start = false;
            }
            let stopped = std::mem::take(&mut state.refused[i]);
            let blocked = if on.settings_resume { stopped } else { [false; 2] };
            (expected, Self::realtime_active(&state, source), blocked)
        };
        if declined {
            return ok(json!(self.publish_realtime_toggle_shown(source, None)));
        }
        // Only a start that turned Mic input on counts as its start (#1999). One that found a
        // session running may have come between a loss's count and the loss's stop of it.
        let turned_on = !active;
        if !active {
            self.realtime().toggle().starting += 1;
            let started = match self.prepare_realtime(source, expected, Starter::Switch, blocked) {
                Ok(Some(options)) => self.start_realtime_session(source, expected, options, microphone).map(Some).map_err(Refusal::from),
                Ok(None) => Ok(None),
                Err(refusal) => Err(refusal),
            };
            self.realtime().toggle().starting -= 1;
            self.finish_server_wait(source, expected);
            self.release_asr_server();
            if let Ok(None) = started {
                return ok(json!(self.publish_realtime_toggle_shown(source, None)));
            }
            if let Err(refusal) = started {
                self.publish_realtime_toggle(source, None);
                // Talk AI took the microphone during the start (its stop of the recognition may
                // have ended a wait first): answered as a start that came while it held it.
                if refusal.code == super::microphone::IN_USE.as_str() || !microphone.current() {
                    return Reply::conflict(super::microphone::IN_USE.as_str());
                }
                return Reply::error(refusal.not_ready(source));
            }
        }
        let (active, code) = {
            let state = self.realtime().state();
            let code = state.failure_reason(i);
            (Self::realtime_active(&state, source), code)
        };
        self.publish_realtime_toggle(source, None);
        if active {
            if turned_on {
                self.transcription().mic_started(source, losses);
            }
            ok(json!(true))
        } else if !microphone.current() {
            Reply::conflict(super::microphone::IN_USE.as_str())
        } else {
            Reply::error(not_ready(source, &code.unwrap_or_else(|| UiErrorCode::RealtimeSessionFailed.as_str().into())))
        }
    }

    /// `_disableRealtimeToggle`.
    pub(crate) fn disable_realtime_toggle(self: &Arc<Self>, source: Source) -> Reply {
        self.invalidate_locked(&mut self.realtime().state(), source);
        self.publish_realtime_toggle(source, None);
        ok(json!(false))
    }

    /// The Device page's choice of `source` was saved ([`super::audio_devices::AudioDevices::on_choice`]):
    /// a running session that follows it starts again on the device it names now (#1510, ★2 (b) of
    /// PR #1671). Told under the devices' lock, so it looks on a thread of its own.
    pub(crate) fn device_choice_changed(self: &Arc<Self>, source: Source) {
        let core = Arc::clone(self);
        if std::thread::Builder::new().name("astarot-realtime-follow".into()).spawn(move || core.follow_device_choice(source)).is_err() {
            self.device_follow_failed(source);
        }
    }

    fn device_follow_failed(&self, source: Source) {
        self.step("[asr] could not start the device change worker");
        // The selection has already been saved. Do not keep recording a different input.
        let mut state = self.realtime().state();
        let i = index(source);
        if state.closed || !input(&state.settings, source).follow_devices || !Self::realtime_active(&state, source) {
            return;
        }
        let code = Code::RealtimeStartFailed.as_str().to_string();
        self.invalidate_locked(&mut state, source);
        state.errors[i] = Some(code.clone());
        drop(state);
        self.publish_realtime_toggle(source, Some(code));
    }

    fn follow_device_choice(self: &Arc<Self>, source: Source) {
        let i = index(source);
        let _one = self.realtime().following[i].lock().unwrap_or_else(|e| e.into_inner());
        let (settings, recorded) = {
            let state = self.realtime().state();
            if state.closed || !Self::realtime_active(&state, source) {
                return;
            }
            let Some(owner) = &state.owners[i] else { return };
            (input(&state.settings, source).clone(), owner.endpoint.clone())
        };
        if !settings.follow_devices {
            return;
        }
        let platform = (self.services().transcription.capture)(self.config().environment());
        if self.capture_endpoint(&settings, source, platform.as_ref()).is_ok_and(|wanted| wanted.name == recorded) {
            return;
        }
        // Talk AI holds the microphone: the session it left running stays as it is.
        let Ok(microphone) = self.microphone.recognition(source) else { return };
        self.restart_realtime(source, &microphone);
    }

    /// Stops a running session and starts it again, as its switch or its page started it, keeping
    /// the bundled server and the switch on meanwhile. A start that fails turns the switch off and
    /// says why, as a session that ended by itself does. A start that went stale says no reason.
    fn restart_realtime(self: &Arc<Self>, source: Source, microphone: &Ticket<'_>) {
        let i = index(source);
        // Safe mode counts the switch as on while the session starts again (#1971): the old session
        // is let go before the new one is prepared and placed.
        let _start = self.budget_realtime_start(source);
        {
            let mut toggle = self.realtime().toggle();
            toggle.starting += 1;
            toggle.restarting[i] = true;
        }
        let expected = {
            let mut state = self.realtime().state();
            if state.closed || !Self::realtime_active(&state, source) {
                None
            } else {
                self.invalidate_locked(&mut state, source);
                Some(state.generation[i])
            }
        };
        let refused = expected.and_then(|expected| {
            let starter = if self.realtime_toggles() { Starter::Switch } else { Starter::Page };
            let result = match self.prepare_realtime(source, expected, starter, [false; 2]) {
                Ok(None) => None,
                Ok(Some(options)) => self.start_realtime_session(source, expected, options, microphone).err().map(Refusal::from),
                Err(refusal) => Some(refusal),
            };
            self.finish_server_wait(source, expected);
            result
        });
        // The outcome is told as the mark is lifted, under the same lock. The session this one
        // replaced ends on a thread of its own at about the same time, and a start that fails at
        // once, on a device that is gone, is as quick: told first, that end would turn the
        // switch off without the reason, and this one would find nothing left to tell.
        // A start that went stale did not fail: a stop, a settings change or another start moved
        // the generation on, and the switch shows what that asked for, with no reason (★1 (a) of
        // PR #1702).
        let reason = refused.map(|refusal| refusal.code).filter(|code| code != UiErrorCode::RealtimeStaleStart.as_str());
        let toggles = self.realtime_toggles();
        {
            let mut toggle = self.realtime().toggle();
            toggle.starting -= 1;
            toggle.restarting[i] = false;
            self.tell_realtime_toggle(&mut toggle, toggles, source, reason);
        }
        self.release_asr_server();
    }

    /// `startRealtimeASR`. The model list is asked for before the session is placed (decision
    /// 81): a server that does not answer it, or does not list the saved model or its language,
    /// is answered here (409), where Python's session started and then failed with it.
    fn start_realtime(self: &Arc<Self>, start: Option<RealtimeStart>) -> Reply {
        let Some(RealtimeStart { source, generation }) = start else { return refused(400, UiErrorCode::RealtimeStartInvalid.as_str()) };
        // A Talk AI conversation holds the microphone alone (#1344); nothing waits for it here.
        let Ok(microphone) = self.microphone.recognition(source) else {
            return Reply::conflict(super::microphone::IN_USE.as_str());
        };
        let RealtimeGeneration::At(expected) = generation else {
            return refused(400, UiErrorCode::RealtimeStartInvalid.as_str());
        };
        // Safe mode counts the session as its switch on from here, as the switch's own start does
        // (#1971): the start asks the server for its models, and lets an ended session go, before
        // it places its own.
        let _start = self.budget_realtime_start(source);
        // Where the main switch shows this session, it starts Mic input as an ON does (#1999). A
        // loss of mute sync after this read stops the session, and Settings' resume stays declined.
        let losses = self.transcription().mute_sync_losses();
        let started = self
            .prepare_realtime(source, expected, Starter::Page, [false; 2])
            .map_err(|refusal| refusal.code)
            .and_then(|options| options.ok_or_else(|| UiErrorCode::RealtimeStaleStart.to_string()))
            .and_then(|options| self.start_realtime_session(source, expected, options, &microphone));
        let result = match started {
            Ok(()) => {
                if self.realtime_toggles() {
                    self.transcription().mic_started(source, losses);
                }
                ok(self.realtime_state())
            }
            // Talk AI took the microphone during the start: answered as a start that came while
            // it held it, whatever ended the start first.
            Err(_) if !microphone.current() => Reply::conflict(super::microphone::IN_USE.as_str()),
            Err(code) => refused(start_status(&code), &code),
        };
        self.publish_realtime_toggle(source, None);
        result
    }

    /// Check the model before touching the recorder and keep it stable through owner
    /// placement. A superseded start owns no results yet. The recorder's accepted
    /// transcripts keep their publication guards, including translations in flight.
    fn begin_realtime_handoff(&self, source: Source, generation: u64, bundled: Option<&AsrSelection>) -> Result<Option<MutexGuard<'_, ()>>, String> {
        let registration = bundled.map(|_| self.speech_servers().settings_guard());
        let changed = bundled.is_some_and(|choice| self.asr_selection(source) != *choice);
        let i = index(source);
        let mut state = self.realtime().state();
        if state.closed || !state.requested[i] || state.generation[i] != generation {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        if changed {
            advance(&mut state, i);
            state.requested[i] = false;
            state.server_runs[i] = None;
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        drop(state);
        // The recorder stops: realtime takes the source.
        let (transcript_key, energy_key) = flags(source);
        let _ = self.config().write_json(transcript_key, json!(false));
        let _ = self.config().write_json(energy_key, json!(false));
        self.run(200, &format!("/set/disable/check_{}_threshold", source.as_str()), json!(false));
        if !self.transcription().stop_legacy(source) {
            return Err(UiErrorCode::RealtimeLegacyStopFailed.as_str().into());
        }
        if !self.realtime_toggles() {
            self.run(200, &format!("/set/disable/transcription_{}", direction(source)), json!(false));
        }

        Ok(registration)
    }

    /// `_startRealtime` with the options [`Self::prepare_realtime`] checked: `Err` is the code
    /// of the 409 (or 400) answer. `microphone` is the start's word that Talk AI did not hold
    /// the microphone: read again where the session is placed ([`super::microphone`]).
    fn start_realtime_session(self: &Arc<Self>, source: Source, expected: u64, prepared: Prepared, microphone: &Ticket<'_>) -> Result<(), String> {
        let i = index(source);
        let Prepared { starter, resume, options: prepared, bundled } = prepared;
        let lifecycle = self.audio_devices().lock_source(source);
        let precheck = |state: &State| -> Result<(), String> {
            if state.closed || expected != state.generation[i] || resume.as_ref().is_some_and(|r| !r.guard.current(self)) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if state.requested[i] && state.owners[i].as_ref().is_none_or(|o| !matches!(o.session.state(), "closed" | "failed")) {
                return Err(UiErrorCode::RealtimeAlreadyStarted.as_str().into());
            }
            Ok(())
        };
        // The device is looked up outside the state's lock (the lists ask the system), from the
        // settings read here; settings changed meanwhile make the start stale.
        let settings = {
            let state = self.realtime().state();
            precheck(&state)?;
            input(&state.settings, source).clone()
        };
        let platform = (self.services().transcription.capture)(self.config().environment());
        let looked_up = self.capture_endpoint(&settings, source, platform.as_ref())?;
        if bundled.as_ref().is_some_and(|choice| self.asr_selection(source) != *choice) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        let (generation, options, endpoint, detect, language, external) = {
            let mut state = self.realtime().state();
            precheck(&state)?;
            if *input(&state.settings, source) != settings {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            let endpoint = looked_up;
            if resume.as_ref().is_some_and(|r| r.endpoint != endpoint.name || r.bundled != bundled) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            if self.carries_own_voice(&endpoint.name) {
                return Err(UiErrorCode::RealtimeEndpointFeedback.as_str().into());
            }
            let mut options = prepared;
            let mut server_run = None;
            if let Some(choice) = &bundled {
                let profile = choice.profile;
                let hub = self.speech_servers().hub();
                let run = hub.current_run(profile);
                options.base_url = hub.binding(profile).map_err(|_| UiErrorCode::SpeechServerNotReady.to_string())?;
                if run.is_none() || hub.current_run(profile) != run {
                    return Err(UiErrorCode::SpeechServerNotReady.as_str().into());
                }
                server_run = run.map(|run| (profile, run));
            }
            if speechcpp::local_url(&options.base_url).is_none() {
                return Err(UiErrorCode::RealtimeBaseUrlInvalid.as_str().into());
            }
            let external = state.external(self.config().environment(), source)?;
            if external && (!self.services().transcription.caption_plan || resume.is_some()
                || options.base_url != state.settings.base_url || options.model.id != state.settings.model) {
                return Err(permission::REQUIRED.into());
            }
            let detect = options.language == "auto";
            let language = if detect {
                self.realtime_fallback_language(source)
            } else {
                Some(Self::realtime_language(&options.language).ok_or(UiErrorCode::RealtimeTranslationLanguageUnsupported.as_str())?)
            };
            if source == Source::Mic {
                // A terminal owner's clean-up may run after this ownership advance: its speech
                // goes before it turns stale.
                self.cancel_mic_voice();
            }
            let waiting = state.awaiting[i].is_some_and(|(run, _)| run == expected);
            let generation = if resume.is_some() { next_generation(&mut state, i) } else { advance(&mut state, i) };
            if waiting {
                state.awaiting[i] = Some((generation, None));
            }
            state.requested[i] = true;
            state.server_runs[i] = server_run.map(|(profile, run)| (generation, profile, run));
            state.errors[i] = None;
            (generation, options, endpoint, detect, language, external)
        };
        let fail_start = |code: &str| -> String {
            let mut state = self.realtime().state();
            if state.generation[i] == generation {
                self.transcription().revoke(source);
                let returning = state.talk_owner;
                self.invalidate_locked(&mut state, source);
                // A failed return still owes its caller an error unless OFF wins.
                if resume.is_some() {
                    state.talk_owner = returning;
                }
                state.errors[i] = Some(code.to_string());
            }
            code.to_string()
        };
        if !self.drain_realtime(source) {
            return Err(fail_start(UiErrorCode::RealtimePreviousOwnerBusy.as_str()));
        }
        // Read once, at the start and outside the state's lock: the list names the device the way
        // the settings show it.
        let device = platform.endpoints(source).ok()
            .and_then(|listed| listed.into_iter().find(|(listed, _)| listed.name == endpoint.name).map(|(_, label)| label))
            .unwrap_or_else(|| endpoint.name.clone());
        let registration = match self.begin_realtime_handoff(source, generation, bundled.as_ref()) {
            Ok(guard) => guard,
            Err(code) if code == UiErrorCode::RealtimeStaleStart.as_str() => return Err(code),
            Err(code) => return Err(fail_start(&code)),
        };
        let mut state = self.realtime().state();
        if state.closed || state.generation[i] != generation {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        // Under the lock Talk AI's stop takes after its claim: a claim since the start began is
        // seen here, and a later one stops the session placed now.
        if resume.as_ref().is_some_and(|r| !r.guard.current(self)) {
            drop(state);
            return Err(fail_start(UiErrorCode::RealtimeStaleStart.as_str()));
        }
        if !microphone.current() {
            drop(state);
            return Err(fail_start(super::microphone::IN_USE.as_str()));
        }
        let recorded = endpoint.name.clone();
        let hint = given_hint(&options);
        let boundary = if source == Source::Mic { self.transcription().mic_boundary.clone() } else { Arc::default() };
        let weak = Arc::downgrade(self);
        let replaced = move |old: &str| {
            let Some(core) = weak.upgrade() else { return };
            let namespace = old.to_owned();
            let overlay = weak.clone();
            core.draw_after_captions(Box::new(move || {
                if let Some(core) = overlay.upgrade() {
                    core.discard_overlay_captions(source.as_str(), &namespace);
                }
            }));
            // The UI rejects captions from a different namespace in the same generation.
            // Announce the replacement before reading any events from that connection.
            core.run(200, "/get/data/realtime_asr_state", core.realtime_state());
        };
        let session = Session::with_boundary(source, options, endpoint, platform, boundary, replaced);
        let session = if external {
            session.with_caption_child(self.services().transcription.caption_worker)
        } else if let Some(returning) = &resume {
            let core = Arc::downgrade(self);
            let guard = returning.guard;
            session.with_start_guard(move || core.upgrade().is_some_and(|core| core.check_mic_return(generation, guard)))
        } else {
            session
        };
        let plan = (source == Source::Mic && self.services().transcription.caption_plan).then(caption_plan::Shared::default);
        let delivery = self.realtime_delivery(source, generation, &session, detect, language, hint, plan.clone());
        let id = self.realtime().owners.fetch_add(1, Ordering::SeqCst);
        state.owners[i] = Some(Owner { starter, bundled, plan: plan.clone(), id, session: session.clone(), delivery: delivery.clone(), device, endpoint: recorded });
        state.awaiting[i] = None;
        drop(state);
        drop(registration);
        drop(lifecycle);
        let started = match plan {
            Some(plan) => plan.lock().unwrap_or_else(|e| e.into_inner()).launch(&session, &delivery, resume.as_ref().is_none_or(|r| r.captions)),
            None => session.start().is_ok() && delivery.start().is_ok(),
        };
        // A mute sync loss or mic change can race launch. The worker checks again
        // around the asynchronous device open, before sending any audio.
        if resume.as_ref().is_some_and(|r| !self.check_mic_return(generation, r.guard)) {
            return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
        }
        if !started {
            // A stop that came once the lock was let go stopped both first, and they refuse to
            // start (RR-05, #1999): the start went stale, and the owner, which runs nothing,
            // ends at once at the next drain.
            if !self.realtime_start_current(source, generation) {
                return Err(UiErrorCode::RealtimeStaleStart.as_str().into());
            }
            return Err(fail_start(Code::RealtimeStartFailed.as_str()));
        }
        Ok(())
    }

    /// The delivery of a session: captions to the UI and the VR large log, finals through the
    /// message pipeline (`publish`, `process`, `admit`, `clear_overlay`, `error` of
    /// `_startRealtime`).
    #[allow(clippy::too_many_arguments)]
    fn realtime_delivery(
        self: &Arc<Self>,
        source: Source,
        generation: u64,
        session: &Session,
        detect: bool,
        language: Option<String>,
        hint: String,
        plan: Option<caption_plan::Shared>,
    ) -> Delivery {
        let weak = Arc::downgrade(self);
        let current = {
            let weak = weak.clone();
            Arc::new(move || {
                weak.upgrade().is_some_and(|core| {
                    let state = core.realtime().state();
                    !state.closed && state.requested[index(source)] && state.generation[index(source)] == generation
                })
            })
        };
        let admit = {
            let plan = plan.clone();
            let (weak, current, session) = (weak.clone(), current.clone(), session.clone());
            Arc::new(move |update: &Update| -> Admission {
                let core = weak.upgrade();
                let admitted: Arc<dyn Fn() -> bool + Send + Sync> = match &core {
                    Some(core) => {
                        let guard = core.transcription().publication_guard(source);
                        let held = Arc::downgrade(core);
                        let connection = session.clone();
                        let namespace = update.namespace.clone();
                        Arc::new(move || guard() && connection.is_current(&namespace) && !(source == Source::Mic && held.upgrade().is_some_and(|c| c.mic_held_back())))
                    }
                    None => Arc::new(|| false),
                };
                let spoken = if detect && !update.language.is_empty() {
                    Self::realtime_language(&update.language).or_else(|| language.clone())
                } else {
                    language.clone()
                };
                // The settings as the update arrived (`MessageSnapshot.capture` in `admit`), and
                // a final's place in the chatbox order: its caption rows, its translation and its
                // outputs all use them, whatever changes while it waits (decision 80).
                let arrival = core.as_ref().map(|core| {
                    let mut arrival = core.admit_message(spec(source), spoken.as_deref(), update.is_final && !session.uses_caption_child());
                    arrival.interval = update.interval;
                    arrival
                });
                // Both sinks must belong to the same admission. Take the lock only once.
                let (caption, ticket) = plan.as_ref().map_or((None, None), |p| {
                    let runtime = p.lock().unwrap_or_else(|e| e.into_inner());
                    (Some(runtime.ticket(caption_plan::Node::Captions)), Some(runtime.ticket(caption_plan::Node::FinalText)))
                });
                let publish = {
                    let (weak, current, admitted, session, arrival) =
                        (weak.clone(), current.clone(), admitted.clone(), session.clone(), arrival.clone());
                    Arc::new(move |payload: Value| -> bool {
                        let (Some(core), Some(arrival)) = (weak.upgrade(), arrival.as_ref()) else { return false };
                        core.publish_caption(source, generation, payload, current.clone(), admitted.clone(), &session, &arrival.snapshot, caption.clone())
                    })
                };
                if session.uses_caption_child() {
                    // Caption-only admission never holds a line in Quick Chat or reserves
                    // an output, and the delivery worker skips the final queue.
                    return Admission { publish, process: Arc::new(|_, _, _| Ok(None)), admitted, quiet: false, held: false };
                }
                // The voice settings when the final arrived (`snapshot_voice`): its speech is
                // refused if they change before the translation is done.
                let voice_snapshot = if source == Source::Mic { core.as_ref().and_then(|core| core.mic_voice_snapshot()) } else { None };
                // A microphone's final whose sound did not last 0.3 s as loud as the microphone
                // threshold is noise, as the energy listener drops such a phrase (#1516): it is
                // shown and not sent. A final the server did not place has no levels to tell.
                let quiet = source == Source::Mic
                    && update.is_final
                    && !update.levels.is_empty()
                    && core.as_ref().is_some_and(|core| {
                        let threshold = u32::try_from(core.config().read(keys::MIC_THRESHOLD)).unwrap_or(0);
                        astarot_transcription::realtime::session::sound_ms(&update.levels, threshold) < QUIET_SOUND_MS
                    });
                // While the user checks each line before it is sent (#1622), a microphone's final
                // waits in the message box, from which it is sent as typed text: it is shown and
                // not processed. Noise is not held, nor a line the word filter takes, which is
                // filtered as before. Both are decided here, once, as the recorder's line is: the
                // pipeline reads the filter again, and a line it no longer took would go out
                // unchecked.
                let check = if source == Source::Mic && update.is_final && !quiet {
                    core.as_ref().and_then(|core| core.mic_line_check(&update.text))
                } else {
                    None
                };
                let held = check == Some(MicLineCheck::Held);
                let filtered = check == Some(MicLineCheck::Filtered);
                // A listening final's sound, for proxy conversation (#1561): how long it lasted as
                // loud as the listening threshold, counted as a microphone final's is (#1516). The
                // proxy does not take one with too little voice; the captions are not judged by it.
                let voiced_ms = if source == Source::Speaker && update.is_final && !update.levels.is_empty() {
                    core.as_ref().map(|core| {
                        let threshold = u32::try_from(core.config().read(keys::SPEAKER_THRESHOLD)).unwrap_or(0);
                        u64::from(astarot_transcription::realtime::session::sound_ms(&update.levels, threshold))
                    })
                } else {
                    None
                };
                // And the vocabulary hint the session gave its model, which the proxy screens the
                // final against (#1508, #1561).
                let hint = if source == Source::Speaker && update.is_final { hint.clone() } else { String::new() };
                let process = {
                    let (weak, current, admitted) = (weak.clone(), current.clone(), admitted.clone());
                    let voice_snapshot = std::sync::Mutex::new(voice_snapshot);
                    Arc::new(move |update: &Update, valid: astarot_transcription::realtime::delivery::Current, output: astarot_transcription::realtime::delivery::Output| -> Result<Option<Value>, ()> {
                        let (Some(core), Some(arrival)) = (weak.upgrade(), arrival.clone()) else { return Ok(None) };
                        if ticket.as_ref().is_some_and(|t| t.strong_count() == 0) || !(current() && valid() && admitted()) {
                            return Ok(None);
                        }
                        if filtered {
                            core.word_filter_took(&update.text);
                            return Ok(None);
                        }
                        let (current, admitted) = (current.clone(), admitted.clone());
                        let ticket = ticket.clone();
                        let guard: super::messages::Guard = Arc::new(move || {
                            ticket.as_ref().is_none_or(|t| t.strong_count() != 0) && current() && admitted()
                        });
                        let id = format!("{}:{}", update.namespace, update.item_id);
                        let arrived = speech_update(update);
                        let received_ns = arrived.received_ns;
                        let mic_voice = voice_snapshot.lock().unwrap().take().map(|snapshot| super::messages::MicVoice { snapshot, update: arrived });
                        let voices = super::messages::Voices { session: update.namespace.clone(), speakers: update.speakers.clone(), voiced_ms, hint: hint.clone() };
                        let delivery = super::messages::RealtimeOutput { send: &*output, valid };
                        Ok(core.process_realtime(spec(source), &update.text, id, guard, arrival, mic_voice, received_ns, voices, delivery))
                    })
                };
                Admission { publish, process, admitted, quiet, held }
            })
        };
        let on_error = {
            let weak = weak.clone();
            Arc::new(move |code: Code| {
                if let Some(core) = weak.upgrade() {
                    let mut state = core.realtime().state();
                    if state.generation[index(source)] == generation {
                        state.errors[index(source)] = Some(code.to_string());
                    }
                }
            })
        };
        let on_stopped = {
            let plan = plan.clone();
            let (weak, session) = (weak.clone(), session.clone());
            Box::new(move || {
                let Some(core) = weak.upgrade() else { return };
                if let Some(namespace) = session.namespace() {
                    core.discard_overlay_captions(source.as_str(), &namespace);
                }
                if let Some(plan) = plan {
                    plan.lock().unwrap_or_else(|e| e.into_inner()).ended();
                }
                core.realtime_ended(source, generation);
            })
        };
        let delivery = Delivery::new(session.clone(), admit, on_error, on_stopped);
        let Some(plan) = plan else { return delivery };
        delivery.with_hidden_held(move |update| {
            let Some(core) = weak.upgrade() else { return };
            let ticket = plan.lock().unwrap_or_else(|e| e.into_inner()).ticket(caption_plan::Node::FinalText);
            if current() && ticket.strong_count() > 0 {
                // Without a caption row there is no outcome to attach. Use the
                // same message-box notification as a held recorder line.
                let id = format!("{}:{}", update.namespace, update.item_id);
                core.notify("transcription_mic", super::messages::held_line(&update.text, Some(&id)));
            }
        })
    }

    fn caption_allowed(&self, source: Source, state: &str, snapshot: &Snapshot) -> bool {
        state != "partial" || (snapshot.partial_log_epoch == Some(self.partial_log_epoch())
            && self.output_route(spec(source).caption_route()).on)
    }

    /// `publish` of `_startRealtime`: a caption row to the UI and the VR large log, drawn with
    /// the settings its update arrived with. The picture is queued for the caption worker (#861),
    /// so that this loop goes on reading the recognition's updates, and the row goes after it.
    #[allow(clippy::too_many_arguments)]
    fn publish_caption(
        self: &Arc<Self>,
        source: Source,
        generation: u64,
        payload: Value,
        current: Arc<dyn Fn() -> bool + Send + Sync>,
        admitted: Arc<dyn Fn() -> bool + Send + Sync>,
        session: &Session,
        snapshot: &Snapshot,
        caption: Option<std::sync::Weak<()>>,
    ) -> bool {
        let mut shown_payload = payload.clone();
        shown_payload["generation"] = json!(generation);
        if payload["state"] == "outcome" {
            // Settling a shown row outlives mute, stop and expiry.
            self.run(200, "/run/realtime_caption", shown_payload);
            return true;
        }
        let epoch = snapshot.delivery_epoch;
        let valid = || epoch == self.delivery_epoch() && caption.as_ref().is_none_or(|ticket| ticket.strong_count() > 0) && current() && admitted();
        if !valid() {
            return false;
        }
        if source == Source::Mic && !session.uses_caption_child() && payload["state"] == "partial" {
            self.proxy_user_spoke();
        }
        // Switching the route off clears pending partials separately (#1077). Skipping a
        // final here must leave its translation eligible if the route comes back on.
        let route = spec(source).caption_route();
        let state = payload["state"].as_str().unwrap_or("").to_string();
        // Cleanup cannot remove partials received after it was queued. Keep
        // those updates on the desktop only while the subtitle route is off.
        if self.config().read(keys::OVERLAY_LARGE_LOG) && self.caption_allowed(source, &state, snapshot) {
            let namespace = payload["namespace"].as_str().unwrap_or("").to_string();
            let item = payload["item_id"].as_str().unwrap_or("").to_string();
            let expires = payload["expires_ns"].as_u64().unwrap_or(0);
            let revision = payload["revision"].as_u64().unwrap_or(0);
            let snapshot = snapshot.clone();
            let partial_of = (state == "partial").then(|| (source.as_str().to_string(), namespace.clone(), item.clone()));
            let (weak, session) = (Arc::downgrade(self), session.clone());
            let (current, admitted) = (current.clone(), admitted.clone());
            let caption = caption.clone();
            self.queue_overlay_caption(super::overlay::CaptionJob {
                partial_of,
                draw: Box::new(move || {
                    let Some(core) = weak.upgrade() else { return };
                    let state = state.as_str();
                    let live = core.output_route(route);
                    // Check the plan ticket before drawing a queued partial.
                    if state == "partial" && caption.as_ref().is_some_and(|ticket| ticket.strong_count() == 0) {
                        return;
                    }
                    if state != "discarded" && !live.on {
                        return;
                    }
                    let still = || {
                        core.config().read(keys::OVERLAY_LARGE_LOG)
                            && (state == "discarded" || (epoch == core.delivery_epoch()
                                && (state != "partial" || snapshot.partial_log_epoch == Some(core.partial_log_epoch()))
                                && core.output_route(route).on
                                && current() && admitted() && session.is_current(&namespace)
                                && astarot_transcription::realtime::delivery::monotonic_ns(Instant::now()) < expires))
                    };
                    let message = caption_message(source, &payload, &snapshot, live.translate);
                    let shown = core.show_overlay_caption(source.as_str(), &namespace, &item, state, revision, &message, &still);
                    // A failed caption is told like a failed output of a message (`_runMessageSink`
                    // "overlay_large"); the caption still reaches the UI and the final goes on.
                    if shown.is_err() {
                        let id = format!("{namespace}:{item}");
                        core.output_failed("overlay_large", spec(source), Some(&id), &still, &mut Vec::new());
                    }
                }),
            });
        }
        if !valid() {
            return false;
        }
        self.run(200, "/run/realtime_caption", shown_payload);
        true
    }

    /// The end of a bundled ASR server (`_speechServerEnded` for "asr", and for Listening's own,
    /// #1242): sessions that used that run stop; a crash is told on the switch.
    pub(crate) fn asr_server_ended(self: &Arc<Self>, profile: Profile, run: Option<u64>, stopped: bool) {
        if stopped {
            self.refuse_resume_after_asr_stop(profile);
        }
        let Some(run) = run else { return };
        let affected: Vec<Source> = {
            let mut state = self.realtime().state();
            let mut affected = Vec::new();
            for source in [Source::Mic, Source::Speaker] {
                let i = index(source);
                if state.requested[i] && state.server_runs[i] == Some((state.generation[i], profile, run)) {
                    affected.push(source);
                    self.invalidate_locked(&mut state, source);
                }
            }
            affected
        };
        if affected.is_empty() {
            return;
        }
        let row = self.speech_servers().state()[profile.name()].clone();
        let reason = (row["state"] == "failed")
            .then(|| row["error_code"].as_str().unwrap_or(UiErrorCode::SpeechServerStartFailed.as_str()).to_string());
        for source in affected {
            self.publish_realtime_toggle(source, reason.clone());
        }
    }
}

/// `_realtimeNotReady`: `details.reason` names the missing piece.
fn not_ready(source: Source, reason: &str) -> ErrorReply {
    let code = if source == Source::Mic { UiErrorCode::TranscriptionSendNotReady } else { UiErrorCode::TranscriptionReceiveNotReady };
    ErrorReply::new(code, json!(false)).details(json!({ "reason": reason }))
}

/// Why a start was refused: the code, and, when the model does not take the chosen language,
/// the languages it does take (#1225), so that the switch's answer can offer them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    code: String,
    languages: Option<Vec<String>>,
}

impl From<String> for Refusal {
    fn from(code: String) -> Self {
        Self { code, languages: None }
    }
}

impl From<&str> for Refusal {
    fn from(code: &str) -> Self {
        code.to_string().into()
    }
}

impl Refusal {
    /// The switch's answer: `details.reason`, and `details.languages` when known.
    fn not_ready(&self, source: Source) -> ErrorReply {
        let reply = not_ready(source, &self.code);
        match &self.languages {
            Some(languages) => reply.details(json!({ "reason": self.code, "languages": languages })),
            None => reply,
        }
    }
}

/// The status of a refused start: its row's for a refusal of the core's table (400 for a start the
/// settings do not allow, as `_startRealtime` answered a `ValueError` of the settings), 409 for any
/// other code, such as a server's, the session's or the capture's.
fn start_status(code: &str) -> u16 {
    match UiErrorCode::from_wire(code) {
        Some(known) if known.metadata().family == Family::Refusal => crate::errors::refusal_status(code),
        _ => 409,
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    if b.core.services().transcription.caption_plan {
        let core = Arc::clone(b.core);
        b.routes.on_success("/set/enable/transcription_send", Arc::new(move |data, result, send| {
            // Settings can start or lose its session between a resume's handler
            // and its reply (RO-27). Serialize the reply with the switch notices.
            if data.get("reason").and_then(Value::as_str) == Some("settings_resume") && core.realtime_toggles() {
                let toggle = core.realtime().toggle();
                send(&json!(toggle.shown[index(Source::Mic)]));
            } else {
                send(result);
            }
        }));
    }
    // A session that follows the Device page starts again on its new choice (#1510).
    let following = Arc::downgrade(b.core);
    b.core.audio_devices().on_choice(Arc::new(move |source| {
        if let Some(core) = following.upgrade() {
            core.device_choice_changed(source);
        }
    }));
    let weak = Arc::downgrade(b.core);
    b.core.speech_servers().on_end(Arc::new(move |ended| {
        if ended.profile.recognizes()
            && let Some(core) = weak.upgrade()
        {
            core.asr_server_ended(ended.profile, ended.run, ended.stopped);
        }
    }));
    b.with("/get/data/realtime_asr_settings", OPEN, |core, _| core.get_realtime_settings());
    b.command("/set/data/realtime_asr_settings", OPEN, |core, settings| core.set_realtime_settings(settings));
    b.command("/get/data/realtime_asr_endpoints", OPEN, |core, source| core.realtime_endpoints(source));
    b.command("/get/data/realtime_asr_models", OPEN, |core, source| core.realtime_models(source));
    // The built-in VRChat terms as the app ships them (#792): the settings page lists them to be
    // changed or taken out. They are no secret, but the name holds "vocabulary" and is masked in
    // the log like the rest of the dictionary.
    b.with("/get/data/builtin_vocabulary", OPEN, |_, _| ok(json!({ "terms": speechcpp::vrchat_terms() })));
    b.with("/get/data/realtime_asr_state", OPEN, |core, _| ok(core.realtime_state()));
    b.command("/run/start_realtime_asr", OPEN, |core, start| core.start_realtime(start));
    // Answered as it arrives (`IMMEDIATE_ENDPOINTS`).
    b.command("/run/stop_realtime_asr", OPEN, |core, source| core.stop_realtime(source));
}

/// The VR large log's view of a caption (`publishRealtimeCaptionOverlay`): the original's
/// language, the names of the translations and "only the translations" come from the snapshot
/// the caption's update arrived with, not from the settings when it is drawn (decision 80).
/// The destinations are the targets for the microphone and the own languages for the speaker.
fn caption_message(source: Source, payload: &Value, snapshot: &Snapshot, translate: bool) -> super::overlay::OverlayMessage {
    // The other party's subtitles without their route's translation show the original alone (#1077).
    let translated = !snapshot.translation_enabled || translate;
    let rows = if translated { payload["translations"].as_array().cloned().unwrap_or_default() } else { Vec::new() };
    let original = payload.get("original").cloned().unwrap_or_else(|| json!({ "message": payload["text"], "transliteration": [] }));
    let redraw_until = (payload["state"] == "partial").then(|| {
        // Preserve the original deadline, including time spent in the queue.
        let now = Instant::now();
        let elapsed = astarot_transcription::realtime::delivery::monotonic_ns(now);
        let expires = payload["expires_ns"].as_u64().unwrap_or(0);
        now + Duration::from_nanos(expires.saturating_sub(elapsed))
    });
    super::overlay::OverlayMessage {
        redraw_until,
        received: source == Source::Speaker,
        small_log: false,
        message: original["message"].as_str().unwrap_or("").to_string(),
        source_language: snapshot.source_language.clone(),
        translations: rows.iter().map(|row| row["message"].as_str().unwrap_or("").to_string()).collect(),
        target_languages: snapshot.target_languages(),
        transliteration_message: original["transliteration"].clone(),
        transliteration_translation: Value::Array(rows.iter().map(|row| row["transliteration"].clone()).collect()),
        // The labels of a final and of its translation (#447); a partial has none.
        speakers: payload["speakers"]
            .as_array()
            .map(|labels| labels.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
        session: payload["namespace"].as_str().map(str::to_string),
        only_translated: snapshot.overlay_only_translated && translated,
    }
}

/// A realtime final as speech sees it (`TranscriptUpdate`), on speech's clock.
fn speech_update(update: &Update) -> astarot_tts::message_hook::TranscriptUpdate {
    let now = astarot_tts::clock::monotonic_ns();
    let age = update.received.map_or(0, |at| i64::try_from(at.elapsed().as_nanos()).unwrap_or(i64::MAX));
    astarot_tts::message_hook::TranscriptUpdate {
        source: update.source.to_string(),
        is_final: update.is_final,
        state: update.state.to_string(),
        namespace: update.namespace.clone(),
        item_id: update.item_id.clone(),
        text: update.text.clone(),
        revision: i64::try_from(update.revision).unwrap_or(i64::MAX),
        received_ns: now.saturating_sub(age),
    }
}

/// The vocabulary hint a session gives its model, which proxy conversation screens the session's
/// listening finals against (#1508, #1561): the prompt it sends (`speechcpp::prompt_text`), or
/// every keyword it sends by its written form, as the prompt's 300 characters do not cap them, and
/// nothing when the model takes neither.
fn given_hint(options: &Options) -> String {
    let request = speechcpp::request_options(&options.model.options, &options.vocabulary);
    if let Some(prompt) = request.get("prompt").and_then(Value::as_str) {
        prompt.to_owned()
    } else if request.contains_key("keywords") {
        options.vocabulary.iter().map(|term| speechcpp::written_form(term)).collect::<Vec<_>>().join("、")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_on_cannot_allow_settings_to_resume_the_mic_after_a_permission_change() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        let mic = Source::Mic;
        let i = index(mic);
        let queued = TranscriptionOn {
            settings_resume: false,
            generation: RealtimeGeneration::At(core.realtime().state().generation[i]),
            mute_sync_losses: None,
        };
        assert!(core.set_caption_permission(&core.caption_permission(), false));
        let current = RealtimeGeneration::At(core.realtime().state().generation[i]);
        assert_eq!(core.set_enable_transcription(mic, queued), Reply::error(not_ready(mic, UiErrorCode::RealtimeStaleStart.as_str())));
        assert!(core.realtime().state().manual_mic_start);
        let resume = TranscriptionOn { settings_resume: true, generation: current, ..queued };
        assert_eq!(core.set_enable_transcription(mic, resume), ok(json!(false)));
        assert!(core.realtime().state().manual_mic_start);
        assert!(!core.realtime().state().requested[i]);
    }

    #[test]
    fn a_late_settings_resume_cannot_reverse_the_pages_newer_notice() {
        for planned in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let services = super::super::Services::default().with(|s| s.transcription.caption_plan = planned);
            let core = super::super::test_support::core(dir.path(), services);
            let routes = super::super::routes(&core);
            core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
            let resume = TranscriptionOn { settings_resume: true, generation: RealtimeGeneration::Unstamped, mute_sync_losses: Some(1) };
            for running in [true, false] {
                let stale = core.set_enable_transcription(Source::Mic, resume);
                assert_eq!(stale.result, json!(!running));
                // Pause the worker between the handler and the answer. The page
                // starts (then fails) on its own key and publishes first.
                core.realtime().state().requested[0] = running;
                core.publish_realtime_toggle(Source::Mic, None);
                let replies = std::cell::RefCell::new(Vec::new());
                routes.publish(Some("/set/enable/transcription_send"), stale.status,
                    &json!({"reason":"settings_resume"}), &stale.result,
                    |value| replies.borrow_mut().push(value.clone()));
                assert_eq!(replies.into_inner(), [json!(if planned { running } else { !running })]);
                assert_eq!(core.realtime().state().requested[0], running);
            }
        }
    }

    // #1999: a start on Settings' page turns its session on (`requested`) before it counts as Mic
    // input's start (`mic_started`), so Settings' resume that comes between, on its own lock key,
    // is declined with the count from before. It answered `false`, and the window then showed
    // Mic input off while its session ran: the page's start told the switch nothing more, as it
    // had shown on already. Nothing outside stops the page's start there, so the test sets the
    // state it leaves, and sends the resume with the count of a loss since Mic input last started.
    // The answer is what the switch shows, read under the lock that tells it: read apart, the
    // page's start could turn its session on in between and fail later, and the switch, which
    // still showed off, heard nothing of it. A restart on the Device page's choice keeps the
    // switch on until its new session has started or failed, and tells the outcome itself.
    #[test]
    fn a_declined_resume_answers_what_the_switch_shows() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        assert!(core.realtime_toggles());
        let resume = TranscriptionOn { settings_resume: true, generation: RealtimeGeneration::Unstamped, mute_sync_losses: Some(1) };
        let generation = core.realtime().state().generation[0];

        // No session runs: the resume starts nothing and answers off.
        assert_eq!(core.set_enable_transcription(Source::Mic, resume).result, json!(false));
        assert_eq!(core.realtime().state().generation[0], generation, "the resume started a session");

        // The page's session runs: the resume still starts nothing, and answers on.
        core.realtime().state().requested[0] = true;
        assert_eq!(core.set_enable_transcription(Source::Mic, resume).result, json!(true), "the switch said off while the session ran");
        assert_eq!(core.realtime().state().generation[0], generation, "the resume started a session");

        // A restart has stopped the old session and not placed the new one yet: the switch stays
        // on, and so does the answer.
        core.realtime().state().requested[0] = false;
        core.realtime().toggle().restarting[0] = true;
        assert_eq!(core.set_enable_transcription(Source::Mic, resume).result, json!(true), "the answer said off while the switch showed on");
        assert!(core.realtime().toggle().shown[0]);
        core.realtime().toggle().restarting[0] = false;
    }

    // #1971: a realtime session's start turns the recorder's switch setting off while the session
    // runs, and the switch shows on: the memories count the session as the switch on.
    #[test]
    fn a_realtime_session_counts_as_its_switch_on() {
        let dir = tempfile::tempdir().unwrap();
        let machine = super::super::resource_budget::Machine { gpu: Some(8 << 30), ram: Some(32 << 30) };
        let core = super::super::test_support::core_on(dir.path(), machine);
        let on = || super::super::test_support::resource_outlook(&core).on;
        assert_eq!(on()[1..3], [false, false]);
        core.realtime().state().requested[0] = true;
        assert_eq!(on()[1..3], [true, false], "Mic input's session");
        core.realtime().state().requested = [false, true];
        assert_eq!(on()[1..3], [false, true], "Listening's session");
        core.realtime().state().requested[1] = false;
        // A session that has ended, failed or is stopping is not counted: the switch shows off,
        // though the session is still asked for until its source is stopped.
        let session = place_session(&core, Source::Mic);
        assert_eq!(on()[1], true, "a session placed and starting");
        assert!(session.close(std::time::Duration::from_secs(3)));
        assert!(core.realtime().state().requested[0]);
        assert_eq!(on()[1], false, "a session that has ended");
        assert!(!core.realtime_listening(Source::Mic));
        assert!(!core.realtime_requested(Source::Mic));
        assert!(!core.realtime_uses_bundled_server());
        core.stop_realtime(Some(RealtimeSource(Source::Mic)));
    }

    // #1971: Settings' start and the restart on a device change ask for the devices and the
    // server's models, and let the previous session go, before they place their own session: the
    // memories count the session as its switch on meanwhile, as the switch's own start does. The
    // test holds each start where it asks for the devices.
    #[test]
    fn a_session_counts_as_its_switch_on_while_it_is_started() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let machine = super::super::resource_budget::Machine { gpu: Some(8 << 30), ram: Some(32 << 30) };
        let held = Arc::new(AtomicBool::new(false));
        let (asked, asked_rx) = std::sync::mpsc::channel();
        let (let_go, let_go_rx) = std::sync::mpsc::channel::<()>();
        let let_go_rx = Mutex::new(let_go_rx);
        let mut services = super::super::Services { machine_memory: Arc::new(move || machine), ..super::super::Services::default() };
        let hold = Arc::clone(&held);
        services.transcription.capture = Arc::new(move |_| {
            if hold.swap(false, Ordering::SeqCst) {
                asked.send(()).unwrap();
                let _ = let_go_rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
            }
            Arc::new(astarot_test_fakes::transcription_capture::FakeCapture::new()) as Arc<dyn CapturePlatform>
        });
        let core = super::super::test_support::core(dir.path(), services);
        // On, and listening through the bundled server whatever the engine.
        let on = || {
            let on = super::super::test_support::resource_outlook(&core).on[1];
            assert_eq!(core.realtime_session_counted(Source::Mic), on, "a session's switch on listens through the server");
            on
        };
        assert!(!on());

        // Settings' start, refused once it goes on: no server is there to ask.
        let generation = core.realtime().state().generation[0];
        held.store(true, Ordering::SeqCst);
        let start = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.start_realtime(Some(RealtimeStart { source: Source::Mic, generation: RealtimeGeneration::At(generation) })).status
        });
        asked_rx.recv_timeout(Duration::from_secs(10)).expect("the start asked for the devices");
        assert!(on(), "Settings' start while it is prepared");
        let_go.send(()).unwrap();
        assert_ne!(start.join().unwrap(), 200, "a start with no server");
        assert!(!on(), "a start that was refused");

        // The restart lets the running session go first, and fails too.
        let _session = place_session(&core, Source::Mic);
        assert!(on());
        held.store(true, Ordering::SeqCst);
        let restart = std::thread::spawn({
            let core = Arc::clone(&core);
            move || {
                let microphone = core.microphone.recognition(Source::Mic).unwrap();
                core.restart_realtime(Source::Mic, &microphone);
            }
        });
        asked_rx.recv_timeout(Duration::from_secs(10)).expect("the restart asked for the devices");
        assert!(!core.realtime().state().requested[0], "the restart let the old session go");
        assert!(on(), "a restart while it is prepared");
        let_go.send(()).unwrap();
        restart.join().unwrap();
        assert!(!on(), "a restart that failed");
        core.stop_realtime(Some(RealtimeSource(Source::Mic)));

        // The main switch, where it starts a session instead of the recorder.
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        assert!(core.realtime_toggles());
        held.store(true, Ordering::SeqCst);
        let switch = std::thread::spawn({
            let core = Arc::clone(&core);
            move || core.set_enable_transcription(Source::Mic, TranscriptionOn { settings_resume: false, generation: RealtimeGeneration::Unstamped, mute_sync_losses: None }).status
        });
        asked_rx.recv_timeout(Duration::from_secs(10)).expect("the switch's start asked for the devices");
        assert!(on(), "the switch's start of a session while it is prepared");
        let_go.send(()).unwrap();
        switch.join().unwrap();
        assert!(!on(), "a switch's start that failed");
    }

    // #1971: the memories count the bundled server a session listens through, which a save of the
    // settings since does not move: Listening's own, its model taken away since, keeps the two
    // sources apart.
    #[test]
    fn a_session_counts_the_server_it_listens_through() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core_on(dir.path(), super::super::resource_budget::Machine { gpu: Some(8 << 30), ram: Some(32 << 30) });
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        let apart = || super::super::test_support::resource_outlook(&core).recognition_apart;
        assert_eq!(core.realtime_server(Source::Speaker), None);
        assert!(!apart(), "no model of its own saved: Mic input's server");
        let _session = place_session(&core, Source::Speaker);
        assert_eq!(core.realtime_server(Source::Speaker), None, "a session whose start found no server yet");
        let run = |generation: u64| core.realtime().state().server_runs[1] = Some((generation, Profile::AsrListening, 7));
        let generation = core.realtime().state().generation[1];
        run(generation);
        assert_eq!(core.realtime_server(Source::Speaker), Some(Profile::AsrListening));
        assert!(apart(), "on Listening's own server");
        run(generation - 1);
        assert_eq!(core.realtime_server(Source::Speaker), None, "the run of an earlier start");
        run(generation);
        core.realtime().state().requested[1] = false;
        assert_eq!(core.realtime_server(Source::Speaker), None, "a session that ended");
        assert!(!apart());
    }

    // #1999: a switch ON that found Mic input's session running started nothing. Coming between a
    // loss's count and the loss's stop of the session, it answered on, and the loss then stopped
    // the session: it does not count as Mic input's start, so Settings' resume stays declined. The
    // test sets the state of a running session and sends the ON with the count of the loss.
    #[test]
    fn a_switch_on_that_found_the_session_running_does_not_count_as_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        core.config().write(keys::SELECTED_TRANSCRIPTION_ENGINE, Some(crate::languages::LOCAL_SPEECH_ENGINE.to_string())).unwrap();
        assert!(core.realtime_toggles());
        let generation = core.realtime().state().generation[0];
        core.realtime().state().requested[0] = true;
        let on = TranscriptionOn { settings_resume: false, generation: RealtimeGeneration::Unstamped, mute_sync_losses: Some(1) };
        assert_eq!(core.set_enable_transcription(Source::Mic, on).result, json!(true));
        assert_eq!(core.realtime().state().generation[0], generation, "the ON started a session");
        assert!(core.transcription().resume_declined(Source::Mic, true, 1), "the ON that found the session running counted as a start");
        core.realtime().state().requested[0] = false;
    }

    #[test]
    fn the_hint_a_session_gives_is_the_one_its_model_takes() {
        // #1508, #1561: proxy conversation screens a listening final against the vocabulary its
        // session gave the model. A model that takes neither a prompt nor keywords is given none.
        let options = |takes: &[&str], terms: &[&str]| Options {
            base_url: String::new(),
            model: speechcpp::Model {
                id: "m".into(),
                languages: vec!["ja".into()],
                accepts_language: true,
                detects_language: false,
                options: takes.iter().map(|name| name.to_string()).collect(),
            },
            language: "ja".into(),
            vocabulary: terms.iter().map(|term| term.to_string()).collect(),
            silence_duration_ms: None,
            vad_threshold_percent: None,
            diarizes: false,
            limits: astarot_transcription::realtime::session::Limits::default(),
            diagnostics: None,
        };
        assert_eq!(given_hint(&options(&["prompt"], &["猫=ねこ", "集会"])), "VRChat用語: 猫、集会");
        assert_eq!(given_hint(&options(&["keywords"], &["猫=ねこ", "集会"])), "猫、集会");
        assert_eq!(given_hint(&options(&["language"], &["猫=ねこ", "集会"])), "");
        assert_eq!(given_hint(&options(&["prompt"], &[])), "");
        assert_eq!(given_hint(&options(&["keywords"], &[])), "");
        // The prompt stops at 300 characters; every keyword is sent.
        let many: Vec<String> = (0..120).map(|i| format!("用語{i:03}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(!given_hint(&options(&["prompt"], &many)).contains("用語119"));
        assert!(given_hint(&options(&["keywords"], &many)).contains("用語119"));
    }

    #[test]
    fn a_device_page_row_finds_its_endpoint_by_node_on_linux_and_by_name_on_windows() {
        // #1510: the captions open the device the Device page chose. A Linux row names its PipeWire
        // node; a Windows row is listed under the endpoint's name, a speaker's with " [Loopback]".
        let endpoint = |name: &str, class: &str| Endpoint { cookie: 7, serial: 1, name: name.into(), media_class: class.into() };
        let linux = vec![
            (endpoint("alsa_input.usb", "Audio/Source"), "USB Microphone".to_string()),
            (endpoint("alsa_input.pci", "Audio/Source"), "Built-in Audio".to_string()),
        ];
        let row = Device { name: "USB Microphone".into(), node_name: Some("alsa_input.usb".into()), ..Device::default() };
        assert_eq!(endpoint_of_device(&linux, &row), Some(linux[0].0.clone()));
        let gone = Device { node_name: Some("alsa_input.gone".into()), ..row.clone() };
        assert_eq!(endpoint_of_device(&linux, &gone), None, "a node is never guessed from its name");
        let windows = vec![
            (endpoint("[\"Windows WASAPI\", \"Headset\"]", "Audio/Sink"), "Headset".to_string()),
            (endpoint("[\"Windows WASAPI\", \"Speakers\"]", "Audio/Sink"), "Speakers".to_string()),
        ];
        let speaker = Device { name: format!("Headset{LOOPBACK_SUFFIX}"), endpoint_id: Some("{0.0.0}".into()), ..Device::default() };
        assert_eq!(endpoint_of_device(&windows, &speaker), Some(windows[0].0.clone()));
        let twice = vec![windows[0].clone(), (endpoint("other", "Audio/Sink"), "Headset".to_string())];
        assert_eq!(endpoint_of_device(&twice, &speaker), None, "two endpoints under one name are not told apart");
        assert_eq!(endpoint_of_device(&windows, &Device { name: "Monitor".into(), ..Device::default() }), None);
    }

    /// Japanese to English and German (slot 2 off), as a final might have arrived with.
    fn arrived_with(multi_target: bool, only_translated: bool) -> Snapshot {
        use crate::config::{SettingValue, TargetLanguages};
        let slot = |language: &str, enable: bool| json!({ "language": language, "country": "", "enable": enable });
        // Three slots each, as a tab's target languages have them.
        let slots = |slots: Value| TargetLanguages::from_stored(&json!({ "1": slots })).tab("1").clone();
        Snapshot {
            delivery_epoch: 0,
            partial_log_epoch: Some(0),
            tab: "1".into(),
            source_language: Some("Japanese".into()),
            your: slots(json!({ "1": slot("Japanese", true), "2": slot("French", true), "3": slot("Korean", false) })),
            target: slots(json!({ "1": slot("English", true), "2": slot("Korean", false), "3": slot("German", true) })),
            translation_enabled: true,
            engine: "DeepL_API".into(),
            weight: String::new(),
            hiragana: false,
            romaji: false,
            send_only_translated: false,
            overlay_only_translated: only_translated,
            format_parts: crate::config::SettingValue::from_stored(&Value::Null),
            multi_target,
            history_generation: 0,
        }
    }

    #[test]
    fn a_partial_admitted_while_off_stays_off_when_published_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        core.config().write(keys::OVERLAY_LARGE_LOG, true).unwrap();
        let route = |on: bool| core.config().set("ROUTE_SWITCHES", json!({"speaker_caption": {"on": on}})).unwrap();
        route(false);
        let arrival = core.admit_message(&REALTIME_SPEAKER, None, false);
        route(true);
        assert!(!core.caption_allowed(Source::Speaker, "partial", &arrival.snapshot));
        assert!(core.caption_allowed(Source::Speaker, "final", &arrival.snapshot));
        assert!(core.caption_allowed(Source::Speaker, "translated", &arrival.snapshot));
        let next = core.admit_message(&REALTIME_SPEAKER, None, false);
        assert!(core.caption_allowed(Source::Speaker, "partial", &next.snapshot));
        route(false);
        assert!(!core.caption_allowed(Source::Speaker, "partial", &next.snapshot));
    }

    #[test]
    fn only_partials_keep_the_original_deadline_for_later_redraws() {
        let snapshot = arrived_with(false, false);
        let deadline = Instant::now() + Duration::from_secs(60);
        let expires = astarot_transcription::realtime::delivery::monotonic_ns(deadline);
        for state in ["partial", "final", "translated"] {
            let payload = json!({ "state": state, "expires_ns": expires, "text": "hello" });
            let message = caption_message(Source::Speaker, &payload, &snapshot, true);
            assert_eq!(message.redraw_until, (state == "partial").then_some(deadline));
        }
    }

    #[test]
    fn a_caption_is_drawn_with_the_settings_its_utterance_arrived_with() {
        // Decision 80: the large log names the translations by the destinations the final was
        // translated to, so that none is dropped or named after a language chosen later.
        let translated = json!({
            "state": "translated",
            "original": { "message": "こんにちは", "transliteration": [] },
            "translations": [{ "message": "Hello", "transliteration": [] }, { "message": "Hallo", "transliteration": [] }],
            "speakers": [],
        });
        let mic = caption_message(Source::Mic, &translated, &arrived_with(true, false), true);
        assert_eq!(mic.target_languages, ["English", "German"]);
        assert_eq!((mic.source_language.as_deref(), mic.only_translated, mic.received), (Some("Japanese"), false, false));
        assert_eq!(mic.translations, ["Hello", "Hallo"]);

        // The speaker's destinations are the own languages; "only the translations" is the one
        // the utterance arrived with.
        let speaker = caption_message(Source::Speaker, &translated, &arrived_with(false, true), true);
        assert_eq!(speaker.target_languages, ["Japanese", "French"]);
        assert!(speaker.only_translated && speaker.received);

        // A final shown before its translation has the recognised text only.
        let final_ = json!({ "state": "final", "text": "こんにちは", "translations": [] });
        let shown = caption_message(Source::Mic, &final_, &arrived_with(true, false), true);
        assert_eq!((shown.message.as_str(), shown.translations.len()), ("こんにちは", 0));
    }

    // #1154: the launch starts what the switches would start now, each server once, Mic input's
    // first, and nothing for an external server.
    #[test]
    fn the_launch_starts_the_servers_the_switches_would_start() {
        let apart = [Profile::Asr, Profile::AsrListening];
        let shared = [Profile::Asr, Profile::Asr];
        // Realtime recognition (Linux, or the local engine on Windows) uses a server whatever the VAD.
        assert_eq!(launch_servers(true, true, [false, false], apart), apart);
        assert_eq!(launch_servers(true, true, [false, false], shared), [Profile::Asr]);
        // Another engine on Windows uses one only for a recording's VAD (decision 84).
        assert_eq!(launch_servers(true, false, [false, false], apart), []);
        assert_eq!(launch_servers(true, false, [false, true], apart), [Profile::AsrListening]);
        assert_eq!(launch_servers(true, false, [true, true], shared), [Profile::Asr]);
        // An external server is the user's to start.
        assert_eq!(launch_servers(false, true, [true, true], apart), []);
    }

    struct Silent;

    impl crate::dispatch::Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    #[test]
    fn a_failed_device_worker_stops_the_source_that_would_keep_the_old_input() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let _session = place_session(&core, Source::Mic);
        assert!(input(&core.realtime().state().settings, Source::Mic).follow_devices);
        core.device_follow_failed(Source::Mic);
        assert!(!core.realtime_session_on(Source::Mic));
        assert_eq!(core.realtime().state().errors[0].as_deref(), Some(Code::RealtimeStartFailed.as_str()));
    }

    #[test]
    fn a_restart_reports_a_stop_even_when_it_finds_no_active_owner() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        // Stop won before the restart checked the state. Its notice was suppressed.
        core.realtime().toggle().shown[0] = true;
        let ticket = core.microphone.recognition(Source::Mic).unwrap();
        core.restart_realtime(Source::Mic, &ticket);
        assert!(!core.realtime().toggle().shown[0]);
    }

    #[test]
    fn a_model_change_before_handoff_keeps_the_recorder_and_its_pending_translations() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        let i = index(source);
        core.config().write(keys::ENABLE_TRANSCRIPTION_SEND, true).unwrap();
        let accepted = core.transcription().publication_guard(source);
        let choice = core.asr_selection(source);
        let generation = {
            let mut state = core.realtime().state();
            let generation = advance(&mut state, i);
            state.requested[i] = true;
            state.server_runs[i] = Some((generation, choice.profile, 1));
            generation
        };
        let mut settings = core.config().read(keys::SPEECH_SERVER_SETTINGS);
        *settings.file_mut(Profile::Asr, "model").unwrap() = "/models/other.gguf".into();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings).unwrap();
        assert_eq!(core.begin_realtime_handoff(source, generation, Some(&choice)).unwrap_err(), UiErrorCode::RealtimeStaleStart.as_str());
        assert!(core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        assert!(accepted());
        let state = core.realtime().state();
        assert!(!state.requested[i]);
        assert!(state.server_runs[i].is_none());
        assert_ne!(state.generation[i], generation);
        drop(state);

        // A retry using the saved model can take over without revoking the result.
        let retry = {
            let mut state = core.realtime().state();
            state.requested[i] = true;
            advance(&mut state, i)
        };
        let current = core.asr_selection(source);
        let _registration = core.begin_realtime_handoff(source, retry, Some(&current)).unwrap();
        assert!(!core.config().read(keys::ENABLE_TRANSCRIPTION_SEND));
        assert!(accepted());
    }

    #[test]
    fn a_pending_talk_return_keeps_only_the_mic_server_until_explicit_stop() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        {
            let mut state = core.realtime().state();
            state.settings.server = RealtimeServer::Bundled;
            state.talk_owner = Some(7);
        }
        // A switch holds each server's first generation. Neither source is active.
        {
            let mut toggle = core.realtime().toggle();
            toggle.asr_owned = [Some(AsrHold::Switch(0)), Some(AsrHold::Switch(0))];
            toggle.shown[index(Source::Mic)] = true;
        }
        // The handover tells the switch OFF, then the old delivery can end later.
        core.publish_realtime_toggle(Source::Mic, None);
        assert!(!core.realtime().toggle().shown[index(Source::Mic)]);
        let held = || core.realtime().toggle().asr_owned.map(|hold| hold.is_some());
        assert_eq!(held(), [true, false]);
        core.release_asr_server();
        assert_eq!(held(), [true, false]);
        core.asr_server_ended(Profile::Asr, None, true);
        assert!(core.realtime().state().talk_owner.is_none());
        core.release_asr_server();
        assert_eq!(held(), [false, false]);
    }

    #[test]
    fn off_cancels_a_resume_waiting_for_the_settings_lock() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let expected = {
            let mut state = core.realtime().state();
            state.settings.server = RealtimeServer::Bundled;
            state.generation[index(Source::Mic)]
        };
        let held = core.speech_servers().settings_guard();
        let start = std::thread::spawn({
            let core = core.clone();
            move || core.prepare_realtime(Source::Mic, expected, Starter::Switch, [false, true]).err()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while core.speech_servers().settings_waiting() == 0 {
            assert!(Instant::now() < deadline && !start.is_finished());
            std::thread::yield_now();
        }
        core.stamp_realtime("/set/disable/transcription_send", &mut Value::Null);
        let cancelled = !core.realtime_start_current(Source::Mic, expected);
        drop(held);
        assert!(cancelled);
        assert_eq!(start.join().unwrap().unwrap().code, UiErrorCode::RealtimeStaleStart.as_str());
        assert_eq!(core.speech_servers().state()["asr"]["generation"], 0);
    }

    #[test]
    fn listening_rechecks_the_stopped_server_after_a_concurrent_model_save() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let held = core.speech_servers().settings_guard();
        let mut settings = core.config().read(keys::SPEECH_SERVER_SETTINGS);
        *settings.file_mut(Profile::Asr, "model").unwrap() = "/models/mic.gguf".into();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings.clone()).unwrap();
        assert_eq!(core.recognition_profile(Source::Speaker), Profile::Asr);
        let resume = std::thread::spawn({
            let core = core.clone();
            move || core.select_asr_server(Source::Speaker, [false, true]).is_none()
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while core.speech_servers().settings_waiting() == 0 {
            assert!(Instant::now() < deadline && !resume.is_finished());
            std::thread::yield_now();
        }
        *settings.file_mut(Profile::Asr, "listening_model").unwrap() = "/models/listening.gguf".into();
        core.config().write(keys::SPEECH_SERVER_SETTINGS, settings).unwrap();
        drop(held);
        assert!(resume.join().unwrap());
        assert_eq!(core.select_asr_server(Source::Speaker, [true, false]).unwrap().0.profile, Profile::AsrListening);
    }

    /// A core that is made and never started, with its settings in `dir`.
    fn core(dir: &std::path::Path) -> Arc<Core> {
        use crate::config::{Config, Environment, Platform};
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        Core::new(config, Arc::new(crate::log::Log::disabled()), Arc::new(Silent), super::super::Services::default())
    }

    /// What a start of `source`'s realtime session does under the state's lock, before it lets
    /// the lock go: the session asked for and placed as the source's owner, not started.
    fn place_session(core: &Arc<Core>, source: Source) -> Session {
        place_with_plan(core, source, None)
    }

    fn place_with_plan(core: &Arc<Core>, source: Source, plan: Option<caption_plan::Shared>) -> Session {
        let i = index(source);
        let mut state = core.realtime().state();
        let generation = advance(&mut state, i);
        state.requested[i] = true;
        let options = Options {
            base_url: "http://127.0.0.1:9".into(),
            model: speechcpp::Model {
                id: "model".into(),
                languages: vec!["ja".into()],
                accepts_language: true,
                detects_language: false,
                options: Vec::new(),
            },
            language: "ja".into(),
            vocabulary: Vec::new(),
            silence_duration_ms: None,
            vad_threshold_percent: None,
            diarizes: false,
            limits: Default::default(),
            diagnostics: None,
        };
        let endpoint = Endpoint { cookie: 1, serial: 1, name: "mic".into(), media_class: "Audio/Source".into() };
        let platform = Arc::new(astarot_test_fakes::transcription_capture::FakeCapture::new());
        let session = Session::new(source, options, endpoint, platform);
        let delivery = core.realtime_delivery(source, generation, &session, false, None, String::new(), plan.clone());
        let owner = Owner { starter: Starter::Switch, bundled: None, plan, id: 0, session: session.clone(), delivery, device: "mic".into(), endpoint: "mic".into() };
        state.owners[i] = Some(owner);
        session
    }

    #[test]
    fn an_ended_listening_session_releases_the_model_while_the_mic_stays_on() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let mic = place_session(&core, Source::Mic);
        let listening = place_session(&core, Source::Speaker);
        assert!(core.listening_model_busy());
        assert!(listening.close(std::time::Duration::from_secs(3)));
        assert!(core.realtime().state().requested[index(Source::Speaker)]);
        assert!(core.recognition_models_busy());
        assert!(!core.listening_model_busy());
        assert!(mic.close(std::time::Duration::from_secs(3)));
    }

    // RR-05 (#1999): a start places its session and delivery as the source's owner under the
    // state's lock, lets the lock go, then starts them. A stop that lands in between stops the
    // owner first: the session refuses to start, and the start gives up before it starts the
    // delivery. Nothing outside can pause a start there, so the test plays that order with the
    // core's own owner, stop and drain. Every later start of the source (the switch, the settings
    // page, the recorder, Talk AI) drains it first. The drain waited for the delivery's threads,
    // which never ran, and failed after its 3 s, until the app restarted.
    #[test]
    fn a_stop_between_placing_a_session_and_starting_it_leaves_the_source_free_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        let i = index(source);
        // What the start does under the state's lock, before it lets the lock go.
        let session = place_session(&core, source);
        // The stop: the main window's `/run/stop_realtime_asr` for the source.
        core.stop_realtime(Some(RealtimeSource(source)));
        // The start goes on: its session refuses to start, so it does not start the delivery.
        assert_eq!(session.start(), Err(Code::RealtimeSessionSingleUse));
        // The next start drains the source first: nothing of that owner runs to wait for.
        assert!(core.drain_realtime(source), "the source's next start finds its previous owner busy");
        assert!(core.realtime().state().owners[i].is_none(), "the owner that never started is kept");
        assert_eq!(core.realtime_state()[source.as_str()]["state"], "idle");
    }

    #[test]
    fn a_late_return_check_cannot_cancel_a_newer_microphone_owner() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let source = Source::Mic;
        place_with_plan(&core, source, Some(caption_plan::Shared::default()));
        let generation = core.realtime().state().generation[index(source)];
        let guard = caption_plan::ReturnGuard::capture(&core);
        assert!(core.check_mic_return(generation, guard));
        core.stop_realtime(Some(RealtimeSource(source)));
        assert!(core.drain_realtime(source));
        place_with_plan(&core, source, Some(caption_plan::Shared::default()));
        assert!(!core.check_mic_return(generation, caption_plan::ReturnGuard { losses: guard.losses + 1, ..guard }));
        assert!(core.realtime_requested(source));
        assert!(core.close_realtime());
    }

    #[test]
    fn a_stop_before_plan_launch_revokes_the_placed_owner_and_drains_both_workers() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let plan = caption_plan::Shared::default();
        let session = place_with_plan(&core, Source::Mic, Some(plan.clone()));
        let owner = core.realtime().state().owners[index(Source::Mic)].clone().unwrap();
        core.stop_realtime(Some(RealtimeSource(Source::Mic)));
        assert!(!plan.lock().unwrap().launch(&session, &owner.delivery, true));
        assert!(core.drain_realtime(Source::Mic));
        assert!(core.realtime().state().owners[index(Source::Mic)].is_none());
    }
}
