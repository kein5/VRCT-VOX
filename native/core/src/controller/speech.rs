//! The bundled speech.cpp servers (`getSpeechServer*`, `startSpeechServer`,
//! `stopSpeechServer` and `_speechServerEnded` in [`src-python/controller.py`]).
//!
//! The processes themselves are owned by `astarot-speech-server`; this module keeps the hub, answers
//! the Settings page and tells the features that use a server when one ends. Saving or restoring
//! the settings never starts a server: only `/run/start_speech_server` (or a feature through
//! [`SpeechServers::hub`]) does.
//!
//! TTS and realtime ASR start and stop these servers and react to their end through
//! [`SpeechServers::on_end`], [`SpeechServers::on_listener`] (TTS: a request to a started
//! server ends with its run), [`SpeechServers::hub`] and [`SpeechServers::start_options`].
//!
//! With [`START_AT_LAUNCH`] on, the launch also starts the servers the switches would start, so
//! that the first switch turned on does not wait for its model (#1154). No switch turns on.
//!
//! [`src-python/controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py

use super::routes::{Builder, OPEN};
use super::{Core, ok};
use crate::config::Environment;
use crate::errors::{self, UiErrorCode};
use crate::protocol::Reply;
use crate::protocol::input::{SpeechServerSettingsChange, SpeechServerStart, SpeechServerStop};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use astarot_speech_server::server::{Binary, Hooks, Launch};
pub use astarot_speech_server::settings::expand_user as expand_model_path;
use astarot_speech_server::settings::Settings;
use astarot_speech_server::{Code, Profile, Stage, StartOptions, State, builds, devices};
use crate::config::{Setting, keys};

const SETTINGS_KEY: Setting<Settings> = keys::SPEECH_SERVER_SETTINGS;
/// Whether the launch starts the bundled servers of the features set up to use them, before any
/// switch is turned on (#1154, "B" of the model decided on 2026-11-28). Off by default: loading a
/// model is heavy for a session that does not use the feature. It turns no switch on.
pub(crate) const START_AT_LAUNCH: Setting<bool> = keys::START_SPEECH_SERVERS_AT_LAUNCH;
/// How long the launch waits for one server before it starts the next. A started server
/// enforces its own start timeout; this only bounds the wait.
const LAUNCH_WAIT: Duration = Duration::from_secs(120 + 5);
/// How long the shutdown waits for every owned server to end (`speech_servers.close(timeout=3)`).
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

/// Where the bundled servers come from, checked against the pinned hashes at each start
/// ([`runtime.py`], `BUNDLE` and `bundled_binary`): the bundles among the app's shipped files
/// ([`crate::resources`]). Which build a start runs is [`astarot_speech_server::builds`].
///
/// [`runtime.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/speech_server/runtime.py
pub fn bundled_launch(env: &Environment) -> Launch {
    Launch::bundles(bundle_folders(env))
}

/// [`SpeechServers::wait_stage`] of the awaited servers' states and stages (None for a server the
/// hub does not know).
fn wait_stage(rows: impl Iterator<Item = Option<(State, Option<Stage>)>>) -> &'static str {
    let stage = |row: Option<(State, Option<Stage>)>| match row {
        Some((State::Ready, _)) => None,
        Some((State::Preparing, Some(stage))) => Some(stage),
        // Not started yet, or on its way to fail or stop, which the switch reports next.
        _ => Some(Stage::Launching),
    };
    rows.filter_map(stage).min().map_or("connecting", Stage::name)
}

/// The folders of the bundled speech.cpp builds, for the servers and for the hardware probe:
/// `build/speechcpp` (the Vulkan build; Windows ships only this one) and, on Linux,
/// `build/speechcpp-cpu` (the CPU build). Each bundle's `bundle.json` says which build it is.
pub fn bundle_folders(env: &Environment) -> Vec<PathBuf> {
    BUNDLES.iter().map(|relative| crate::resources::locate(&env.app_dir, relative)).collect()
}

/// The bundle folders inside the shipped files, the Vulkan build first. Why one fails its check
/// goes to `error.log` under the folder's name, which `astarot-speech-server` knows by these names
/// (`bundle::origin`).
pub const BUNDLES: [&str; 2] = ["build/speechcpp", "build/speechcpp-cpu"];

/// A server ended. `run` names the start that ended (`None` when a Stop found none); `stopped`
/// is true when the user stopped it from Settings, false when it ended on its own. Each run's
/// end is told once, whichever came first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    pub profile: Profile,
    pub run: Option<u64>,
    pub stopped: bool,
}

pub type EndListener = Arc<dyn Fn(Ended) + Send + Sync>;
/// A speech (not recognition) server listens on `(port, pid)`, or no longer does (`None`).
pub type ListenerHook = Arc<dyn Fn(Profile, Option<(u16, u32)>) + Send + Sync>;

#[derive(Default)]
struct Subscribers {
    ended: Vec<EndListener>,
    listeners: Vec<ListenerHook>,
    /// The last run of each profile whose end was told.
    told: HashMap<Profile, u64>,
}

/// The servers of the app and who hears of them.
pub struct SpeechServers {
    hub: astarot_speech_server::SpeechServers,
    launch: Launch,
    environment: devices::Environment,
    subscribers: Arc<Mutex<Subscribers>>,
    /// The settings change under this lock, and so does a model file a download puts in them.
    settings_lock: Mutex<()>,
    /// How many threads have asked for `settings_lock` and not got it yet: a test that holds the
    /// lock waits until a writer asks for it, and only then checks what the writer has not done.
    #[cfg(test)]
    settings_waiting: std::sync::atomic::AtomicUsize,
    /// Process-local cache for `/get/data/speech_server_devices`: avoids spawning `speech devices`
    /// on every visit to the Speech Servers settings section. `unavailable` is not cached so
    /// reopening the page after installing a Vulkan loader or recovering from a transient failure
    /// retries automatically.
    devices_cache: Mutex<Option<Value>>,
}

/// Tells the end of a run once. A stopped server ends twice in the hub, by the Stop and when its
/// child is gone, and a late end can come after a newer run's (Python's `_speechServerEnded`
/// skipped a run at or below the last one it handled).
fn tell_ended(subscribers: &Mutex<Subscribers>, ended: Ended) {
    let listeners = {
        let mut subscribers = subscribers.lock().unwrap();
        if let Some(run) = ended.run {
            if subscribers.told.get(&ended.profile).is_some_and(|told| run <= *told) {
                return;
            }
            subscribers.told.insert(ended.profile, run);
        }
        subscribers.ended.clone()
    };
    for listener in listeners {
        listener(ended);
    }
}

impl SpeechServers {
    pub(crate) fn new(launch: Launch) -> Self {
        let subscribers = Arc::new(Mutex::new(Subscribers::default()));
        let on_end = Arc::clone(&subscribers);
        let on_listener = Arc::clone(&subscribers);
        let hub = astarot_speech_server::SpeechServers::with_hooks(
            launch.clone(),
            Some(Box::new(move |profile, run| tell_ended(&on_end, Ended { profile, run: Some(run), stopped: false }))),
            Some(Box::new(move |profile| {
                let heard = Arc::clone(&on_listener);
                Hooks {
                    // A failure is reported as one fixed code; nothing the server printed.
                    on_failure: Some(Box::new(|code| errors::report_failure(errors::Area::SpeechServer, code.as_str()))),
                    on_listener: Some(Box::new(move |listener| {
                        let hooks = heard.lock().unwrap().listeners.clone();
                        for hook in hooks {
                            hook(profile, listener);
                        }
                    })),
                    ..Hooks::default()
                }
            })),
        );
        let environment = launch.environment.clone();
        Self {
            hub,
            launch,
            environment,
            subscribers,
            settings_lock: Mutex::new(()),
            #[cfg(test)]
            settings_waiting: std::sync::atomic::AtomicUsize::new(0),
            devices_cache: Mutex::new(None),
        }
    }

    /// The hub, for a feature that starts or stops a server for its own use (the TTS toggle,
    /// realtime ASR) or binds to a ready one (`binding`, `current_run`).
    pub fn hub(&self) -> &astarot_speech_server::SpeechServers {
        &self.hub
    }

    /// Tells `listener` of every end: a Stop from Settings and a server that ended on its own
    /// (`_speechServerEnded`). TTS turns itself off and realtime ASR invalidates the captures
    /// that used the run that ended; a run that is not theirs is to be ignored.
    pub fn on_end(&self, listener: EndListener) {
        self.subscribers.lock().unwrap().ended.push(listener);
    }

    /// Tells `hook` where a speech server listens (the audio listener monitor of TTS).
    pub fn on_listener(&self, hook: ListenerHook) {
        self.subscribers.lock().unwrap().listeners.push(hook);
    }

    /// Whether the profile's server is preparing, ready or still stopping. A model file in its
    /// settings may not be replaced then (`model_target_busy`).
    pub fn is_running(&self, profile: Profile) -> bool {
        let state = self.hub.profile_state(profile).health.state;
        !matches!(state, astarot_speech_server::State::Stopped | astarot_speech_server::State::Failed)
    }

    pub(super) fn file_in_use(&self, profile: Profile, field: &str) -> bool {
        self.is_running(profile)
            || (profile == Profile::Asr && matches!(field, "vad_model" | "diarization_model") && self.is_running(Profile::AsrListening))
    }

    /// The options a start of `profile` would use, with its files checked. Every start comes here
    /// first (a switch, the launch, an audition, Settings' Start): a file the check refuses is
    /// marked when it is a catalog download, so that its card offers to get it again (#517).
    pub fn start_options(&self, core: &Core, profile: Profile) -> Result<StartOptions, Code> {
        let settings = core.config().read(SETTINGS_KEY);
        let options = settings.start_options(profile);
        if options.as_ref().is_err_and(|code| *code == Code::SpeechServerModelInvalid) {
            core.mark_unusable_downloads(profile, &settings);
        }
        options
    }

    /// The lock the settings change under: held by the Settings page's save, and by a writer
    /// outside this module while it reads them, checks what it read and writes them back (a model
    /// download's apply, `Core::apply_model_paths`). Without it, settings the page saved in
    /// between were put back (`docs/spec/atomicity.md`, RV-08).
    pub(crate) fn settings_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        #[cfg(test)]
        self.settings_waiting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let guard = self.settings_lock.lock().unwrap();
        #[cfg(test)]
        self.settings_waiting.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        guard
    }

    /// How many threads wait for [`SpeechServers::settings_guard`] now.
    #[cfg(test)]
    pub(crate) fn settings_waiting(&self) -> usize {
        self.settings_waiting.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Puts a model file into a profile's settings, under the settings' lock: refused with
    /// `model_target_busy` while its server runs, and with `settings_changed` when the field no
    /// longer holds `expected` (or holds no file of the profile's own row,
    /// [`Settings::file_mut`]). A download's apply (`applyModelDownload`) does the same in
    /// `Core::apply_model_paths`, which also refuses while Listening's server or another user of
    /// the model runs, and answers with the downloads' own codes.
    pub fn replace_model_file(
        &self,
        core: &Core,
        profile: Profile,
        field: &str,
        expected: &str,
        path: &str,
    ) -> Result<(), &'static str> {
        let _settings = self.settings_guard();
        if self.file_in_use(profile, field) {
            return Err(UiErrorCode::ModelTargetBusy.as_str());
        }
        let mut settings = core.config().read(SETTINGS_KEY);
        let Some(slot) = settings.file_mut(profile, field).filter(|slot| slot.as_str() == expected) else {
            return Err(UiErrorCode::SettingsChanged.as_str());
        };
        *slot = path.to_owned();
        core.config().write(SETTINGS_KEY, settings).map(|_| ()).map_err(|_| Code::SpeechServerSettingsInvalid.as_str())
    }

    /// What a main switch that waits for the bundled servers of `profiles` says of its wait
    /// (#1393): the stage of the least advanced of them, `launching` while one is not up yet or
    /// its process does not run, `loading` while one loads its model, and `connecting` once all
    /// are ready and the switch is about to use them.
    pub fn wait_stage(&self, profiles: &[Profile]) -> &'static str {
        let rows = self.hub.state();
        wait_stage(profiles.iter().map(|profile| rows.iter().find(|(p, _)| p == profile).map(|(_, row)| (row.health.state, row.health.stage))))
    }

    /// The state of each profile, as the Settings page polls it.
    pub fn state(&self) -> Value {
        let mut result = Map::new();
        for (profile, state) in self.hub.state() {
            let health = &state.health;
            let mut row = Map::new();
            row.insert("state".into(), json!(health.state.name()));
            row.insert("base_url".into(), json!(health.base_url));
            row.insert("error_code".into(), json!(health.error_code.map(Code::as_str)));
            if let Some(standby) = &health.low_latency {
                row.insert(
                    "low_latency".into(),
                    json!({ "state": standby.state, "completed": standby.completed, "error_code": standby.error_code.map(Code::as_str) }),
                );
            }
            // Only when a start runs other than asked (the CPU build after the Vulkan build
            // did not start).
            if let Some(notice) = health.notice {
                row.insert("notice".into(), json!(notice.as_str()));
            }
            row.insert("generation".into(), json!(state.generation));
            result.insert(profile.name().into(), Value::Object(row));
        }
        Value::Object(result)
    }

    /// The GPUs the bundled speech.cpp lists, without starting a model (`list_gpus`), and what
    /// the CPU choice runs on. No GPU when the bundle is missing or fails its check.
    ///
    /// `devices` keeps Python's rows. The CPU is a choice of its own on every platform, so it is
    /// not a row: `cpu_build` says what runs it (`separate`: the CPU build, Linux; `shared`: the
    /// one Vulkan build with `--device cpu`, Windows; `missing`), and `gpu_build` whether the
    /// GPU choices can start (`ready`; `unavailable`: the Vulkan build is bundled and does not
    /// start on this PC, e.g. without `libvulkan.so.1`; `missing`).
    pub fn devices(&self) -> Value {
        self.devices_with(false)
    }

    /// Like [`Self::devices`], re-running the probe instead of returning the process-local cache
    /// when `refresh` is true.
    pub fn devices_with(&self, refresh: bool) -> Value {
        let mut cache = self.devices_cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !refresh && let Some(cached) = cache.as_ref() {
            return cached.clone();
        }
        let survey = match &self.launch.binary {
            Binary::Bundled(_) => builds::survey(&self.launch.builds(), &self.environment),
            Binary::Fixed(binary) => {
                let listed = devices::list_gpus_checked(binary, &self.environment);
                let gpu_build = if listed.is_some() { "ready" } else { "unavailable" };
                builds::Survey { gpus: listed.unwrap_or_default(), gpu_build, cpu_build: "shared" }
            }
        };
        let rows: Vec<Value> =
            survey.gpus.into_iter().map(|gpu| json!({ "name": gpu.name, "kind": gpu.kind, "label": gpu.label })).collect();
        let value = json!({ "devices": rows, "cpu_build": survey.cpu_build, "gpu_build": survey.gpu_build });
        if survey.gpu_build == "unavailable" {
            *cache = None;
        } else {
            *cache = Some(value.clone());
        }
        value
    }

    /// The builds the GPU check runs and the environment they start with: the checked bundles,
    /// or a fixed executable (tests) as the one build.
    pub(crate) fn check_builds(&self) -> (builds::Builds, devices::Environment) {
        let builds = match &self.launch.binary {
            Binary::Bundled(_) => self.launch.builds(),
            Binary::Fixed(binary) => builds::Builds { vulkan: Some(binary.clone()), cpu: None },
        };
        (builds, self.environment.clone())
    }

    fn stop(&self, profile: Profile) {
        // Not joined: the answer goes out at once, and the end is told to the listeners now,
        // with the run this Stop ended.
        let subscribers = &self.subscribers;
        self.hub.stop(
            profile,
            None,
            Some(&|profile, run| tell_ended(subscribers, Ended { profile, run, stopped: true })),
        );
    }

    /// Stops every server and refuses new starts. False when an end could not be confirmed.
    pub(crate) fn close(&self) -> bool {
        self.hub.close(CLOSE_TIMEOUT)
    }
}

/// A 400 or 409 answer with only a code, as Python answered these endpoints.
fn refused(status: u16, code: &str) -> Reply {
    Reply::status(status, json!({ "error_code": code }))
}

impl Core {
    /// The speech.cpp servers and the hooks of the features that use them.
    pub fn speech_servers(&self) -> &SpeechServers {
        &self.speech
    }

    /// Closes the owned servers at the end of the run (`Controller.shutdown`).
    pub(crate) fn close_speech_servers(&self) {
        if !self.speech.close() {
            self.step("[speech] owned server shutdown unconfirmed");
        }
    }

    /// With [`START_AT_LAUNCH`] on, starts the bundled servers the switches would start now, on a
    /// thread of its own once the endpoints are open (#1154): Mic input's and Listening's ASR
    /// servers, then the TTS servers of the languages TTS would read. Each one is held for the
    /// switch that uses it, which takes it over when it is turned on; from then on the server
    /// stops with that switch, as one the switch started (#1396).
    pub(crate) fn start_speech_servers_at_launch(self: &Arc<Self>) {
        if !self.config().read(START_AT_LAUNCH) {
            return;
        }
        let core = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("speech_servers_at_launch".into()).spawn(move || core.speech_servers_at_launch());
        if spawned.is_err() {
            self.step("[speech] the servers' start at launch could not be started");
        }
    }

    /// One server after another: two models loading at once would contend for the GPU's memory,
    /// and the first switch waits for its own server only.
    fn speech_servers_at_launch(&self) {
        self.step("[speech] starting the bundled servers at launch");
        for server in self.asr_servers_at_launch() {
            if self.shutdown_requested() {
                return;
            }
            let started = self.start_asr_server_at_launch(server);
            self.wait_at_launch(server, started);
        }
        let Some(voice) = self.voice() else { return };
        let servers = match voice.servers_at_launch(self) {
            Ok(servers) => servers,
            Err(code) => {
                self.step(&format!("[speech] no TTS server to start at launch ({code})"));
                return;
            }
        };
        for server in servers {
            if self.shutdown_requested() {
                return;
            }
            let started = voice.start_server_at_launch(self, server).map_err(str::to_owned);
            self.wait_at_launch(server, started);
        }
    }

    /// Records the catalog download whose file the server of `profile` could not read (#517), so
    /// that the downloads answer it in `unreadable` and its card offers to download it again,
    /// which asks for the consent. It reads the server's last failure: only
    /// [`Code::SpeechServerModelUnreadable`] with the field speech.cpp named counts, and only a
    /// file the manager published for an entry (a model of one's own marks nothing). Called
    /// whenever a server ends by itself ([`add`]) and by the switches that wait for one, which may
    /// see the failure first; recording twice is harmless. Only the entry's id is logged, never
    /// the path.
    /// Returns the id when this call recorded it.
    /// The file is the one run `run` was started with, not the one the settings name now: they may
    /// have changed since the run failed.
    pub(crate) fn unreadable_download(&self, profile: Profile, run: u64) -> Option<String> {
        let path = self.speech.hub.unreadable_file(profile, run)?;
        self.mark_download(profile, &path)
    }

    /// The catalog downloads among the files of `profile`'s settings that the start's check
    /// refused (#517): gone, or not beginning as GGUF, as a download cut off at its start or
    /// damaged there leaves it. Files of one's own are left to their settings.
    fn mark_unusable_downloads(&self, profile: Profile, settings: &Settings) {
        let row = settings.profile(profile);
        let model = if profile == Profile::AsrListening { &row.listening_model } else { &row.model };
        for path in [model, &row.vad_model, &row.diarization_model, &row.voice_file] {
            if !path.is_empty() && !astarot_speech_server::settings::usable_gguf(path) {
                self.mark_download(profile, path);
            }
        }
    }

    /// Marks the download whose file is `path`, if the catalog published it, and logs its id
    /// (never the path) the first time.
    fn mark_download(&self, profile: Profile, path: &str) -> Option<String> {
        let id = self.ops().downloads.mark_unreadable(std::path::Path::new(path))?;
        self.step(&format!("[speech] the {} server cannot use the file of {id}; it can be downloaded again", profile.name()));
        Some(id)
    }

    /// Waits while a server the launch started (`started`) loads its model. A server that was up
    /// already, or that did not start, is not waited for; why it did not is logged as its code.
    fn wait_at_launch(&self, server: Profile, started: Result<Option<u64>, String>) {
        let run = match started {
            Ok(Some(run)) => run,
            Ok(None) => return,
            Err(code) => {
                self.step(&format!("[speech] the {} server was not started at launch ({code})", server.name()));
                return;
            }
        };
        let deadline = Instant::now() + LAUNCH_WAIT;
        while !self.shutdown_requested() && Instant::now() < deadline {
            let row = self.speech.hub.profile_state(server);
            if row.generation != run || row.health.state != astarot_speech_server::State::Preparing {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn get_settings(core: &Core) -> Reply {
    let mut settings = core.config().read_json(SETTINGS_KEY);
    settings["profile_order"] = json!(Profile::SETTINGS.map(Profile::name));
    ok(settings)
}

/// The change a window sent, read at the boundary ([`crate::protocol::input`]): `None` when it
/// was refused.
fn set_settings(core: &Core, change: Option<SpeechServerSettingsChange>) -> Reply {
    let Some(change) = change else {
        return refused(400, Code::SpeechServerSettingsInvalid.as_str());
    };
    let vad = {
        let _settings = core.speech.settings_guard();
        // Whether the VAD could be turned on is read under the lock as well: read before it, a
        // model applied while this save waited was taken as the state before the save.
        let vad = core.vad_available();
        // The change goes over the settings saved now, under the lock a model's apply writes them
        // under: what it put in meanwhile stays (AR-07 in `docs/spec/atomicity.md`).
        let saved = core.config().read(SETTINGS_KEY);
        if let Some(expected) = change.expected_listening_model.as_deref() {
            if saved.profile(Profile::Asr).listening_model != expected {
                return refused(409, UiErrorCode::SettingsChanged.as_str());
            }
            if saved.profile(Profile::Asr).model.trim().is_empty() {
                return refused(409, UiErrorCode::RealtimeAsrModelMissing.as_str());
            }
            if core.listening_model_busy() {
                return refused(409, UiErrorCode::ModelTargetBusy.as_str());
            }
        }
        let Some(settings) = change.settings(&saved) else {
            return refused(400, Code::SpeechServerSettingsInvalid.as_str());
        };
        if core.config().write(SETTINGS_KEY, settings).is_err() {
            return refused(400, Code::SpeechServerSettingsInvalid.as_str());
        }
        vad
    };
    core.vad_available_since(vad);
    get_settings(core)
}

/// A start a request asked for, read at the boundary ([`crate::protocol::input`]): `None` when it
/// was refused there.
fn start(core: &Core, start: Option<SpeechServerStart>) -> Reply {
    let Some(SpeechServerStart { profile, generation }) = start else {
        return refused(400, UiErrorCode::SpeechServerRequestInvalid.as_str());
    };
    // The files are checked before the hub is asked; the hub checks the generation after it,
    // so a Stop that came meanwhile is not undone.
    let _settings = core.speech.settings_guard();
    let options = match core.speech.start_options(core, profile) {
        Ok(options) => options,
        Err(code) => return refused(400, code.as_str()),
    };
    if let Err(code) = core.speech.hub.start(profile, options, generation) {
        let code = if [Code::SpeechServerClosed, Code::SpeechServerStaleStart, Code::SpeechServerBusy].contains(&code) { code.as_str() } else { UiErrorCode::SpeechServerStartFailed.as_str() };
        return refused(409, code);
    }
    ok(core.speech.state())
}

/// A stop, read at the boundary as [`start`] is.
fn stop(core: &Core, stop: Option<SpeechServerStop>) -> Reply {
    let Some(SpeechServerStop(profile)) = stop else {
        return refused(400, UiErrorCode::SpeechServerRequestInvalid.as_str());
    };
    core.speech.stop(profile);
    ok(core.speech.state())
}

pub(crate) fn add(b: &mut Builder<'_>) {
    // A server that ended because speech.cpp could not read a model file: the download of that
    // file is marked, whoever started the server (a switch, the launch, Settings) (#517).
    let weak = Arc::downgrade(b.core);
    b.core.speech_servers().on_end(Arc::new(move |ended| {
        if !ended.stopped
            && let (Some(core), Some(run)) = (weak.upgrade(), ended.run)
        {
            core.unreadable_download(ended.profile, run);
        }
    }));
    b.with("/get/data/speech_server_settings", OPEN, |core, _| get_settings(core));
    b.command("/set/data/speech_server_settings", OPEN, |core, settings| set_settings(core, settings));
    b.with("/get/data/speech_server_devices", OPEN, |core, data| {
        let refresh = data.get("refresh").and_then(Value::as_bool).unwrap_or(false);
        ok(core.speech.devices_with(refresh))
    });
    b.with("/get/data/speech_server_state", OPEN, |core, _| ok(core.speech.state()));
    b.command("/run/start_speech_server", OPEN, |core, request| start(core, request));
    // Answered as it arrives (`IMMEDIATE_ENDPOINTS`): it never waits behind a busy worker.
    b.command("/run/stop_speech_server", OPEN, |core, request| stop(core, request));
    b.switch("start_speech_servers_at_launch", START_AT_LAUNCH, true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Platform};
    use crate::controller::Services;
    use crate::dispatch::Output;
    use crate::log::Log;
    use crate::protocol::input::FromRequest;

    /// What the core tells the UI, by endpoint.
    #[derive(Default)]
    struct Told(Mutex<Vec<(String, Value)>>);

    impl Told {
        fn of(&self, endpoint: &str) -> Vec<Value> {
            self.0.lock().unwrap().iter().filter(|(e, _)| e == endpoint).map(|(_, value)| value.clone()).collect()
        }
    }

    impl Output for Told {
        fn answer(&self, _: u16, endpoint: Option<&str>, value: &Value) {
            if let Some(endpoint) = endpoint {
                self.0.lock().unwrap().push((endpoint.to_owned(), value.clone()));
            }
        }
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    fn core(dir: &std::path::Path, told: Arc<Told>) -> Arc<Core> {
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
        Core::new(config, Arc::new(Log::disabled()), told, Services::default())
    }

    // The UI learns whether the VAD can be turned on from a change it is told of: a save compares
    // the state after it with the state before it. Read before the wait for the settings' lock,
    // the state before missed a VAD model applied meanwhile. A save that empties the VAD field then
    // took that model out again, and the UI was not told: it went on saying the VAD could be
    // turned on.
    #[test]
    fn a_save_tells_the_vad_change_against_the_apply_it_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let core = core(dir.path(), Arc::clone(&told));
        let mut saved = core.config().read(SETTINGS_KEY);
        *saved.file_mut(Profile::Asr, "model").unwrap() = "/models/asr.gguf".into();
        core.config().write(SETTINGS_KEY, saved).unwrap();
        assert!(!core.vad_available());
        let page = Option::<SpeechServerSettingsChange>::from_request(&json!({ "profiles": { "asr": { "vad_model": "" } } }));
        assert!(page.is_some());

        let held = core.speech.settings_guard();
        let save = std::thread::spawn({
            let core = Arc::clone(&core);
            move || set_settings(&core, page)
        });
        // Once the save asks for the lock the test holds, nothing it does under the lock has
        // happened yet, however slowly it was started.
        let deadline = Instant::now() + Duration::from_secs(10);
        while core.speech.settings_waiting() == 0 {
            assert!(!save.is_finished(), "the save ended without asking for the settings' lock");
            assert!(Instant::now() < deadline, "the save did not ask for the settings' lock within 10 s");
            std::thread::sleep(Duration::from_millis(1));
        }
        // The apply the save waits for puts a VAD model in.
        let mut applied = core.config().read(SETTINGS_KEY);
        *applied.file_mut(Profile::Asr, "vad_model").unwrap() = "/downloads/vad.gguf".into();
        core.config().write(SETTINGS_KEY, applied).unwrap();
        assert!(core.vad_available());
        drop(held);

        save.join().unwrap();
        assert_eq!(told.of("/get/data/vad_available").last(), Some(&json!(core.vad_available())), "the UI is told what the save left");
    }

    #[test]
    fn listening_starts_wait_for_the_settings_save_before_reading_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Arc::new(Told::default()));
        for launch in [false, true] {
            let held = core.speech.settings_guard();
            let worker = std::thread::spawn({
                let core = Arc::clone(&core);
                move || {
                    let profile = Profile::AsrListening;
                    if launch {
                        assert!(core.start_asr_server_at_launch(profile).is_err());
                    } else {
                        let _ = start(&core, Some(SpeechServerStart { profile, generation: 0 }));
                    }
                }
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            while core.speech.settings_waiting() == 0 {
                assert!(!worker.is_finished(), "Listening read the empty settings before the save finished");
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            drop(held);
            worker.join().unwrap();
        }
    }

    #[test]
    fn a_wait_says_the_stage_of_its_least_advanced_server() {
        let stage = |rows: &[Option<(State, Option<Stage>)>]| wait_stage(rows.iter().copied());
        let (launching, loading, ready) =
            (Some((State::Preparing, Some(Stage::Launching))), Some((State::Preparing, Some(Stage::Loading))), Some((State::Ready, None)));
        assert_eq!(stage(&[launching]), "launching");
        assert_eq!(stage(&[loading]), "loading");
        assert_eq!(stage(&[ready]), "connecting");
        assert_eq!(stage(&[loading, launching]), "launching");
        assert_eq!(stage(&[ready, loading]), "loading");
        // A server not started yet, or failing or stopping, has not come far.
        for row in [None, Some((State::Stopped, None)), Some((State::Failed, None)), Some((State::Stopping, None))] {
            assert_eq!(stage(&[loading, row]), "launching", "{row:?}");
        }
    }

    #[test]
    fn a_bundle_folder_that_fails_its_check_is_logged_under_its_own_name() {
        let origins = BUNDLES.map(|relative| astarot_speech_server::bundle::origin(std::path::Path::new(relative)));
        assert_eq!(origins, ["speech_server.bundle.speechcpp", "speech_server.bundle.speechcpp-cpu"]);
    }
}
