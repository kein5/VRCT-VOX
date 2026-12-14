//! In-process realtime audio pipeline controller bridging `astarot-core::Backend`,
//! `astarot-overlay` (`OverlayKind::Caption`), and the CPUI desktop UI (`SettingsApp`).
//!
//! Runs the exact same `astarot_core::Backend` state machine as `src-tauri` (microphone capture
//! -> VAD/ASR -> translation -> TTS / VRChat OSC chatbox / caption events) without spawning a
//! sidecar or modifying shipping Tauri behavior. Never auto-starts the microphone on launch.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_core::controller::audio_devices::Source;
use astarot_core::dispatch::Dispatcher;
use astarot_core::{Backend, Options};
use astarot_i18n::keys::cpui::realtime as text;
use astarot_i18n::{Key, tr};
use astarot_overlay::caption::CaptionStyle;
use astarot_overlay::{
    OverlayBackend, OverlayError, OverlayKind, OverlayManager, OverlayRect, OverlayWindowSpec,
};
use cpui::Waker;
use serde_json::{Value, json};

use crate::core_link::{CoreLink, Hooks};

const DEFAULT_CAPTION_RECT: OverlayRect = OverlayRect {
    x: 120,
    y: 820,
    width: 960,
    height: 112,
};

const MAX_CAPTION_TITLE_CHARS: usize = 240;

/// The screen the captions are placed on where the overlay cannot tell its work area.
const ASSUMED_WORK_AREA: OverlayRect = OverlayRect { x: 0, y: 0, width: 1920, height: 1080 };

/// How the desktop captions look and where they stand, as the settings say
/// (`OVERLAY_DESKTOP_SETTINGS`, `OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES`). The rules are the
/// shipping overlay's (`captionOverlay.rs`, `captionOverlay.css`, `lines.ts`) as far as one
/// caption goes:
///
/// - A band 80% of the work area wide, centred, 3% of its height from the bottom or the top edge.
///   It is as high as three lines of the text size need, and never more than 34% of the area.
/// - The text size in px; the plate behind the words takes the opacity, and the words stay
///   opaque with a dark shadow, so that they read also at 0%.
/// - A caption is shown for the display time after it last changed, and is then taken away.
/// - With "show only the translation" on, a caption that has a translation shows only it.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopCaptionLook {
    pub top: bool,
    pub font_size: u32,
    pub opacity: f32,
    pub display: Duration,
    pub translation_only: bool,
}

impl Default for DesktopCaptionLook {
    fn default() -> Self {
        Self { top: false, font_size: 28, opacity: 0.6, display: Duration::from_secs(6), translation_only: false }
    }
}

impl DesktopCaptionLook {
    /// The look the settings give; a part they do not hold keeps the default.
    pub fn from_config(config: &Config) -> Self {
        let saved: Value = config.read(keys::OVERLAY_DESKTOP_SETTINGS);
        let default = Self::default();
        Self {
            top: saved.get("position").and_then(Value::as_str) == Some("top"),
            font_size: saved.get("font_size").and_then(Value::as_u64).map_or(default.font_size, |n| n.clamp(16, 72) as u32),
            opacity: saved.get("opacity").and_then(Value::as_f64).map_or(default.opacity, |n| n.clamp(0.0, 1.0) as f32),
            display: saved.get("display_duration").and_then(Value::as_u64).map_or(default.display, |n| Duration::from_secs(n.clamp(1, 60))),
            translation_only: config.read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES),
        }
    }

    /// The renderer's style for this look.
    pub fn style(&self) -> CaptionStyle {
        let size = self.font_size as f32;
        let plate = (self.opacity * 255.0).round() as u8;
        CaptionStyle {
            background_rgba: [8, 12, 22, plate],
            border_rgba: [92, 104, 128, (self.opacity * 180.0).round() as u8],
            shadow_rgba: [0, 0, 0, 230],
            corner_radius: size * 0.5,
            pad_x: size * 0.7,
            pad_y: size * 0.35,
            font_size: size,
            ..CaptionStyle::default()
        }
    }

    /// How far a caption at the bottom stays above the screen's bottom edge, for an overlay that
    /// cannot tell its work area: placed from the assumed area's top, it could fall below a
    /// smaller screen. None where the area is known, and for a caption at the top.
    pub fn bottom_margin(&self, area: Option<OverlayRect>) -> Option<i32> {
        let known = area.is_some_and(|area| area.width > 0 && area.height > 0);
        (!known && !self.top).then(|| (ASSUMED_WORK_AREA.height as f32 * 0.03) as i32)
    }

    /// Where the window stands on `area` (the overlay's work area, or an assumed 1920 x 1080 one
    /// where it cannot tell).
    pub fn bounds(&self, area: Option<OverlayRect>) -> OverlayRect {
        let area = area.filter(|area| area.width > 0 && area.height > 0).unwrap_or(ASSUMED_WORK_AREA);
        let style = self.style();
        let needed = (style.font_size * style.line_height_factor * style.max_lines as f32 + style.pad_y * 2.0).ceil() as u32 + 2;
        let height = needed.min((area.height as f32 * 0.34) as u32).max(1);
        let width = ((area.width as f32 * 0.8) as u32).max(1);
        let margin = (area.height as f32 * 0.03) as i32;
        let x = area.x + (area.width.saturating_sub(width) / 2) as i32;
        let y = if self.top { area.y + margin } else { area.y + area.height as i32 - margin - height as i32 };
        OverlayRect { x, y, width, height }
    }
}

/// The caption the overlay shows: the translation alone when `translation_only` and there is one,
/// else the original and its translation as [`format_caption_line`] joins them.
fn overlay_caption(original: &str, translation: &str, translation_only: bool) -> String {
    if translation_only && !translation.trim().is_empty() {
        translation.trim().to_string()
    } else {
        format_caption_line(original, translation)
    }
}

/// Maximum time stop, disable, shutdown, and caption push wait for the caption overlay worker
/// before returning so a stalled compositor (e.g. a wedged Wayland worker) can never delay
/// microphone teardown or freeze the UI thread.
const OVERLAY_OP_TIMEOUT: Duration = Duration::from_millis(100);

const CAPTION_OVERLAY_REQUEST_PREFIX: &str = "cpui-overlay-desktop-";

/// Maximum time `RealtimeController::shutdown` waits for an in-flight
/// `/set/{enable,disable}/overlay_desktop` request to complete on core's dispatcher before
/// stopping the dispatcher and writing the latest preference directly into `Config`.
const CAPTION_OVERLAY_SHUTDOWN_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

fn parse_caption_overlay_request_seq(request_id: Option<&str>) -> Option<u64> {
    request_id?
        .strip_prefix(CAPTION_OVERLAY_REQUEST_PREFIX)?
        .parse()
        .ok()
}

/// Major lifecycle states of the in-process realtime voice pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RealtimePhase {
    /// `Backend::start` is running `core.init()` on its background thread.
    Initializing,
    /// Core is initialized and ready; microphone capture is off.
    Idle,
    /// User requested start (`/set/enable/transcription_send`) and capture is opening.
    Starting,
    /// Microphone capture / recognition is active.
    Listening,
    /// At least one utterance has been translated and delivered through the pipeline.
    Translated,
    /// User requested stop (`/set/disable/transcription_send`) and core teardown is in progress.
    Stopping,
    /// Pipeline was explicitly stopped and acknowledged by core.
    Stopped,
    /// Pipeline encountered a device, engine, or output error.
    Error,
}

impl RealtimePhase {
    /// Short label displayed in the CPUI status readout, in the language of the UI.
    pub fn label(self) -> Key {
        match self {
            Self::Initializing => text::PHASE_INITIALIZING,
            Self::Idle => text::PHASE_IDLE,
            Self::Starting => text::PHASE_STARTING,
            Self::Listening => text::PHASE_LISTENING,
            Self::Translated => text::PHASE_TRANSLATED,
            Self::Stopping => text::PHASE_STOPPING,
            Self::Stopped => text::PHASE_STOPPED,
            Self::Error => text::PHASE_ERROR,
        }
    }
}

/// One enumerated microphone device option reported by `astarot-core::AudioDevices`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MicDeviceOption {
    pub id: String,
    pub label: String,
}

/// Point-in-time snapshot of the realtime audio pipeline for UI rendering and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeSnapshot {
    pub ready: bool,
    pub phase: RealtimePhase,
    pub mic_active: bool,
    pub translation_enabled: bool,
    pub send_to_chatbox: bool,
    pub tts_enabled: bool,
    pub tts_generation: u64,
    pub caption_overlay_enabled: bool,
    pub caption_overlay_open: bool,
    pub caption_overlay_available: bool,
    pub caption_glyph_rendering: bool,
    pub caption_overlay_note: Option<String>,
    pub caption_updates: u64,
    pub auto_mic_select: bool,
    pub mic_selection_pending: bool,
    /// Whether a request to start or stop the microphone is still unanswered or waiting to be
    /// sent. The phase can already say "stopped" or "error" then (a device error, a lost mute
    /// sync), while the start is still on its way: only "stop" takes it back.
    pub mic_request_pending: bool,
    pub selected_mic_id: String,
    pub selected_mic_name: String,
    pub mic_options: Vec<MicDeviceOption>,
    pub latest_original: String,
    pub latest_translation: String,
    pub latest_caption: String,
    pub utterance_count: u64,
    pub mute_sync_notice: Option<String>,
    pub last_error: Option<String>,
    pub backend_exit_code: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingMicOp {
    AutoEnable,
    AutoDisable,
    ManualSelect(&'static str, Value),
}

struct SharedState {
    snapshot: RealtimeSnapshot,
    latest_caption_item_id: Option<String>,
    latest_caption_epoch: Option<u64>,
    latest_caption_seq: u64,
    /// Whether the overlay shows only the translation of a caption that has one.
    caption_translation_only: bool,
    pending_mic_op: Option<PendingMicOp>,
    mic_op_in_flight: bool,
    pending_start: bool,
    in_flight_starts: u64,
    stop_request_seq: u64,
    pending_stop_request_id: Option<String>,
    caption_overlay_request_seq: u64,
    pending_caption_overlay_request_id: Option<String>,
    /// True whenever the user has toggled the caption overlay and Core has not yet confirmed the
    /// latest toggle with a 200 reply (including while in flight or after a 423/error rejection),
    /// so `shutdown` reconciles `Config` with the UI's latest choice before Core's final save.
    caption_overlay_pref_dirty: bool,
    core_mic_generation: Option<u64>,
    session_epoch: u64,
    accepting_speech: bool,
    /// Non-zero exit code of an unexpected backend exit, formatted lazily on snapshot/draw so an
    /// exit that arrives before `astarot_i18n::install` still shows in the UI language.
    backend_exit_error_code: Option<i32>,
    /// Key of the current VRChat mute-sync notice, resolved lazily on snapshot/draw so a notice
    /// arriving before `astarot_i18n::install` still shows in the UI language.
    mute_sync_notice_key: Option<Key>,
    waker: Option<Waker>,
}

impl SharedState {
    fn snapshot(&self) -> RealtimeSnapshot {
        let mut snap = self.snapshot.clone();
        snap.mic_request_pending = self.mic_request_pending();
        if let Some(code) = self.backend_exit_error_code {
            snap.last_error = Some(tr!(text::BACKEND_EXITED, code = code.to_string()).to_string());
        }
        if let Some(key) = self.mute_sync_notice_key {
            snap.mute_sync_notice = Some(key.to_string());
        }
        snap
    }
    /// Whether a start is waiting to be sent or unanswered, or a stop is unanswered. Never once
    /// the backend has ended: it answers nothing any more, so there is nothing left to take back,
    /// and a "stop" pressed then would only show a stopping that cannot come to an end.
    fn mic_request_pending(&self) -> bool {
        self.snapshot.backend_exit_code.is_none()
            && (self.pending_start || self.in_flight_starts > 0 || self.pending_stop_request_id.is_some())
    }

    /// The backend has ended with `code`: nothing answers the requests still counted, so they
    /// are over with it, and no start or stop is left under way.
    fn retire_ended_backend(&mut self, code: i32, shutting_down: bool) {
        self.snapshot.backend_exit_code = Some(code);
        self.snapshot.ready = false;
        self.snapshot.mic_active = false;
        self.pending_start = false;
        self.in_flight_starts = 0;
        self.pending_stop_request_id = None;
        self.accepting_speech = false;
        if code != 0 && !shutting_down {
            self.snapshot.phase = RealtimePhase::Error;
            self.snapshot.last_error = None;
            self.backend_exit_error_code = Some(code);
        } else if matches!(self.snapshot.phase, RealtimePhase::Starting | RealtimePhase::Stopping) {
            self.snapshot.phase = RealtimePhase::Stopped;
        }
    }

    fn sync_mic_selection_pending(&mut self) {
        self.snapshot.mic_selection_pending =
            self.mic_op_in_flight || self.pending_mic_op.is_some();
    }
}

struct CaptionOverlayGate {
    enabled: bool,
    enabled_seq: u64,
    session_active: bool,
    session_epoch: u64,
    font_path: Option<PathBuf>,
    /// How the captions look and where they stand, from the settings.
    look: DesktopCaptionLook,
}

struct ShowRequest {
    spec: OverlayWindowSpec,
    expected_epoch: Option<u64>,
    caption_seq: Option<u64>,
    /// Where the window stands and how long the caption stays: the window is placed on the
    /// overlay's work area by the worker, which knows it.
    look: DesktopCaptionLook,
    /// The caption on screen drawn again in another look: it keeps the time it was given, and
    /// is not drawn again once it was taken away.
    restyle: bool,
    reply: mpsc::SyncSender<()>,
}

struct HideRequest {
    /// `Some(epoch)` for stop-path hides (skipped only when a caption from a newer epoch
    /// `displayed_epoch > epoch` is already on screen); `None` for unconditional hides
    /// (disable switch / shutdown).
    epoch: Option<u64>,
    replies: Vec<mpsc::SyncSender<Result<(), String>>>,
}

#[derive(Default)]
struct OverlayWorkerInbox {
    shutdown: bool,
    shutdown_replies: Vec<mpsc::SyncSender<()>>,
    pending_hide: Option<HideRequest>,
    pending_show: Option<ShowRequest>,
    /// Highest `caption_seq` already handed to or executed by the worker so a delayed
    /// re-enable push carrying an older cached caption cannot overwrite a newer caption.
    last_shown_seq: u64,
}

struct CaptionOverlayHandle {
    gate: Arc<Mutex<CaptionOverlayGate>>,
    inbox: Option<Arc<(Mutex<OverlayWorkerInbox>, Condvar)>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
    ack: Condvar,
    op_timeout: Duration,
}

impl CaptionOverlayHandle {
    fn new(
        manager: Option<OverlayManager<Box<dyn OverlayBackend>>>,
        enabled: bool,
        session_active: bool,
        session_epoch: u64,
        state: Arc<Mutex<SharedState>>,
        shutting_down: Arc<AtomicBool>,
        op_timeout: Duration,
    ) -> Self {
        let gate = Arc::new(Mutex::new(CaptionOverlayGate {
            enabled,
            enabled_seq: 0,
            session_active,
            session_epoch,
            font_path: None,
            look: DesktopCaptionLook::default(),
        }));
        let (inbox, worker) = match manager {
            Some(mut mgr) => {
                let inbox = Arc::new((Mutex::new(OverlayWorkerInbox::default()), Condvar::new()));
                let worker_inbox = Arc::clone(&inbox);
                let worker_gate = Arc::clone(&gate);
                let worker_state = state;
                let handle = thread::Builder::new()
                    .name("astarot-caption-overlay".to_string())
                    .spawn(move || {
                        // Epoch of the caption currently displayed by `mgr` (if open). Tracked
                        // on the worker thread so stop-path hides close stale captions even if
                        // `gate.session_epoch` already advanced to a newer session before the
                        // worker ran `Hide`.
                        let mut displayed_epoch: Option<u64> = None;
                        // When the caption on screen has been shown for its display time.
                        let mut hide_at: Option<Instant> = None;
                        loop {
                            enum Action {
                                Shutdown(Vec<mpsc::SyncSender<()>>),
                                Hide(HideRequest),
                                Show(ShowRequest),
                                /// The caption on screen was shown for its display time.
                                Expire,
                            }
                            let action = {
                                let (lock, cv) = &*worker_inbox;
                                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                                while !q.shutdown
                                    && q.pending_hide.is_none()
                                    && q.pending_show.is_none()
                                {
                                    match hide_at {
                                        Some(at) => {
                                            let now = Instant::now();
                                            if now >= at {
                                                break;
                                            }
                                            q = cv
                                                .wait_timeout(q, at - now)
                                                .map(|(q, _)| q)
                                                .unwrap_or_else(|e| e.into_inner().0);
                                        }
                                        None => q = cv.wait(q).unwrap_or_else(|e| e.into_inner()),
                                    }
                                }
                                if q.shutdown {
                                    let replies = std::mem::take(&mut q.shutdown_replies);
                                    q.pending_hide = None;
                                    q.pending_show = None;
                                    Action::Shutdown(replies)
                                } else if let Some(hide) = q.pending_hide.take() {
                                    Action::Hide(hide)
                                } else if let Some(show) = q.pending_show.take() {
                                    if let Some(seq) = show.caption_seq
                                        && seq > q.last_shown_seq
                                    {
                                        q.last_shown_seq = seq;
                                    }
                                    Action::Show(show)
                                } else {
                                    Action::Expire
                                }
                            };
                            match action {
                                Action::Expire => {
                                    hide_at = None;
                                    if mgr.hide(OverlayKind::Caption).is_ok() {
                                        displayed_epoch = None;
                                        let waker = {
                                            let mut guard = worker_state
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner());
                                            guard.snapshot.caption_overlay_open = false;
                                            guard.waker.clone()
                                        };
                                        if let Some(waker) = waker {
                                            waker.wake();
                                        }
                                    }
                                }
                                Action::Shutdown(replies) => {
                                    let _ = mgr.hide(OverlayKind::Caption);
                                    drop(mgr);
                                    for reply in replies {
                                        let _ = reply.send(());
                                    }
                                    return;
                                }
                                Action::Hide(hide) => {
                                    let skip_for_newer_caption = hide.epoch.is_some_and(|epoch| {
                                        displayed_epoch.is_some_and(|shown| shown > epoch)
                                    });
                                    let outcome = if skip_for_newer_caption {
                                        Ok(())
                                    } else {
                                        let res = mgr
                                            .hide(OverlayKind::Caption)
                                            .map_err(|err| err.to_string());
                                        match &res {
                                            Ok(()) => {
                                                displayed_epoch = None;
                                                // Only a caption taken away loses its time: a stale
                                                // hide skipped above leaves the newer one its own.
                                                hide_at = None;
                                                let waker = {
                                                    let mut guard = worker_state
                                                        .lock()
                                                        .unwrap_or_else(|e| e.into_inner());
                                                    guard.snapshot.caption_overlay_open = false;
                                                    guard.waker.clone()
                                                };
                                                if let Some(waker) = waker {
                                                    waker.wake();
                                                }
                                            }
                                            Err(err_msg) => {
                                                let still_relevant = {
                                                    let g = worker_gate
                                                        .lock()
                                                        .unwrap_or_else(|e| e.into_inner());
                                                    match hide.epoch {
                                                        None => !g.enabled,
                                                        Some(ep) => g.session_epoch <= ep,
                                                    }
                                                };
                                                if still_relevant {
                                                    let waker = {
                                                        let mut guard = worker_state
                                                            .lock()
                                                            .unwrap_or_else(|e| e.into_inner());
                                                        guard.snapshot.caption_overlay_open = false;
                                                        guard.snapshot.caption_overlay_note =
                                                            Some(err_msg.clone());
                                                        guard.waker.clone()
                                                    };
                                                    if let Some(waker) = waker {
                                                        waker.wake();
                                                    }
                                                }
                                            }
                                        }
                                        res
                                    };
                                    for reply in hide.replies {
                                        let _ = reply.send(outcome.clone());
                                    }
                                }
                                Action::Show(mut show) => {
                                    let shown_epoch = {
                                        let g = worker_gate
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner());
                                        let stale = show
                                            .expected_epoch
                                            .is_some_and(|e| e != g.session_epoch);
                                        // A new look for a caption that is no longer on screen
                                        // (its time ran out, or it was taken away) draws nothing.
                                        let gone = show.restyle && hide_at.is_none();
                                        if shutting_down.load(Ordering::SeqCst)
                                            || !g.enabled
                                            || !g.session_active
                                            || stale
                                            || gone
                                        {
                                            None
                                        } else {
                                            show.spec.font_path = g.font_path.clone();
                                            // The look the settings name now: one changed while
                                            // this caption waited to be shown applies to it.
                                            show.look = g.look.clone();
                                            Some(show.expected_epoch.unwrap_or(g.session_epoch))
                                        }
                                    };
                                    if let Some(epoch) = shown_epoch {
                                        show.spec.bounds = show.look.bounds(mgr.work_area());
                                        show.spec.bottom_margin = show.look.bottom_margin(mgr.work_area());
                                        show.spec.caption_style = Some(show.look.style());
                                        let res = mgr.show(&show.spec);
                                        if res.is_ok() && !show.restyle {
                                            // Shown anew or changed: it stays for its display time.
                                            // A new look alone keeps the time it was given.
                                            hide_at = Some(Instant::now() + show.look.display);
                                        }
                                        if res.is_ok() {
                                            // Always record the displayed epoch regardless of gate
                                            // changes that raced with `mgr.show()` so any queued
                                            // `Hide` knows which session's caption is on screen.
                                            displayed_epoch = Some(epoch);
                                        }
                                        // A look changed while it was being shown: it is drawn
                                        // again in it. A drawing again that fails leaves the
                                        // caption shown as it is, with its time; the screen asks
                                        // again for its text ([`RealtimeController::set_desktop_caption_look`]).
                                        while res.is_ok() {
                                            let newer = {
                                                let g = worker_gate.lock().unwrap_or_else(|e| e.into_inner());
                                                (g.look != show.look).then(|| g.look.clone())
                                            };
                                            let Some(look) = newer else { break };
                                            show.look = look;
                                            show.spec.bounds = show.look.bounds(mgr.work_area());
                                            show.spec.bottom_margin = show.look.bottom_margin(mgr.work_area());
                                            show.spec.caption_style = Some(show.look.style());
                                            if mgr.show(&show.spec).is_err() {
                                                break;
                                            }
                                        }
                                        let gate_still_valid = {
                                            let g = worker_gate
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner());
                                            !shutting_down.load(Ordering::SeqCst)
                                                && g.enabled
                                                && g.session_active
                                                && show
                                                    .expected_epoch
                                                    .is_none_or(|e| e == g.session_epoch)
                                        };
                                        let waker = {
                                            let mut guard = worker_state
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner());
                                            let state_still_valid = guard
                                                .snapshot
                                                .caption_overlay_enabled
                                                && guard.accepting_speech
                                                && show
                                                    .expected_epoch
                                                    .is_none_or(|e| e == guard.session_epoch)
                                                && !shutting_down.load(Ordering::SeqCst);
                                            if gate_still_valid && state_still_valid {
                                                match res {
                                                    Ok(()) => {
                                                        guard.snapshot.caption_overlay_open = true;
                                                        guard.snapshot.caption_overlay_note = None;
                                                        guard.snapshot.caption_updates += 1;
                                                    }
                                                    Err(err) => {
                                                        guard.snapshot.caption_overlay_open = false;
                                                        guard.snapshot.caption_overlay_note =
                                                            Some(err.to_string());
                                                    }
                                                }
                                            } else {
                                                guard.snapshot.caption_overlay_open = false;
                                            }
                                            guard.waker.clone()
                                        };
                                        if let Some(waker) = waker {
                                            waker.wake();
                                        }
                                    }
                                    let _ = show.reply.send(());
                                }
                            }
                        }
                    })
                    .ok();
                (handle.as_ref().map(|_| inbox), handle)
            }
            None => (None, None),
        };
        Self {
            gate,
            inbox,
            worker: Mutex::new(worker),
            ack: Condvar::new(),
            op_timeout,
        }
    }

    fn enqueue_show(
        &self,
        spec: OverlayWindowSpec,
        expected_epoch: Option<u64>,
        caption_seq: Option<u64>,
        look: DesktopCaptionLook,
    ) -> Option<mpsc::Receiver<()>> {
        self.enqueue(spec, expected_epoch, caption_seq, look, false)
    }

    /// Asks for the caption on screen to be drawn again in `look`, keeping the time it was
    /// given. The worker drops it when that caption is no longer on screen.
    fn enqueue_restyle(
        &self,
        spec: OverlayWindowSpec,
        expected_epoch: Option<u64>,
        caption_seq: Option<u64>,
        look: DesktopCaptionLook,
    ) -> Option<mpsc::Receiver<()>> {
        self.enqueue(spec, expected_epoch, caption_seq, look, true)
    }

    fn enqueue(
        &self,
        spec: OverlayWindowSpec,
        expected_epoch: Option<u64>,
        caption_seq: Option<u64>,
        look: DesktopCaptionLook,
        restyle: bool,
    ) -> Option<mpsc::Receiver<()>> {
        let inbox = self.inbox.as_ref()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let (lock, cv) = &**inbox;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if q.shutdown {
            return None;
        }
        // Reject strictly older captions (e.g. a re-enable push reading a cached caption A after
        // newer caption B was already queued or shown) while still allowing re-showing the same
        // latest sequence (`seq == last_shown_seq`) after a disable/re-enable cycle.
        if let Some(seq) = caption_seq {
            if seq < q.last_shown_seq {
                return None;
            }
            if q.pending_show
                .as_ref()
                .and_then(|s| s.caption_seq)
                .is_some_and(|pending_seq| seq < pending_seq)
            {
                return None;
            }
        }
        // Coalesce pending Show requests to the latest caption so slow backends never accumulate
        // an unbounded backlog of stale frames. A new look that takes the place of a caption not
        // shown yet shows that caption as a new one.
        let restyle = restyle && q.pending_show.as_ref().is_none_or(|pending| pending.restyle);
        q.pending_show = Some(ShowRequest {
            spec,
            expected_epoch,
            caption_seq,
            look,
            restyle,
            reply: reply_tx,
        });
        cv.notify_one();
        Some(reply_rx)
    }

    fn close_epoch_and_enqueue_hide(
        &self,
        epoch: u64,
    ) -> Option<mpsc::Receiver<Result<(), String>>> {
        {
            let mut gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            if epoch >= gate.session_epoch {
                gate.session_epoch = epoch;
                gate.session_active = false;
            }
        }
        // Always enqueue the epoch-tagged hide: if a newer session already rendered on screen
        // (`displayed_epoch > epoch`), the worker skips it; if the stopped session's caption is
        // still displayed, the worker closes it even if `gate.session_epoch` already advanced.
        self.enqueue_hide(Some(epoch))
    }

    fn enqueue_hide(&self, epoch: Option<u64>) -> Option<mpsc::Receiver<Result<(), String>>> {
        let inbox = self.inbox.as_ref()?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let (lock, cv) = &**inbox;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if q.shutdown {
            return None;
        }
        match epoch {
            None => {
                // Unconditional hide (disable / shutdown) supersedes any queued Show.
                q.pending_show = None;
            }
            Some(hide_epoch) => {
                if q.pending_show
                    .as_ref()
                    .is_some_and(|s| s.expected_epoch.is_none_or(|e| e <= hide_epoch))
                {
                    q.pending_show = None;
                }
            }
        }
        match &mut q.pending_hide {
            Some(existing) => {
                existing.epoch = match (existing.epoch, epoch) {
                    (None, _) | (_, None) => None,
                    (Some(a), Some(b)) => Some(a.max(b)),
                };
                existing.replies.push(reply_tx);
            }
            None => {
                q.pending_hide = Some(HideRequest {
                    epoch,
                    replies: vec![reply_tx],
                });
            }
        }
        cv.notify_one();
        Some(reply_rx)
    }

    fn wait_hide(
        &self,
        rx: Option<mpsc::Receiver<Result<(), String>>>,
    ) -> Option<Result<(), String>> {
        rx?.recv_timeout(self.op_timeout).ok()
    }

    fn shutdown_bounded(&self) {
        {
            let mut gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
            gate.enabled = false;
            gate.session_active = false;
        }
        let Some(inbox) = self.inbox.as_ref() else {
            return;
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        {
            let (lock, cv) = &**inbox;
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            q.shutdown = true;
            q.pending_show = None;
            q.pending_hide = None;
            q.shutdown_replies.push(reply_tx);
            cv.notify_one();
        }
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if reply_rx.recv_timeout(self.op_timeout).is_ok()
            && let Some(worker) = handle
        {
            let _ = worker.join();
        }
        // If the overlay worker timed out (e.g. wedged inside a stalled Wayland backend), detach
        // the JoinHandle rather than blocking `shutdown()` / `Drop`.
    }
}

type CaptionOverlaySlot = Arc<CaptionOverlayHandle>;

/// In-process controller driving `astarot_core::Backend` and `astarot-overlay`'s Caption window.
pub struct RealtimeController {
    /// Starts the core and carries every request to it and every line back (`core_link`).
    link: Arc<CoreLink>,
    backend: Backend,
    state: Arc<Mutex<SharedState>>,
    caption_overlay: CaptionOverlaySlot,
    shutting_down: Arc<AtomicBool>,
    /// Whether a shutdown saw the core stop.
    shutdown_completed: AtomicBool,
}

impl RealtimeController {
    /// Starts the real `astarot_core::Backend` in-process and attaches an optional
    /// `astarot-overlay` backend for `OverlayKind::Caption`.
    ///
    /// Pass `overlay_backend = astarot_overlay::default_overlay_backend()` in production, or a
    /// fake/headless backend in tests. Never auto-starts the microphone.
    pub fn start(
        mut options: Options,
        overlay_backend: Result<Box<dyn OverlayBackend>, OverlayError>,
    ) -> Arc<Self> {
        let (overlay_manager, overlay_available, glyph_rendering, overlay_note) =
            match overlay_backend {
                Ok(backend) => {
                    let glyphs = backend.supports_caption_glyph_rendering();
                    (Some(OverlayManager::new(backend)), true, glyphs, None)
                }
                Err(err) => (None, false, false, Some(err.to_string())),
            };

        let initial = RealtimeSnapshot {
            ready: false,
            phase: RealtimePhase::Initializing,
            mic_active: false,
            translation_enabled: false,
            send_to_chatbox: false,
            tts_enabled: false,
            tts_generation: 0,
            caption_overlay_enabled: false,
            caption_overlay_open: false,
            caption_overlay_available: overlay_available,
            caption_glyph_rendering: glyph_rendering,
            caption_overlay_note: overlay_note,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            mic_request_pending: false,
            selected_mic_id: String::new(),
            selected_mic_name: String::new(),
            mic_options: Vec::new(),
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: None,
            backend_exit_code: None,
        };

        let state = Arc::new(Mutex::new(SharedState {
            snapshot: initial,
            latest_caption_item_id: None,
            latest_caption_epoch: None,
            latest_caption_seq: 0,
            caption_translation_only: false,
            pending_mic_op: None,
            mic_op_in_flight: false,
            pending_start: false,
            in_flight_starts: 0,
            stop_request_seq: 0,
            pending_stop_request_id: None,
            caption_overlay_request_seq: 0,
            pending_caption_overlay_request_id: None,
            caption_overlay_pref_dirty: false,
            core_mic_generation: None,
            session_epoch: 0,
            accepting_speech: false,
            backend_exit_error_code: None,
            mute_sync_notice_key: None,
            waker: None,
        }));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let caption_overlay = Arc::new(CaptionOverlayHandle::new(
            overlay_manager,
            false,
            false,
            0,
            Arc::clone(&state),
            Arc::clone(&shutting_down),
            OVERLAY_OP_TIMEOUT,
        ));
        let sink_dispatcher: Arc<OnceLock<Weak<Dispatcher>>> = Arc::new(OnceLock::new());

        let line_state = Arc::clone(&state);
        let line_overlay = Arc::clone(&caption_overlay);
        let line_shutting_down = Arc::clone(&shutting_down);
        let line_dispatcher = Arc::clone(&sink_dispatcher);
        let exit_state = Arc::clone(&state);
        let exit_overlay = Arc::clone(&caption_overlay);
        let exit_shutting_down = Arc::clone(&shutting_down);

        let hooks = Hooks {
            line: Some(Arc::new(move |raw: &str| {
                handle_backend_line(
                    raw,
                    &line_state,
                    &line_overlay,
                    &line_shutting_down,
                    &line_dispatcher,
                );
            })),
            exit: Some(Arc::new(move |code| {
                let waker = {
                    let mut guard = exit_state.lock().unwrap_or_else(|e| e.into_inner());
                    guard.retire_ended_backend(code, exit_shutting_down.load(Ordering::SeqCst));
                    guard.waker.clone()
                };
                exit_overlay.ack.notify_all();
                if let Some(waker) = waker {
                    waker.wake();
                }
            })),
        };

        // Revoke any queued `pending_start` synchronously the instant core detects VRChat mute-sync
        // loss (`osc.rs` calls `mic_mute.sync_lost` strictly before emitting `/set/disable/transcription_send`,
        // `/set/disable/vrc_mic_mute_sync`, or `/run/enable_osc_query`), so an in-flight mic
        // selection reply arriving between those notifications can never dispatch a stale Start.
        {
            let prev_sync_lost = Arc::clone(&options.services.adapters.mic_mute.sync_lost);
            let sync_lost_state = Arc::clone(&state);
            options.services.adapters.mic_mute.sync_lost = Arc::new(move || {
                prev_sync_lost();
                handle_mute_sync_lost(&sync_lost_state);
            });
        }

        // The link starts the core: its lines reach `handle_backend_line` through the hooks, and
        // the screens read the core's state and send their own requests through the same link.
        let link = CoreLink::start(options, hooks);
        let backend = link.backend().clone();
        let _ = sink_dispatcher.set(Arc::downgrade(backend.dispatcher()));

        // Sync `tts_enabled` / `tts_generation` immediately when a bundled speech server stops or
        // crashes (`Voice::server_ended` disables TTS without emitting a push line). Registered
        // after `Backend::start` so it runs strictly after `Voice`'s own `on_end` listener.
        {
            let weak_dispatcher = Arc::downgrade(backend.dispatcher());
            let end_state = Arc::clone(&state);
            let end_shutting_down = Arc::clone(&shutting_down);
            backend.core().speech_servers().on_end(Arc::new(move |_| {
                if end_shutting_down.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(dispatcher) = weak_dispatcher.upgrade() {
                    let reply = dispatcher.call(Some("/get/data/voice_status"), &Value::Null);
                    if reply.status == 200 {
                        let waker = {
                            let mut guard =
                                end_state.lock().unwrap_or_else(|e| e.into_inner());
                            apply_voice_status(&mut guard.snapshot, &reply.result);
                            guard.waker.clone()
                        };
                        if let Some(waker) = waker {
                            waker.wake();
                        }
                    }
                }
            }));
        }

        // Seed persisted toggle values immediately from `Config` (available synchronously right
        // after `Backend::start` returns, before `core.init()` completes).
        {
            let cfg = backend.core().config();
            let overlay_desktop = cfg.read(keys::OVERLAY_DESKTOP);
            {
                let mut gate = caption_overlay
                    .gate
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                gate.enabled = overlay_desktop;
                gate.look = DesktopCaptionLook::from_config(&cfg);
            }
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.translation_enabled = cfg.read(keys::ENABLE_TRANSLATION);
            guard.snapshot.send_to_chatbox = cfg.read(keys::SEND_MESSAGE_TO_VRC);
            guard.snapshot.caption_overlay_enabled = overlay_desktop;
            guard.caption_translation_only = cfg.read(keys::OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES);
            guard.snapshot.auto_mic_select = cfg.read(keys::AUTO_MIC_SELECT);
            guard.snapshot.selected_mic_id = cfg.read(keys::SELECTED_MIC_DEVICE_ID);
            guard.snapshot.selected_mic_name = cfg.read(keys::SELECTED_MIC_DEVICE);
        }

        Arc::new(Self {
            link,
            backend,
            state,
            caption_overlay,
            shutting_down,
            shutdown_completed: AtomicBool::new(false),
        })
    }

    /// Underlying `astarot_core::Backend`.
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// The link to the core this controller runs on: the core's numbered state and any endpoint,
    /// for the screens that are not part of the voice pipeline.
    pub fn link(&self) -> &Arc<CoreLink> {
        &self.link
    }

    /// Underlying in-process `Config` shared with `SettingsApp`.
    pub fn config(&self) -> Arc<Config> {
        Arc::clone(self.backend.core().config())
    }

    /// Configures the preferred bundled/user TrueType font path used by the caption overlay's
    /// dedicated glyph rendering layer.
    pub fn set_caption_font_path(&self, path: Option<PathBuf>) {
        let mut gate = self
            .caption_overlay
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        gate.font_path = path;
    }

    /// Registers a CPUI `Waker` so background pipeline events trigger an immediate repaint.
    pub fn set_waker(&self, waker: Waker) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.waker = Some(waker);
    }

    /// The VR page reads just the current caption, without cloning the device list.
    pub fn latest_caption(&self) -> String {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.snapshot.latest_caption.clone()
    }

    /// Returns a cloned snapshot of the current realtime pipeline state.
    pub fn snapshot(&self) -> RealtimeSnapshot {
        let mut snap = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot()
        };
        // Gate UI readiness on `Backend::is_ready()` so Start is never offered before
        // `dispatcher.open()` has opened `WAIT` endpoints or after backend shutdown begins.
        snap.ready = snap.ready && self.backend.is_ready();
        snap
    }

    /// Returns `true` when `core.init()` has completed and the backend has not begun shutting down.
    pub fn is_ready(&self) -> bool {
        self.backend.is_ready()
    }

    /// Waits up to `timeout` for `core.init()` to finish opening endpoints.
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        self.backend.wait_ready(timeout)
    }

    /// Refreshes enumerated microphone options directly from `Core::audio_devices()`.
    pub fn refresh_mic_devices(&self) {
        let audio = self.backend.core().audio_devices();
        let options_value = audio.options(Source::Mic);
        let options = parse_mic_options(&options_value);
        let cfg = self.backend.core().config();
        let selected_id = cfg.read(keys::SELECTED_MIC_DEVICE_ID);
        let selected_name = cfg.read(keys::SELECTED_MIC_DEVICE);
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.mic_options = options;
            guard.snapshot.selected_mic_id = selected_id;
            guard.snapshot.selected_mic_name = selected_name;
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Starts the microphone realtime pipeline (mic -> VAD/ASR -> translation -> TTS/Chatbox/Caption).
    ///
    /// If a manual microphone selection (including disabling `auto_mic_select`) is still in flight,
    /// defers sending `/set/enable/transcription_send` until the selection completes so both
    /// recorder and realtime `capture_endpoint` paths open the user-selected microphone.
    /// Non-immediate enqueue runs under `self.state` so `stop_mic_pipeline()` cannot race ahead
    /// of an already-dispatched start request.
    pub fn start_mic_pipeline(&self) {
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.last_error = None;
            if guard.mic_op_in_flight || guard.pending_mic_op.is_some() {
                guard.pending_start = true;
            } else {
                guard.pending_start = false;
                guard.in_flight_starts += 1;
                self.link.send("/set/enable/transcription_send", None);
            }
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Requests microphone recognition teardown, immediately cancels any pending SpeechCpp ASR
    /// server startup wait via `/run/stop_realtime_asr`, halts queued TTS playback, and hides the
    /// Caption overlay. Transitions to `Stopping` until core acknowledges the queued
    /// `/set/disable/transcription_send` request (matched by `request_id` so unsolicited
    /// notifications from `/run/stop_realtime_asr` cannot prematurely unlock Start).
    pub fn stop_mic_pipeline(&self) {
        // An ended backend takes no request and answers none: a stop asked for now would show a
        // stopping that never ends. What it left behind was retired when it ended.
        // The captions it left on screen are still taken down. The check and the change are made
        // under one lock, so the backend cannot end between them.
        let (stop_epoch, waker, ended) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.pending_start = false;
            guard.accepting_speech = false;
            guard.session_epoch += 1;
            let stop_epoch = guard.session_epoch;
            if guard.snapshot.backend_exit_code.is_some() {
                guard.snapshot.caption_overlay_open = false;
                (stop_epoch, guard.waker.clone(), true)
            } else {
                guard.stop_request_seq += 1;
                let req_id = format!("cpui-stop-{}", guard.stop_request_seq);
                guard.pending_stop_request_id = Some(req_id.clone());
                guard.snapshot.phase = RealtimePhase::Stopping;
                guard.snapshot.caption_overlay_open = false;
                // Enqueue `/set/disable/transcription_send` under `self.state` so it is strictly
                // ordered after any start dispatched by `start_mic_pipeline` or a device-selection
                // reply. Non-immediate endpoints only stamp + enqueue without invoking `Sink::line`.
                self.link.send_with_id("/set/disable/transcription_send", None, &req_id);
                (stop_epoch, guard.waker.clone(), false)
            }
        };
        // 1. Close the caption session epoch synchronously on the fast gate (never blocks on the
        //    overlay backend) and enqueue Hide asynchronously so no in-flight caption push from
        //    the stopped session can reopen the window.
        let hide_rx = self.caption_overlay.close_epoch_and_enqueue_hide(stop_epoch);
        // 2. Dispatch immediate stop endpoints strictly BEFORE any bounded wait on the overlay
        //    worker so a stalled Wayland/X11 compositor can never delay microphone teardown.
        if !ended {
            let mic_source = json!({ "source": "mic" });
            self.link.send("/run/stop_realtime_asr", Some(&mic_source));
            self.link.send("/run/stop_voice", None);
        }
        // 3. Wait at most `op_timeout` for Hide to finish: responsive backends complete
        //    synchronously, while stalled backends time out cleanly without blocking Stop.
        if let Some(Err(err)) = self.caption_overlay.wait_hide(hide_rx) {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.snapshot.caption_overlay_note = Some(err);
        }
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Selects a microphone device by its enumerated ID with strict single-flight serialization:
    /// at most one auto-enable, auto-disable, or device-selection request is in flight at a time,
    /// overlapping selections coalesce to the latest intent, and any queued Start waits until the
    /// final selection acknowledges `200` so realtime `capture_endpoint` always opens the last
    /// chosen mic.
    pub fn select_mic_device(&self, id_or_name: &str) {
        let trimmed = id_or_name.trim();
        if trimmed.is_empty() {
            return;
        }
        let val = json!(trimmed);
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let has_id_match = guard
                .snapshot
                .mic_options
                .iter()
                .any(|opt| opt.id == trimmed && !opt.id.is_empty());
            let select_endpoint = if has_id_match {
                "/set/data/selected_mic_device_id"
            } else {
                "/set/data/selected_mic_device"
            };
            if guard.mic_op_in_flight {
                // Keep only the latest pending intent; it will run once the currently in-flight
                // auto-enable, auto-disable, or device-selection reply arrives.
                guard.pending_mic_op = Some(PendingMicOp::ManualSelect(select_endpoint, val));
            } else {
                guard.mic_op_in_flight = true;
                if guard.snapshot.auto_mic_select {
                    guard.pending_mic_op = Some(PendingMicOp::ManualSelect(select_endpoint, val));
                    self.link.send("/set/disable/auto_mic_select", None);
                } else {
                    guard.pending_mic_op = None;
                    self.link.send(select_endpoint, Some(&val));
                }
            }
            guard.sync_mic_selection_pending();
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Enables or disables automatic OS-default microphone following using the same single-flight
    /// microphone operation queue as manual device selection.
    pub fn set_auto_mic_select(&self, enabled: bool) {
        let waker = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let op = if enabled {
                PendingMicOp::AutoEnable
            } else {
                PendingMicOp::AutoDisable
            };
            if guard.mic_op_in_flight {
                guard.pending_mic_op = Some(op);
            } else {
                guard.mic_op_in_flight = true;
                guard.pending_mic_op = None;
                let endpoint = if enabled {
                    "/set/enable/auto_mic_select"
                } else {
                    "/set/disable/auto_mic_select"
                };
                self.link.send(endpoint, None);
            }
            guard.sync_mic_selection_pending();
            guard.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Stop through the same numbered requests as the switches. No toggle can
    /// accidentally start an idle input. VR uses this path even with the panel closed.
    pub fn stop_project(&self) -> (u64, Vec<crate::core_link::RequestSlot>) {
        let epoch = self.backend.core().revoke_delivery();
        let mut pending = Vec::new();
        // The session owns the confirmation and any late start replies. Its stop
        // also cancels consent before the indicator can start a connection.
        if !self.link.stop_talk_ai() {
            let mut slot = crate::core_link::RequestSlot::new();
            slot.send(&self.link, "/set/disable/talk_ai", None);
            pending.push(slot);
        }
        for endpoint in [
            "/set/disable/transcription_receive", "/set/disable/ocr_capture",
            "/run/stop_direct_voice", "/run/disable_tts",
            "/set/disable/translation",
        ] {
            let mut slot = crate::core_link::RequestSlot::new();
            slot.send(&self.link, endpoint, None);
            pending.push(slot);
        }
        self.stop_mic_pipeline();
        (epoch, pending)
    }

    pub(crate) fn mic_stopped(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.pending_stop_request_id.is_none() && !state.pending_start && state.in_flight_starts == 0
            && !state.snapshot.mic_active && state.snapshot.phase == RealtimePhase::Stopped
    }

    /// Toggles translation for the microphone pipeline.
    pub fn set_translation_enabled(&self, enabled: bool) {
        let endpoint = if enabled {
            "/set/enable/translation"
        } else {
            "/set/disable/translation"
        };
        self.link.send(endpoint, None);
    }

    /// Sends a text message through core's standard chat pipeline (`/run/send_message_box`:
    /// translation, VRChat Chatbox OSC, and TTS when enabled).
    pub fn send_chat_message(&self, id: &str, message: &str) {
        let payload = json!({ "id": id, "message": message });
        self.link.send("/run/send_message_box", Some(&payload));
    }

    /// Toggles VRChat OSC chatbox delivery (`SEND_MESSAGE_TO_VRC`).
    pub fn set_send_to_chatbox(&self, enabled: bool) {
        let endpoint = if enabled {
            "/set/enable/send_message_to_vrc"
        } else {
            "/set/disable/send_message_to_vrc"
        };
        self.link.send(endpoint, None);
    }

    /// Independently enables or disables TTS output via `astarot-core`'s voice controller.
    pub fn set_tts_enabled(&self, enabled: bool) {
        if enabled {
            let generation = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .snapshot
                .tts_generation;
            let payload = json!({ "generation": generation });
            self.link.send("/run/enable_tts", Some(&payload));
        } else {
            self.link.send("/run/disable_tts", None);
        }
    }

    /// Enables or disables forwarding recognized/translated captions to `astarot-overlay`,
    /// persisting the choice to core's `OVERLAY_DESKTOP` setting (`/set/{enable,disable}/overlay_desktop`).
    ///
    /// Serializes `enabled` state changes with `show`/`hide` under `caption_overlay`'s mutex so
    /// an in-flight caption update cannot reopen the window after disabling.
    pub fn set_caption_overlay_enabled(&self, enabled: bool) {
        if enabled {
            let (req_seq, accepting_speech, session_epoch) = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.snapshot.caption_overlay_enabled = true;
                guard.caption_overlay_request_seq += 1;
                let req_seq = guard.caption_overlay_request_seq;
                let req_id = format!("{CAPTION_OVERLAY_REQUEST_PREFIX}{req_seq}");
                guard.pending_caption_overlay_request_id = Some(req_id.clone());
                guard.caption_overlay_pref_dirty = true;
                self.link.send_with_id("/set/enable/overlay_desktop", None, &req_id);
                (req_seq, guard.accepting_speech, guard.session_epoch)
            };
            let applied = {
                let mut gate = self
                    .caption_overlay
                    .gate
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if req_seq >= gate.enabled_seq {
                    gate.enabled_seq = req_seq;
                    gate.enabled = true;
                    if accepting_speech && session_epoch >= gate.session_epoch {
                        gate.session_epoch = session_epoch;
                        gate.session_active = true;
                    }
                    true
                } else {
                    false
                }
            };
            // Read the latest caption and its sequence AFTER opening the gate so any caption
            // arriving right before `gate.enabled = true` (which skipped enqueue while disabled)
            // is captured here; any newer caption arriving after this read carries a higher
            // `caption_seq` and supersedes this replay via `enqueue_show`.
            if applied {
                let pending_caption = {
                    let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if guard.snapshot.caption_overlay_enabled
                        && guard.accepting_speech
                        && guard.latest_caption_epoch == Some(guard.session_epoch)
                        && !guard.snapshot.latest_caption.is_empty()
                    {
                        Some((
                            overlay_caption(&guard.snapshot.latest_original, &guard.snapshot.latest_translation, guard.caption_translation_only),
                            guard.session_epoch,
                            guard.latest_caption_seq,
                        ))
                    } else {
                        None
                    }
                };
                if let Some((text, epoch, caption_seq)) = pending_caption {
                    push_caption_to_overlay_with_seq(
                        &text,
                        Some(epoch),
                        Some(caption_seq),
                        &self.caption_overlay,
                        &self.shutting_down,
                        true,
                    );
                }
            }
        } else {
            let req_seq = {
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.snapshot.caption_overlay_enabled = false;
                guard.caption_overlay_request_seq += 1;
                let req_seq = guard.caption_overlay_request_seq;
                let req_id = format!("{CAPTION_OVERLAY_REQUEST_PREFIX}{req_seq}");
                guard.pending_caption_overlay_request_id = Some(req_id.clone());
                guard.caption_overlay_pref_dirty = true;
                self.link.send_with_id("/set/disable/overlay_desktop", None, &req_id);
                req_seq
            };
            let hide_rx = {
                let mut gate = self
                    .caption_overlay
                    .gate
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if req_seq >= gate.enabled_seq {
                    gate.enabled_seq = req_seq;
                    gate.enabled = false;
                    // Enqueue the unconditional hide while still holding `gate` so a concurrent
                    // re-enable cannot slip a Show in ahead of this Hide.
                    Some(self.caption_overlay.enqueue_hide(None))
                } else {
                    None
                }
            };
            if let Some(hide_rx) = hide_rx {
                let hide_result = self.caption_overlay.wait_hide(hide_rx);
                let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if guard.caption_overlay_request_seq == req_seq {
                    match hide_result {
                        Some(Ok(())) | None => {
                            guard.snapshot.caption_overlay_open = false;
                        }
                        Some(Err(err)) => {
                            guard.snapshot.caption_overlay_open = false;
                            guard.snapshot.caption_overlay_note = Some(err);
                        }
                    }
                }
            }
        }
        let waker = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .waker
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Sends an arbitrary core endpoint request (used by tests and advanced controls).
    /// Takes how the desktop captions look and where they stand, as the settings say now. Called
    /// once a frame; a look that changed applies at once to the caption on screen.
    pub fn set_desktop_caption_look(&self, look: DesktopCaptionLook) {
        {
            let mut gate = self.caption_overlay.gate.lock().unwrap_or_else(|e| e.into_inner());
            if gate.look == look {
                return;
            }
            gate.look = look.clone();
        }
        let on_screen = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.caption_translation_only = look.translation_only;
            // Also while the caption is still being shown: the worker draws it again once it is
            // on screen, with the text the new look gives, and drops it when it is not.
            (guard.accepting_speech
                && guard.latest_caption_epoch == Some(guard.session_epoch)
                && !guard.snapshot.latest_caption.is_empty())
            .then(|| {
                (
                    overlay_caption(&guard.snapshot.latest_original, &guard.snapshot.latest_translation, look.translation_only),
                    guard.session_epoch,
                    guard.latest_caption_seq,
                )
            })
        };
        // The caption on screen is drawn again in the new look; one that was taken away stays away.
        if let Some((text, epoch, caption_seq)) = on_screen {
            restyle_caption_on_overlay(&text, Some(epoch), Some(caption_seq), &self.caption_overlay, &self.shutting_down);
        }
    }

    pub fn send_request(&self, endpoint: &str, data: Option<&Value>) {
        self.link.send(endpoint, data);
    }

    /// Stops the core backend and closes any open Caption overlay cleanly.
    pub fn shutdown(&self) {
        if self.shutting_down.swap(true, Ordering::SeqCst) {
            return;
        }
        {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.accepting_speech = false;
            guard.snapshot.caption_overlay_open = false;
        }
        self.caption_overlay.shutdown_bounded();
        // If the user toggled the caption overlay right before closing CPUI, give the queued
        // `/set/{enable,disable}/overlay_desktop` request a short bounded window to complete on
        // core's dispatcher. If it is still pending when the window expires (for example while
        // startup or another route holds the dispatcher), stop the dispatcher first so no stale
        // earlier toggle can race, then write the user's latest preference directly into `Config`
        // so `core.shutdown()` persists it.
        let fallback_overlay_pref = {
            let deadline = Instant::now() + CAPTION_OVERLAY_SHUTDOWN_DRAIN_TIMEOUT;
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            while guard.pending_caption_overlay_request_id.is_some()
                && guard.snapshot.backend_exit_code.is_none()
            {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let (next_guard, wait_res) = self
                    .caption_overlay
                    .ack
                    .wait_timeout(guard, remaining)
                    .unwrap_or_else(|e| e.into_inner());
                guard = next_guard;
                if wait_res.timed_out() {
                    break;
                }
            }
            if guard.pending_caption_overlay_request_id.is_some()
                || guard.caption_overlay_pref_dirty
            {
                Some(guard.snapshot.caption_overlay_enabled)
            } else {
                None
            }
        };
        if let Some(desired) = fallback_overlay_pref {
            self.backend.dispatcher().stop(Duration::from_secs(2));
            let _ = self
                .backend
                .core()
                .config()
                .write(keys::OVERLAY_DESKTOP, desired);
        }
        let stopped = self.backend.kill_and_wait(Duration::from_secs(3));
        self.shutdown_completed.store(stopped, Ordering::SeqCst);
    }

    /// Whether [`Self::shutdown`] saw the core stop, which is when the settings are written.
    /// False before a shutdown, and after one whose wait ran out while the core was still
    /// stopping: what reads the settings next (a restart) must not start then.
    pub fn shutdown_completed(&self) -> bool {
        self.shutdown_completed.load(Ordering::SeqCst)
    }
}

impl Drop for RealtimeController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn parse_mic_options(value: &Value) -> Vec<MicDeviceOption> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let id = obj.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let label = obj
                .get("label")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)?;
            Some(MicDeviceOption { id, label })
        })
        .collect()
}

fn format_caption_line(original: &str, translation: &str) -> String {
    let orig = original.trim();
    let trans = translation.trim();
    match (orig.is_empty(), trans.is_empty()) {
        (true, true) => String::new(),
        (false, true) => orig.to_string(),
        (true, false) => trans.to_string(),
        (false, false) => format!("{trans} ({orig})"),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out
}

fn extract_error_text(status: u16, result: &Value) -> String {
    if let Some(obj) = result.as_object() {
        let code = obj.get("error_code").and_then(Value::as_str);
        let msg = obj.get("message").and_then(Value::as_str);
        match (code, msg) {
            (Some(c), Some(m)) if !m.is_empty() => return format!("{c}: {m}"),
            (Some(c), _) => return c.to_string(),
            (None, Some(m)) if !m.is_empty() => return m.to_string(),
            _ => {}
        }
    }
    if let Some(s) = result.as_str()
        && !s.is_empty()
    {
        return s.to_string();
    }
    format!("HTTP {status}")
}

fn is_realtime_stale_start(result: &Value) -> bool {
    result
        .get("details")
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        == Some("realtime_stale_start")
}

fn dispatch_non_immediate(
    sink_dispatcher: &OnceLock<Weak<Dispatcher>>,
    shutting_down: &AtomicBool,
    endpoint: &str,
    data: Option<&Value>,
) -> bool {
    if shutting_down.load(Ordering::SeqCst) {
        return false;
    }
    let Some(dispatcher) = sink_dispatcher.get().and_then(Weak::upgrade) else {
        return false;
    };
    dispatcher.receive_line(&astarot_core::protocol::request_line(endpoint, data));
    true
}

/// Dispatches the next queued microphone operation (auto-enable, auto-disable, or manual device
/// selection) or releases a deferred Start once no microphone operation remains pending.
///
/// Must be called under `SharedState`'s mutex so any concurrent `stop_mic_pipeline()` either
/// clears `pending_start` first or enqueues its disable strictly after a dispatched Start.
fn advance_mic_op_queue(
    guard: &mut SharedState,
    sink_dispatcher: &OnceLock<Weak<Dispatcher>>,
    shutting_down: &AtomicBool,
) {
    match guard.pending_mic_op.take() {
        Some(PendingMicOp::AutoEnable) => {
            guard.mic_op_in_flight = true;
            dispatch_non_immediate(
                sink_dispatcher,
                shutting_down,
                "/set/enable/auto_mic_select",
                None,
            );
        }
        Some(PendingMicOp::AutoDisable) => {
            guard.mic_op_in_flight = true;
            dispatch_non_immediate(
                sink_dispatcher,
                shutting_down,
                "/set/disable/auto_mic_select",
                None,
            );
        }
        Some(PendingMicOp::ManualSelect(next_ep, next_val)) => {
            guard.mic_op_in_flight = true;
            if guard.snapshot.auto_mic_select {
                // Auto-select is currently enabled (for example, an in-flight AutoEnable just
                // finished): disable auto-select first before saving the manual device so
                // realtime `capture_endpoint` never falls back to the OS default.
                guard.pending_mic_op = Some(PendingMicOp::ManualSelect(next_ep, next_val));
                dispatch_non_immediate(
                    sink_dispatcher,
                    shutting_down,
                    "/set/disable/auto_mic_select",
                    None,
                );
            } else {
                dispatch_non_immediate(sink_dispatcher, shutting_down, next_ep, Some(&next_val));
            }
        }
        None => {
            guard.mic_op_in_flight = false;
            if guard.pending_start {
                guard.pending_start = false;
                if dispatch_non_immediate(
                    sink_dispatcher,
                    shutting_down,
                    "/set/enable/transcription_send",
                    None,
                ) {
                    guard.in_flight_starts += 1;
                }
            }
        }
    }
    guard.sync_mic_selection_pending();
}

fn handle_mute_sync_lost(state: &Arc<Mutex<SharedState>>) {
    let waker = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending_start = false;
        if guard.snapshot.phase == RealtimePhase::Starting && guard.pending_stop_request_id.is_none()
        {
            guard.snapshot.phase = RealtimePhase::Stopped;
        }
        guard.waker.clone()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
}

fn extract_core_mic_generation(result: &Value) -> Option<u64> {
    result
        .get("mic")
        .and_then(|mic| mic.get("generation"))
        .and_then(Value::as_u64)
}

#[cfg(test)]
fn push_caption_to_overlay(
    caption: &str,
    expected_epoch: Option<u64>,
    _state: &Arc<Mutex<SharedState>>,
    caption_overlay: &CaptionOverlaySlot,
    shutting_down: &AtomicBool,
) {
    push_caption_to_overlay_with_seq(
        caption,
        expected_epoch,
        None,
        caption_overlay,
        shutting_down,
        true,
    );
}

fn push_caption_to_overlay_with_seq(
    caption: &str,
    expected_epoch: Option<u64>,
    caption_seq: Option<u64>,
    caption_overlay: &CaptionOverlaySlot,
    shutting_down: &AtomicBool,
    wait_for_completion: bool,
) {
    push_caption(caption, expected_epoch, caption_seq, caption_overlay, shutting_down, wait_for_completion, false);
}

/// Draws the caption on screen again in the look the settings name now, without giving it a
/// new display time; nothing when it is no longer on screen.
fn restyle_caption_on_overlay(caption: &str, expected_epoch: Option<u64>, caption_seq: Option<u64>, caption_overlay: &CaptionOverlaySlot, shutting_down: &AtomicBool) {
    push_caption(caption, expected_epoch, caption_seq, caption_overlay, shutting_down, false, true);
}

fn push_caption(
    caption: &str,
    expected_epoch: Option<u64>,
    caption_seq: Option<u64>,
    caption_overlay: &CaptionOverlaySlot,
    shutting_down: &AtomicBool,
    wait_for_completion: bool,
    restyle: bool,
) {
    if shutting_down.load(Ordering::SeqCst) || caption.trim().is_empty() {
        return;
    }

    let mut spec = OverlayWindowSpec::caption_default(DEFAULT_CAPTION_RECT);
    spec.title = format!(
        "ASTAROT Caption — {}",
        truncate_chars(caption, MAX_CAPTION_TITLE_CHARS)
    );
    spec.caption_text = Some(caption.trim().to_string());
    let look;

    // Fast pre-check under the non-blocking gate so disabled/stopped/stale captions never even
    // touch the overlay worker queue; the worker re-checks the same gate right before `show()`.
    {
        let gate = caption_overlay
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let stale_epoch = expected_epoch.is_some_and(|epoch| epoch != gate.session_epoch);
        if shutting_down.load(Ordering::SeqCst) || !gate.enabled || !gate.session_active || stale_epoch {
            return;
        }
        spec.font_path = gate.font_path.clone();
        look = gate.look.clone();
    }

    let queued = if restyle {
        caption_overlay.enqueue_restyle(spec, expected_epoch, caption_seq, look)
    } else {
        caption_overlay.enqueue_show(spec, expected_epoch, caption_seq, look)
    };
    let Some(reply_rx) = queued else {
        return;
    };
    // Core notification paths (`handle_backend_line`) pass `wait_for_completion = false` so they
    // never hold `Feed::send`'s delivery lock waiting on the overlay worker (which would delay
    // `/run/stop_realtime_asr` / `/run/stop_voice` by up to `op_timeout`); the worker still
    // updates `SharedState` and wakes the UI waker on completion.
    if wait_for_completion {
        let _ = reply_rx.recv_timeout(caption_overlay.op_timeout);
    }
}

fn handle_backend_line(
    raw: &str,
    state: &Arc<Mutex<SharedState>>,
    caption_overlay: &CaptionOverlaySlot,
    shutting_down: &AtomicBool,
    sink_dispatcher: &OnceLock<Weak<Dispatcher>>,
) {
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    let status = parsed.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
    let Some(endpoint) = parsed.get("endpoint").and_then(Value::as_str) else {
        return;
    };
    let result = parsed.get("result").unwrap_or(&Value::Null);
    let request_id = parsed.get("request_id").and_then(Value::as_str);

    // When a new mic session starts, query core's authoritative realtime mic generation before
    // locking `state` so late captions from an earlier core generation are rejected even after a
    // fast Stop -> Start cycle.
    let started_core_mic_gen =
        if endpoint == "/set/enable/transcription_send" && status == 200 && result.as_bool() == Some(true) {
            sink_dispatcher
                .get()
                .and_then(Weak::upgrade)
                .and_then(|dispatcher| {
                    let reply = dispatcher.call(Some("/get/data/realtime_asr_state"), &Value::Null);
                    (reply.status == 200)
                        .then(|| extract_core_mic_generation(&reply.result))
                        .flatten()
                })
        } else {
            None
        };

    let mut caption_to_push: Option<(String, u64, u64)> = None;
    let mut activate_caption_epoch: Option<u64> = None;
    let mut deactivate_caption_epoch: Option<u64> = None;
    let mut sync_caption_overlay_enabled: Option<(bool, u64)> = None;
    let mut caption_overlay_ack_changed = false;

    let waker = {
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());

        match endpoint {
            "/run/initialization_complete" => {
                let snap = &mut guard.snapshot;
                snap.ready = true;
                if snap.phase == RealtimePhase::Initializing {
                    snap.phase = RealtimePhase::Idle;
                }
                if let Some(obj) = result.as_object() {
                    if let Some(opts) = obj.get("/get/data/selectable_mic_device_options") {
                        let parsed_opts = parse_mic_options(opts);
                        if !parsed_opts.is_empty() {
                            snap.mic_options = parsed_opts;
                        }
                    }
                    if let Some(id) = obj
                        .get("/get/data/selected_mic_device_id")
                        .and_then(Value::as_str)
                    {
                        snap.selected_mic_id = id.to_string();
                    }
                    if let Some(name) = obj
                        .get("/get/data/selected_mic_device")
                        .and_then(Value::as_str)
                    {
                        snap.selected_mic_name = name.to_string();
                    }
                    if let Some(auto) = obj
                        .get("/get/data/auto_mic_select")
                        .and_then(Value::as_bool)
                    {
                        snap.auto_mic_select = auto;
                    }
                    if let Some(vs) = obj.get("/get/data/voice_status") {
                        apply_voice_status(snap, vs);
                    }
                    if let Some(en) = obj
                        .get("/get/data/send_message_to_vrc")
                        .and_then(Value::as_bool)
                    {
                        snap.send_to_chatbox = en;
                    }
                    // Whether translation is on is not among the start-up's reads: it is read
                    // from the settings when the controller attaches, and the core says each
                    // change after that.
                    if guard.caption_overlay_request_seq == 0
                        && let Some(en) = obj
                            .get("/get/data/overlay_desktop")
                            .and_then(Value::as_bool)
                    {
                        guard.snapshot.caption_overlay_enabled = en;
                        sync_caption_overlay_enabled = Some((en, 0));
                    }
                }
            }
            "/run/selectable_mic_device_options" | "/get/data/selectable_mic_device_options" => {
                if status == 200 {
                    guard.snapshot.mic_options = parse_mic_options(result);
                }
            }
            "/run/selected_mic_device" => {
                if status == 200
                    && let Some(name) = result.as_str()
                {
                    guard.snapshot.selected_mic_name = name.to_string();
                }
            }
            "/run/selected_mic_device_id" => {
                if status == 200
                    && let Some(id) = result.as_str()
                {
                    guard.snapshot.selected_mic_id = id.to_string();
                }
            }
            "/set/data/selected_mic_device" | "/set/data/selected_mic_device_id" => {
                if status == 200 {
                    if let Some(val) = result.as_str() {
                        if endpoint == "/set/data/selected_mic_device_id" {
                            guard.snapshot.selected_mic_id = val.to_string();
                        } else {
                            guard.snapshot.selected_mic_name = val.to_string();
                        }
                    }
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else if guard.pending_mic_op.is_some() {
                    // Superseded by a newer user selection: proceed to the latest choice.
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                    guard.mic_op_in_flight = false;
                    guard.pending_start = false;
                    if !guard.snapshot.mic_active {
                        guard.snapshot.phase = RealtimePhase::Error;
                    }
                    guard.sync_mic_selection_pending();
                }
            }
            "/set/enable/auto_mic_select" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    guard.snapshot.auto_mic_select = val;
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else if guard.pending_mic_op.is_some() {
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                    guard.mic_op_in_flight = false;
                    guard.pending_start = false;
                    guard.sync_mic_selection_pending();
                }
            }
            "/set/disable/auto_mic_select" => {
                if status == 200 && result.as_bool() == Some(false) {
                    guard.snapshot.auto_mic_select = false;
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else if matches!(guard.pending_mic_op, Some(PendingMicOp::AutoEnable)) {
                    // User switched back to Auto while disabling failed: honor the latest intent.
                    advance_mic_op_queue(&mut guard, sink_dispatcher, shutting_down);
                } else {
                    guard.snapshot.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        tr!(text::AUTO_MIC_OFF_FAILED).to_string()
                    });
                    guard.pending_mic_op = None;
                    guard.mic_op_in_flight = false;
                    guard.pending_start = false;
                    if !guard.snapshot.mic_active {
                        guard.snapshot.phase = RealtimePhase::Error;
                    }
                    guard.sync_mic_selection_pending();
                }
            }
            "/run/stop_realtime_asr" | "/get/data/realtime_asr_state" => {
                if status == 200
                    && let Some(core_gen) = extract_core_mic_generation(result)
                {
                    guard.core_mic_generation = Some(
                        guard
                            .core_mic_generation
                            .map_or(core_gen, |cur| cur.max(core_gen)),
                    );
                }
            }
            "/set/enable/transcription_send" => {
                guard.in_flight_starts = guard.in_flight_starts.saturating_sub(1);
                if guard.snapshot.backend_exit_code.is_some() {
                    // An answer that arrives after the backend ended opens nothing again: what
                    // the end left on screen (the error, the stopped state) stays.
                } else if status == 200 && result.as_bool() == Some(true) {
                    if guard.snapshot.phase == RealtimePhase::Stopping
                        || guard.pending_stop_request_id.is_some()
                    {
                        // Stop was already queued behind this Start; keep `Stopping` and leave
                        // speech/caption delivery closed until the queued Stop response completes.
                        guard.snapshot.mic_active = true;
                    } else {
                        guard.snapshot.mic_active = true;
                        guard.snapshot.phase = RealtimePhase::Listening;
                        guard.snapshot.last_error = None;
                        guard.accepting_speech = true;
                        guard.session_epoch += 1;
                        if let Some(core_gen) = started_core_mic_gen {
                            guard.core_mic_generation = Some(
                                guard
                                    .core_mic_generation
                                    .map_or(core_gen, |cur| cur.max(core_gen)),
                            );
                        }
                        activate_caption_epoch = Some(guard.session_epoch);
                    }
                } else if is_realtime_stale_start(result) {
                    // Expected cancellation triggered by `/run/stop_realtime_asr` (or a newer
                    // start); never surface it as a start failure.
                    if guard.in_flight_starts == 0 {
                        guard.snapshot.mic_active = false;
                        if guard.snapshot.phase == RealtimePhase::Starting
                            && guard.pending_stop_request_id.is_none()
                        {
                            guard.snapshot.phase = RealtimePhase::Stopped;
                        }
                    }
                } else {
                    guard.snapshot.mic_active = false;
                    guard.accepting_speech = false;
                    if guard.pending_stop_request_id.is_none() {
                        guard.snapshot.phase = RealtimePhase::Error;
                    }
                    guard.snapshot.last_error = Some(if status >= 400 {
                        extract_error_text(status, result)
                    } else {
                        tr!(text::MIC_START_FAILED).to_string()
                    });
                }
            }
            "/set/disable/transcription_send" => {
                let stop_reply_matches = match guard.pending_stop_request_id.as_deref() {
                    Some(expected) => request_id == Some(expected),
                    None => true,
                };
                if guard.snapshot.backend_exit_code.is_some() {
                    // The end retired every stop still out, so no ID is left to tell an older
                    // answer from the latest: none of them changes what the end left on screen.
                } else if !stop_reply_matches {
                    // Unsolicited notification (for example from immediate `/run/stop_realtime_asr`)
                    // or a superseded stop reply while our latest queued Stop request is still in
                    // flight: clear active capture/captions, but stay in `Stopping` until the
                    // queued Stop response arrives so a new Start cannot race ahead of it.
                    if status == 200 && result.as_bool() != Some(true) {
                        let was_accepting = guard.accepting_speech;
                        guard.snapshot.mic_active = false;
                        guard.accepting_speech = false;
                        if was_accepting {
                            guard.session_epoch += 1;
                            deactivate_caption_epoch = Some(guard.session_epoch);
                        }
                    }
                } else {
                    guard.pending_stop_request_id = None;
                    if status == 200 && result.as_bool() != Some(true) {
                        let was_accepting = guard.accepting_speech;
                        guard.snapshot.mic_active = false;
                        guard.accepting_speech = false;
                        if was_accepting {
                            guard.session_epoch += 1;
                            deactivate_caption_epoch = Some(guard.session_epoch);
                        }
                        if guard.snapshot.phase != RealtimePhase::Error
                            && guard.in_flight_starts == 0
                            && !guard.pending_start
                        {
                            guard.snapshot.phase = RealtimePhase::Stopped;
                        }
                    } else {
                        guard.snapshot.phase = RealtimePhase::Error;
                        guard.snapshot.last_error = Some(if status >= 400 {
                            extract_error_text(status, result)
                        } else {
                            tr!(text::MIC_STOP_UNCONFIRMED).to_string()
                        });
                    }
                }
            }
            "/run/transcription_send_mic_message" => {
                if guard.accepting_speech && result["delivery_reason"] != "held" {
                    let orig = result
                        .get("original")
                        .and_then(|o| o.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let trans_joined = extract_translations(result).join(" / ");
                    guard.latest_caption_item_id = None;
                    guard.snapshot.latest_original = orig.to_string();
                    guard.snapshot.latest_translation = trans_joined.clone();
                    guard.snapshot.utterance_count += 1;
                    guard.snapshot.phase = if !trans_joined.is_empty() {
                        RealtimePhase::Translated
                    } else {
                        RealtimePhase::Listening
                    };
                    let caption = format_caption_line(orig, &trans_joined);
                    if !caption.is_empty() {
                        guard.snapshot.latest_caption = caption;
                        guard.latest_caption_epoch = Some(guard.session_epoch);
                        guard.latest_caption_seq += 1;
                        let shown = overlay_caption(orig, &trans_joined, guard.caption_translation_only);
                        caption_to_push =
                            Some((shown, guard.session_epoch, guard.latest_caption_seq));
                    }
                }
            }
            "/run/realtime_caption" => {
                let is_non_mic_source = result
                    .get("source")
                    .and_then(Value::as_str)
                    .is_some_and(|src| src != "mic");
                let event_core_gen = result.get("generation").and_then(Value::as_u64);
                let stale_core_gen = match (guard.core_mic_generation, event_core_gen) {
                    (Some(current), Some(incoming)) => incoming < current,
                    _ => false,
                };
                if guard.accepting_speech && !is_non_mic_source && !stale_core_gen {
                    if let Some(incoming) = event_core_gen {
                        guard.core_mic_generation = Some(
                            guard
                                .core_mic_generation
                                .map_or(incoming, |cur| cur.max(incoming)),
                        );
                    }
                    let caption_state = result.get("state").and_then(Value::as_str).unwrap_or("");
                    let item_id = result
                        .get("item_id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let text = result
                        .get("original")
                        .and_then(|o| o.get("message"))
                        .and_then(Value::as_str)
                        .or_else(|| result.get("text").and_then(Value::as_str))
                        .unwrap_or("");
                    let trans_joined = extract_translations(result).join(" / ");
                    match caption_state {
                        "partial" | "final" => {
                            let utterance_changed = item_id.is_none()
                                || guard.latest_caption_item_id != item_id
                                || caption_state == "partial";
                            if utterance_changed {
                                guard.snapshot.latest_translation.clear();
                            }
                            if item_id.is_some() {
                                guard.latest_caption_item_id = item_id;
                            }
                            guard.snapshot.latest_original = text.to_string();
                            if caption_state == "final" {
                                guard.snapshot.utterance_count += 1;
                            }
                            if guard.snapshot.mic_active {
                                guard.snapshot.phase = RealtimePhase::Listening;
                            }
                            let caption = format_caption_line(text, "");
                            if !caption.is_empty() {
                                guard.snapshot.latest_caption = caption.clone();
                                guard.latest_caption_epoch = Some(guard.session_epoch);
                                guard.latest_caption_seq += 1;
                                caption_to_push =
                                    Some((caption, guard.session_epoch, guard.latest_caption_seq));
                            }
                        }
                        "translated" => {
                            // Drop late translations that belong to a superseded utterance so an old
                            // translation is never combined with the next utterance's original text.
                            let stale_item = match (
                                guard.latest_caption_item_id.as_ref(),
                                item_id.as_ref(),
                            ) {
                                (Some(current), Some(incoming)) => current != incoming,
                                _ => false,
                            };
                            if !stale_item {
                                if item_id.is_some() {
                                    guard.latest_caption_item_id = item_id;
                                }
                                if !text.is_empty() {
                                    guard.snapshot.latest_original = text.to_string();
                                }
                                guard.snapshot.latest_translation = trans_joined.clone();
                                guard.snapshot.phase = RealtimePhase::Translated;
                                let caption = format_caption_line(
                                    &guard.snapshot.latest_original,
                                    &guard.snapshot.latest_translation,
                                );
                                if !caption.is_empty() {
                                    guard.snapshot.latest_caption = caption;
                                    guard.latest_caption_epoch = Some(guard.session_epoch);
                                    guard.latest_caption_seq += 1;
                                    let shown = overlay_caption(
                                        &guard.snapshot.latest_original,
                                        &guard.snapshot.latest_translation,
                                        guard.caption_translation_only,
                                    );
                                    caption_to_push = Some((
                                        shown,
                                        guard.session_epoch,
                                        guard.latest_caption_seq,
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "/get/data/voice_status"
            | "/run/enable_tts"
            | "/run/disable_tts"
            | "/run/stop_voice" => {
                if status == 200 {
                    apply_voice_status(&mut guard.snapshot, result);
                } else if status >= 400 {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/translation" | "/set/disable/translation" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    guard.snapshot.translation_enabled = val;
                } else if status >= 400 {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                }
            }
            // The core turned translation off by itself (the GPU ran out of memory): it says so
            // with the value in the refusal's `data`. The words are the notice's to say.
            "/run/enable_translation" => {
                if let Some(val) = result.as_bool().or_else(|| result.get("data").and_then(Value::as_bool)) {
                    guard.snapshot.translation_enabled = val;
                }
            }
            "/set/enable/send_message_to_vrc" | "/set/disable/send_message_to_vrc" => {
                if status == 200
                    && let Some(val) = result.as_bool()
                {
                    guard.snapshot.send_to_chatbox = val;
                } else if status >= 400 {
                    guard.snapshot.last_error = Some(extract_error_text(status, result));
                }
            }
            "/set/enable/overlay_desktop" | "/set/disable/overlay_desktop" => {
                // Enforce monotonic request identity even after `pending_caption_overlay_request_id`
                // has been cleared (e.g. a later Disable returned 423 first, followed by a delayed
                // 200 from an earlier Enable).
                let is_current = match parse_caption_overlay_request_seq(request_id) {
                    Some(seq) => seq == guard.caption_overlay_request_seq,
                    None => guard.pending_caption_overlay_request_id.is_none(),
                };
                if is_current {
                    if guard.pending_caption_overlay_request_id.take().is_some() {
                        caption_overlay_ack_changed = true;
                    }
                    if status == 200
                        && let Some(val) = result.as_bool()
                    {
                        guard.caption_overlay_pref_dirty = false;
                        guard.snapshot.caption_overlay_enabled = val;
                        sync_caption_overlay_enabled = Some((val, guard.caption_overlay_request_seq));
                    } else if status >= 400 {
                        guard.snapshot.last_error = Some(extract_error_text(status, result));
                    }
                }
            }
            "/run/enable_osc_query" => {
                let enabled = result.get("data").and_then(Value::as_bool).unwrap_or(true);
                let mute_sync_disabled = result
                    .get("disabled_functions")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("vrc_mic_mute_sync")));
                let mic_stopped =
                    result.get("microphone_stopped").and_then(Value::as_bool) == Some(true);
                if mute_sync_disabled {
                    guard.mute_sync_notice_key = Some(text::MUTE_SYNC_DISABLED);
                    guard.snapshot.mute_sync_notice = None;
                } else if enabled {
                    guard.mute_sync_notice_key = None;
                    guard.snapshot.mute_sync_notice = None;
                }
                if mute_sync_disabled || mic_stopped {
                    // Revoke any Start still waiting on an in-flight device selection so it cannot
                    // fire automatically after mute sync was lost or core stopped capture.
                    guard.pending_start = false;
                }
                if mic_stopped {
                    guard.snapshot.mic_active = false;
                    guard.accepting_speech = false;
                    guard.session_epoch += 1;
                    deactivate_caption_epoch = Some(guard.session_epoch);
                    if guard.snapshot.phase != RealtimePhase::Error
                        && guard.pending_stop_request_id.is_none()
                    {
                        guard.snapshot.phase = RealtimePhase::Stopped;
                    }
                } else if mute_sync_disabled
                    && guard.snapshot.phase == RealtimePhase::Starting
                    && guard.pending_stop_request_id.is_none()
                {
                    guard.snapshot.phase = RealtimePhase::Stopped;
                }
            }
            "/set/enable/vrc_mic_mute_sync" => {
                if status == 200 && result.as_bool() == Some(true) {
                    guard.mute_sync_notice_key = None;
                    guard.snapshot.mute_sync_notice = None;
                }
            }
            "/run/error_device"
            | "/run/message_output_error"
            | "/run/error_translation_mic_vram_overflow" => {
                let err_text = extract_error_text(status, result);
                guard.snapshot.last_error = Some(err_text);
                if endpoint != "/run/message_output_error" {
                    guard.snapshot.phase = RealtimePhase::Error;
                }
            }
            // Speech recognition failed and the core stopped its source. The line is told, not
            // refused (its status is 200), and names the source: only the microphone's failure
            // is this controller's phase; the listening side's is said and nothing more.
            "/run/transcription_recognition_error" => {
                guard.snapshot.last_error = Some(extract_error_text(status, result));
                if result.get("source").and_then(Value::as_str) != Some("speaker") {
                    guard.snapshot.phase = RealtimePhase::Error;
                }
            }
            _ => {}
        }

        guard.waker.clone()
    };

    if caption_overlay_ack_changed {
        caption_overlay.ack.notify_all();
    }

    if let Some((enabled, expected_seq)) = sync_caption_overlay_enabled
        && !shutting_down.load(Ordering::SeqCst)
    {
        let should_hide = {
            let mut gate = caption_overlay
                .gate
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if expected_seq >= gate.enabled_seq {
                gate.enabled_seq = expected_seq;
                gate.enabled = enabled;
                if !enabled {
                    Some(caption_overlay.enqueue_hide(None))
                } else {
                    None
                }
            } else {
                // Superseded by a newer `set_caption_overlay_enabled` after `state` unlocked.
                None
            }
        };
        if let Some(hide_rx) = should_hide {
            let hide_err = caption_overlay.wait_hide(hide_rx).and_then(Result::err);
            let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
            if expected_seq >= guard.caption_overlay_request_seq {
                guard.snapshot.caption_overlay_open = false;
                if let Some(err) = hide_err {
                    guard.snapshot.caption_overlay_note = Some(err);
                }
            }
        }
    }

    if let Some(epoch) = activate_caption_epoch
        && !shutting_down.load(Ordering::SeqCst)
    {
        let mut gate = caption_overlay
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if epoch > gate.session_epoch {
            gate.session_epoch = epoch;
            gate.session_active = true;
        }
    }

    if let Some(epoch) = deactivate_caption_epoch {
        let hide_rx = caption_overlay.close_epoch_and_enqueue_hide(epoch);
        let hide_err = caption_overlay.wait_hide(hide_rx).and_then(Result::err);
        let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
        if epoch >= guard.session_epoch {
            guard.snapshot.caption_overlay_open = false;
        }
        if let Some(err) = hide_err {
            guard.snapshot.caption_overlay_note = Some(err);
        }
    }

    if let Some((caption, epoch, caption_seq)) = caption_to_push {
        push_caption_to_overlay_with_seq(
            &caption,
            Some(epoch),
            Some(caption_seq),
            caption_overlay,
            shutting_down,
            false,
        );
    }

    if let Some(waker) = waker {
        waker.wake();
    }
}

fn extract_translations(result: &Value) -> Vec<&str> {
    result
        .get("translations")
        .or_else(|| result.get("translation"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("message")
                        .and_then(Value::as_str)
                        .or_else(|| item.as_str())
                })
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn apply_voice_status(snap: &mut RealtimeSnapshot, value: &Value) {
    if let Some(generation) = value.get("tts_generation").and_then(Value::as_u64) {
        if generation < snap.tts_generation {
            // Drop stale voice_status snapshots so an asynchronous server_ended refresh cannot
            // roll back a newer `tts_generation` / `tts_enabled` state.
            return;
        }
        snap.tts_generation = generation;
    }
    if let Some(enabled) = value.get("tts_enabled").and_then(Value::as_bool) {
        snap.tts_enabled = enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_overlay::OverlayCapabilities;

    #[test]
    fn phase_labels_and_failures_follow_the_ui_language() {
        let phases = [
            RealtimePhase::Initializing,
            RealtimePhase::Idle,
            RealtimePhase::Starting,
            RealtimePhase::Listening,
            RealtimePhase::Translated,
            RealtimePhase::Stopping,
            RealtimePhase::Stopped,
            RealtimePhase::Error,
        ];
        let labels = || phases.map(|phase| phase.label().to_string());
        {
            let _language = astarot_i18n::testing::use_language("ja");
            assert_eq!(
                labels(),
                ["初期化中", "待機", "開始中", "認識中", "翻訳済み", "停止中", "停止", "エラー"]
            );
            assert_eq!(
                tr!(text::BACKEND_EXITED, code = "3").to_string(),
                "バックエンドが異常終了しました（終了コード: 3）"
            );
            assert_eq!(
                tr!(text::MIC_START_FAILED).to_string(),
                "マイク認識を開始できませんでした（利用可能なマイクまたは設定を確認してください）"
            );
        }
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(
            labels(),
            ["Initializing", "Idle", "Starting", "Listening", "Translated", "Stopping", "Stopped", "Error"]
        );
        assert_eq!(
            tr!(text::BACKEND_EXITED, code = "3").to_string(),
            "The ASTAROT engine stopped unexpectedly (exit code: 3)."
        );
    }

    struct CountingOverlayBackend {
        shows: Arc<Mutex<Vec<String>>>,
        open: bool,
    }

    impl OverlayBackend for CountingOverlayBackend {
        fn capabilities(&self) -> OverlayCapabilities {
            OverlayCapabilities {
                frameless: true,
                transparent: true,
                always_on_top: true,
                click_through: true,
                skip_taskbar: true,
                programmatic_placement: true,
            }
        }

        fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            self.open = true;
            self.shows.lock().unwrap().push(spec.title.clone());
            Ok(())
        }

        fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            self.shows.lock().unwrap().push(spec.title.clone());
            Ok(())
        }

        fn set_click_through(
            &mut self,
            _kind: OverlayKind,
            _enabled: bool,
        ) -> Result<(), OverlayError> {
            Ok(())
        }

        fn close(&mut self, _kind: OverlayKind) -> Result<(), OverlayError> {
            self.open = false;
            Ok(())
        }

        fn is_open(&self, _kind: OverlayKind) -> bool {
            self.open
        }
    }

    fn test_state(
        overlay_enabled: bool,
        shows: Arc<Mutex<Vec<String>>>,
    ) -> (Arc<Mutex<SharedState>>, CaptionOverlaySlot, Arc<AtomicBool>) {
        test_state_with_backend(
            overlay_enabled,
            Box::new(CountingOverlayBackend { shows, open: false }),
        )
    }

    fn test_state_with_backend(
        overlay_enabled: bool,
        backend: Box<dyn OverlayBackend>,
    ) -> (Arc<Mutex<SharedState>>, CaptionOverlaySlot, Arc<AtomicBool>) {
        let snapshot = RealtimeSnapshot {
            ready: true,
            phase: RealtimePhase::Listening,
            mic_active: true,
            translation_enabled: true,
            send_to_chatbox: true,
            tts_enabled: false,
            tts_generation: 0,
            caption_overlay_enabled: overlay_enabled,
            caption_overlay_open: false,
            caption_overlay_available: true,
            caption_glyph_rendering: false,
            caption_overlay_note: None,
            caption_updates: 0,
            auto_mic_select: true,
            mic_selection_pending: false,
            mic_request_pending: false,
            selected_mic_id: String::new(),
            selected_mic_name: String::new(),
            mic_options: Vec::new(),
            latest_original: String::new(),
            latest_translation: String::new(),
            latest_caption: String::new(),
            utterance_count: 0,
            mute_sync_notice: None,
            last_error: None,
            backend_exit_code: None,
        };
        let state = Arc::new(Mutex::new(SharedState {
            snapshot,
            latest_caption_item_id: None,
            latest_caption_epoch: None,
            latest_caption_seq: 0,
            caption_translation_only: false,
            pending_mic_op: None,
            mic_op_in_flight: false,
            pending_start: false,
            in_flight_starts: 0,
            stop_request_seq: 0,
            pending_stop_request_id: None,
            caption_overlay_request_seq: 0,
            pending_caption_overlay_request_id: None,
            caption_overlay_pref_dirty: false,
            core_mic_generation: None,
            session_epoch: 1,
            accepting_speech: true,
            backend_exit_error_code: None,
            mute_sync_notice_key: None,
            waker: None,
        }));
        let shutting_down = Arc::new(AtomicBool::new(false));
        let overlay = Arc::new(CaptionOverlayHandle::new(
            Some(OverlayManager::new(backend)),
            overlay_enabled,
            true,
            1,
            Arc::clone(&state),
            Arc::clone(&shutting_down),
            OVERLAY_OP_TIMEOUT,
        ));
        (state, overlay, shutting_down)
    }

    #[test]
    fn new_partial_clears_previous_translation_and_drops_stale_item_translation() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Utterance A translated.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "state": "translated",
                    "item_id": "item-a",
                    "original": { "message": "おはよう" },
                    "translations": [{ "message": "Good morning" }]
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "おはよう");
            assert_eq!(guard.snapshot.latest_translation, "Good morning");
        }

        // Utterance B partial arrives -> must clear A's translation immediately.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "state": "partial",
                    "item_id": "item-b",
                    "text": "こんばんは"
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "こんばんは");
            assert!(
                guard.snapshot.latest_translation.is_empty(),
                "new utterance partial must clear previous utterance translation"
            );
        }

        // Late translation for superseded item-a must not attach to item-b.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "state": "translated",
                    "item_id": "item-a",
                    "original": { "message": "おはよう" },
                    "translations": [{ "message": "Late A" }]
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "こんばんは");
            assert!(guard.snapshot.latest_translation.is_empty());
        }
    }

    #[test]
    fn disabled_caption_overlay_cannot_be_reopened_by_inflight_push() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, Arc::clone(&shows));
        // Simulate stale `snapshot.caption_overlay_enabled = true` while overlay lock already disabled it.
        state.lock().unwrap().snapshot.caption_overlay_enabled = true;

        push_caption_to_overlay("should not appear", Some(1), &state, &overlay, &shutting_down);
        assert!(shows.lock().unwrap().is_empty());
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn stop_blocks_inflight_caption_reopen_and_late_speech_events() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Simulate `stop_mic_pipeline()` closing the session epoch while `overlay.enabled` stays true.
        {
            let mut guard = state.lock().unwrap();
            guard.accepting_speech = false;
            guard.session_epoch += 1;
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.snapshot.caption_overlay_open = false;
        }
        {
            let mut ov = overlay.gate.lock().unwrap();
            ov.session_epoch = 2;
            ov.session_active = false;
        }

        // 1. An already-prepared in-flight caption push from epoch 1 must not reopen the window.
        push_caption_to_overlay("stale caption", Some(1), &state, &overlay, &shutting_down);
        assert!(shows.lock().unwrap().is_empty());
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);

        // 2. Late speech/caption events arriving while Stopping/Stopped must not overwrite the phase.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/transcription_send_mic_message",
                "result": {
                    "original": { "message": "遅れた発話" },
                    "translations": [{ "message": "Late utterance" }]
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
            assert_eq!(guard.snapshot.utterance_count, 0);
            assert!(shows.lock().unwrap().is_empty());
        }
    }

    /// Hears one line the core sent by itself.
    fn hear(state: &Arc<Mutex<SharedState>>, overlay: &CaptionOverlaySlot, shutting_down: &AtomicBool, line: Value) {
        handle_backend_line(&line.to_string(), state, overlay, shutting_down, &OnceLock::new());
    }

    #[test]
    fn held_mic_input_does_not_reopen_the_caption_overlay() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        hear(&state, &overlay, &shutting_down, json!({
            "status": 200, "endpoint": "/run/transcription_send_mic_message",
            "result": { "original": { "message": "draft" }, "delivery_reason": "held" }
        }));
        assert!(state.lock().unwrap().snapshot.latest_caption.is_empty());
        assert!(shows.lock().unwrap().is_empty());
    }

    #[test]
    fn translation_the_core_turned_off_by_itself_shows_off() {
        let (state, overlay, shutting_down) = test_state(false, Arc::new(Mutex::new(Vec::new())));
        assert!(state.lock().unwrap().snapshot.translation_enabled);

        // As the core says it when the GPU ran out of memory: a refusal with the value in `data`.
        hear(
            &state,
            &overlay,
            &shutting_down,
            json!({
                "status": 400,
                "endpoint": "/run/enable_translation",
                "result": { "error_code": "TRANSLATION_DISABLED_VRAM", "message": "", "data": false, "details": {} }
            }),
        );

        let guard = state.lock().unwrap();
        assert!(!guard.snapshot.translation_enabled);
        // The words are the notice's: the voice route is not put into an error by it.
        assert_eq!(guard.snapshot.phase, RealtimePhase::Listening);
        assert_eq!(guard.snapshot.last_error, None);
    }

    #[test]
    fn a_failure_of_speech_recognition_is_said_and_only_the_microphones_is_the_routes_error() {
        let failure = |source: &str| {
            json!({
                "status": 200,
                "endpoint": "/run/transcription_recognition_error",
                "result": {
                    "text": "",
                    "language": null,
                    "recognition_error": true,
                    "error_code": "TRANSCRIPTION_DEVICE_LOST",
                    "stage": "capture",
                    "source": source,
                    "message": "The device went away.",
                    "recoverable": false
                }
            })
        };

        let (state, overlay, shutting_down) = test_state(false, Arc::new(Mutex::new(Vec::new())));
        hear(&state, &overlay, &shutting_down, failure("speaker"));
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.last_error.as_deref(), Some("TRANSCRIPTION_DEVICE_LOST: The device went away."));
            assert_eq!(guard.snapshot.phase, RealtimePhase::Listening, "the listening side is not the microphone's route");
        }

        hear(&state, &overlay, &shutting_down, failure("mic"));
        assert_eq!(state.lock().unwrap().snapshot.phase, RealtimePhase::Error);
    }

    #[test]
    fn names_the_core_never_sends_change_nothing() {
        let (state, overlay, shutting_down) = test_state(false, Arc::new(Mutex::new(Vec::new())));
        let before = state.lock().unwrap().snapshot.clone();

        for endpoint in ["/run/voice_status", "/run/realtime_asr_error"] {
            hear(
                &state,
                &overlay,
                &shutting_down,
                json!({ "status": 400, "endpoint": endpoint, "result": { "error_code": "X", "tts_enabled": true } }),
            );
        }
        // The start-up's reads carry no `/get/data/translation`: one that came would not be read.
        hear(
            &state,
            &overlay,
            &shutting_down,
            json!({ "status": 200, "endpoint": "/run/initialization_complete", "result": { "/get/data/translation": false } }),
        );

        let after = state.lock().unwrap().snapshot.clone();
        assert_eq!(after.translation_enabled, before.translation_enabled);
        assert_eq!(after.tts_enabled, before.tts_enabled);
        assert_eq!(after.phase, before.phase);
        assert_eq!(after.last_error, before.last_error);
    }

    #[test]
    fn stale_voice_status_generation_does_not_overwrite_newer_tts_state() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, _, _) = test_state(false, shows);
        let mut guard = state.lock().unwrap();

        apply_voice_status(
            &mut guard.snapshot,
            &json!({ "tts_enabled": true, "tts_generation": 5 }),
        );
        assert!(guard.snapshot.tts_enabled);
        assert_eq!(guard.snapshot.tts_generation, 5);

        // Stale refresh from an older generation must be ignored.
        apply_voice_status(
            &mut guard.snapshot,
            &json!({ "tts_enabled": false, "tts_generation": 4 }),
        );
        assert!(guard.snapshot.tts_enabled);
        assert_eq!(guard.snapshot.tts_generation, 5);

        // Newer generation updates cleanly.
        apply_voice_status(
            &mut guard.snapshot,
            &json!({ "tts_enabled": false, "tts_generation": 6 }),
        );
        assert!(!guard.snapshot.tts_enabled);
        assert_eq!(guard.snapshot.tts_generation, 6);
    }

    #[test]
    fn a_microphone_request_on_its_way_is_told_whatever_the_phase_says() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, _overlay, _shutting_down) = test_state(false, shows);
        let mut guard = state.lock().unwrap();
        // A device error or a lost mute sync can set these phases while a start is unanswered.
        for phase in [RealtimePhase::Error, RealtimePhase::Stopped, RealtimePhase::Idle] {
            guard.snapshot.phase = phase;
            assert!(!guard.mic_request_pending(), "nothing on its way");
            guard.pending_start = true;
            assert!(guard.mic_request_pending(), "a start waiting to be sent");
            guard.pending_start = false;
            guard.in_flight_starts = 1;
            assert!(guard.mic_request_pending(), "a start sent and not answered");
            guard.in_flight_starts = 0;
            guard.pending_stop_request_id = Some("cpui-stop-1".to_string());
            assert!(guard.mic_request_pending(), "a stop sent and not answered");
            guard.pending_stop_request_id = None;
        }
        // The backend has ended with a start still counted: nothing answers it any more, and
        // there is nothing to stop.
        guard.in_flight_starts = 1;
        guard.snapshot.phase = RealtimePhase::Error;
        assert!(guard.mic_request_pending());
        guard.snapshot.backend_exit_code = Some(1);
        assert!(!guard.mic_request_pending(), "an ended backend leaves nothing to take back");
    }

    #[test]
    fn an_ended_backend_leaves_no_start_or_stop_under_way() {
        for (phase, code, shutting_down, expected) in [
            (RealtimePhase::Starting, 0, false, RealtimePhase::Stopped),
            (RealtimePhase::Stopping, 0, false, RealtimePhase::Stopped),
            (RealtimePhase::Stopping, 1, true, RealtimePhase::Stopped),
            (RealtimePhase::Starting, 1, false, RealtimePhase::Error),
            (RealtimePhase::Listening, 0, false, RealtimePhase::Listening),
        ] {
            let (state, _overlay, _shutting_down) = test_state(false, Arc::new(Mutex::new(Vec::new())));
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = phase;
            guard.snapshot.mic_active = true;
            guard.accepting_speech = true;
            guard.in_flight_starts = 1;
            guard.pending_stop_request_id = Some("cpui-stop-1".to_string());
            guard.retire_ended_backend(code, shutting_down);
            assert_eq!(guard.snapshot.phase, expected, "{phase:?} ended with {code}");
            assert_eq!(guard.snapshot.backend_exit_code, Some(code));
            assert!(!guard.snapshot.mic_active && !guard.accepting_speech);
            assert!(!guard.mic_request_pending());
        }
    }

    #[test]
    fn a_start_answered_after_the_backend_ended_opens_nothing_again() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.in_flight_starts = 1;
            guard.retire_ended_backend(1, false);
        }
        let epoch = state.lock().unwrap().session_epoch;

        handle_backend_line(
            &json!({ "status": 200, "endpoint": "/set/enable/transcription_send", "result": true }).to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.snapshot.phase, RealtimePhase::Error);
        assert!(guard.snapshot().last_error.is_some(), "the end's error stays on screen");
        assert!(!guard.snapshot.mic_active && !guard.accepting_speech);
        assert_eq!(guard.session_epoch, epoch, "no caption session opens");
    }

    #[test]
    fn a_stop_answered_after_the_backend_ended_keeps_the_ends_error() {
        let _language = astarot_i18n::testing::use_language("en");
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.pending_stop_request_id = Some("cpui-stop-2".to_string());
            guard.retire_ended_backend(1, false);
        }
        let said = state.lock().unwrap().snapshot().last_error;
        assert!(said.is_some());

        // An older stop's failure, and a late success: neither is about a running backend.
        for (status, result) in [(500, json!({ "message": "stop failed" })), (200, json!(false))] {
            handle_backend_line(
                &json!({
                    "status": status,
                    "endpoint": "/set/disable/transcription_send",
                    "result": result,
                    "request_id": "cpui-stop-1"
                })
                .to_string(),
                &state,
                &overlay,
                &shutting_down,
                &dispatcher,
            );
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Error, "{status}");
            assert_eq!(guard.snapshot().last_error, said, "{status}: the end's explanation stays");
        }
    }

    #[test]
    fn backend_exit_error_is_translated_when_read_not_when_the_backend_ends() {
        let (state, _overlay, _shutting_down) = test_state(false, Arc::new(Mutex::new(Vec::new())));
        state.lock().unwrap().retire_ended_backend(101, false);
        {
            let _language = astarot_i18n::testing::use_language("ja");
            assert_eq!(
                state.lock().unwrap().snapshot().last_error.as_deref(),
                Some("バックエンドが異常終了しました（終了コード: 101）")
            );
        }
        {
            let _language = astarot_i18n::testing::use_language("en");
            assert_eq!(
                state.lock().unwrap().snapshot().last_error.as_deref(),
                Some("The ASTAROT engine stopped unexpectedly (exit code: 101).")
            );
        }
    }

    #[test]
    fn mute_sync_notice_is_translated_when_read_not_when_the_line_arrives() {
        let (state, overlay, shutting_down) = test_state(false, Arc::new(Mutex::new(Vec::new())));
        let dispatcher = OnceLock::new();
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": false
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let _language = astarot_i18n::testing::use_language("ja");
            assert_eq!(
                state.lock().unwrap().snapshot().mute_sync_notice.as_deref(),
                Some("OSCQuery との接続不可により VRChat ミュート同期が自動解除されました（開始前に設定を確認してください）")
            );
        }
        {
            let _language = astarot_i18n::testing::use_language("en");
            assert_eq!(
                state.lock().unwrap().snapshot().mute_sync_notice.as_deref(),
                Some("VRChat mute sync was turned off because OSCQuery could not be reached. Check the settings before you start.")
            );
        }
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/enable/vrc_mic_mute_sync",
                "result": true
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert_eq!(state.lock().unwrap().snapshot().mute_sync_notice, None);
    }

    #[test]
    fn realtime_stale_start_cancellation_does_not_surface_error() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.snapshot.mic_active = false;
            guard.snapshot.last_error = None;
            guard.in_flight_starts = 1;
        }

        handle_backend_line(
            &json!({
                "status": 400,
                "endpoint": "/set/enable/transcription_send",
                "result": {
                    "error_code": "transcription_send_not_ready",
                    "data": false,
                    "details": { "reason": "realtime_stale_start" }
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
        assert!(!guard.snapshot.mic_active);
        assert!(
            guard.snapshot.last_error.is_none(),
            "expected stale-start cancellation must not surface as an error"
        );
        assert_eq!(guard.in_flight_starts, 0);
    }

    #[test]
    fn rejected_stop_and_mute_sync_loss_are_surfaced_truthfully() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();

        handle_backend_line(
            &json!({
                "status": 423,
                "endpoint": "/set/disable/transcription_send",
                "result": { "error_code": "BACKEND_BUSY" }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Error);
            assert!(guard.snapshot.mic_active, "failed stop must not claim mic stopped");
            assert!(
                guard
                    .snapshot
                    .last_error
                    .as_deref()
                    .is_some_and(|e| e.contains("BACKEND_BUSY"))
            );
        }

        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": true
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(!guard.snapshot.mic_active);
            assert!(guard.snapshot().mute_sync_notice.is_some());
        }
    }

    #[test]
    fn failed_auto_mic_disable_surfaces_error_and_aborts_pending_selection_and_start() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.mic_active = false;
            guard.snapshot.auto_mic_select = true;
            guard.mic_op_in_flight = true;
            guard.pending_mic_op = Some(PendingMicOp::ManualSelect(
                "/set/data/selected_mic_device_id",
                json!("mic:b"),
            ));
            guard.pending_start = true;
        }

        handle_backend_line(
            &json!({
                "status": 500,
                "endpoint": "/set/disable/auto_mic_select",
                "result": { "error_code": "AUTO_MIC_DISABLE_FAILED" }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.snapshot.phase, RealtimePhase::Error);
        assert!(guard.snapshot.auto_mic_select);
        assert!(guard.pending_mic_op.is_none());
        assert!(!guard.mic_op_in_flight);
        assert!(!guard.pending_start);
        assert!(
            guard
                .snapshot
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("AUTO_MIC_DISABLE_FAILED"))
        );
    }

    type RecordedRequests = Arc<Mutex<Vec<(String, Value)>>>;

    struct RecordingOutput {
        received: RecordedRequests,
    }

    impl astarot_core::dispatch::Output for RecordingOutput {
        fn answer(&self, _status: u16, _endpoint: Option<&str>, _result: &Value) {}
        fn received(&self, endpoint: &str, data: &Value) {
            self.received
                .lock()
                .unwrap()
                .push((endpoint.to_string(), data.clone()));
        }
        fn note(&self, _text: &str) {}
    }

    fn recording_dispatcher() -> (Arc<Dispatcher>, OnceLock<Weak<Dispatcher>>, RecordedRequests) {
        let received = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::new(RecordingOutput {
            received: Arc::clone(&received),
        });
        let dispatcher = Dispatcher::new(astarot_core::dispatch::Routes::new(), output, None);
        let slot = OnceLock::new();
        let _ = slot.set(Arc::downgrade(&dispatcher));
        (dispatcher, slot, received)
    }

    #[test]
    fn auto_enable_reply_followed_by_pending_manual_select_keeps_manual_select_queued_until_auto_disabled() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let (_dispatcher_keepalive, dispatcher, received) = recording_dispatcher();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.auto_mic_select = false;
            guard.mic_op_in_flight = true;
            guard.pending_mic_op = Some(PendingMicOp::ManualSelect(
                "/set/data/selected_mic_device_id",
                json!("mic:c"),
            ));
        }

        // In-flight AutoEnable completes -> `auto_mic_select` becomes true, so the controller
        // MUST actually dispatch `/set/disable/auto_mic_select` first while keeping Mic C queued.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/enable/auto_mic_select",
                "result": true
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(guard.snapshot.auto_mic_select);
            assert!(guard.mic_op_in_flight);
            assert_eq!(
                guard.pending_mic_op,
                Some(PendingMicOp::ManualSelect(
                    "/set/data/selected_mic_device_id",
                    json!("mic:c")
                ))
            );
            assert_eq!(
                *received.lock().unwrap(),
                vec![("/set/disable/auto_mic_select".to_string(), Value::Null)],
                "AutoEnable reply must dispatch /set/disable/auto_mic_select before Mic C"
            );
        }

        // Next `/set/disable/auto_mic_select` completes -> now `auto_mic_select == false` and the
        // manual Mic C selection MUST be dispatched to the dispatcher.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/auto_mic_select",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(!guard.snapshot.auto_mic_select);
            assert!(guard.mic_op_in_flight);
            assert!(guard.pending_mic_op.is_none());
            assert_eq!(
                *received.lock().unwrap(),
                vec![
                    ("/set/disable/auto_mic_select".to_string(), Value::Null),
                    ("/set/data/selected_mic_device_id".to_string(), json!("mic:c")),
                ],
                "disable auto-select reply must dispatch the queued Mic C selection"
            );
        }
    }

    #[test]
    fn unsolicited_disable_and_osc_query_notifications_do_not_complete_pending_stop_before_matching_reply() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let dispatcher = OnceLock::new();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Stopping;
            guard.pending_stop_request_id = Some("cpui-stop-1".to_string());
        }

        // 1. Unsolicited `/set/disable/transcription_send` notification (no request_id) from
        // immediate `/run/stop_realtime_asr` must NOT mark Stop completed yet.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/transcription_send",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
            assert_eq!(
                guard.pending_stop_request_id.as_deref(),
                Some("cpui-stop-1")
            );
        }

        // 2. Unsolicited `/run/enable_osc_query` with `microphone_stopped: true` must ALSO keep
        // `phase == Stopping` while the queued Stop request is still awaiting its matching reply.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": true
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopping);
            assert_eq!(
                guard.pending_stop_request_id.as_deref(),
                Some("cpui-stop-1")
            );
        }

        // 3. Matching reply for the queued Stop request transitions cleanly to Stopped.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/transcription_send",
                "result": false,
                "request_id": "cpui-stop-1"
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopped);
            assert!(guard.pending_stop_request_id.is_none());
        }
    }

    #[test]
    fn stale_core_generation_caption_is_dropped_after_stop_and_restart() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Core reports mic generation advanced to 4 on `/run/stop_realtime_asr`.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/stop_realtime_asr",
                "result": { "mic": { "generation": 4 } }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        // Late caption from stopped core generation 3 arrives after restart -> must be dropped.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "source": "mic",
                    "generation": 3,
                    "state": "final",
                    "item_id": "old-item",
                    "text": "旧セッションの字幕"
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert!(guard.snapshot.latest_original.is_empty());
            assert!(shows.lock().unwrap().is_empty());
        }

        // Current core generation 4 caption is accepted normally.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/realtime_caption",
                "result": {
                    "source": "mic",
                    "generation": 4,
                    "state": "final",
                    "item_id": "new-item",
                    "text": "新セッションの字幕"
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.latest_original, "新セッションの字幕");
            assert_eq!(guard.latest_caption_epoch, Some(1));
        }
        // `handle_backend_line` enqueues Show without blocking `Feed::send`; wait briefly for the
        // overlay worker to deliver the accepted caption.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline && shows.lock().unwrap().is_empty() {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(shows.lock().unwrap().len(), 1);
    }

    #[test]
    fn mute_sync_loss_revokes_pending_start_via_sync_lost_hook_without_affecting_normal_disable() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, shows);
        let (_dispatcher_keepalive, dispatcher, received) = recording_dispatcher();
        {
            let mut guard = state.lock().unwrap();
            guard.snapshot.phase = RealtimePhase::Starting;
            guard.snapshot.mic_active = false;
            guard.mic_op_in_flight = true;
            guard.pending_start = true;
        }

        // Normal user-initiated `/set/disable/vrc_mic_mute_sync` (no request_id) must NOT revoke
        // a queued Start waiting on mic selection.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/vrc_mic_mute_sync",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            state.lock().unwrap().pending_start,
            "normal /set/disable/vrc_mic_mute_sync reply must preserve pending_start"
        );

        // Actual OSCQuery mute-sync loss invokes `mic_mute.sync_lost` synchronously BEFORE any
        // wire notification (`osc.rs:304`), revoking `pending_start` immediately.
        handle_mute_sync_lost(&state);

        // Even if the in-flight auto-mic reply arrives BEFORE `/run/enable_osc_query`, it must
        // NOT dispatch `/set/enable/transcription_send`.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/enable/auto_mic_select",
                "result": true
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            received.lock().unwrap().is_empty(),
            "in-flight mic op reply after sync_lost hook must not dispatch Start"
        );

        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/enable_osc_query",
                "result": {
                    "data": false,
                    "disabled_functions": ["vrc_mic_mute_sync"],
                    "microphone_stopped": false
                }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );

        let guard = state.lock().unwrap();
        assert!(!guard.pending_start, "mute sync loss must revoke queued Start");
        assert_eq!(guard.snapshot.phase, RealtimePhase::Stopped);
        assert!(guard.snapshot().mute_sync_notice.is_some());
    }

    #[test]
    fn push_caption_populates_both_title_and_glyph_caption_text_and_font_path() {
        struct CaptureSpecBackend {
            specs: Arc<Mutex<Vec<OverlayWindowSpec>>>,
            open: bool,
        }
        impl OverlayBackend for CaptureSpecBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open = true;
                self.specs.lock().unwrap().push(spec.clone());
                Ok(())
            }
            fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.specs.lock().unwrap().push(spec.clone());
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open = false;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
            fn supports_caption_glyph_rendering(&self) -> bool {
                true
            }
        }

        let specs = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(CaptureSpecBackend {
                specs: Arc::clone(&specs),
                open: false,
            }),
        );
        let font_path = PathBuf::from("fonts/NotoSansJP[wght].ttf");
        {
            let mut guard = overlay.gate.lock().unwrap();
            guard.font_path = Some(font_path.clone());
        }

        push_caption_to_overlay("  こんにちは / Hello  ", Some(1), &state, &overlay, &shutting_down);

        let captured = specs.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert!(captured[0].title.contains("こんにちは / Hello"));
        assert_eq!(
            captured[0].caption_text.as_deref(),
            Some("こんにちは / Hello")
        );
        assert_eq!(captured[0].font_path.as_deref(), Some(font_path.as_path()));
    }

    #[test]
    fn init_complete_and_stale_disable_reply_cannot_clobber_newer_caption_overlay_toggle() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Simulate a completed user toggle ON (seq 1) before `/run/initialization_complete` arrives.
        {
            let mut guard = state.lock().unwrap();
            guard.caption_overlay_request_seq = 1;
            guard.pending_caption_overlay_request_id = None;
            guard.snapshot.caption_overlay_enabled = true;
        }
        {
            let mut gate = overlay.gate.lock().unwrap();
            gate.enabled = true;
            gate.enabled_seq = 1;
        }

        // Stale `/run/initialization_complete` carrying `/get/data/overlay_desktop: false` must
        // NOT overwrite the completed user toggle (since caption_overlay_request_seq > 0).
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/run/initialization_complete",
                "result": { "/get/data/overlay_desktop": false }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(state.lock().unwrap().snapshot.caption_overlay_enabled);
        assert!(overlay.gate.lock().unwrap().enabled);

        // Now simulate a newer enable toggle (seq 2) already applied to `overlay.gate` while a stale
        // disable reply (`expected_seq = 1`) reaches the overlay sync step: `gate.enabled` must
        // remain true and the open caption must not be hidden.
        push_caption_to_overlay("表示中字幕", Some(1), &state, &overlay, &shutting_down);
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);
        {
            let mut guard = state.lock().unwrap();
            guard.caption_overlay_request_seq = 1;
            guard.pending_caption_overlay_request_id = Some("cpui-overlay-desktop-1".to_string());
        }
        {
            let mut gate = overlay.gate.lock().unwrap();
            gate.enabled = true;
            gate.enabled_seq = 2;
        }
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/overlay_desktop",
                "request_id": "cpui-overlay-desktop-1",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            overlay.gate.lock().unwrap().enabled,
            "stale disable reply (seq 1) must not overwrite newer overlay enabled_seq (2)"
        );
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn delayed_earlier_enable_success_cannot_undo_later_disable_after_423() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(false, Arc::clone(&shows));
        let dispatcher = OnceLock::new();

        // Simulate user toggling Enable (seq 1), then Disable (seq 2) while Enable is still in
        // flight on the shared overlay route.
        {
            let mut guard = state.lock().unwrap();
            guard.caption_overlay_request_seq = 2;
            guard.pending_caption_overlay_request_id =
                Some(format!("{CAPTION_OVERLAY_REQUEST_PREFIX}2"));
            guard.caption_overlay_pref_dirty = true;
            guard.snapshot.caption_overlay_enabled = false;
        }
        {
            let mut gate = overlay.gate.lock().unwrap();
            gate.enabled = false;
            gate.enabled_seq = 2;
        }

        // Core delivers Disable's 423 FIRST (route busy with Enable), clearing pending_request_id
        // while keeping `caption_overlay_pref_dirty` set so shutdown reconciles `Config`.
        handle_backend_line(
            &json!({
                "status": 423,
                "endpoint": "/set/disable/overlay_desktop",
                "request_id": format!("{CAPTION_OVERLAY_REQUEST_PREFIX}2"),
                "result": { "message": "busy" }
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(state.lock().unwrap().pending_caption_overlay_request_id.is_none());
        assert!(
            state.lock().unwrap().caption_overlay_pref_dirty,
            "423 rejection must keep caption_overlay_pref_dirty set so shutdown persists false"
        );
        assert!(!state.lock().unwrap().snapshot.caption_overlay_enabled);
        assert!(!overlay.gate.lock().unwrap().enabled);

        // Later, Core delivers the earlier Enable's delayed 200 (seq 1). Even though no request is
        // pending anymore, the monotonic sequence identity must reject it so Disable stays active
        // and `caption_overlay_pref_dirty` remains set for shutdown reconciliation.
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/enable/overlay_desktop",
                "request_id": format!("{CAPTION_OVERLAY_REQUEST_PREFIX}1"),
                "result": true
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        assert!(
            state.lock().unwrap().caption_overlay_pref_dirty,
            "ignored stale enable reply must not clear caption_overlay_pref_dirty"
        );
        assert!(
            !state.lock().unwrap().snapshot.caption_overlay_enabled,
            "delayed earlier enable (seq 1) must not undo later disable (seq 2) after 423"
        );
        assert!(
            !overlay.gate.lock().unwrap().enabled,
            "overlay gate must remain closed after delayed earlier enable"
        );

        // Subsequent speech must not reopen the desktop caption overlay.
        push_caption_to_overlay("漏れてはいけない字幕", Some(1), &state, &overlay, &shutting_down);
        assert!(shows.lock().unwrap().is_empty());
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn stalled_overlay_hide_returns_within_bounded_timeout_and_keeps_stop_unblocked() {
        use std::time::Instant;

        struct StallingCloseBackend {
            open: bool,
            close_entered: mpsc::SyncSender<()>,
            release_close: mpsc::Receiver<()>,
            close_finished: Arc<AtomicBool>,
        }

        impl OverlayBackend for StallingCloseBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open = true;
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                let _ = self.close_entered.send(());
                let _ = self.release_close.recv_timeout(Duration::from_secs(5));
                self.open = false;
                self.close_finished.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
        }

        let (close_entered_tx, close_entered_rx) = mpsc::sync_channel(1);
        let (release_close_tx, release_close_rx) = mpsc::sync_channel(1);
        let close_finished = Arc::new(AtomicBool::new(false));
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(StallingCloseBackend {
                open: false,
                close_entered: close_entered_tx,
                release_close: release_close_rx,
                close_finished: Arc::clone(&close_finished),
            }),
        );
        let dispatcher = OnceLock::new();

        // Open caption first so `hide()` actually invokes `close()`.
        push_caption_to_overlay("表示中字幕", Some(1), &state, &overlay, &shutting_down);
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);

        // Simulate core acknowledging stop while backend `close()` is wedged: `handle_backend_line`
        // must finish within a bounded timeout instead of hanging indefinitely.
        let started = Instant::now();
        handle_backend_line(
            &json!({
                "status": 200,
                "endpoint": "/set/disable/transcription_send",
                "result": false
            })
            .to_string(),
            &state,
            &overlay,
            &shutting_down,
            &dispatcher,
        );
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "stalled overlay hide must time out promptly, took {elapsed:?}"
        );
        close_entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker should have started hide()");
        assert!(
            !close_finished.load(Ordering::SeqCst),
            "stop path must have returned while close() was still stalled"
        );
        {
            let guard = state.lock().unwrap();
            assert_eq!(guard.snapshot.phase, RealtimePhase::Stopped);
            assert!(!guard.snapshot.mic_active);
            assert!(!guard.snapshot.caption_overlay_open);
        }

        // Shutdown while hide is still stalled must also return promptly without deadlocking.
        let shutdown_started = Instant::now();
        overlay.shutdown_bounded();
        assert!(
            shutdown_started.elapsed() < Duration::from_secs(1),
            "shutdown_bounded must not hang on a stalled overlay backend"
        );

        // Unblock the fake backend so its detached thread exits cleanly.
        let _ = release_close_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !close_finished.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(close_finished.load(Ordering::SeqCst));
    }

    #[test]
    fn stalled_overlay_show_does_not_block_stop_and_queued_hide_closes_after_unblock() {
        use std::time::Instant;

        struct StallingOpenBackend {
            open: Arc<AtomicBool>,
            open_entered: mpsc::SyncSender<()>,
            release_open: mpsc::Receiver<()>,
            close_count: Arc<Mutex<u32>>,
        }

        impl OverlayBackend for StallingOpenBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                let _ = self.open_entered.send(());
                let _ = self.release_open.recv_timeout(Duration::from_secs(5));
                self.open.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open.store(false, Ordering::SeqCst);
                *self.close_count.lock().unwrap() += 1;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open.load(Ordering::SeqCst)
            }
        }

        let open_flag = Arc::new(AtomicBool::new(false));
        let close_count = Arc::new(Mutex::new(0_u32));
        let (open_entered_tx, open_entered_rx) = mpsc::sync_channel(1);
        let (release_open_tx, release_open_rx) = mpsc::sync_channel(1);
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(StallingOpenBackend {
                open: Arc::clone(&open_flag),
                open_entered: open_entered_tx,
                release_open: release_open_rx,
                close_count: Arc::clone(&close_count),
            }),
        );

        // Start a caption push that stalls inside `open()`.
        let push_state = Arc::clone(&state);
        let push_overlay = Arc::clone(&overlay);
        let push_shutdown = Arc::clone(&shutting_down);
        let pusher = thread::spawn(move || {
            push_caption_to_overlay("滞留中の字幕", Some(1), &push_state, &push_overlay, &push_shutdown);
        });
        open_entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker should enter stalling open()");

        // Closing the epoch and enqueuing Hide must not block on the stuck open().
        let t0 = Instant::now();
        let hide_rx = overlay.close_epoch_and_enqueue_hide(2);
        assert!(
            t0.elapsed() < Duration::from_millis(50),
            "closing epoch and enqueuing Hide must be non-blocking"
        );
        let _ = overlay.wait_hide(hide_rx);
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "wait_hide must return within bounded timeout while open() is stalled"
        );
        let _ = pusher.join();

        // Once the stalled open() unblocks, the queued Hide runs immediately and closes the window.
        let _ = release_open_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && *close_count.lock().unwrap() == 0 {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*close_count.lock().unwrap(), 1);
        assert!(!open_flag.load(Ordering::SeqCst));
    }

    #[test]
    fn rapid_caption_pushes_while_show_is_stalled_coalesce_to_latest_caption() {
        struct CoalescingShowBackend {
            open: bool,
            first_entered: Option<mpsc::SyncSender<()>>,
            release_first: Option<mpsc::Receiver<()>>,
            delivered: Arc<Mutex<Vec<String>>>,
        }

        impl OverlayBackend for CoalescingShowBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                if let Some(tx) = self.first_entered.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release_first.take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                self.open = true;
                self.delivered
                    .lock()
                    .unwrap()
                    .push(spec.caption_text.clone().unwrap_or_default());
                Ok(())
            }
            fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.delivered
                    .lock()
                    .unwrap()
                    .push(spec.caption_text.clone().unwrap_or_default());
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open = false;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
        }

        let (entered_tx, entered_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(CoalescingShowBackend {
                open: false,
                first_entered: Some(entered_tx),
                release_first: Some(release_rx),
                delivered: Arc::clone(&delivered),
            }),
        );

        // Start a first Show that stalls inside `open()`.
        let first_state = Arc::clone(&state);
        let first_overlay = Arc::clone(&overlay);
        let first_shutdown = Arc::clone(&shutting_down);
        let first_thread = thread::spawn(move || {
            push_caption_to_overlay("caption-0", Some(1), &first_state, &first_overlay, &first_shutdown);
        });
        entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker entered stalled open()");

        // Enqueue 8 more captions while `open()` is blocked: pending_show must coalesce to the
        // latest ("caption-8") instead of queuing all 8.
        for i in 1..=8 {
            let mut spec = OverlayWindowSpec::caption_default(DEFAULT_CAPTION_RECT);
            spec.caption_text = Some(format!("caption-{i}"));
            let _ = overlay.enqueue_show(spec, Some(1), Some(i as u64), DesktopCaptionLook::default());
        }

        // Release the stalled first Show and wait for the latest coalesced caption to land.
        let _ = release_tx.send(());
        let _ = first_thread.join();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline && delivered.lock().unwrap().len() < 2 {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            *delivered.lock().unwrap(),
            vec!["caption-0".to_string(), "caption-8".to_string()],
            "intermediate captions must coalesce to the latest pending caption"
        );
    }

    #[test]
    fn stale_epoch_hide_does_not_close_newer_session_caption_overlay() {
        struct CloseCountingBackend {
            open: bool,
            closes: Arc<Mutex<u32>>,
        }

        impl OverlayBackend for CloseCountingBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open = true;
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open = false;
                *self.closes.lock().unwrap() += 1;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
        }

        let closes = Arc::new(Mutex::new(0_u32));
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(CloseCountingBackend {
                open: false,
                closes: Arc::clone(&closes),
            }),
        );

        // Advance to session epoch 3 and open a caption in epoch 3.
        {
            let mut guard = state.lock().unwrap();
            guard.session_epoch = 3;
            guard.accepting_speech = true;
        }
        {
            let mut gate = overlay.gate.lock().unwrap();
            gate.session_epoch = 3;
            gate.session_active = true;
        }
        push_caption_to_overlay("epoch-3 caption", Some(3), &state, &overlay, &shutting_down);
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);

        // Both `close_epoch_and_enqueue_hide(2)` and a direct stale `enqueue_hide(Some(2))` must
        // be skipped because epoch 3's caption is already displayed (`displayed_epoch == Some(3)`).
        let rx0 = overlay.close_epoch_and_enqueue_hide(2);
        assert_eq!(overlay.wait_hide(rx0), Some(Ok(())));
        let rx = overlay.enqueue_hide(Some(2));
        assert_eq!(overlay.wait_hide(rx), Some(Ok(())));
        assert_eq!(*closes.lock().unwrap(), 0, "stale epoch hide must not invoke backend close()");
        assert!(overlay.gate.lock().unwrap().session_active);
        assert_eq!(overlay.gate.lock().unwrap().session_epoch, 3);
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);

        // Unconditional hide (disable switch) still closes regardless of epoch.
        let rx_uncond = overlay.enqueue_hide(None);
        assert_eq!(overlay.wait_hide(rx_uncond), Some(Ok(())));
        assert_eq!(*closes.lock().unwrap(), 1, "unconditional hide must invoke backend close()");
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn slow_show_reflects_open_state_after_caller_timeout() {
        use std::time::Instant;

        struct DelayedOpenBackend {
            open: bool,
            entered: Option<mpsc::SyncSender<()>>,
            release: Option<mpsc::Receiver<()>>,
        }

        impl OverlayBackend for DelayedOpenBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                if let Some(tx) = self.entered.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release.take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                self.open = true;
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open = false;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
        }

        let (entered_tx, entered_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(DelayedOpenBackend {
                open: false,
                entered: Some(entered_tx),
                release: Some(release_rx),
            }),
        );

        let started = Instant::now();
        push_caption_to_overlay("遅延表示字幕", Some(1), &state, &overlay, &shutting_down);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "caller must return within bounded timeout"
        );
        entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker entered delayed open()");
        assert!(
            !state.lock().unwrap().snapshot.caption_overlay_open,
            "not open yet while delayed open() is still blocked"
        );

        // Once the delayed open() finishes after the caller timed out, the worker must still
        // update `caption_overlay_open` and `caption_updates` in `SharedState`.
        let _ = release_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !state.lock().unwrap().snapshot.caption_overlay_open {
            thread::sleep(Duration::from_millis(10));
        }
        let guard = state.lock().unwrap();
        assert!(guard.snapshot.caption_overlay_open);
        assert_eq!(guard.snapshot.caption_updates, 1);
        assert!(guard.snapshot.caption_overlay_note.is_none());
    }

    #[test]
    fn stale_epoch_1_caption_is_closed_by_hide_2_even_after_gate_advances_to_epoch_3() {
        use std::time::Instant;

        struct StallingFirstOpenBackend {
            open: Arc<AtomicBool>,
            entered: Option<mpsc::SyncSender<()>>,
            release: Option<mpsc::Receiver<()>>,
            closes: Arc<Mutex<u32>>,
        }

        impl OverlayBackend for StallingFirstOpenBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                if let Some(tx) = self.entered.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release.take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                self.open.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open.store(false, Ordering::SeqCst);
                *self.closes.lock().unwrap() += 1;
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open.load(Ordering::SeqCst)
            }
        }

        let open_flag = Arc::new(AtomicBool::new(false));
        let closes = Arc::new(Mutex::new(0_u32));
        let (entered_tx, entered_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(StallingFirstOpenBackend {
                open: Arc::clone(&open_flag),
                entered: Some(entered_tx),
                release: Some(release_rx),
                closes: Arc::clone(&closes),
            }),
        );

        // Epoch 1 Show stalls inside `open()`.
        push_caption_to_overlay("epoch-1 caption", Some(1), &state, &overlay, &shutting_down);
        entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker entered epoch-1 open()");

        // Stop enqueues `Hide(2)` and times out; then a new session starts and moves gate to epoch 3
        // BEFORE epoch 1's `open()` returns.
        let _ = overlay.close_epoch_and_enqueue_hide(2);
        {
            let mut gate = overlay.gate.lock().unwrap();
            gate.session_epoch = 3;
            gate.session_active = true;
        }
        {
            let mut guard = state.lock().unwrap();
            guard.session_epoch = 3;
            guard.accepting_speech = true;
        }

        // Release epoch 1's stalled `open()`: worker records `displayed_epoch = Some(1)`, so the
        // queued `Hide(2)` must NOT be skipped and must close the stale epoch-1 caption window.
        let _ = release_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && *closes.lock().unwrap() == 0 {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            *closes.lock().unwrap(),
            1,
            "Hide(2) must close stale epoch-1 caption even after gate advanced to epoch 3"
        );
        assert!(!open_flag.load(Ordering::SeqCst));
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn timed_out_hide_error_records_caption_overlay_note_only_when_still_relevant() {
        use std::time::Instant;

        struct DelayedFailCloseBackend {
            open: bool,
            close_entered: mpsc::SyncSender<()>,
            release_close: mpsc::Receiver<()>,
        }

        impl OverlayBackend for DelayedFailCloseBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open = true;
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                let _ = self.close_entered.send(());
                let _ = self.release_close.recv_timeout(Duration::from_secs(5));
                Err(OverlayError::Unsupported("delayed hide failure"))
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
        }

        // Case 1: Disabled (epoch = None) and stays disabled -> late error must populate note.
        {
            let (entered_tx, entered_rx) = mpsc::sync_channel(1);
            let (release_tx, release_rx) = mpsc::sync_channel(1);
            let (state, overlay, shutting_down) = test_state_with_backend(
                true,
                Box::new(DelayedFailCloseBackend {
                    open: false,
                    close_entered: entered_tx,
                    release_close: release_rx,
                }),
            );
            push_caption_to_overlay("字幕", Some(1), &state, &overlay, &shutting_down);
            overlay.gate.lock().unwrap().enabled = false;
            let rx = overlay.enqueue_hide(None);
            entered_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("worker entered delayed close()");
            // Caller times out and drops receiver before close() finishes.
            assert!(overlay.wait_hide(rx).is_none());

            let _ = release_tx.send(());
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline
                && state.lock().unwrap().snapshot.caption_overlay_note.is_none()
            {
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                state
                    .lock()
                    .unwrap()
                    .snapshot
                    .caption_overlay_note
                    .as_deref()
                    .is_some_and(|n| n.contains("delayed hide failure")),
                "late close error while disabled must be recorded in caption_overlay_note"
            );
        }

        // Case 2: Re-enabled before delayed disable-hide fails -> stale error must NOT clobber note.
        {
            let (entered_tx, entered_rx) = mpsc::sync_channel(1);
            let (release_tx, release_rx) = mpsc::sync_channel(1);
            let (state, overlay, shutting_down) = test_state_with_backend(
                true,
                Box::new(DelayedFailCloseBackend {
                    open: false,
                    close_entered: entered_tx,
                    release_close: release_rx,
                }),
            );
            push_caption_to_overlay("字幕", Some(1), &state, &overlay, &shutting_down);
            overlay.gate.lock().unwrap().enabled = false;
            let rx = overlay.enqueue_hide(None);
            entered_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("worker entered delayed close()");
            assert!(overlay.wait_hide(rx).is_none());

            // Re-enable before the delayed close() fails.
            overlay.gate.lock().unwrap().enabled = true;
            let _ = release_tx.send(());
            // Deterministically synchronize with the worker AFTER the delayed close() error
            // handler completes by awaiting a subsequent epoch-0 Hide (skipped because
            // `displayed_epoch == Some(1) > 0`, and never clears `caption_overlay_note`).
            let sync_rx = overlay.enqueue_hide(Some(0));
            assert_eq!(
                overlay.wait_hide(sync_rx),
                Some(Ok(())),
                "worker must finish processing the delayed hide error before asserting note"
            );
            assert!(
                state.lock().unwrap().snapshot.caption_overlay_note.is_none(),
                "stale disable close error must not overwrite note after re-enable"
            );
        }
    }

    #[test]
    fn disable_and_reenable_during_stalled_show_resets_caption_overlay_open_on_hide_before_next_show() {
        use std::time::Instant;

        struct SyncedTwoShowBackend {
            open: bool,
            open_calls: usize,
            show_a_entered: mpsc::SyncSender<()>,
            release_show_a: mpsc::Receiver<()>,
            hide_done: mpsc::SyncSender<()>,
            show_b_entered: mpsc::SyncSender<()>,
            release_show_b: mpsc::Receiver<()>,
        }

        impl OverlayBackend for SyncedTwoShowBackend {
            fn capabilities(&self) -> OverlayCapabilities {
                OverlayCapabilities {
                    always_on_top: true,
                    frameless: true,
                    transparent: true,
                    click_through: true,
                    skip_taskbar: true,
                    programmatic_placement: true,
                }
            }
            fn open(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                self.open_calls += 1;
                if self.open_calls == 1 {
                    let _ = self.show_a_entered.send(());
                    let _ = self.release_show_a.recv_timeout(Duration::from_secs(5));
                } else {
                    let _ = self.show_b_entered.send(());
                    let _ = self.release_show_b.recv_timeout(Duration::from_secs(5));
                }
                self.open = true;
                Ok(())
            }
            fn update(&mut self, _spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
                Ok(())
            }
            fn set_click_through(&mut self, _k: OverlayKind, _e: bool) -> Result<(), OverlayError> {
                Ok(())
            }
            fn close(&mut self, _k: OverlayKind) -> Result<(), OverlayError> {
                self.open = false;
                let _ = self.hide_done.send(());
                Ok(())
            }
            fn is_open(&self, _k: OverlayKind) -> bool {
                self.open
            }
        }

        let (show_a_entered_tx, show_a_entered_rx) = mpsc::sync_channel(1);
        let (release_show_a_tx, release_show_a_rx) = mpsc::sync_channel(1);
        let (hide_done_tx, hide_done_rx) = mpsc::sync_channel(1);
        let (show_b_entered_tx, show_b_entered_rx) = mpsc::sync_channel(1);
        let (release_show_b_tx, release_show_b_rx) = mpsc::sync_channel(1);

        let (state, overlay, shutting_down) = test_state_with_backend(
            true,
            Box::new(SyncedTwoShowBackend {
                open: false,
                open_calls: 0,
                show_a_entered: show_a_entered_tx,
                release_show_a: release_show_a_rx,
                hide_done: hide_done_tx,
                show_b_entered: show_b_entered_tx,
                release_show_b: release_show_b_rx,
            }),
        );

        // 1. Show A stalls inside `open()`.
        push_caption_to_overlay_with_seq("Show A", Some(1), Some(1), &overlay, &shutting_down, true);
        show_a_entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker entered Show A");

        // 2. Disable enqueues unconditional Hide (times out because Show A holds worker),
        //    then user re-enables and queues Show B while Show A is still finishing.
        overlay.gate.lock().unwrap().enabled = false;
        let _ = overlay.enqueue_hide(None);
        overlay.gate.lock().unwrap().enabled = true;
        {
            let mut spec = OverlayWindowSpec::caption_default(DEFAULT_CAPTION_RECT);
            spec.caption_text = Some("Show B".to_string());
            let _ = overlay.enqueue_show(spec, Some(1), Some(2), DesktopCaptionLook::default());
        }

        // 3. Release Show A: Show A finishes, then worker executes Hide (closing the window),
        //    then worker enters Show B (which stalls). Between Hide finishing and Show B
        //    completing, `caption_overlay_open` MUST be `false`.
        let _ = release_show_a_tx.send(());
        hide_done_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker executed Hide after Show A");
        show_b_entered_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker entered Show B after Hide");
        assert!(
            !state.lock().unwrap().snapshot.caption_overlay_open,
            "caption_overlay_open must be false after Hide closes the window and before Show B finishes"
        );

        // 4. Release Show B: once Show B completes, `caption_overlay_open` becomes `true`.
        let _ = release_show_b_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !state.lock().unwrap().snapshot.caption_overlay_open {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);
    }

    #[test]
    fn the_desktop_caption_stands_on_the_work_area_as_its_settings_say() {
        let look = DesktopCaptionLook::default();
        let area = OverlayRect { x: 0, y: 0, width: 2000, height: 1000 };
        // 80% of the width, centred; 3% of the height from the bottom; three lines high.
        let bottom = look.bounds(Some(area));
        assert_eq!((bottom.x, bottom.width), (200, 1600));
        assert_eq!(bottom.y + bottom.height as i32, 1000 - 30);
        let style = look.style();
        assert_eq!(style.font_size, 28.0);
        assert!(bottom.height as f32 >= style.font_size * style.line_height_factor * 3.0 + style.pad_y * 2.0);
        // At the top: 3% from the top edge, on a work area that does not start at 0.
        let top = DesktopCaptionLook { top: true, ..look.clone() }.bounds(Some(OverlayRect { x: -1920, y: 40, width: 1920, height: 1000 }));
        assert_eq!((top.x, top.y), (-1920 + 192, 40 + 30));
        // A large text is never more than 34% of the area high.
        let large = DesktopCaptionLook { font_size: 72, ..look.clone() }.bounds(Some(OverlayRect { x: 0, y: 0, width: 800, height: 400 }));
        assert_eq!(large.height, 136);
        // Where the overlay cannot tell its work area, a 1920 x 1080 one is assumed.
        assert_eq!(look.bounds(None), look.bounds(Some(OverlayRect { x: 0, y: 0, width: 1920, height: 1080 })));
        // The plate takes the opacity; the words stay opaque.
        let clear = DesktopCaptionLook { opacity: 0.0, ..look.clone() }.style();
        assert_eq!((clear.background_rgba[3], clear.text_rgba[3]), (0, 255));
        assert_eq!(DesktopCaptionLook { opacity: 1.0, ..look }.style().background_rgba[3], 255);
    }

    #[test]
    fn only_the_translation_is_shown_when_asked_and_when_there_is_one() {
        assert_eq!(overlay_caption("こんにちは", "Hello", false), "Hello (こんにちは)");
        assert_eq!(overlay_caption("こんにちは", "Hello", true), "Hello");
        // Without a translation the original still shows.
        assert_eq!(overlay_caption("こんにちは", " ", true), "こんにちは");
    }

    /// Records the specs it is shown and says when it is closed.
    struct RecordingBackend {
        shown: Arc<Mutex<Vec<OverlayWindowSpec>>>,
        closed: mpsc::Sender<()>,
        open: bool,
    }

    impl OverlayBackend for RecordingBackend {
        fn capabilities(&self) -> OverlayCapabilities {
            OverlayCapabilities { frameless: true, transparent: true, always_on_top: true, click_through: true, skip_taskbar: true, programmatic_placement: true }
        }
        fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            self.open = true;
            self.shown.lock().unwrap().push(spec.clone());
            Ok(())
        }
        fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
            self.shown.lock().unwrap().push(spec.clone());
            Ok(())
        }
        fn set_click_through(&mut self, _kind: OverlayKind, _enabled: bool) -> Result<(), OverlayError> {
            Ok(())
        }
        fn close(&mut self, _kind: OverlayKind) -> Result<(), OverlayError> {
            self.open = false;
            let _ = self.closed.send(());
            Ok(())
        }
        fn is_open(&self, _kind: OverlayKind) -> bool {
            self.open
        }
        fn work_area(&self) -> Option<OverlayRect> {
            Some(OverlayRect { x: 0, y: 0, width: 1000, height: 1000 })
        }
    }

    #[test]
    fn a_caption_at_the_bottom_of_a_screen_of_unknown_size_keeps_off_its_bottom_edge() {
        let bottom = DesktopCaptionLook::default();
        assert_eq!(bottom.bottom_margin(None), Some(32), "kept off the bottom edge of whatever screen");
        assert_eq!(bottom.bottom_margin(Some(OverlayRect { x: 0, y: 0, width: 1000, height: 1000 })), None, "placed by its bounds on a known area");
        let top = DesktopCaptionLook { top: true, ..DesktopCaptionLook::default() };
        assert_eq!(top.bottom_margin(None), None, "a caption at the top is placed from the top");
    }

    #[test]
    fn a_desktop_caption_is_placed_and_styled_by_its_look_and_goes_away_after_its_time() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let (closed_tx, closed) = mpsc::channel();
        let (state, overlay, shutting_down) =
            test_state_with_backend(true, Box::new(RecordingBackend { shown: Arc::clone(&shown), closed: closed_tx, open: false }));
        overlay.gate.lock().unwrap().look = DesktopCaptionLook { top: true, font_size: 40, display: Duration::from_millis(150), ..DesktopCaptionLook::default() };

        push_caption_to_overlay_with_seq("字幕", Some(1), Some(1), &overlay, &shutting_down, true);
        let spec = shown.lock().unwrap().last().cloned().expect("the caption was shown");
        // On the backend's work area, at the top, in the size asked for.
        assert_eq!((spec.bounds.x, spec.bounds.y, spec.bounds.width), (100, 30, 800));
        assert_eq!(spec.caption_style.as_ref().map(|style| style.font_size), Some(40.0));
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);

        // After its display time it is taken away, and the screen is told.
        closed.recv_timeout(Duration::from_secs(2)).expect("the caption went away after its time");
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && state.lock().unwrap().snapshot.caption_overlay_open {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!state.lock().unwrap().snapshot.caption_overlay_open);

        // A caption that changes in time stays: each change counts its time again.
        overlay.gate.lock().unwrap().look.display = Duration::from_millis(400);
        push_caption_to_overlay_with_seq("一", Some(1), Some(2), &overlay, &shutting_down, true);
        thread::sleep(Duration::from_millis(250));
        push_caption_to_overlay_with_seq("一二", Some(1), Some(3), &overlay, &shutting_down, true);
        thread::sleep(Duration::from_millis(250));
        assert!(closed.try_recv().is_err(), "not taken away while it changed within its time");
        closed.recv_timeout(Duration::from_secs(2)).expect("taken away once it stopped changing");
    }

    #[test]
    fn a_caption_waiting_to_be_shown_takes_the_look_the_settings_name_when_it_is_shown() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let (closed_tx, _closed) = mpsc::channel();
        let (_state, overlay, _shutting_down) =
            test_state_with_backend(true, Box::new(RecordingBackend { shown: Arc::clone(&shown), closed: closed_tx, open: false }));
        // The look changed after the caption was asked for, before the worker showed it.
        overlay.gate.lock().unwrap().look.font_size = 44;
        let mut spec = OverlayWindowSpec::caption_default(DEFAULT_CAPTION_RECT);
        spec.caption_text = Some("字幕".into());
        let reply = overlay.enqueue_show(spec, Some(1), Some(1), DesktopCaptionLook::default()).expect("queued");
        reply.recv_timeout(Duration::from_secs(2)).expect("shown");
        let spec = shown.lock().unwrap().last().cloned().expect("the caption was shown");
        assert_eq!(spec.caption_style.as_ref().map(|style| style.font_size), Some(44.0));
    }

    #[test]
    fn a_new_look_or_a_stale_hide_keeps_the_time_of_the_caption_on_screen() {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let (closed_tx, closed) = mpsc::channel();
        let (_state, overlay, shutting_down) =
            test_state_with_backend(true, Box::new(RecordingBackend { shown: Arc::clone(&shown), closed: closed_tx, open: false }));
        overlay.gate.lock().unwrap().look.display = Duration::from_millis(400);

        // A hide of an older session is skipped, and the caption keeps its time.
        push_caption_to_overlay_with_seq("字幕", Some(1), Some(1), &overlay, &shutting_down, true);
        let hide = overlay.enqueue_hide(Some(0));
        assert_eq!(overlay.wait_hide(hide), Some(Ok(())));
        assert!(closed.try_recv().is_err(), "the stale hide left the caption on screen");
        closed.recv_timeout(Duration::from_secs(2)).expect("taken away after its time all the same");

        // A new look draws the caption again without a new time.
        push_caption_to_overlay_with_seq("字幕", Some(1), Some(2), &overlay, &shutting_down, true);
        thread::sleep(Duration::from_millis(250));
        overlay.gate.lock().unwrap().look.opacity = 0.2;
        let before = shown.lock().unwrap().len();
        push_caption("字幕", Some(1), Some(2), &overlay, &shutting_down, true, true);
        assert_eq!(shown.lock().unwrap().len(), before + 1, "drawn again in the new look");
        // Its time ends 400 ms after it was shown, not after the new look.
        closed.recv_timeout(Duration::from_millis(300)).expect("taken away at the time it was given");

        // Once it went away, a new look does not bring it back.
        let before = shown.lock().unwrap().len();
        push_caption("字幕", Some(1), Some(2), &overlay, &shutting_down, true, true);
        assert_eq!(shown.lock().unwrap().len(), before, "a caption whose time ran out is not drawn again");
        assert!(closed.recv_timeout(Duration::from_millis(600)).is_err(), "nothing was shown to take away");
    }

    #[test]
    fn older_caption_seq_from_reenable_cannot_overwrite_newer_caption() {
        let shows = Arc::new(Mutex::new(Vec::new()));
        let (state, overlay, shutting_down) = test_state(true, Arc::clone(&shows));

        // Newer caption B (seq 2) is pushed and displayed.
        push_caption_to_overlay_with_seq("Caption B", Some(1), Some(2), &overlay, &shutting_down, true);
        assert_eq!(shows.lock().unwrap().len(), 1);
        assert!(shows.lock().unwrap()[0].contains("Caption B"));

        // Older caption A (seq 1) from a racing re-enable must be rejected so Caption B stays.
        push_caption_to_overlay_with_seq("Caption A", Some(1), Some(1), &overlay, &shutting_down, true);
        assert_eq!(
            shows.lock().unwrap().len(),
            1,
            "older caption seq 1 must not overwrite newer caption seq 2"
        );

        // Re-showing the same latest seq 2 (e.g. after disable -> re-enable with no newer caption)
        // is still allowed.
        push_caption_to_overlay_with_seq("Caption B", Some(1), Some(2), &overlay, &shutting_down, true);
        assert_eq!(shows.lock().unwrap().len(), 2);
        assert!(state.lock().unwrap().snapshot.caption_overlay_open);
    }
}
