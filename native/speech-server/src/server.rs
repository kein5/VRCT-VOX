//! One owned speech.cpp server: started once, watched until it ends.

use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use astarot_error_codes::{Detail, DiagnosticCause};
use astarot_ops::process::OwnedChild;
use astarot_server_runner::command;
use astarot_server_runner::http::{request, Body, Cancel};
use serde_json::Value;

use crate::builds::{choose, Builds};
use crate::bundle::{pinned, Build, Pins};
use crate::cause::{model_file_code, EngineCode, Failure, BUNDLE, CLEANUP, HOOKS, LAUNCH, OUTPUT, READY};
use crate::devices::{device_rows, Environment};
use crate::settings::{Profile, StartOptions};
use crate::standby::{self, LowLatencyStandby};
use crate::warmup::warm_up;
use crate::Code;

/// How long a server may take from its start to its first answer.
pub const START_TIMEOUT: Duration = Duration::from_secs(120);
/// How long after the start of its cleanup the process of a server may take to go when the stop's
/// waits could not confirm its end (#1786). The stop does not wait for it: the server looks for the
/// process every 0.25 s after them. On a Windows PC whose cores were all kept busy, 19 of 450 stops
/// did not see their process end within the waits; each process went 1.9 to 15.4 s after its stop
/// began, all within 30 s.
pub const END_CHECK_LIMIT: Duration = Duration::from_secs(30);
/// How often a process whose end is checked after the stop's waits is looked for.
const END_CHECK_EVERY: Duration = Duration::from_millis(250);
/// What a warm-up leaves of the start timeout, so it cannot be what fails the start.
const WARM_UP_MARGIN: Duration = Duration::from_secs(2);
const LINE_LIMIT: usize = 65536;
/// The loader reports a missing import as this NTSTATUS. Only vulkan-1.dll can be
/// missing: the executable's other imports are all part of Windows.
#[cfg(windows)]
const DLL_NOT_FOUND: u32 = 0xC000_0135;

/// The states of a server, the same for every server of the app (#1478).
pub use astarot_server_runner::State;

/// How far a start has come while the server prepares (#1393), for a switch that waits for it
/// to say. The stages come in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The build is chosen and asked for its devices; the server's process does not run yet.
    Launching,
    /// The process runs: it loads its model, then answers the checks and warms up.
    Loading,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Launching => "launching",
            Stage::Loading => "loading",
        }
    }

    /// The stage of a server in `state` whose process was `launched` or not.
    fn of(state: State, launched: bool) -> Option<Stage> {
        (state == State::Preparing).then_some(if launched { Stage::Loading } else { Stage::Launching })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    pub state: State,
    /// While the state is [`State::Preparing`], how far the start has come; None otherwise.
    pub stage: Option<Stage>,
    /// `http://127.0.0.1:<port>` while the server is ready.
    pub base_url: Option<String>,
    pub error_code: Option<Code>,
    pub low_latency: Option<standby::Health>,
    /// Why this start runs other than asked, for the user ([`Code::SpeechServerCpuFallback`]).
    pub notice: Option<Code>,
    /// With [`Code::SpeechServerModelUnreadable`], the file speech.cpp could not read, as the name
    /// of its field in the start options ([`UNREADABLE_FIELDS`]), never its path. None when the
    /// failure named none of them.
    pub unreadable: Option<&'static str>,
}

impl Health {
    pub(crate) fn stopped() -> Health {
        Health { state: State::Stopped, stage: None, base_url: None, error_code: None, low_latency: None, notice: None, unreadable: None }
    }
}

/// What a start loads and where it computes, as far as it has come: the resource budget counts a
/// server that runs by these, not by the settings saved since (#1971).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The model file the start loads.
    pub model: String,
    /// The device asked for until the build is chosen; then the one passed to `--device`, with
    /// `auto` and `gpu` resolved.
    pub device: String,
    /// The bundled build, once chosen; None before the choice and for a fixed executable.
    pub build: Option<Build>,
    /// For a start that asked for `auto`, once its build is chosen: whether it computes on the
    /// CPU. An `auto` start on this PC chooses the same until a GPU, a driver or a Vulkan loader
    /// comes or goes. None for a start that asked for another device, and before the choice.
    pub auto_on_cpu: Option<bool>,
}

impl Placed {
    /// Whether the start computes on the CPU: the CPU build, or the device `cpu`.
    pub fn on_cpu(&self) -> bool {
        self.build == Some(Build::Cpu) || self.device == "cpu"
    }
}

/// The fields of [`StartOptions`] that name a model file the server loads, as
/// [`Health::unreadable`] names them.
pub const UNREADABLE_FIELDS: [&str; 4] = ["model", "vad_model", "diarization_model", "voice_file"];

/// Where the executable comes from.
#[derive(Clone, Debug)]
pub enum Binary {
    /// The app's bundle folders (`build/speechcpp`, and on Linux `build/speechcpp-cpu`), each
    /// checked against the pinned hashes at each start. Which build runs is chosen per start
    /// ([`crate::builds`]).
    Bundled(Vec<PathBuf>),
    /// A given executable, unchecked and never asked for its devices. For tests.
    Fixed(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Launch {
    pub binary: Binary,
    pub environment: Environment,
    pub start_timeout: Duration,
    /// What a bundle is checked against: the pinned hashes
    /// ([`bundle::pinned`](crate::bundle::pinned)); tests give the hash of a stand-in.
    pub pins: Pins,
    /// How long a process whose end the stop's waits could not confirm may take to go
    /// ([`END_CHECK_LIMIT`]); tests shorten it.
    pub end_check_limit: Duration,
    /// For tests: while it is true, the server's process is still reported there after its cleanup
    /// ended it, as a process that is slow to end on a loaded PC (#1786). The process itself ends
    /// as any other. None in the app.
    pub slow_end: Option<Arc<AtomicBool>>,
}

impl Launch {
    pub fn bundled(bundle: impl Into<PathBuf>) -> Launch {
        Launch::bundles(vec![bundle.into()])
    }

    /// The bundles in `folders`; the first of each build that passes its check is used.
    pub fn bundles(folders: Vec<PathBuf>) -> Launch {
        Launch::of(Binary::Bundled(folders))
    }

    pub fn fixed(binary: impl Into<PathBuf>) -> Launch {
        Launch::of(Binary::Fixed(binary.into()))
    }

    fn of(binary: Binary) -> Launch {
        Launch {
            binary,
            environment: None,
            start_timeout: START_TIMEOUT,
            pins: pinned(),
            end_check_limit: END_CHECK_LIMIT,
            slow_end: None,
        }
    }

    /// The checked builds of the bundle folders; none for a fixed executable.
    pub fn builds(&self) -> Builds {
        match &self.binary {
            Binary::Bundled(folders) => Builds::find(folders, &self.pins),
            Binary::Fixed(_) => Builds::default(),
        }
    }
}

type Hook<T> = Option<Box<dyn Fn(T) + Send + Sync>>;

/// What the owner of a server is told. None of these receive server output.
#[derive(Default)]
pub struct Hooks {
    /// The server ended, for any reason. Called once, after its child is gone, or after the stop's
    /// waits when they could not confirm that and the child is looked for later
    /// ([`END_CHECK_LIMIT`]).
    pub on_end: Hook<Profile>,
    /// The server failed with this code. For the usage events.
    pub on_failure: Hook<Code>,
    /// A speech (not recognition) server listens on this port with this process id; it
    /// is told again with None when the server ends. For the audio listener monitor.
    pub on_listener: Hook<Option<(u16, u32)>>,
    /// "auto" or "gpu" was resolved to this device for this start.
    pub on_device: Hook<String>,
}

/// Why a run failed: the code its owner is told, and each cause found for it, which the run writes
/// in order. A failure has one cause, except a bundle check that passes no folder: that has one for
/// each folder ([`Builds::check`]).
struct RunFailure {
    code: Code,
    causes: Vec<DiagnosticCause>,
}

impl RunFailure {
    /// No bundle folder passed its check: why each failed, or that there was none to check.
    fn bundle(refused: Vec<DiagnosticCause>) -> RunFailure {
        let causes = if refused.is_empty() { vec![DiagnosticCause::new(BUNDLE, "no_checked_build")] } else { refused };
        RunFailure { code: Code::SpeechBundleMissingOrInvalid, causes }
    }

    /// Each cause with the code, as the diagnostic log gets them.
    fn failures(&self) -> impl Iterator<Item = Failure> + '_ {
        self.causes.iter().map(|&cause| Failure { code: self.code, cause })
    }
}

impl From<Failure> for RunFailure {
    fn from(failure: Failure) -> RunFailure {
        RunFailure { code: failure.code, causes: vec![failure.cause] }
    }
}

struct Done {
    finished: Mutex<bool>,
    changed: Condvar,
}

impl Done {
    fn new() -> Arc<Done> {
        Arc::new(Done { finished: Mutex::new(false), changed: Condvar::new() })
    }

    fn finish(&self) {
        *self.finished.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn wait(&self, timeout: Duration) -> bool {
        let finished = self.finished.lock().unwrap();
        *self.changed.wait_timeout_while(finished, timeout, |finished| !*finished).unwrap().0
    }
}

struct Shared {
    health: Health,
    options: StartOptions,
    /// The bundled build this start runs; None for a fixed executable or before the choice.
    build: Option<Build>,
    /// Whether an `auto` start computes on the CPU, once its build is chosen ([`Placed`]).
    auto_on_cpu: Option<bool>,
    started: bool,
    thread: Option<(ThreadId, JoinHandle<()>)>,
    child: Option<Arc<OwnedChild>>,
    pid: Option<u32>,
    standby: Option<Arc<LowLatencyStandby>>,
    warm_token: Option<Arc<Cancel>>,
    cleanup_ok: bool,
}

impl Shared {
    fn placed(&self) -> Placed {
        Placed { model: self.options.model.clone(), device: self.options.device.clone(), build: self.build, auto_on_cpu: self.auto_on_cpu }
    }
}

struct Inner {
    profile: Profile,
    launch: Launch,
    hooks: Hooks,
    stop: AtomicBool,
    shared: Mutex<Shared>,
    /// The run has ended and told it: its state, its child, its hooks.
    done: Arc<Done>,
    /// After `done`: the run has also written its causes, and its thread is about to return.
    written: Arc<Done>,
}

/// A server that is started at most once. A restart is a new `SpeechServer`.
pub struct SpeechServer {
    inner: Arc<Inner>,
}

impl SpeechServer {
    pub fn new(profile: Profile, options: StartOptions, launch: Launch, hooks: Hooks) -> SpeechServer {
        let shared = Shared {
            health: Health::stopped(),
            options,
            build: None,
            auto_on_cpu: None,
            started: false,
            thread: None,
            child: None,
            pid: None,
            standby: None,
            warm_token: None,
            cleanup_ok: true,
        };
        SpeechServer {
            inner: Arc::new(Inner {
                profile,
                launch,
                hooks,
                stop: AtomicBool::new(false),
                shared: Mutex::new(shared),
                done: Done::new(),
                written: Done::new(),
            }),
        }
    }

    pub fn profile(&self) -> Profile {
        self.inner.profile
    }

    /// The path of the file [`Health::unreadable`] names, from this server's own start options:
    /// the file its owner gave it, never what the server printed. None unless it failed with
    /// [`Code::SpeechServerModelUnreadable`] and named one of its fields.
    pub(crate) fn unreadable_file(&self) -> Option<String> {
        let shared = self.inner.shared.lock().unwrap();
        if shared.health.error_code != Some(Code::SpeechServerModelUnreadable) {
            return None;
        }
        let options = &shared.options;
        let path = match shared.health.unreadable? {
            "model" => &options.model,
            "vad_model" => &options.vad_model,
            "diarization_model" => &options.diarization_model,
            "voice_file" => &options.voice_file,
            _ => return None,
        };
        Some(path.clone())
    }

    pub fn health(&self) -> Health {
        self.inner.health()
    }

    /// The process id of the server, once it was launched.
    pub fn pid(&self) -> Option<u32> {
        self.inner.shared.lock().unwrap().pid
    }

    /// The device this start uses, after "auto" and "gpu" were resolved.
    pub fn device(&self) -> String {
        self.inner.shared.lock().unwrap().options.device.clone()
    }

    /// The bundled build this start runs, once chosen.
    pub fn build(&self) -> Option<Build> {
        self.inner.shared.lock().unwrap().build
    }

    /// What this start loads and where it computes, read together ([`Placed`]).
    pub fn placed(&self) -> Placed {
        self.inner.shared.lock().unwrap().placed()
    }

    pub fn start(&self) -> Result<(), Code> {
        let mut shared = self.inner.shared.lock().unwrap();
        if shared.started || self.inner.stop.load(Ordering::SeqCst) {
            return Err(Code::SpeechServerSingleUse);
        }
        shared.started = true;
        shared.health.state = State::Preparing;
        let inner = self.inner.clone();
        let name = format!("astarot-speech-{}", self.inner.profile.name());
        match std::thread::Builder::new().name(name).spawn(move || inner.run()) {
            Ok(thread) => shared.thread = Some((thread.thread().id(), thread)),
            Err(error) => {
                shared.health.state = State::Failed;
                shared.health.error_code = Some(Code::SpeechServerLaunchFailed);
                self.inner.done.finish();
                drop(shared);
                Failure::io(Code::SpeechServerLaunchFailed, LAUNCH, "thread_spawn_failed", &error).report();
                self.inner.written.finish();
                return Err(Code::SpeechServerLaunchFailed);
            }
        }
        Ok(())
    }

    /// Ask the server to end. It returns at once; `close` waits for the end.
    pub fn stop(&self) {
        let token = {
            let mut shared = self.inner.shared.lock().unwrap();
            self.inner.stop.store(true, Ordering::SeqCst);
            shared.health.base_url = None;
            if matches!(shared.health.state, State::Preparing | State::Ready) {
                shared.health.state = State::Stopping;
            }
            shared.warm_token.clone()
        };
        if let Some(token) = token {
            token.cancel();
        }
    }

    /// Stop and wait. True when the run ended within `timeout`, its hooks included, and the
    /// server's child is known to be gone. It waits for the stop's waits, not for a child they
    /// leave to be looked for later (#1786): that one is false until the child is found gone. The
    /// causes the run writes after its end do not change the answer either: its thread is joined
    /// once they are written within the time left, and is left to end by itself otherwise.
    pub fn close(&self, timeout: Duration) -> bool {
        self.stop();
        let deadline = Instant::now() + timeout;
        let (started, own_thread) = {
            let shared = self.inner.shared.lock().unwrap();
            let own = shared.thread.as_ref().is_some_and(|(id, _)| *id == std::thread::current().id());
            (shared.started, own)
        };
        let finished = !started || (!own_thread && self.inner.done.wait(timeout));
        if finished {
            let thread = self.inner.shared.lock().unwrap().thread.take();
            let left = deadline.saturating_duration_since(Instant::now());
            if let Some((_, thread)) = thread.filter(|_| self.inner.written.wait(left)) {
                let _ = thread.join();
            }
        }
        finished && self.inner.shared.lock().unwrap().cleanup_ok
    }
}

/// `\x1b[...m` colour codes removed.
fn strip_ansi(line: &[u8]) -> Vec<u8> {
    let mut clean = Vec::with_capacity(line.len());
    let mut at = 0;
    while at < line.len() {
        if line[at] == 0x1b && line.get(at + 1) == Some(&b'[') {
            let mut end = at + 2;
            while end < line.len() && (line[end].is_ascii_digit() || line[end] == b';') {
                end += 1;
            }
            if line.get(end) == Some(&b'm') {
                at = end + 1;
                continue;
            }
        }
        clean.push(line[at]);
        at += 1;
    }
    clean
}

/// speech.cpp prints a failure as "speech: <category>: ..." or "speech: <category> (<option>): ...".
/// Three categories have a next step of their own for the user ([`EngineCode::code`]): `model_file`
/// is a model file it cannot read ("cannot read <path> as a GGUF file", "cannot read the tensor
/// <name> of <path>; the file is shorter than its header says"), which a download again fixes
/// (#517), unless the line says that a later speech.cpp reads the file or that this one runs no
/// model of its kind ([`model_file_code`], #2006).
fn engine_failure(line: &[u8]) -> Option<Code> {
    match EngineCode::of_line(line)? {
        EngineCode::ModelFile => Some(model_file_code(line)),
        engine => engine.code(),
    }
}

/// The reason of a server that ended after the Linux loader said `libvulkan.so` is missing.
const LOADER_MISSING: &str = "vulkan_loader_missing";

/// Which model file of `options` a `model_file` failure names (#517): the field whose path the
/// line holds, the longest when one path holds another. speech.cpp writes the path as it was
/// given. Only the field's name leaves here; the line and the path go nowhere.
fn unreadable_field(line: &[u8], options: &StartOptions) -> Option<&'static str> {
    let paths = [&options.model, &options.vad_model, &options.diarization_model, &options.voice_file];
    UNREADABLE_FIELDS
        .into_iter()
        .zip(paths)
        .filter(|(_, path)| !path.is_empty() && line.windows(path.len()).any(|window| window == path.as_bytes()))
        .max_by_key(|(_, path)| path.len())
        .map(|(field, _)| field)
}

/// The Linux dynamic loader could not find the Vulkan loader the Vulkan build links:
/// "<path>: error while loading shared libraries: libvulkan.so.1: cannot open shared object
/// file: ...". The same next step as a missing vulkan-1.dll on Windows.
fn vulkan_loader_missing(line: &[u8]) -> Option<Code> {
    const MARK: &[u8] = b"error while loading shared libraries: libvulkan.so";
    line.windows(MARK.len()).any(|window| window == MARK).then_some(Code::SpeechServerVulkanMissing)
}

/// The port in "API at http://127.0.0.1:<port>/v1", which ends the line or precedes a ";".
fn ready_port(line: &[u8]) -> Option<Result<u16, Code>> {
    const MARK: &[u8] = b"API at http://127.0.0.1:";
    (0..line.len().saturating_sub(MARK.len())).find_map(|at| {
        let rest = line[at..].strip_prefix(MARK)?;
        let digits = rest.iter().take(5).take_while(|byte| byte.is_ascii_digit()).count();
        let after = rest[digits..].strip_prefix(b"/v1")?;
        if digits == 0 || !(after.is_empty() || after[0] == b';') {
            return None;
        }
        let port: u32 = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
        Some(u16::try_from(port).ok().filter(|port| *port != 0).ok_or(Code::SpeechServerProtocol))
    })
}

/// Numeric loopback only, with a total request deadline even for slow headers.
fn get_json(port: u16, path: &str, deadline: Instant) -> Result<Value, Failure> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or(Failure::new(Code::SpeechServerStartTimeout, READY, "deadline_passed"))?
        .min(Duration::from_millis(500));
    let response = request(port, "GET", path, None, Body::Keep(65536), Instant::now() + remaining, None)
        .map_err(|error| Failure::io(Code::SpeechServerReadiness, READY, "request_failed", &error))?;
    if response.status != 200 {
        let cause = DiagnosticCause::new(READY, "status").with(Detail::HttpStatus(response.status));
        return Err(Failure { code: Code::SpeechServerReadiness, cause });
    }
    serde_json::from_slice(&response.body).map_err(|_| Failure::new(Code::SpeechServerReadiness, READY, "not_json"))
}

impl Inner {
    fn health(&self) -> Health {
        let shared = self.shared.lock().unwrap();
        let mut health = shared.health.clone();
        health.low_latency = shared.standby.as_ref().map(|standby| standby.health());
        // The process id is there once the process was launched.
        health.stage = Stage::of(health.state, shared.pid.is_some());
        health
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn arguments(&self, options: &StartOptions) -> Vec<String> {
        arguments(options)
    }

    /// The server answered on `port`: check what it serves, then warm it up off this thread.
    fn ready(
        self: &Arc<Self>,
        port: u16,
        deadline: Instant,
        warm: &mut Option<(JoinHandle<()>, Arc<Done>)>,
    ) -> Result<(), Failure> {
        if get_json(port, "/health", deadline)? != serde_json::json!({"status": "ok"}) {
            return Err(Failure::new(Code::SpeechServerReadiness, READY, "health_not_ok"));
        }
        if self.stopping() {
            return Ok(());
        }
        let unlisted = Failure::new(Code::SpeechServerModelTasks, READY, "tasks_unlisted");
        let models = get_json(port, "/v1/models", deadline)?;
        let rows = models.get("data").and_then(Value::as_array).ok_or(unlisted)?;
        let mut tasks = rows
            .iter()
            .map(|row| row.get("speech")?.get("task")?.as_str())
            .collect::<Option<Vec<_>>>()
            .ok_or(unlisted)?;
        let (low_latency, diarization) = {
            let shared = self.shared.lock().unwrap();
            (shared.options.low_latency, !shared.options.diarization_model.is_empty())
        };
        let mut expected = self.profile.spec().capability.tasks().to_vec();
        // A file in the diarization field that is another kind of model fails here.
        if self.profile.recognizes() && diarization {
            expected.push("diarization");
        }
        tasks.sort_unstable();
        expected.sort_unstable();
        if tasks != expected {
            return Err(Failure::new(Code::SpeechServerModelTasks, READY, "tasks_mismatch"));
        }
        if !self.profile.recognizes() {
            if let (Some(hook), Some(pid)) = (&self.hooks.on_listener, self.shared.lock().unwrap().pid) {
                hook(Some((port, pid)));
            }
        }
        if low_latency {
            let speech = &rows[0]["speech"];
            let device = speech.get("device").and_then(Value::as_str).unwrap_or("CPU");
            // Only a profile that may have a standby, with the model it was made for, on a GPU.
            let architecture = speech.get("architecture").and_then(Value::as_str);
            let unsupported = self.profile.spec().low_latency.is_none_or(|needed| architecture != Some(needed));
            if unsupported || device.eq_ignore_ascii_case("cpu") {
                let reason = if unsupported { "model_unsupported" } else { "on_cpu" };
                return Err(Failure::new(Code::SpeechServerLowLatencyRequiresGpuIrodori, READY, reason));
            }
            self.shared.lock().unwrap().standby = Some(Arc::new(LowLatencyStandby::new(port)));
        }
        // This thread has to keep reading the child's output and watching for its exit
        // while the warm-up runs, and that can take many seconds.
        let (inner, rows, done) = (self.clone(), rows.clone(), Done::new());
        let finished = done.clone();
        let name = format!("astarot-speech-warm-{}", self.profile.name());
        let thread = std::thread::Builder::new().name(name).spawn(move || {
            inner.finish_start(port, &rows, deadline);
            finished.finish();
        });
        let thread = thread.map_err(|error| Failure::io(Code::SpeechServerLaunchFailed, LAUNCH, "thread_spawn_failed", &error))?;
        *warm = Some((thread, done));
        Ok(())
    }

    fn finish_start(&self, port: u16, models: &[Value], deadline: Instant) {
        let token = Arc::new(Cancel::new());
        {
            let mut shared = self.shared.lock().unwrap();
            shared.warm_token = Some(token.clone());
            if self.stopping() {
                token.cancel();
            }
        }
        let limit = deadline.checked_duration_since(Instant::now()).and_then(|left| left.checked_sub(WARM_UP_MARGIN));
        // Only the first real request pays for a warm-up that failed.
        warm_up(self.profile, port, models, &token, limit);
        let standby = self.shared.lock().unwrap().standby.clone().filter(|_| !self.stopping());
        if let Some(standby) = &standby {
            let _ = standby.start();
        }
        {
            let mut shared = self.shared.lock().unwrap();
            shared.warm_token = None;
            let alive = shared.child.as_ref().is_some_and(|child| child.running());
            if !self.stopping() && alive {
                shared.health.state = State::Ready;
                shared.health.base_url = Some(format!("http://127.0.0.1:{port}"));
            }
        }
        // Once the start is told: a slow write holds it up no more.
        if let Some(standby) = standby {
            standby.report_start_failure();
        }
    }

    /// The executable a start runs: the fixed one, or the bundled build chosen for the device asked
    /// for. None once the run is stopped.
    fn binary(&self) -> Result<Option<PathBuf>, RunFailure> {
        let folders = match &self.launch.binary {
            Binary::Fixed(binary) => return Ok(Some(binary.clone())),
            Binary::Bundled(folders) => folders,
        };
        let (builds, refused) = Builds::check(folders, &self.launch.pins);
        if builds.is_empty() {
            return Err(RunFailure::bundle(refused));
        }
        if self.stopping() {
            return Ok(None);
        }
        // Asked here, at each start: an external GPU may have been plugged in or out,
        // and a Vulkan loader or driver installed or removed.
        let asked = self.shared.lock().unwrap().options.device.clone();
        let choice = choose(&builds, &asked, |binary| device_rows(binary, &self.launch.environment))
            .map_err(|code| Failure::new(code, BUNDLE, "no_checked_build"))?;
        {
            let mut shared = self.shared.lock().unwrap();
            shared.build = Some(choice.build);
            shared.health.notice = choice.notice;
            shared.options.device = choice.device.clone();
            shared.auto_on_cpu = (asked == "auto").then(|| shared.placed().on_cpu());
        }
        if choice.device != asked {
            if let Some(hook) = &self.hooks.on_device {
                hook(choice.device);
            }
        }
        Ok(Some(choice.binary))
    }

    /// Starts `binary` and watches it until it ends or the run is stopped. `deadline` is the
    /// start's, counted from before the build was chosen.
    fn watch(
        self: &Arc<Self>,
        binary: PathBuf,
        deadline: Instant,
        warm: &mut Option<(JoinHandle<()>, Arc<Done>)>,
        lines: &mut Option<Receiver<Vec<u8>>>,
    ) -> Result<(), Failure> {
        if self.stopping() {
            return Ok(());
        }
        let options = self.shared.lock().unwrap().options.clone();
        let mut launch = command(&binary, &self.launch.environment);
        launch.args(self.arguments(&options)).stdout(Stdio::null()).stderr(Stdio::piped());
        // Owned by this thread, which watches it until it ends (`run` ends it).
        let launched = OwnedChild::spawn(launch).map_err(|error| Failure::io(Code::SpeechServerLaunchFailed, LAUNCH, "spawn_failed", &error));
        let child = Arc::new(launched?);
        let stderr = child.take_stderr();
        {
            let mut shared = self.shared.lock().unwrap();
            shared.pid = Some(child.id());
            shared.child = Some(child.clone());
        }

        // The pipe is read on its own thread: a read of it cannot be bounded in time.
        let (sender, receiver) = sync_channel::<Vec<u8>>(64);
        let reader = std::thread::Builder::new().name("astarot-speech-output".into()).spawn(move || {
            let Some(mut stderr) = stderr else { return };
            let mut block = [0u8; 8192];
            while let Ok(read) = stderr.read(&mut block) {
                if read == 0 || sender.send(block[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        if let Err(error) = &reader {
            return Err(Failure::io(Code::SpeechServerLaunchFailed, LAUNCH, "thread_spawn_failed", error));
        }
        let receiver = lines.insert(receiver);

        let mut exit_error = Code::SpeechServerExited;
        // Why it ended, for the log: speech.cpp's own code for the failure it printed, or the
        // Linux loader's, the same line that chose `exit_error`.
        let mut ended = "exited";
        let mut pending: Vec<u8> = Vec::new();
        let mut open = true;
        while !self.stopping() {
            let status = child.try_wait().map_err(|error| Failure::io(Code::SpeechServerLaunchFailed, LAUNCH, "wait_failed", &error))?;
            let exited = status.is_some();
            let is_ready = self.shared.lock().unwrap().health.state == State::Ready;
            if !exited && !is_ready && Instant::now() >= deadline {
                // Before or after the server said where it listens.
                let reason = if warm.is_some() { "warming_up" } else { "not_listening" };
                return Err(Failure::new(Code::SpeechServerStartTimeout, READY, reason));
            }
            #[cfg(windows)]
            if status.is_some_and(|status| status.code() == Some(DLL_NOT_FOUND as i32)) {
                exit_error = Code::SpeechServerVulkanMissing;
            }
            if exited {
                // A fast failure can exit before the first read. Take a bounded amount
                // of what it wrote, including its final partial line.
                let until = Instant::now() + Duration::from_millis(500);
                while open && pending.len() <= LINE_LIMIT {
                    match receiver.recv_timeout(until.saturating_duration_since(Instant::now())) {
                        Ok(data) => pending.extend(data),
                        Err(_) => break,
                    }
                }
                if !pending.is_empty() && !pending.ends_with(b"\n") {
                    pending.push(b'\n');
                }
            } else if open {
                match receiver.recv_timeout(Duration::from_millis(50)) {
                    Ok(data) => pending.extend(data),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => open = false,
                }
            } else {
                // The server closed its error stream and still runs: only its exit is left to see.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                let mut line: Vec<u8> = pending.drain(..=end).collect();
                line.pop();
                if line.len() > LINE_LIMIT {
                    return Err(Failure::new(Code::SpeechServerProtocol, OUTPUT, "line_too_long"));
                }
                let mut line = strip_ansi(&line);
                while line.last() == Some(&b'\r') {
                    line.pop();
                }
                // Only the fixed engine's error category is mapped, and for `model_file` which of
                // its three codes the line is (#2006). The line itself, which can contain local
                // model paths or input, goes nowhere.
                let engine = EngineCode::of_line(&line);
                if let Some(code) = engine_failure(&line).or_else(|| vulkan_loader_missing(&line)) {
                    if exit_error != Code::SpeechServerOutOfMemory {
                        exit_error = code;
                        ended = engine.map_or(LOADER_MISSING, EngineCode::as_str);
                    }
                    if code == Code::SpeechServerModelUnreadable {
                        let mut shared = self.shared.lock().unwrap();
                        let field = unreadable_field(&line, &shared.options);
                        shared.health.unreadable = shared.health.unreadable.or(field);
                    }
                } else if let Some(engine) = engine.filter(|_| exit_error == Code::SpeechServerExited) {
                    // A failure with no code of its own: the server ends as `speech_server_exited`,
                    // and the log says which it was.
                    ended = engine.as_str();
                }
                if exited || self.shared.lock().unwrap().health.state == State::Ready || warm.is_some() {
                    continue;
                }
                if let Some(port) = ready_port(&line) {
                    let port = port.map_err(|code| Failure::new(code, OUTPUT, "port_invalid"))?;
                    self.ready(port, deadline, warm)?;
                }
            }
            if pending.len() > LINE_LIMIT {
                return Err(Failure::new(Code::SpeechServerProtocol, OUTPUT, "line_too_long"));
            }
            if let Some(status) = status {
                return Err(Failure { code: exit_error, cause: DiagnosticCause::exit(LAUNCH, ended, status) });
            }
        }
        Ok(())
    }

    fn run(self: Arc<Self>) {
        let mut warm = None;
        let mut lines = None;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), RunFailure> {
            let deadline = Instant::now() + self.launch.start_timeout;
            let Some(binary) = self.binary()? else { return Ok(()) };
            Ok(self.watch(binary, deadline, &mut warm, &mut lines)?)
        }));
        let watched = match outcome {
            Ok(result) => result.err(),
            Err(_) => Some(Failure::new(Code::SpeechServerLaunchFailed, LAUNCH, "panicked").into()),
        };
        // The limit of a later check of the child counts from here.
        let cleanup = Instant::now();

        // End the warm-up first: it holds a request to the child that is about to go.
        let token = self.shared.lock().unwrap().warm_token.clone();
        if let Some(token) = token {
            token.cancel();
        }
        if let Some((thread, done)) = warm.take() {
            if done.wait(Duration::from_secs(1)) {
                let _ = thread.join();
            }
        }
        let (standby, child, listened) = {
            let shared = self.shared.lock().unwrap();
            (shared.standby.clone(), shared.child.clone(), !self.profile.recognizes() && shared.pid.is_some())
        };
        if listened {
            if let Some(hook) = &self.hooks.on_listener {
                hook(None);
            }
        }
        let standby_closed = standby.is_none_or(|standby| standby.end(Duration::from_secs(1)));
        let ending = child.map(|child| Ending { child, held: self.launch.slow_end.clone() });
        let ended = ending.as_ref().is_none_or(|ending| ending.end(Duration::from_secs(1)));
        drop(lines);
        // Only the child is left: it is looked for after the stop's waits instead of making them
        // longer, and the end is settled then (#1786).
        let later = ending.filter(|_| standby_closed && !ended);
        // What the diagnostic log is told, in order, once the end has been told.
        let mut causes = Vec::new();
        let failure = {
            let mut shared = self.shared.lock().unwrap();
            shared.cleanup_ok = standby_closed && ended;
            let stopped = self.stopping();
            // What a run that was stopped saw is the stop's doing, not a failure.
            causes.extend(watched.iter().filter(|_| !stopped).flat_map(RunFailure::failures));
            // A child looked for later says why only if it is not found gone (`settle_end`).
            if !ended && later.is_none() {
                causes.push(Failure::new(Code::SpeechServerCleanupUnconfirmed, CLEANUP, "child_not_ended"));
            }
            if !standby_closed {
                causes.push(Failure::new(Code::SpeechServerCleanupUnconfirmed, CLEANUP, "standby_not_closed"));
            }
            let failure = if !shared.cleanup_ok && later.is_none() {
                Some(Code::SpeechServerCleanupUnconfirmed)
            } else if stopped {
                None
            } else {
                watched.as_ref().map(|failed| failed.code)
            };
            // A stop is still stopping while its child is looked for; a failure says itself at once.
            shared.health.state = match failure {
                Some(_) => State::Failed,
                None if later.is_some() => State::Stopping,
                None => State::Stopped,
            };
            shared.health.base_url = None;
            shared.health.error_code = failure;
            failure
        };
        if let (Some(code), Some(hook)) = (failure, &self.hooks.on_failure) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hook(code)));
        }
        if let Some(hook) = &self.hooks.on_end {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hook(self.profile))).is_err() {
                let mut shared = self.shared.lock().unwrap();
                shared.health.state = State::Failed;
                shared.health.error_code = Some(Code::SpeechServerNotificationFailed);
                causes.push(Failure::new(Code::SpeechServerNotificationFailed, HOOKS, "on_end_panicked"));
            }
        }
        if let Some(ending) = later {
            causes.extend(self.check_end_later(ending, cleanup + self.launch.end_check_limit));
        }
        self.done.finish();
        // The child goes before the causes are written, so that a thread a `close` leaves to end
        // by itself does not keep it. Its drop kills one that could not be ended, after the lock is
        // let go: a `close` waits for that lock.
        let child = self.shared.lock().unwrap().child.take();
        drop(child);
        // The thread's last step, once the end was told to all (the state, the hooks, a `close`).
        // A slow write changes no answer: a `close` joins this thread only once it has written,
        // within its time limit (`docs/spec/error-convention.md`, "Causes").
        for failure in causes {
            failure.report();
        }
        self.written.finish();
    }

    /// Looks for the child on a thread of its own until it is gone or `limit` has passed, and
    /// settles the end then (#1786). Without that thread the end is not confirmed, and why is
    /// returned for the run to write with its own causes.
    fn check_end_later(self: &Arc<Self>, ending: Ending, limit: Instant) -> Option<Failure> {
        let inner = self.clone();
        let name = format!("astarot-speech-end-{}", self.profile.name());
        let checking = std::thread::Builder::new().name(name).spawn(move || {
            let unconfirmed = inner.settle_end(ending.gone_by(limit));
            // The child goes before the cause is written, as at the end of a run; the thread's
            // last step is the write, once the end was told.
            drop(ending);
            if let Some(failure) = unconfirmed {
                failure.report();
            }
        });
        match checking {
            Ok(_) => None,
            Err(_) => self.settle_end(false),
        }
    }

    /// The end of a child looked for after the stop's waits: a stop that found it `gone` has
    /// stopped, and a failure stays as it said. A child still there at the limit fails the server
    /// as an end that cannot be confirmed, until the app restarts; why is returned for the
    /// diagnostic log.
    fn settle_end(&self, gone: bool) -> Option<Failure> {
        {
            let mut shared = self.shared.lock().unwrap();
            shared.cleanup_ok = gone;
            if !gone {
                shared.health.state = State::Failed;
                shared.health.error_code = Some(Code::SpeechServerCleanupUnconfirmed);
            } else if shared.health.state == State::Stopping {
                shared.health.state = State::Stopped;
            }
        }
        if let (false, Some(hook)) = (gone, &self.hooks.on_failure) {
            let unconfirmed = Code::SpeechServerCleanupUnconfirmed;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hook(unconfirmed)));
        }
        (!gone).then_some(Failure::new(Code::SpeechServerCleanupUnconfirmed, CLEANUP, "child_not_gone_by_limit"))
    }
}

/// The child of a server at the end of its run (#1786).
struct Ending {
    child: Arc<OwnedChild>,
    /// [`Launch::slow_end`]: while it is true, the child is reported there.
    held: Option<Arc<AtomicBool>>,
}

impl Ending {
    /// Ends the child within the stop's waits ([`OwnedChild::end`]). False while it is not known
    /// to be gone.
    fn end(&self, grace: Duration) -> bool {
        self.child.end(grace) && self.gone()
    }

    /// Whether the child has ended and been reaped.
    fn gone(&self) -> bool {
        let held = self.held.as_ref().is_some_and(|held| held.load(Ordering::SeqCst));
        !held && matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Looks for the child every [`END_CHECK_EVERY`] until it is gone or `limit` has passed. A
    /// child found gone counts as gone, also when a late look finds it so after the limit.
    fn gone_by(&self, limit: Instant) -> bool {
        loop {
            if self.gone() {
                return true;
            }
            let left = limit.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(END_CHECK_EVERY.min(left));
        }
    }
}

/// The shortest speech the detection model of a server counts, in ms (decision 85 of
/// `docs/internals/core-integration.md`): Python's VAD took 64 ms; speech.cpp's default is
/// 250 ms, which left short replies unrecognised.
pub const MIN_SPEECH_MS: u32 = 64;

/// The command line of `speech serve` for `options`.
fn arguments(options: &StartOptions) -> Vec<String> {
    let mut args = vec!["serve".to_owned(), options.model.clone()];
    for model in [&options.vad_model, &options.diarization_model] {
        if !model.is_empty() {
            args.push(model.clone());
        }
    }
    args.extend(["--host", "127.0.0.1", "--port", "0", "--device"].map(str::to_owned));
    args.push(options.device.clone());
    if !options.vad_model.is_empty() {
        args.extend(["--min-speech-duration-ms".to_owned(), MIN_SPEECH_MS.to_string()]);
    }
    if !options.voice_file.is_empty() {
        args.extend(["--add-voice".to_owned(), format!("custom={}", options.voice_file)]);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_preparing_server_has_a_stage_and_its_process_moves_it_to_loading() {
        assert_eq!(Stage::of(State::Preparing, false), Some(Stage::Launching));
        assert_eq!(Stage::of(State::Preparing, true), Some(Stage::Loading));
        for state in [State::Stopped, State::Ready, State::Stopping, State::Failed] {
            assert_eq!((Stage::of(state, false), Stage::of(state, true)), (None, None), "{state:?}");
        }
        assert!(Stage::Launching < Stage::Loading);
        assert_eq!((Stage::Launching.name(), Stage::Loading.name()), ("launching", "loading"));
    }

    #[test]
    fn a_server_with_a_detection_model_counts_speech_from_64_ms() {
        // Decision 85 (c): the VAD of realtime captions and of the recorder.
        let options = |vad: &str| StartOptions { model: "/m/asr.gguf".into(), vad_model: vad.into(), device: "auto".into(), ..Default::default() };
        let with_vad = arguments(&options("/m/vad.gguf"));
        assert_eq!(with_vad[..3], ["serve", "/m/asr.gguf", "/m/vad.gguf"]);
        let at = with_vad.iter().position(|a| a == "--min-speech-duration-ms").expect("the option");
        assert_eq!(with_vad[at + 1], "64");
        // A server without one (speech, or recognition alone) is started as before.
        assert!(!arguments(&options("")).iter().any(|a| a == "--min-speech-duration-ms"));
    }

    #[test]
    fn the_ready_line_gives_its_port_and_nothing_else_does() {
        assert_eq!(ready_port(b"    API at http://127.0.0.1:8080/v1; Ctrl-C stops the server"), Some(Ok(8080)));
        assert_eq!(ready_port(b"API at http://127.0.0.1:65535/v1"), Some(Ok(65535)));
        assert_eq!(ready_port(b"API at http://127.0.0.1:0/v1"), Some(Err(Code::SpeechServerProtocol)));
        assert_eq!(ready_port(b"API at http://127.0.0.1:70000/v1"), Some(Err(Code::SpeechServerProtocol)));
        assert_eq!(ready_port(b"API at http://127.0.0.1:8080/v1/models"), None);
        assert_eq!(ready_port(b"API at http://127.0.0.1:808080/v1"), None);
        assert_eq!(ready_port(b"API at http://192.168.0.2:8080/v1"), None);
        assert_eq!(ready_port(b""), None);
    }

    #[test]
    fn only_the_three_engine_categories_are_mapped() {
        assert_eq!(engine_failure(b"speech: out_of_memory: cannot allocate"), Some(Code::SpeechServerOutOfMemory));
        assert_eq!(engine_failure(b"speech: device (--device): no device"), Some(Code::SpeechServerDeviceFailed));
        assert_eq!(engine_failure(b"speech: device: failed"), Some(Code::SpeechServerDeviceFailed));
        assert_eq!(engine_failure(b"speech: devices: x"), None);
        assert_eq!(engine_failure(b"note speech: device: x"), None);
        assert_eq!(engine_failure(b"speech: model: x"), None);
        // The lines speech.cpp 0.11.2 to 0.18.0 print for a file that is not GGUF and for one cut short.
        assert_eq!(
            engine_failure(b"speech: model_file: cannot read /m/asr.gguf as a GGUF file; check that it is a model file and that the download is complete"),
            Some(Code::SpeechServerModelUnreadable)
        );
        assert_eq!(
            engine_failure(b"speech: model_file: cannot read the tensor encoder.2.weight of /m/vad.gguf; the file is shorter than its header says"),
            Some(Code::SpeechServerModelUnreadable)
        );
        assert_eq!(engine_failure(b"speech: model_files: x"), None);
        // The lines speech.cpp 0.15.0 printed for files a later release reads and for kinds it does
        // not run (#2006), checked against the bundled binary with GGUF headers made for it.
        assert_eq!(
            engine_failure(b"speech: model_file: /m/tts.gguf has layout 99 of irodori-tts, which speech.cpp 9.9.9 and later read; this is 0.15.0"),
            Some(Code::SpeechServerModelTooNew)
        );
        assert_eq!(
            engine_failure(b"speech: model_file: /m/asr.gguf is a model of future-family, which this build of speech.cpp does not run; it runs qwen3-asr, silero-vad"),
            Some(Code::SpeechServerModelUnsupported)
        );
        assert_eq!(
            engine_failure(b"speech: model_file: /m/llama.gguf is a file of llama and has no speech.layout: it was written for another program, and speech.cpp reads only its own files; use a model file for speech.cpp from its Hugging Face repository, or a voice file made with speech voice"),
            Some(Code::SpeechServerModelUnsupported)
        );
        // A file that cannot be opened at all is another category, which the settings' check finds first.
        assert_eq!(engine_failure(b"speech: io: cannot open /m/asr.gguf; check the path and that the file can be read"), None);
    }

    #[test]
    fn an_unreadable_file_is_named_by_its_field_and_never_by_its_path() {
        let options = StartOptions {
            model: "/m/a.gguf".into(),
            vad_model: "/m/a.gguf.vad.gguf".into(),
            diarization_model: "/m/日本語 v1.gguf".into(),
            device: "auto".into(),
            ..Default::default()
        };
        let line = |path: &str| format!("speech: model_file: cannot read {path} as a GGUF file; check that it is a model file").into_bytes();
        assert_eq!(unreadable_field(&line("/m/a.gguf"), &options), Some("model"));
        // One path holds the other: the longer one is the file.
        assert_eq!(unreadable_field(&line("/m/a.gguf.vad.gguf"), &options), Some("vad_model"));
        let cut = "speech: model_file: cannot read the tensor x of /m/日本語 v1.gguf; the file is shorter than its header says";
        assert_eq!(unreadable_field(cut.as_bytes(), &options), Some("diarization_model"));
        assert_eq!(unreadable_field(&line("/other/x.gguf"), &options), None);
        // An empty field names nothing, though every line holds "".
        assert_eq!(unreadable_field(&line("/other/x.gguf"), &StartOptions::default()), None);
    }

    #[test]
    fn a_missing_vulkan_loader_on_linux_is_named() {
        let line = b"/opt/vrct-vox/_internal/build/speechcpp/speech: error while loading shared libraries: \
                     libvulkan.so.1: cannot open shared object file: No such file or directory";
        assert_eq!(vulkan_loader_missing(line), Some(Code::SpeechServerVulkanMissing));
        assert_eq!(vulkan_loader_missing(b"speech: error while loading shared libraries: libstdc++.so.6"), None);
        assert_eq!(vulkan_loader_missing(b""), None);
    }

    #[test]
    fn colour_codes_are_removed() {
        assert_eq!(strip_ansi(b"\x1b[31mspeech: device: x\x1b[0m"), b"speech: device: x");
        assert_eq!(strip_ansi(b"\x1b[1;31ma\x1b[K"), b"a\x1b[K");
    }
}
