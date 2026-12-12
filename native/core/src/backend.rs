//! One run of the backend: start-up, the requests, and the end ([`mainloop.py`]).
//!
//! [`Backend::start`] reads the settings, starts the workers and runs the start-up sequence on
//! its own thread; endpoints marked "wait" answer 423 inside until it ends. Lines from the UI go
//! to [`Backend::write_line`]; answers and notifications come out through the [`Sink`]. The run
//! ends when the watchdog is not fed, when the UI's input closes, or when the host stops it;
//! the sink then hears the exit code, as the UI heard a sidecar process end.
//!
//! [`mainloop.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/mainloop.py

use crate::config::{Config, Environment};
use crate::controller::{self, Core, Services};
use crate::dispatch::{self, Dispatcher, Output};
use crate::log::Log;
use crate::protocol::ReplyTo;
use crate::ui_snapshot::{Feed, Observer, UiSnapshot};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The exit code of a run whose start-up stopped on an internal error (a panic, or no thread to
/// run it on). It is the code a Rust program that panics ends with, so the UI can name it.
pub const STARTUP_FAILED_EXIT: i32 = 101;
/// The exit code of a run whose start-up did not end within [`Options::startup_limit`].
pub const STARTUP_TIMEOUT_EXIT: i32 = 124;
/// How long the start-up may take before the run is ended and the UI told. The engines are
/// checked at the same time, each with its own network timeout, so this is far beyond a slow
/// start; it is there for a start-up that hangs, so the UI does not say "starting" for ever.
pub const STARTUP_LIMIT: Duration = Duration::from_secs(180);

/// Where the backend's lines and its end go.
#[derive(Clone)]
pub struct Sink {
    /// One answer or notification, as one line of JSON.
    pub line: Arc<dyn Fn(String) + Send + Sync>,
    /// The run ended, with the code a process would have ended with.
    pub exit: Arc<dyn Fn(i32) + Send + Sync>,
}

pub struct Options {
    pub env: Environment,
    /// A host may supply a Quick Chat shortcut if the saved bindings leave it free.
    /// Tauri leaves this unset, so only CPUI consumes the one-time migration.
    pub quick_chat_default: Option<fn(&Value) -> Option<Value>>,
    pub workers: usize,
    /// The watchdog's timeout and check interval; `None` runs without it.
    pub watchdog: Option<(Duration, Duration)>,
    /// How long a graceful stop may take before the run is ended anyway.
    pub grace: Duration,
    /// How long the start-up may take before the run ends with [`STARTUP_TIMEOUT_EXIT`];
    /// `None` waits for it however long it takes.
    pub startup_limit: Option<Duration>,
    /// Write `process.log` and `error.log` under the settings folder.
    pub logs: bool,
    /// Write `process.log` after what is there instead of emptying it: for a run started again
    /// after a failed one, whose record would otherwise be lost.
    pub continue_logs: bool,
    pub services: Services,
    /// Who hears each change the windows can see, numbered (`ui_snapshot`, #1352): the shell.
    pub ui_observer: Option<Observer>,
    /// The generation before this run's first change. The shell gives the last one it heard, so
    /// the generations grow across runs.
    pub first_generation: u64,
}

impl Options {
    pub fn new(env: Environment) -> Self {
        Self {
            env,
            quick_chat_default: None,
            workers: dispatch::DEFAULT_WORKER_COUNT,
            watchdog: Some((astarot_ops::watchdog::TIMEOUT, astarot_ops::watchdog::INTERVAL)),
            grace: Duration::from_secs(30),
            startup_limit: Some(STARTUP_LIMIT),
            logs: true,
            continue_logs: false,
            services: Services::default(),
            ui_observer: None,
            first_generation: 0,
        }
    }
}

struct LineOutput {
    sink: Sink,
    log: Arc<Log>,
    /// Numbers each line and tells the shell of it (#1352).
    feed: Arc<Feed>,
    /// Hears that a line went out: what the switches need may have changed (#1333). Set once
    /// the core is made, which is after this output.
    readiness: std::sync::OnceLock<Arc<controller::readiness::Watch>>,
}

impl Output for LineOutput {
    fn answer(&self, status: u16, endpoint: Option<&str>, result: &Value) {
        self.answer_for(status, endpoint, result, &ReplyTo::default());
    }

    fn answer_for(&self, status: u16, endpoint: Option<&str>, result: &Value, to: &ReplyTo) {
        self.log.response(status, endpoint, result);
        let line = crate::protocol::response_line_for(status, endpoint, result, to);
        self.feed.send(line, status, endpoint, to.origin.as_ref(), &*self.sink.line);
        // After the line, with no lock of the feed held: the watch only notes it.
        if let Some(readiness) = self.readiness.get() {
            readiness.poke();
        }
    }

    fn received(&self, endpoint: &str, data: &Value) {
        let mut record = serde_json::Map::new();
        record.insert("receive_data".into(), data.clone());
        self.log.step(endpoint, Some(&Value::Object(record)));
    }

    fn note(&self, text: &str) {
        self.log.step(text, None);
    }
}

struct Inner {
    core: Arc<Core>,
    dispatcher: Arc<Dispatcher>,
    sink: Sink,
    feed: Arc<Feed>,
    grace: Duration,
    ending: AtomicBool,
    /// Set when the end begins, so that it happens once.
    exit_code: Mutex<Option<i32>>,
    /// Set when the end is over: the log written and the sink told. [`Backend::wait`] waits for it.
    ended: Mutex<Option<i32>>,
    exited: Condvar,
    /// Where the start-up sequence is. Set and read under its lock together with `ending`, so a
    /// start-up that ends at its deadline either opens or is stopped, not both.
    startup: Mutex<Startup>,
    startup_changed: Condvar,
}

/// Where the start-up sequence ([`Core::init`]) is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Startup {
    /// It runs.
    Running,
    /// It ended and the endpoints opened.
    Opened,
    /// It ended and the endpoints stay closed: the run was stopped meanwhile (its deadline passed,
    /// or the host ended it), or it stopped on an internal error.
    Closed,
}

/// A running backend.
#[derive(Clone)]
pub struct Backend {
    inner: Arc<Inner>,
}

impl Backend {
    pub fn start(options: Options, sink: Sink) -> Backend {
        let logs = options.env.state_dir.join("logs");
        let log = Arc::new(match (options.logs, options.continue_logs) {
            (false, _) => Log::disabled(),
            (true, false) => Log::new(&logs),
            (true, true) => Log::continuing(&logs),
        });
        log.step("Start Initialization", None);
        log.step(&crate::shipped_libraries::use_libraries(&options.env.app_dir, &options.env.state_dir), None);
        let store = (options.services.secret_store)(&options.env);
        let config = Config::open_for_host(options.env.clone(), store, options.quick_chat_default);
        let feed = Arc::new(Feed::new(Arc::clone(&config), options.ui_observer, options.first_generation));
        let output = Arc::new(LineOutput { sink: sink.clone(), log: Arc::clone(&log), feed: Arc::clone(&feed), readiness: std::sync::OnceLock::new() });
        let core = Core::new(config, Arc::clone(&log), output.clone(), options.services);
        let _ = output.readiness.set(Arc::clone(core.readiness_watch()));
        let routes = controller::routes(&core);
        let stamp_core = Arc::clone(&core);
        let stamp: dispatch::Stamp = Arc::new(move |endpoint, data| stamp_core.stamp(endpoint, data));
        let dispatcher = Dispatcher::new(routes, output, Some(stamp));
        dispatcher.start(options.workers);
        let inner = Arc::new(Inner {
            core: Arc::clone(&core),
            dispatcher: Arc::clone(&dispatcher),
            sink,
            feed,
            grace: options.grace,
            ending: AtomicBool::new(false),
            exit_code: Mutex::new(None),
            ended: Mutex::new(None),
            exited: Condvar::new(),
            startup: Mutex::new(Startup::Running),
            startup_changed: Condvar::new(),
        });
        let backend = Backend { inner };
        if let Some((timeout, interval)) = options.watchdog {
            let weak = Arc::downgrade(&backend.inner);
            core.start_watchdog(timeout, interval, Arc::new(move || {
                if let Some(inner) = weak.upgrade() {
                    Backend { inner }.escalate("The UI stopped feeding the watchdog; stopping");
                }
            }));
        }
        let starter = backend.clone();
        let spawned = std::thread::Builder::new().name("backend_init".into()).spawn(move || starter.run_startup());
        if spawned.is_err() {
            backend.startup_failed("The start-up thread could not be started");
            return backend;
        }
        if let Some(limit) = options.startup_limit {
            let watcher = backend.clone();
            // Without this thread a start-up that hangs is not ended, as before.
            let _ = std::thread::Builder::new().name("backend_init_deadline".into()).spawn(move || watcher.watch_startup(limit));
        }
        backend
    }

    /// The start-up sequence, then the endpoints open. A panic in it ends the run with
    /// [`STARTUP_FAILED_EXIT`], so the UI shows why it cannot start instead of "starting" for
    /// ever. Only a fixed line is logged: a panic's message may quote what the user said.
    fn run_startup(&self) {
        let core = &self.inner.core;
        if std::panic::catch_unwind(AssertUnwindSafe(|| core.init(&self.inner.dispatcher))).is_err() {
            self.startup_failed("The start-up stopped on an internal error");
            return;
        }
        {
            let mut startup = self.startup();
            // Open `WAIT` endpoints before advertising readiness so `is_ready()` and
            // `wait_ready()` never return `true` while `WAIT` endpoints still reject with 423.
            // A `/run/shutdown` during the start-up stops the core but does not end the run, so
            // the core decides too, in turn with recording a stop: a request held for the
            // start-up, such as a server's switch, would otherwise run on the stopped core and
            // open what it stopped.
            let opened = !self.inner.ending.load(Ordering::SeqCst)
                && core.open_unless_stopping(|| self.inner.dispatcher.open());
            if !opened {
                // Stopped meanwhile, or past its deadline: the endpoints stay closed.
                *startup = Startup::Closed;
                self.inner.startup_changed.notify_all();
                return;
            }
            *startup = Startup::Opened;
            self.inner.startup_changed.notify_all();
        }
        // The windows hear that the core is ready, after the start-up's own line.
        self.inner.feed.set_ready(true);
        if std::panic::catch_unwind(AssertUnwindSafe(|| core.after_init())).is_err() {
            core.log().error("The work after the start-up stopped on an internal error");
        }
    }

    fn startup_failed(&self, why: &str) {
        self.inner.core.log().error(why);
        self.finish(STARTUP_FAILED_EXIT, true);
        *self.startup() = Startup::Closed;
        self.inner.startup_changed.notify_all();
    }

    /// The start-up's state, under its lock.
    fn startup(&self) -> std::sync::MutexGuard<'_, Startup> {
        self.inner.startup.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Ends the run when the start-up has not ended after `limit`.
    fn watch_startup(&self, limit: Duration) {
        let startup = self.startup();
        let (startup, _) = self.inner.startup_changed
            .wait_timeout_while(startup, limit, |startup| *startup == Startup::Running && !self.inner.ending.load(Ordering::SeqCst))
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.end_past_deadline(startup);
    }

    /// The start-up's deadline passes now. Unless the start-up has ended or the run is ending
    /// already, the run ends with [`STARTUP_TIMEOUT_EXIT`]; a start-up that goes on stops at its
    /// next check and starts nothing more. The deadline's watcher does the same once
    /// [`Options::startup_limit`] has passed. A test calls it to pass the deadline at the moment it
    /// chooses, instead of after a time (#1073).
    pub fn pass_startup_deadline(&self) {
        self.end_past_deadline(self.startup());
    }

    /// Decides under the start-up's lock, which the caller hands over: a start-up that has not
    /// ended by then cannot open the endpoints after the deadline was seen.
    fn end_past_deadline(&self, startup: std::sync::MutexGuard<'_, Startup>) {
        if *startup != Startup::Running || self.inner.ending.swap(true, Ordering::SeqCst) {
            return;
        }
        drop(startup);
        self.inner.core.log().error("The start-up did not end in time; stopping");
        self.finish(STARTUP_TIMEOUT_EXIT, true);
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.inner.core
    }

    pub fn dispatcher(&self) -> &Arc<Dispatcher> {
        &self.inner.dispatcher
    }

    /// Whether the start-up sequence (`core.init`) has completed and `WAIT` endpoints are open.
    pub fn is_ready(&self) -> bool {
        *self.startup() == Startup::Opened && !self.inner.ending.load(Ordering::SeqCst)
    }

    /// Waits up to `timeout` for the start-up sequence to complete, returning `true` once ready
    /// or `false` if the run ended or the timeout elapsed first.
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        let startup = self.startup();
        let (startup, _) = self
            .inner
            .startup_changed
            .wait_timeout_while(startup, timeout, |startup| {
                *startup == Startup::Running && !self.inner.ending.load(Ordering::SeqCst)
            })
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *startup == Startup::Opened && !self.inner.ending.load(Ordering::SeqCst)
    }

    /// Waits up to `timeout` until the start-up sequence has ended, whether it opened the
    /// endpoints or not, and says whether it has. A start-up the run was stopped during goes on to
    /// its next check and stops there; a test waits for that before it looks at what the start-up
    /// started (#1073).
    pub fn wait_startup_ended(&self, timeout: Duration) -> bool {
        let startup = self.startup();
        let (startup, _) = self
            .inner
            .startup_changed
            .wait_timeout_while(startup, timeout, |startup| *startup == Startup::Running)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *startup != Startup::Running
    }

    /// Sends one endpoint request in-process using the standard wire framing.
    pub fn send_request(&self, endpoint: &str, data: Option<&Value>) {
        self.write_line(&crate::protocol::request_line(endpoint, data));
    }

    /// The core's state as the windows show it, now (`ui_snapshot`, #1352). With `settings`, and
    /// once the core is ready, it holds every `/get/data/` read the start-up sends, read now: what
    /// the settings window shows when it opens. The reads are made after the generation is read, so
    /// a change after it may already show in them; a window takes the changes after the generation
    /// all the same, and they say no less than the reads.
    pub fn ui_snapshot(&self, settings: bool) -> UiSnapshot {
        let (generation, slices) = self.inner.feed.current();
        let settings = (settings && slices.status.ready).then(|| self.inner.core.snapshot_of(self.inner.dispatcher.routes()));
        UiSnapshot { generation, slices, settings }
    }

    /// One line from the UI.
    pub fn write_line(&self, line: &str) {
        if self.inner.ending.load(Ordering::SeqCst) {
            return;
        }
        self.inner.dispatcher.receive_line(line);
    }

    /// The UI's input closed: stop as the watchdog would, without waiting for it. Nothing is
    /// done if a stop was already asked for.
    pub fn close_input(&self) {
        if self.inner.core.shutdown_requested() {
            return;
        }
        self.escalate("The UI input closed; stopping");
    }

    /// Stops the run now, as when the host ends the process.
    pub fn kill(&self) {
        self.finish(-1, true);
    }

    /// [`Backend::kill`], then waits up to `limit` until the core has stopped what it ran, saved
    /// the settings and written its log. A new run on the same settings folder starts only after
    /// that, so it finds the ports free, its settings are not overwritten by the old run's last
    /// save, and the old run's lines come before its own. False when the stop or the log took
    /// longer: the old run's last lines may then come after the new run's.
    pub fn kill_and_wait(&self, limit: Duration) -> bool {
        self.kill();
        let deadline = Instant::now() + limit;
        let core = Arc::clone(&self.inner.core);
        let (done, stopped) = std::sync::mpsc::channel();
        // A second shutdown returns once the first one, already running, has finished.
        let spawned = std::thread::Builder::new().name("backend_stop_wait".into()).spawn(move || {
            core.shutdown();
            // The old run's last lines go before the new run's in a log it continues (#1797), in
            // what is left of the same limit.
            let written = core.log().flush(deadline.saturating_duration_since(Instant::now()));
            let _ = done.send(written);
        });
        spawned.is_ok() && stopped.recv_timeout(limit).unwrap_or(false)
    }

    /// The graceful stop with a hard deadline (`escalateShutdown`), once.
    pub fn escalate(&self, why: &str) {
        if self.inner.ending.swap(true, Ordering::SeqCst) {
            return;
        }
        // The stop runs on another thread below; the start-up sees it from now (#1073).
        self.inner.core.request_shutdown();
        self.inner.core.log().step(why, None);
        let deadline = self.clone();
        let grace = self.inner.grace;
        std::thread::spawn(move || {
            std::thread::sleep(grace);
            deadline.finish(1, false);
        });
        let graceful = self.clone();
        std::thread::spawn(move || {
            graceful.inner.core.shutdown();
            graceful.finish(0, false);
        });
    }

    fn finish(&self, code: i32, stop_core: bool) {
        {
            let mut exit = self.inner.exit_code.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if exit.is_some() {
                return;
            }
            *exit = Some(code);
        }
        {
            // Under the start-up lock, so the deadline's watcher cannot miss it and wakes at once.
            let _startup = self.startup();
            if stop_core {
                // The stop runs on another thread below. A start-up that goes on sees it from
                // now, before anyone hears the end, and starts nothing more at its next check
                // (#1073). Without this it saw the stop only once that thread had started.
                self.inner.core.request_shutdown();
            }
            self.inner.ending.store(true, Ordering::SeqCst);
            self.inner.startup_changed.notify_all();
        }
        if stop_core {
            let core = Arc::clone(&self.inner.core);
            std::thread::spawn(move || core.shutdown());
        }
        // A start-up that panicked may leave a lock poisoned; the UI must still hear the end.
        let closed = std::panic::catch_unwind(AssertUnwindSafe(|| {
            self.inner.dispatcher.stop(Duration::from_secs(2));
            self.inner.core.close();
        }));
        if closed.is_err() {
            self.inner.core.log().error("The run could not be closed cleanly");
        }
        // The log writes on threads of its own (#1797): what it was handed reaches the files before
        // anyone hears the end, as the process may exit then. A disk that stalls holds the end up
        // for the limit at most.
        self.inner.core.log().flush(crate::log::FLUSH_LIMIT);
        // Before the end: a window that hears the end knows the core is no longer ready.
        self.inner.feed.set_ready(false);
        (self.inner.sink.exit)(code);
        *self.inner.ended.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(code);
        self.inner.exited.notify_all();
    }

    /// The exit code once the run has ended: its log written, as far as [`crate::log::FLUSH_LIMIT`]
    /// allowed, and the sink told. A caller may end the process then.
    pub fn wait(&self, timeout: Duration) -> Option<i32> {
        let ended = self.inner.ended.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (ended, _) = self.inner.exited.wait_timeout_while(ended, timeout, |code| code.is_none())
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *ended
    }
}
