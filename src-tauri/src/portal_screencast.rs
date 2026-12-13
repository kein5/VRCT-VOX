//! Sharing a window for chat reading or a window or monitor for Talk AI.
//!
//! On Wayland the desktop asks the user to choose a source. Each caller has
//! its own portal session and PipeWire helper (`native/screen-capture`).
//! Chat reading starts through `screencast_start`. The Rust reader in
//! `native/ocr-runtime/src/capture/portal.rs` reads the latest frame.
//! Talk AI calls `open_talk_screen` and always asks for a fresh selection.
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::fd::OwnedFd;
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use zbus::{OwnedVariant, Variant};
use zbus::Proxy;

use crate::code::{Code, failed};
use astarot_platform::wait::wait_until;
use astarot_error_codes::UiErrorCode;
use astarot_platform::portal::{self, DESKTOP, Event, Feature, Signals};

const INTERFACE: &str = Feature::ScreenCast.interface();
const HELPER: &str = "astarot-screen-capture";
/// Where window sharing fails, in the app's log.
const ORIGIN: &str = "app.screencast";
/// The folder, private to this process and the helper it starts, where the helper writes the
/// newest frame and chat reading reads it (`$XDG_RUNTIME_DIR/astarot/vr-panel-<pid>`). It held the
/// VR panel's frames too until #1491 handed those over in the process; the names stay.
pub const DIRECTORY_ENV: &str = astarot_app_identity::env::VR_PANEL_DIR;
/// The core reads this file in the directory [`prepare`] made.
const FRAME_NAME: &str = "screen-frame";
const SOURCE_MONITOR: u32 = 1;
const SOURCE_WINDOW: u32 = 2;
const CURSOR_HIDDEN: u32 = 1;
/// The desktop keeps the permission until the user revokes it there.
const PERSIST_UNTIL_REVOKED: u32 = 2;
const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
/// The user chooses a window in the desktop's dialog.
const DIALOG_TIMEOUT: Duration = Duration::from_secs(180);
const STREAM_TIMEOUT: Duration = Duration::from_secs(10);
/// Chat reading looks at the window about once a second; more frames are only copied and dropped.
const FRAME_INTERVAL_MS: u32 = 250;
const TOKEN_LIMIT: usize = 512;

/// What `screencast_start` answers: the token that restores this choice next time, if the desktop gave one.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Started {
    restore_token: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct Support {
    supported: bool,
    active: bool,
}

#[derive(Clone, Serialize)]
struct Ended {
    reason: &'static str,
}

struct Running {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

#[derive(Default)]
pub struct Screencast(Mutex<Option<Running>>);

impl Screencast {
    /// Asks the current sharing to end. Returns at once; `take` waits for it.
    fn cancel(&self) {
        if let Ok(current) = self.0.lock() {
            if let Some(running) = current.as_ref() {
                running.stop.store(true, Ordering::Release);
            }
        }
    }

    fn take(&self) -> Option<Running> {
        self.0.lock().ok()?.take()
    }

    fn active(&self) -> bool {
        self.0.lock().is_ok_and(|current| current.as_ref().is_some_and(|running| !running.thread.is_finished()))
    }
}

/// One start or stop at a time, so a new sharing never overlaps the helper of the previous one.
static SERIAL: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// A saved token is sent back only when it looks like one; anything else means "ask the user".
fn usable_token(token: Option<&str>) -> Option<&str> {
    token.filter(|token| !token.is_empty() && token.len() <= TOKEN_LIMIT && !token.chars().any(char::is_control))
}

#[derive(Clone, Copy)]
enum Selection<'a> {
    OcrWindow(Option<&'a str>),
    TalkWindow,
    TalkMonitor,
}

impl Selection<'_> {
    fn source(self) -> u32 {
        match self {
            Selection::OcrWindow(_) | Selection::TalkWindow => SOURCE_WINDOW,
            Selection::TalkMonitor => SOURCE_MONITOR,
        }
    }
}

/// The options of `SelectSources`: one window, no pointer in the picture, and a permission the desktop remembers.
/// `version` and `cursor_modes` are what this desktop's portal says it supports.
fn select_options<'a>(handle_token: &'a str, version: u32, cursor_modes: u32, selection: Selection<'a>) -> HashMap<&'static str, Variant<'a>> {
    let mut options = HashMap::from([
        ("handle_token", Variant::from(handle_token)),
        ("types", Variant::from(selection.source())),
        ("multiple", Variant::from(false)),
    ]);
    if cursor_modes & CURSOR_HIDDEN != 0 {
        options.insert("cursor_mode", Variant::from(CURSOR_HIDDEN));
    }
    // Restoring a choice exists from version 4 on; an older portal rejects the unknown options.
    if version >= 4 && let Selection::OcrWindow(restore_token) = selection {
        options.insert("persist_mode", Variant::from(PERSIST_UNTIL_REVOKED));
        if let Some(token) = usable_token(restore_token) {
            options.insert("restore_token", Variant::from(token));
        }
    }
    options
}

fn text(results: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
    results.get(key).and_then(|value| value.try_clone().ok()).and_then(|value| String::try_from(value).ok())
}

/// The PipeWire node of the shared window and the token for next time, from a `Start` response.
fn started(results: &HashMap<String, OwnedVariant>) -> Result<(u32, Started), Code> {
    let streams = results.get("streams")
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| Vec::<(u32, HashMap<String, OwnedVariant>)>::try_from(value).ok())
        .ok_or(Code::PortalRequestFailed)?;
    // One window was asked for (`multiple` is false).
    let (node, _) = streams.first().ok_or(Code::PortalRequestFailed)?;
    let restore_token = text(results, "restore_token").filter(|token| usable_token(Some(token)).is_some());
    Ok((*node, Started { restore_token }))
}

/// Where the helper may be: next to the packaged backend (the archive keeps it beside the app, the
/// AppImage under `usr/lib/astarot` while the app is in `usr/bin`), or in the checkout a
/// development build came from.
fn helper_candidates(executable: &Path, checkout: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(directory) = executable.parent() {
        candidates.push(directory.join("_internal/build").join(HELPER));
        if let Some(prefix) = directory.parent() {
            candidates.push(prefix.join("lib").join(astarot_app_identity::LINUX_PACKAGE.current()).join("_internal/build").join(HELPER));
        }
    }
    if let Some(checkout) = checkout {
        candidates.push(checkout.join("build").join(HELPER));
    }
    candidates
}

fn helper_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let checkout = if cfg!(debug_assertions) { Path::new(env!("CARGO_MANIFEST_DIR")).parent() } else { None };
    helper_candidates(&executable, checkout).into_iter().find(|path| path.is_file())
}

fn directory_for(runtime: &Path, process: u32) -> PathBuf {
    runtime.join("astarot").join(format!("vr-panel-{process}"))
}

/// Directories of processes that no longer exist (a crash leaves one behind).
fn stale_directories(parent: &Path, alive: impl Fn(u32) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else { return Vec::new() };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let process = name.to_str()?.strip_prefix("vr-panel-")?.parse::<u32>().ok()?;
            (!alive(process)).then(|| entry.path())
        })
        .collect()
}

/// Chooses the private directory and tells the core about it. Call before the
/// core starts; without a runtime directory a window cannot be shared.
pub fn prepare() -> Option<PathBuf> {
    // A value inherited from elsewhere would point the core at someone else's files.
    // SAFETY: run() calls this first, before Tauri or the core start any other thread.
    unsafe { std::env::remove_var(DIRECTORY_ENV) };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|path| path.is_absolute())?;
    let directory = directory_for(&runtime, std::process::id());
    let parent = directory.parent()?;
    DirBuilder::new().recursive(true).mode(0o700).create(parent).ok()?;
    for stale in stale_directories(parent, |process| Path::new(&format!("/proc/{process}")).exists()) {
        let _ = std::fs::remove_dir_all(stale);
    }
    let _ = std::fs::remove_dir_all(&directory);
    DirBuilder::new().mode(0o700).create(&directory).ok()?;
    // SAFETY: run() calls this first, before Tauri or the core start any other thread.
    unsafe { std::env::set_var(DIRECTORY_ENV, &directory) };
    Some(directory)
}

/// Removes the directory when the app ends: the last shared frame must not outlive the app.
pub fn cleanup() {
    if let Some(directory) = std::env::var_os(DIRECTORY_ENV) {
        let _ = std::fs::remove_dir_all(directory);
    }
}

fn frame_path() -> Option<PathBuf> {
    let directory = std::env::var_os(DIRECTORY_ENV).map(PathBuf::from)?;
    directory.is_dir().then(|| directory.join(FRAME_NAME))
}

#[derive(Debug, PartialEq)]
enum HelperLine {
    Streaming,
    Failed(String),
}

/// What one line of the helper's stderr means. PipeWire may print lines of its own there.
fn helper_line(line: &str) -> Option<HelperLine> {
    let line = line.trim_end();
    if line == "streaming" {
        return Some(HelperLine::Streaming);
    }
    let reason = line.strip_prefix("screen_capture_")?;
    let plain = !reason.is_empty() && reason.len() <= 48 && reason.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_');
    plain.then(|| HelperLine::Failed(reason.to_owned()))
}

/// Why a sharing that was running is over, as the page is told. `None` when the app itself ended it.
/// "ended": the window was closed or the user stopped sharing from the desktop. "failed": something broke.
fn end_reason(stop_requested: bool, session_closed: bool, helper_failure: Option<&str>) -> Option<&'static str> {
    if stop_requested {
        None
    } else if session_closed || helper_failure == Some("stream_ended") {
        Some("ended")
    } else {
        Some("failed")
    }
}

struct Helper {
    child: Child,
    /// The helper stops when this end of its stdout pipe closes.
    lifeline: Option<ChildStdout>,
    lines: mpsc::Receiver<HelperLine>,
    frame: PathBuf,
}

impl Helper {
    fn start(program: &Path, remote: OwnedFd, node: u32, frame: &Path) -> Result<Self, Code> {
        let mut command = Command::new(program);
        command.arg(std::process::id().to_string())
            .arg(node.to_string())
            .arg(frame)
            .arg(FRAME_INTERVAL_MS.to_string())
            // The portal's PipeWire connection becomes the helper's stdin; nothing else is inherited by number.
            .stdin(Stdio::from(remote))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Inside the AppImage the app runs with its bundled libraries first; the helper loads the
        // host's PipeWire, with the rest of the host's environment (#924, item 22).
        astarot_app_identity::appimage::restore_host_environment(&mut command);
        let mut child = command.spawn().map_err(failed(Code::ScreencastHelperFailed, ORIGIN, "start_helper"))?;
        let lifeline = child.stdout.take();
        let (sender, lines) = mpsc::channel();
        if let Some(stderr) = child.stderr.take() {
            let reader = std::thread::Builder::new().name("astarot-screen-capture-log".into()).spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let Some(parsed) = helper_line(&line) else { continue };
                    if let HelperLine::Failed(reason) = &parsed {
                        crate::startup_log(&format!("Window sharing helper stopped: {reason}"));
                    }
                    if sender.send(parsed).is_err() {
                        break;
                    }
                }
            });
            if let Err(error) = reader {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed(Code::ScreencastHelperFailed, ORIGIN, "helper_log_thread")(error));
            }
        }
        Ok(Self { child, lifeline, lines, frame: frame.to_owned() })
    }

    /// Waits until frames can flow.
    fn wait_streaming(&mut self, check: impl Fn() -> Result<(), Code>) -> Result<(), Code> {
        let deadline = Instant::now() + STREAM_TIMEOUT;
        loop {
            check()?;
            match self.lines.recv_timeout(Duration::from_millis(50)) {
                Ok(HelperLine::Streaming) => return Ok(()),
                Ok(HelperLine::Failed(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Code::ScreencastHelperFailed),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
                return Err(Code::ScreencastHelperFailed);
            }
            if Instant::now() >= deadline {
                return Err(Code::ScreencastStreamTimeout);
            }
        }
    }

    /// The reason the helper gave when it has stopped on its own.
    fn stopped(&mut self) -> Option<String> {
        let mut failure = None;
        while let Ok(line) = self.lines.try_recv() {
            if let HelperLine::Failed(reason) = line {
                failure = Some(reason);
            }
        }
        if failure.is_none() && !matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
            return None;
        }
        // The reason is written just before the helper exits; give the reader a moment for it.
        let failure = failure.or_else(|| match self.lines.recv_timeout(Duration::from_millis(200)) {
            Ok(HelperLine::Failed(reason)) => Some(reason),
            _ => None,
        });
        Some(failure.unwrap_or_else(|| "exited".to_owned()))
    }

    fn stop(&mut self) {
        // Closing the lifeline lets the helper mark the frame file as over and remove it.
        self.lifeline = None;
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // A killed helper leaves its file; the backend must not keep reading the last picture.
        let _ = std::fs::remove_file(&self.frame);
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

enum Signal {
    Nothing,
    /// The desktop closed our session: the window is gone, or the user stopped sharing there.
    Closed,
    /// The portal, its desktop backend or the bus went away.
    Lost,
}

struct Portal {
    bus: portal::Portal,
    streams: Signals,
}

impl Portal {
    fn open(check: &dyn Fn() -> Result<(), Code>) -> Result<Self, Code> {
        let (bus, streams) = portal::Portal::open(Feature::ScreenCast, || Instant::now() + SETUP_TIMEOUT,
            &|| check().map_err(|_| portal::Error::Cancelled))?;
        if !bus.registered() {
            crate::startup_log("Window sharing: the portal did not accept the app id");
        }
        Ok(Self { bus, streams })
    }

    fn property(&self, deadline: Instant, check: &dyn Fn() -> Result<(), Code>, name: &str) -> Result<Option<u32>, Code> {
        Ok(wait_until(deadline, check, async {
            Proxy::new(self.bus.connection(), self.bus.destination(), DESKTOP, INTERFACE).await?.get_property::<u32>(name).await
        })?.ok())
    }

    /// Asks the user for a window (or restores the remembered one) and returns its PipeWire node,
    /// the connection to read it with, and the token for next time.
    fn share(&mut self, check: &dyn Fn() -> Result<(), Code>, selection: Selection<'_>) -> Result<(u32, OwnedFd, Started), Code> {
        let setup = Instant::now() + SETUP_TIMEOUT;
        let version = self.property(setup, check, "version")?.ok_or(Code::ScreencastUnsupported)?;
        let sources = self.property(setup, check, "AvailableSourceTypes")?.unwrap_or(0);
        if version < 1 || sources & selection.source() == 0 {
            return Err(Code::ScreencastUnsupported);
        }
        let cursor_modes = if version >= 2 { self.property(setup, check, "AvailableCursorModes")?.unwrap_or(0) } else { 0 };

        let active = || check().map_err(|_| portal::Error::Cancelled);
        let session = self.bus.create_session(setup, &active)?;

        let token = self.bus.token();
        let options = select_options(&token, version, cursor_modes, selection);
        self.bus.request(Instant::now() + SETUP_TIMEOUT, &active, "SelectSources", &token, &(&session, options))?;

        let token = self.bus.token();
        let options = HashMap::from([("handle_token", Variant::from(token.as_str()))]);
        let results = self.bus.request(Instant::now() + DIALOG_TIMEOUT, &active, "Start", &token, &(&session, "", options))?;
        let (node, started) = started(&results)?;

        let reply = wait_until(Instant::now() + SETUP_TIMEOUT, check, self.bus.connection().call_method(
            Some(self.bus.destination()), DESKTOP, Some(INTERFACE), "OpenPipeWireRemote",
            &(&session, HashMap::<&str, Variant>::new()),
        ))?.map_err(failed(Code::PortalRequestFailed, ORIGIN, "pipewire_remote"))?;
        let remote: zbus::OwnedFd = reply.body().deserialize().map_err(failed(Code::PortalRequestFailed, ORIGIN, "pipewire_remote_answer"))?;
        self.bus.identify_backends();
        Ok((node, remote.into(), started))
    }

    /// Looks at the bus for a moment. Never blocks longer than `slice`.
    fn poll(&mut self, slice: Duration) -> Signal {
        match wait_until(Instant::now() + slice, || Ok::<_, Code>(()), self.streams.next_event()) {
            Ok(Event::Lost) => Signal::Lost,
            Ok(Event::Closed) => Signal::Closed,
            _ => Signal::Nothing,
        }
    }
}

/// One sharing, from the request to its end. Runs on its own thread, which is also the parent the
/// helper is tied to: when this thread ends, the kernel ends the helper.
fn run(app: AppHandle, program: PathBuf, frame: PathBuf, restore_token: Option<String>, stop: Arc<AtomicBool>,
    reply: mpsc::Sender<Result<Started, Code>>) {
    let check = || if stop.load(Ordering::Acquire) { Err(Code::PortalCancelled) } else { Ok(()) };
    let opened = Portal::open(&check).and_then(|mut portal| {
        let (node, remote, started) = portal.share(&check, Selection::OcrWindow(restore_token.as_deref()))?;
        // Declared after the portal, so the helper stops first when both go away.
        let mut helper = Helper::start(&program, remote, node, &frame)?;
        helper.wait_streaming(check)?;
        Ok((portal, helper, started))
    });
    let (mut portal, mut helper) = match opened {
        Ok((portal, helper, started)) => {
            // Nobody is waiting for the answer any more (the page went away): do not keep sharing.
            if reply.send(Ok(started)).is_err() {
                return;
            }
            (portal, helper)
        }
        Err(code) => {
            let _ = reply.send(Err(code));
            return;
        }
    };
    let reason = loop {
        if stop.load(Ordering::Acquire) {
            break end_reason(true, false, None);
        }
        if let Some(failure) = helper.stopped() {
            break end_reason(false, false, Some(&failure));
        }
        match portal.poll(Duration::from_millis(200)) {
            Signal::Nothing => {}
            Signal::Closed => break end_reason(false, true, None),
            Signal::Lost => break end_reason(false, false, None),
        }
    };
    drop(helper);
    drop(portal);
    if let Some(reason) = reason {
        crate::startup_log(&format!("Window sharing is over: {reason}"));
        let _ = app.emit_to("main", "screencast-ended", Ended { reason });
        // The settings window's chat reading section shows the sharing too (#1236).
        let _ = app.emit_to(crate::settings_window::LABEL, "screencast-ended", Ended { reason });
    }
}

/// One monitor or window chosen in the desktop's own dialog for a Talk AI session. The portal
/// permission is never restored or written to settings. Dropping the screen worker closes
/// its own helper and portal session, independently of chat reading.
struct TalkScreen {
    reader: astarot_core::controller::talk_ai::SharedWindowCapture,
    helper: Helper,
    portal: Portal,
    error: &'static str,
}

impl astarot_core::controller::talk_ai::ScreenReader for TalkScreen {
    fn frame(&mut self) -> Result<Option<astarot_core::controller::talk_ai::BgrImage>, &'static str> {
        if self.helper.stopped().is_some() || !matches!(self.portal.poll(Duration::from_millis(1)), Signal::Nothing) {
            return Err(self.error);
        }
        self.reader.capture().map_err(|_| self.error)
    }
}

pub(crate) fn open_talk_screen(source: &str, stop: &AtomicBool) -> Result<Box<dyn astarot_core::controller::talk_ai::ScreenReader>, &'static str> {
    use astarot_core::controller::talk_ai::{SharedWindowCapture, open_native_screen};

    let kind = match source {
        "monitor" if crate::quick_chat::wayland_session() => Selection::TalkMonitor,
        "window" if crate::quick_chat::wayland_session() => Selection::TalkWindow,
        _ => return open_native_screen(source, stop),
    };
    let error = if matches!(kind, Selection::TalkMonitor) { UiErrorCode::TalkMonitorUnavailable } else { UiErrorCode::TalkWindowUnavailable }.as_str();
    static NEXT_FRAME: AtomicU64 = AtomicU64::new(0);
    let name = format!("talk-screen-{}", NEXT_FRAME.fetch_add(1, Ordering::Relaxed));
    let frame = frame_path().ok_or(error)?.with_file_name(name);
    let program = helper_path().ok_or(error)?;
    let check = || if stop.load(Ordering::Acquire) { Err(Code::PortalCancelled) } else { Ok(()) };
    let open = || {
        let mut portal = Portal::open(&check)?;
        let (node, remote, _) = portal.share(&check, kind)?;
        let mut helper = Helper::start(&program, remote, node, &frame)?;
        helper.wait_streaming(check)?;
        Ok::<_, Code>(TalkScreen { reader: SharedWindowCapture::new(Some(frame)), helper, portal, error })
    };
    open().map(|monitor| Box::new(monitor) as Box<dyn astarot_core::controller::talk_ai::ScreenReader>)
        .map_err(|_| error)
}

async fn finish(state: &Screencast) {
    state.cancel();
    if let Some(running) = state.take() {
        let _ = tauri::async_runtime::spawn_blocking(move || running.thread.join()).await;
    }
}

/// Whether the button for sharing a window belongs on this desktop, and whether a window is shared now.
#[tauri::command]
pub fn screencast_support(window: WebviewWindow, state: State<'_, Screencast>) -> Result<Support, Code> {
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::ScreencastForbidden);
    }
    Ok(Support { supported: crate::quick_chat::wayland_session(), active: state.active() })
}

/// Asks the desktop to share one window with chat reading. Call only on the user's request: the
/// button in the settings, or turning chat reading on where a window was shared before.
/// A sharing that is already running is replaced.
#[tauri::command]
pub async fn screencast_start(window: WebviewWindow, app: AppHandle, state: State<'_, Screencast>, restore_token: Option<String>)
    -> Result<Started, Code> {
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::ScreencastForbidden);
    }
    if !crate::quick_chat::wayland_session() {
        return Err(Code::ScreencastUnavailable);
    }
    let frame = frame_path().ok_or(Code::ScreencastUnavailable)?;
    let program = helper_path().ok_or(Code::ScreencastHelperMissing)?;
    // A request that is still waiting for its dialog gives way to this one.
    state.cancel();
    let _serial = SERIAL.lock().await;
    finish(&state).await;

    let stop = Arc::new(AtomicBool::new(false));
    let (reply, result) = mpsc::channel();
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new().name("astarot-portal-screencast".into())
            .spawn(move || run(app, program, frame, restore_token, stop, reply))
            .map_err(failed(Code::ScreencastUnavailable, ORIGIN, "share_thread"))?
    };
    *state.0.lock().map_err(|_| Code::ScreencastUnavailable)? = Some(Running { stop: stop.clone(), thread });
    // Kept in the command future: when the caller goes away before the answer, the request and
    // anything it has started are given up.
    struct StopOnDrop(Arc<AtomicBool>, bool);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            if !self.1 {
                self.0.store(true, Ordering::Release);
            }
        }
    }
    let mut guard = StopOnDrop(stop, false);
    let limit = SETUP_TIMEOUT * 4 + DIALOG_TIMEOUT + STREAM_TIMEOUT;
    let answer = tauri::async_runtime::spawn_blocking(move || result.recv_timeout(limit))
        .await
        .map_err(failed(Code::PortalUnavailable, ORIGIN, "wait_share"))?;
    let started = answer.map_err(|_| Code::PortalTimeout)??;
    guard.1 = true;
    Ok(started)
}

/// Ends the sharing: the helper stops and the desktop is told the session is over.
#[tauri::command]
pub async fn screencast_stop(window: WebviewWindow, state: State<'_, Screencast>) -> Result<(), Code> {
    if !crate::settings_window::main_or_settings(window.label()) {
        return Err(Code::ScreencastForbidden);
    }
    state.cancel();
    let _serial = SERIAL.lock().await;
    finish(&state).await;
    Ok(())
}

/// The app is exiting: end the sharing before the process goes away.
pub fn shutdown<R: tauri::Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<Screencast>() else { return };
    state.cancel();
    if let Some(running) = state.take() {
        let _ = running.thread.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_directories_of_dead_processes_are_stale() {
        let parent = std::env::temp_dir().join(format!("vrct-vr-panel-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        for name in ["vr-panel-10", "vr-panel-20", "vr-panel-x", "other"] {
            std::fs::create_dir_all(parent.join(name)).unwrap();
        }
        let stale = stale_directories(&parent, |process| process == 10);
        assert_eq!(stale, vec![parent.join("vr-panel-20")]);
        assert_eq!(directory_for(Path::new("/run/user/1000"), 42), Path::new("/run/user/1000/astarot/vr-panel-42"));
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn talk_ai_asks_for_one_new_source_and_never_persists_the_permission() {
        for (selection, source) in [
            (Selection::TalkWindow, SOURCE_WINDOW),
            (Selection::TalkMonitor, SOURCE_MONITOR),
        ] {
            let options = select_options("t1", 5, 1, selection);
            assert_eq!(options["types"], Variant::from(source));
            assert_eq!(options["multiple"], Variant::from(false));
            assert!(!options.contains_key("persist_mode"));
            assert!(!options.contains_key("restore_token"));
        }
    }

    fn results(entries: Vec<(&str, Variant<'_>)>) -> HashMap<String, OwnedVariant> {
        entries.into_iter().map(|(key, value)| (key.to_owned(), OwnedVariant::try_from(value).unwrap())).collect()
    }

    fn streams(nodes: &[u32]) -> Variant<'static> {
        let streams: Vec<(u32, HashMap<String, Variant<'static>>)> = nodes.iter()
            .map(|node| (*node, HashMap::from([("source_type".to_owned(), Variant::from(SOURCE_WINDOW))])))
            .collect();
        Variant::from(streams)
    }

    #[test]
    fn asks_for_one_window_without_the_pointer_and_remembers_the_choice() {
        let options = select_options("t1", 5, 7, Selection::OcrWindow(Some("saved")));
        assert_eq!(options["handle_token"], Variant::from("t1"));
        assert_eq!(options["types"], Variant::from(2u32));
        assert_eq!(options["multiple"], Variant::from(false));
        assert_eq!(options["cursor_mode"], Variant::from(1u32));
        assert_eq!(options["persist_mode"], Variant::from(2u32));
        assert_eq!(options["restore_token"], Variant::from("saved"));
        assert_eq!(options.len(), 6);
    }

    #[test]
    fn leaves_out_what_the_desktop_does_not_support() {
        // No saved token: the desktop asks, and still remembers the answer.
        let first = select_options("t1", 4, 1, Selection::OcrWindow(None));
        assert!(first.contains_key("persist_mode") && !first.contains_key("restore_token"));
        // Before version 4 there is no restoring; an unknown option would fail the request.
        let old = select_options("t1", 3, 1, Selection::OcrWindow(Some("saved")));
        assert!(!old.contains_key("persist_mode") && !old.contains_key("restore_token"));
        // The pointer can only be embedded or sent as metadata here: say nothing rather than ask for it.
        assert!(!select_options("t1", 5, 6, Selection::OcrWindow(None)).contains_key("cursor_mode"));
        // A token that is not one is not sent.
        assert!(!select_options("t1", 5, 1, Selection::OcrWindow(Some(""))).contains_key("restore_token"));
    }

    #[test]
    fn only_plain_tokens_are_used() {
        assert_eq!(usable_token(Some("0b3c9f2e-token")), Some("0b3c9f2e-token"));
        assert_eq!(usable_token(None), None);
        assert_eq!(usable_token(Some("")), None);
        assert_eq!(usable_token(Some("a\nb")), None);
        let long = "x".repeat(TOKEN_LIMIT + 1);
        assert_eq!(usable_token(Some(&long)), None);
        assert_eq!(usable_token(Some(&long[..TOKEN_LIMIT])), Some(&long[..TOKEN_LIMIT]));
    }

    #[test]
    fn a_start_response_names_the_node_and_the_next_token() {
        let response = results(vec![("streams", streams(&[57])), ("restore_token", Variant::from("next"))]);
        assert_eq!(started(&response), Ok((57, Started { restore_token: Some("next".into()) })));
        // The desktop may not hand out a token (the user chose not to be remembered).
        let once = results(vec![("streams", streams(&[58]))]);
        assert_eq!(started(&once), Ok((58, Started { restore_token: None })));
        let odd = results(vec![("streams", streams(&[59])), ("restore_token", Variant::from(""))]);
        assert_eq!(started(&odd), Ok((59, Started { restore_token: None })));
    }

    #[test]
    fn a_start_response_without_a_stream_is_a_failure() {
        assert_eq!(started(&results(vec![])), Err(Code::PortalRequestFailed));
        assert_eq!(started(&results(vec![("streams", streams(&[]))])), Err(Code::PortalRequestFailed));
        assert_eq!(started(&results(vec![("streams", Variant::from("57"))])), Err(Code::PortalRequestFailed));
    }

    #[test]
    fn the_helper_is_looked_for_in_the_package_then_in_the_checkout() {
        // The archive: the app sits beside `_internal`.
        let packaged = helper_candidates(Path::new("/opt/astarot/astarot"), None);
        assert_eq!(packaged[0], PathBuf::from("/opt/astarot/_internal/build/astarot-screen-capture"));
        // The AppImage: the app is in usr/bin, the backend's files under usr/lib/astarot.
        let appimage = helper_candidates(Path::new("/tmp/.mount_x/usr/bin/astarot"), None);
        assert_eq!(appimage, vec![
            PathBuf::from("/tmp/.mount_x/usr/bin/_internal/build/astarot-screen-capture"),
            PathBuf::from("/tmp/.mount_x/usr/lib/astarot/_internal/build/astarot-screen-capture"),
        ]);
        let development = helper_candidates(Path::new("/src/target/debug/astarot"), Some(Path::new("/src")));
        assert_eq!(development.last(), Some(&PathBuf::from("/src/build/astarot-screen-capture")));
        assert_eq!(development.len(), 3);
        // An app at the root has no folder above its own to hold a package's lib/; without its own
        // path (current_exe failed) only the checkout is left.
        assert_eq!(helper_candidates(Path::new("/astarot"), None), vec![PathBuf::from("/_internal/build/astarot-screen-capture")]);
        assert_eq!(helper_candidates(Path::new(""), Some(Path::new("/src"))), vec![PathBuf::from("/src/build/astarot-screen-capture")]);
    }

    /// The shared window's frame goes in the private folder `prepare` made and announced
    /// (ASTAROT_VR_PANEL_DIR), where the OCR reads it; with no such folder, nothing is shared.
    #[test]
    fn the_frame_goes_only_in_the_folder_the_app_made() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("vr-panel-1");
        std::fs::create_dir(&folder).unwrap();
        // SAFETY: the other tests of this binary read the environment only through std, and none
        // reads this variable: only `frame_path`, which this test alone calls, and `prepare` and
        // `cleanup`, which no test calls, use it.
        unsafe { std::env::set_var(DIRECTORY_ENV, &folder) };
        assert_eq!(frame_path(), Some(folder.join("screen-frame")));
        // Gone, as after `cleanup` or a crash: no frame is written.
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(frame_path(), None);
        unsafe { std::env::remove_var(DIRECTORY_ENV) };
        assert_eq!(frame_path(), None);
    }

    #[test]
    fn helper_lines_are_its_two_messages_and_nothing_else() {
        assert_eq!(helper_line("streaming"), Some(HelperLine::Streaming));
        assert_eq!(helper_line("screen_capture_stream_ended\n"), Some(HelperLine::Failed("stream_ended".into())));
        for other in ["", "streaming now", "screen_capture_", "screen_capture_Bad", "screen_capture_a b",
            "[W] pw.context: something", "asr_capture_stalled"] {
            assert_eq!(helper_line(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_page_hears_why_sharing_is_over_unless_the_app_ended_it() {
        // Stopped by the app (chat reading turned off, the button, exit): nothing to report.
        assert_eq!(end_reason(true, false, None), None);
        assert_eq!(end_reason(true, true, Some("stream_ended")), None);
        // The window was closed or sharing was stopped from the desktop.
        assert_eq!(end_reason(false, true, None), Some("ended"));
        assert_eq!(end_reason(false, false, Some("stream_ended")), Some("ended"));
        // Anything else is a failure: the helper broke, or the portal went away.
        assert_eq!(end_reason(false, false, Some("format_unsupported")), Some("failed"));
        assert_eq!(end_reason(false, false, Some("exited")), Some("failed"));
        assert_eq!(end_reason(false, false, None), Some("failed"));
    }
}
