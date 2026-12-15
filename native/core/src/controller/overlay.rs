//! The VR overlays: the small and the large subtitle log, the VR panel and its launcher
//! ([`controller.py`]: `syncOverlayRunning`, the overlay switches and settings, `sendTextOverlay`,
//! the VR panel's endpoints and the overlay's callbacks; [`model.py`]'s overlay part).
//!
//! The overlay itself is `native/vr-overlay`. It is made with the routes, as Python made it
//! with the model, and runs while a subtitle log or the VR panel is on. Its thread waits for
//! SteamVR: turning an overlay on without SteamVR answers on and connects once SteamVR runs.
//!
//! The message pipeline shows messages through [`Core::show_overlay_message`] and the realtime
//! captions through [`Core::show_overlay_caption`] and [`Core::discard_overlay_captions`]. A
//! realtime caption is drawn on a thread of its own ([`CaptionWorker`], #861), never on the loop
//! that reads the recognition's updates.
//!
//! [`controller.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

use super::routes::{Builder, OPEN, WAIT};
use super::settings::{store_object, switch};
use super::{Core, error, ok, ok_true};
use crate::config::round_decimal;
use crate::protocol::input::{Float, LogWindow, RenderedLayout, VrPanelWindows};
use crate::config::schema::default_launcher;
use crate::errors::{ErrorReply, UiErrorCode};
use crate::protocol::Reply;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use astarot_vr_overlay::engine::{self, Event, Options, Overlay, PANEL_ANCHORS, Surface, WindowSettings};
use astarot_vr_overlay::fonts::{FontLibrary, valid_family_name};
use astarot_vr_overlay::placement;
use astarot_vr_overlay::subtitle::{CaptionId, CaptionState, Direction, LargePicture, Reading, Renderer, Subtitle, Subtitles, Translation};
use astarot_vr_overlay::tooltip::validate_tooltip;
use crate::config::{Setting, keys};

/// The log window's default size and the range a corner drag allows (logical px).
const PANEL_DEFAULT_SIZE: (i64, i64) = (900, 700);
const PANEL_SIZE_RANGE: ((f64, f64), (f64, f64)) = ((600.0, 400.0), (1400.0, 1000.0));
/// The large log's overlay is a quarter of its stored width (`Model.init`).
const LARGE_LOG_SCALE: f64 = 0.25;

/// `clampPanelSize`: Python's `round` sends a tie to the even number.
fn clamp_panel_size(width: f64, height: f64) -> (i64, i64) {
    let ((min_w, min_h), (max_w, max_h)) = PANEL_SIZE_RANGE;
    (width.clamp(min_w, max_w).round_ties_even() as i64, height.clamp(min_h, max_h).round_ties_even() as i64)
}

/// `mirrorHandPosition`: the same place on the other hand (the hands mirror along x).
fn mirror_hand(position: &Value) -> Value {
    let mut mirrored = position.clone();
    for key in ["x_pos", "y_rotation", "z_rotation"] {
        let negated = match &position[key] {
            Value::Number(n) if n.is_f64() => n.as_f64().map(|f| json!(-f)),
            Value::Number(n) => n.as_i64().map(|i| json!(-i)),
            _ => None,
        };
        if let Some(value) = negated {
            mirrored[key] = value;
        }
    }
    mirrored["tracker"] = json!(if position["tracker"] == "LeftHand" { "RightHand" } else { "LeftHand" });
    mirrored
}

/// The subtitle fonts: the system's. No font is bundled; the family chosen in the settings
/// (`OVERLAY_FONT_FAMILY`) comes first (decision 6 in `docs/internals/core-integration.md`).
pub fn default_fonts(_environment: &crate::config::Environment) -> Arc<FontLibrary> {
    Arc::new(FontLibrary::new(Vec::new()))
}

/// The overlay and the subtitle pictures.
pub(crate) struct VrOverlay {
    engine: Overlay,
    subtitles: Subtitles,
    supported: bool,
    /// Whether the subtitle fonts were loaded ahead of the first message ([`warm_subtitle_fonts`]).
    fonts_warmed: AtomicBool,
    /// Draws the realtime captions on the large log.
    captions: CaptionWorker,
    partial_epoch: AtomicU64,
}

/// A realtime caption waiting to be drawn on the large log.
pub(crate) struct CaptionJob {
    /// The caption (source, namespace, item) when this is a partial: a newer partial of the same
    /// caption takes its place in the queue, as only the latest can be seen.
    pub partial_of: Option<(String, String, String)>,
    pub draw: Box<dyn FnOnce() + Send>,
}

#[derive(Default)]
struct CaptionQueue {
    /// The captions waiting, each with its number in the order they were queued.
    jobs: VecDeque<(u64, CaptionJob)>,
    /// The number of the caption queued last.
    last: u64,
    /// The number of the caption being drawn.
    drawing: Option<u64>,
    running: bool,
    closed: bool,
}

/// Draws the realtime captions in the order they came, on a thread of its own (#861). The loop
/// that reads the recognition's updates only queues them: a picture can take seconds the first
/// time, while the subtitle fonts are read, and the updates it did not read meanwhile filled the
/// session's mailbox (`realtime_updates_overflow`). The thread starts with the first caption and
/// ends with the core.
#[derive(Default)]
struct CaptionWorker {
    queue: Arc<(Mutex<CaptionQueue>, Condvar)>,
}

impl CaptionWorker {
    fn push(&self, job: CaptionJob) {
        self.enqueue(job, None);
    }

    fn enqueue(&self, job: CaptionJob, clear_source: Option<&str>) {
        let (lock, wake) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(|e| e.into_inner());
        if queue.closed {
            return;
        }
        if let Some(source) = clear_source {
            // A new partial after reopening must never inherit a position before cleanup.
            queue.jobs.retain(|(_, old)| old.partial_of.as_ref().is_none_or(|id| id.0 != source));
        }
        queue.last += 1;
        let number = queue.last;
        let waiting = job.partial_of.as_ref().and_then(|id| queue.jobs.iter().position(|(_, j)| j.partial_of.as_ref() == Some(id)));
        match waiting {
            // The partial it replaces is let go; this one takes its place in the order.
            Some(i) => queue.jobs[i] = (number, job),
            None => queue.jobs.push_back((number, job)),
        }
        if !queue.running {
            queue.running = true;
            let shared = Arc::clone(&self.queue);
            let started = std::thread::Builder::new().name("overlay-captions".into()).spawn(move || Self::run(&shared));
            if started.is_err() {
                queue.running = false;
                queue.jobs.clear();
            }
        }
        wake.notify_one();
    }

    fn run(shared: &(Mutex<CaptionQueue>, Condvar)) {
        let (lock, wake) = shared;
        loop {
            let job = {
                let mut queue = lock.lock().unwrap_or_else(|e| e.into_inner());
                queue.drawing = None;
                while queue.jobs.is_empty() && !queue.closed {
                    queue = wake.wait(queue).unwrap_or_else(|e| e.into_inner());
                }
                if queue.closed {
                    queue.jobs.clear();
                    queue.running = false;
                    return;
                }
                let job = queue.jobs.pop_front();
                queue.drawing = job.as_ref().map(|(number, _)| *number);
                job
            };
            if let Some((_, job)) = job {
                (job.draw)();
            }
        }
    }

    /// The number of the caption queued last (0 before any).
    fn last(&self) -> u64 {
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).last
    }

    /// Whether every caption queued up to `number` was drawn or let go; later ones may still wait.
    fn drawn_through(&self, number: u64) -> bool {
        let queue = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        queue.drawing.is_none_or(|drawing| drawing > number) && queue.jobs.iter().all(|(queued, _)| *queued > number)
    }
}

impl Drop for CaptionWorker {
    fn drop(&mut self) {
        let (lock, wake) = &*self.queue;
        lock.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        wake.notify_all();
    }
}

/// Loads the subtitle fonts on a thread of their own, once, when a log is first on. The first
/// picture otherwise reads them, which took about 0.3 s on a PC with many fonts (#556) and kept
/// the message's later outputs waiting. A log never turned on loads no font.
fn warm_subtitle_fonts(vr: &VrOverlay) {
    if vr.fonts_warmed.swap(true, Ordering::SeqCst) {
        return;
    }
    let library = Arc::clone(vr.subtitles.renderer.library());
    let _ = std::thread::Builder::new().name("overlay-fonts".into()).spawn(move || {
        // The fonts of Japanese (the default group) and of Latin, as a sent message is drawn.
        let sample = Subtitle {
            original: Some("あA".into()),
            language: Some("Japanese".into()),
            translations: vec![Translation { text: "A".into(), language: "English".into(), readings: Vec::new() }],
            ..Subtitle::default()
        };
        let _ = Renderer::new(library).small_log(&sample, None);
    });
}

/// One message for the logs, as the message pipeline has it (what Python's `small_overlay` and
/// `large_overlay` sinks passed to `createOverlayImage*`).
// Shown by the message pipeline, which is wired separately.
#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub(crate) struct OverlayMessage {
    pub redraw_until: Option<std::time::Instant>,
    /// Shown on the right (sent: microphone, chat) or the left (received: speaker, OCR).
    pub received: bool,
    /// Whether the message may go to the small log too (`overlay_small_log`: the speaker only).
    pub small_log: bool,
    pub message: String,
    /// The original's language (`snapshot.source_language`).
    pub source_language: Option<String>,
    pub translations: Vec<String>,
    /// The enabled target languages, in order (`language_payload(destinations)` read as a list).
    pub target_languages: Vec<String>,
    /// The original's readings: a list of `{"orig", "hira", "hepburn"}`.
    pub transliteration_message: Value,
    /// Each translation's readings: a list of such lists.
    pub transliteration_translation: Value,
    /// Who spoke a realtime caption of the game audio, by the speech server's labels (#447).
    pub speakers: Vec<String>,
    /// The realtime session the labels belong to: the small log writes the names the user gave
    /// its voices. The large log has the session in the caption's id.
    pub session: Option<String>,
    /// Only the translations are shown (`OVERLAY_SHOW_ONLY_TRANSLATED_MESSAGES` in the snapshot
    /// the message or the caption's utterance was admitted with; decision 80).
    pub only_translated: bool,
}

#[allow(dead_code)]
impl OverlayMessage {
    /// What the logs show. Only the translations when [`Self::only_translated`].
    fn subtitle(&self) -> Subtitle {
        let only_translated = self.only_translated;
        let readings = |i: usize| self.transliteration_translation.get(i).map(Reading::list).unwrap_or_default();
        Subtitle {
            redraw_until: self.redraw_until,
            original: (!only_translated).then(|| self.message.clone()),
            language: if only_translated { None } else { self.source_language.clone() },
            readings: Reading::list(&self.transliteration_message),
            translations: self
                .translations
                .iter()
                .zip(&self.target_languages)
                .enumerate()
                .map(|(i, (text, language))| Translation { text: text.clone(), language: language.clone(), readings: readings(i) })
                .collect(),
            speakers: self.speakers.clone(),
        }
    }
}

fn settings_of(config: &crate::config::Config) -> [WindowSettings; 5] {
    let mut large = WindowSettings::from_json(&config.read_json(keys::OVERLAY_LARGE_LOG_SETTINGS));
    large.ui_scaling *= LARGE_LOG_SCALE;
    [
        WindowSettings::from_json(&config.read_json(keys::OVERLAY_SMALL_LOG_SETTINGS)),
        large,
        WindowSettings::from_json(&config.read_json(keys::OVERLAY_VR_PANEL_SETTINGS)),
        WindowSettings::from_json(&config.read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS)),
        WindowSettings::from_json(&json!({
            "x_pos": 0.0, "y_pos": 0.0, "z_pos": 0.0, "x_rotation": 0.0, "y_rotation": 0.0, "z_rotation": 0.0,
            "display_duration": 5, "fadeout_duration": 0, "opacity": 1.0, "ui_scaling": 0.36, "tracker": "Playspace",
        })),
    ]
}

impl Core {
    fn vr(&self) -> Option<&VrOverlay> {
        self.vr.get()
    }

    /// Makes the overlay with the saved settings (`Model.init`). A launcher saved out of reach
    /// is first pulled back near the wrist.
    fn make_overlay(core: &Arc<Core>) {
        let config = core.config();
        let launcher = config.read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS);
        let placement = WindowSettings::from_json(&launcher);
        let current = placement::Placement {
            x_pos: placement.position[0],
            y_pos: placement.position[1],
            z_pos: placement.position[2],
            x_rotation: placement.position[3],
            y_rotation: placement.position[4],
            z_rotation: placement.position[5],
            ui_scaling: placement.ui_scaling,
            tracker: astarot_vr_overlay::math::Tracker::from_setting(&placement.tracker),
        };
        if placement::launcher_out_of_reach(&current) {
            core.step("overlay: the saved launcher was out of reach; it moves near the wrist");
            let near = placement::launcher_nearest_in_reach(&current);
            let mut moved = launcher.clone();
            for (key, value) in [("x_pos", near.x_pos), ("y_pos", near.y_pos), ("z_pos", near.z_pos), ("ui_scaling", near.ui_scaling)] {
                moved[key] = json!(value);
            }
            let _ = config.write_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS, moved);
        }
        let services = core.services();
        let surface = services.vr.panel_surface.clone();
        let supported = surface.as_ref().is_some_and(|s| s.available());
        let weak: Weak<Core> = Arc::downgrade(core);
        let log = Arc::clone(core.log());
        let engine = Overlay::new(Options {
            vr: Arc::clone(&services.vr.runtime),
            surface,
            settings: settings_of(config),
            launcher_defaults: WindowSettings::from_json(&default_launcher()),
            events: Arc::new(move |event| {
                if let Some(core) = weak.upgrade() {
                    core.on_overlay_event(event);
                }
            }),
            log: Arc::new(move |text| log.step(text, None)),
            steamvr_poll: services.vr.steamvr_poll,
        });
        let fonts = (services.vr.fonts)(config.environment());
        let subtitles = Subtitles::new(fonts, Arc::new(astarot_vr_overlay::subtitle::local_time));
        // A saved family that is gone draws with the automatic fonts; the setting stays.
        subtitles.renderer.set_font_family(Some(&config.read(keys::OVERLAY_FONT_FAMILY)));
        let _ = core.vr.set(VrOverlay {
            engine,
            subtitles,
            supported,
            fonts_warmed: AtomicBool::new(false),
            captions: CaptionWorker::default(),
            partial_epoch: AtomicU64::new(0),
        });
    }

    /// `/set/data/overlay_font_family`: a family on this system, or "" for automatic. The
    /// subtitles drawn after use it.
    fn set_overlay_font_family(&self, data: &Value) -> Reply {
        let current = || self.config().read_json(keys::OVERLAY_FONT_FAMILY);
        let Some(family) = data.as_str().map(str::trim) else {
            return error(UiErrorCode::ValidationConfigValueInvalid, current());
        };
        if !family.is_empty() && !valid_family_name(family) {
            return error(UiErrorCode::ValidationConfigValueInvalid, current());
        }
        if let Some(vr) = self.vr()
            && !family.is_empty()
            && !vr.subtitles.renderer.library().has_family(family)
        {
            return error(UiErrorCode::OverlayFontNotFound, current());
        }
        if self.config().write_json(keys::OVERLAY_FONT_FAMILY, json!(family)).is_err() {
            return error(UiErrorCode::ValidationConfigValueInvalid, current());
        }
        if let Some(vr) = self.vr() {
            vr.subtitles.renderer.set_font_family(Some(family));
        }
        ok(current())
    }

    /// `/get/data/overlay_font_missing_languages`: the languages no font on this system can
    /// draw (their text would be left out of the subtitles), for a notice in the settings.
    fn overlay_font_missing_languages(&self) -> Value {
        let missing = self.vr().map(|vr| vr.subtitles.renderer.library().missing_languages()).unwrap_or_default();
        json!(missing)
    }

    /// What the VR page learns when the overlay is made: the layout and the launcher's
    /// animation state (`setOverlayLayoutCallback`, `setOverlayLauncherIntroCallback`).
    pub(crate) fn announce_overlay(&self) {
        if let Some(vr) = self.vr() {
            self.notify("vr_panel_layout", vr.engine.vr_layout());
            self.notify("vr_panel_launcher_intro", json!("idle"));
        }
    }

    fn vr_panel_supported(&self) -> bool {
        self.vr().is_some_and(|vr| vr.supported)
    }

    /// Runs the overlay while a log or the VR panel is on and stops it otherwise
    /// (`syncOverlayRunning`). The VR panel counts only where it can run.
    pub(crate) fn sync_overlay_running(&self) -> bool {
        let Some(vr) = self.vr() else { return true };
        let config = self.config();
        let vr_panel = config.read(keys::OVERLAY_VR_PANEL) && vr.supported;
        vr.engine.set_vr_panel_enabled(vr_panel);
        vr.engine.set_panel_locked(config.read(keys::OVERLAY_VR_PANEL_LOCKED));
        vr.engine.set_launcher_auto_hide(config.read(keys::OVERLAY_VR_LAUNCHER_AUTO_HIDE));
        let logs = config.read(keys::OVERLAY_SMALL_LOG) || config.read(keys::OVERLAY_LARGE_LOG);
        if logs {
            warm_subtitle_fonts(vr);
        }
        if logs || vr_panel {
            vr.engine.start()
        } else {
            vr.engine.shutdown();
            true
        }
    }

    pub(crate) fn stop_overlay(&self) {
        if let Some(vr) = self.vr() {
            vr.engine.shutdown();
        }
    }

    fn enable_log(&self, key: Setting<bool>) -> Reply {
        if !self.config().read(key) {
            let _ = self.config().write(key, true);
            if !self.sync_overlay_running() || !self.config().read(key) {
                let _ = self.config().write(key, false);
                return error(UiErrorCode::OverlayRuntimeFailed, json!(false));
            }
        }
        ok(self.config().read_json(key))
    }

    pub(crate) fn partial_log_epoch(&self) -> u64 {
        self.vr().map_or(0, |vr| vr.partial_epoch.load(Ordering::Acquire))
    }

    fn disable_log(&self, key: Setting<bool>, surface: Surface) -> Reply {
        if self.config().read(key) {
            let _ = self.config().write(key, false);
            if let Some(vr) = self.vr() {
                if surface == Surface::Large {
                    // Invalidate waiting partials, then synchronize with any upload
                    // holding the history lock before clearing the surface.
                    vr.partial_epoch.fetch_add(1, Ordering::AcqRel);
                    vr.subtitles.clear_partials();
                }
                vr.engine.clear_image(surface);
            }
            self.sync_overlay_running();
        }
        ok(self.config().read_json(key))
    }

    fn enable_vr_panel(&self) -> Reply {
        if !self.vr_panel_supported() {
            return error(UiErrorCode::OverlayVrPanelUnsupported, json!(false));
        }
        self.enable_log(keys::OVERLAY_VR_PANEL)
    }

    fn disable_vr_panel(&self) -> Reply {
        if self.config().read(keys::OVERLAY_VR_PANEL) {
            let _ = self.config().write(keys::OVERLAY_VR_PANEL, false);
            self.sync_overlay_running();
        }
        ok(self.config().read_json(keys::OVERLAY_VR_PANEL))
    }

    /// Hands a log's stored settings to the running overlay (`updateOverlay*LogSettings`).
    fn apply_log_settings(&self, surface: Surface) {
        let Some(vr) = self.vr() else { return };
        let (key, scale) = if surface == Surface::Small { (keys::OVERLAY_SMALL_LOG_SETTINGS, 1.0) } else { (keys::OVERLAY_LARGE_LOG_SETTINGS, LARGE_LOG_SCALE) };
        let mut settings = WindowSettings::from_json(&self.config().read(key));
        settings.ui_scaling *= scale;
        vr.engine.set_window(surface, settings);
    }

    /// A subtitle log's settings from the UI. A field the request leaves to the saved value keeps
    /// it, so the saved settings are read and written under the lock the overlay's own position
    /// updates take (`on_overlay_position`).
    fn set_log_settings(&self, key: Setting<Value>, surface: Surface, settings: Option<LogWindow>) -> Reply {
        let reply = {
            let _guard = self.vr_window_lock.lock().unwrap();
            store_object(self, key, settings)
        };
        if reply.status == 200 {
            self.apply_log_settings(surface);
        }
        reply
    }

    /// `getVrPanelLayout`: the overlay's layout and tooltip generation; before the overlay is
    /// made, the layout of the saved log size and generation 0.
    fn vr_panel_layout(&self) -> Value {
        if let Some(vr) = self.vr() {
            return vr.engine.vr_layout();
        }
        let settings = self.config().read_json(keys::OVERLAY_VR_PANEL_SETTINGS);
        // Whole numbers after their check.
        let size = |key: &str, default: i64| settings[key].as_f64().unwrap_or(default as f64);
        let (width, height) = clamp_panel_size(size("width", PANEL_DEFAULT_SIZE.0), size("height", PANEL_DEFAULT_SIZE.1));
        engine::layout_json(&astarot_vr_overlay::layout::VrLayout::for_panel(width as u32, height as u32), 0)
    }

    fn set_vr_panel_opacity(&self, Float(opacity): Float) -> Reply {
        let current = || self.config().read_json(keys::OVERLAY_VR_PANEL_SETTINGS)["opacity"].clone();
        let opacity = match opacity {
            Some(value) if (0.2..=1.0).contains(&value) => value,
            _ => return error(UiErrorCode::ValidationConfigValueInvalid, current()),
        };
        {
            let _guard = self.vr_window_lock.lock().unwrap();
            let mut settings = self.config().read_json(keys::OVERLAY_VR_PANEL_SETTINGS);
            settings["opacity"] = json!(round_decimal(opacity, 2));
            if self.config().write_json(keys::OVERLAY_VR_PANEL_SETTINGS, settings).is_err() {
                return Reply::status(500, "Internal error");
            }
        }
        if let Some(vr) = self.vr() {
            vr.engine.set_panel_opacity(current().as_f64().unwrap_or(1.0));
        }
        ok(current())
    }

    fn set_vr_launcher_hand(&self, data: &Value) -> Reply {
        let tracker = || self.config().read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS)["tracker"].clone();
        let hand = match data.as_str() {
            Some(hand @ ("LeftHand" | "RightHand")) => hand,
            _ => return error(UiErrorCode::ValidationConfigValueInvalid, tracker()),
        };
        let changed = {
            let _guard = self.vr_window_lock.lock().unwrap();
            let current = self.config().read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS);
            let changed = current["tracker"] != hand;
            if changed {
                let mut moved = mirror_hand(&current);
                moved["tracker"] = json!(hand);
                if self.config().write_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS, moved).is_err() {
                    return Reply::status(500, "Internal error");
                }
            }
            changed
        };
        if changed && let Some(vr) = self.vr() {
            vr.engine.set_window(Surface::Launcher, WindowSettings::from_json(&self.config().read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS)));
        }
        ok(tracker())
    }

    fn reset_vr_launcher(&self) -> Reply {
        {
            let _guard = self.vr_window_lock.lock().unwrap();
            if self.config().write_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS, default_launcher()).is_err() {
                return Reply::status(500, "Internal error");
            }
        }
        if let Some(vr) = self.vr() {
            vr.engine.request_launcher_reset(false);
        }
        self.notify("overlay_vr_launcher_hand", self.config().read_json(keys::OVERLAY_VR_LAUNCHER_SETTINGS)["tracker"].clone());
        ok_true()
    }

    fn set_vr_panel_anchor(&self, data: &Value) -> Reply {
        let anchor = data.as_str().filter(|a| PANEL_ANCHORS.contains(a));
        let Some(anchor) = anchor else {
            return error(UiErrorCode::ValidationConfigValueInvalid, self.config().read_json(keys::OVERLAY_VR_PANEL_SETTINGS)["tracker"].clone());
        };
        if let Some(vr) = self.vr() {
            vr.engine.request_anchor(anchor);
        }
        ok(data.clone())
    }

    /// `setVrPanelWindows`: the page alone sends it; anything but `true` is closed.
    fn set_vr_panel_windows(&self, VrPanelWindows { log, popup }: VrPanelWindows) -> Reply {
        if let Some(vr) = self.vr() {
            vr.engine.set_vr_windows(log, popup);
        }
        ok(json!({ "log": log, "popup": popup }))
    }

    fn set_vr_panel_tooltip(&self, data: &Value) -> Reply {
        let Ok(tooltip) = validate_tooltip(data) else {
            return error(UiErrorCode::ValidationConfigValueInvalid, Value::Null);
        };
        if let Some(vr) = self.vr() {
            vr.engine.set_tooltip(tooltip);
        }
        ok(data.clone())
    }

    /// `setVrPanelLayoutRendered`: two integers, the log size the page drew. A side that is not a
    /// size (below 0 or too large) is 0 to the overlay; the answer repeats the two numbers.
    fn set_vr_panel_layout_rendered(&self, layout: Option<RenderedLayout>) -> Reply {
        let Some(RenderedLayout { width, height }) = layout else {
            return error(UiErrorCode::ValidationConfigValueInvalid, Value::Null);
        };
        if let Some(vr) = self.vr() {
            let side = |v: i64| u32::try_from(v).unwrap_or(0);
            vr.engine.set_layout_rendered((side(width), side(height)));
        }
        ok(json!([width, height]))
    }

    /// `sendTextOverlay`: the settings' sample text on the logs that are on.
    fn send_text_overlay(&self, data: &Value) -> Reply {
        let Some(vr) = self.vr() else { return ok(data.clone()) };
        let text = match data {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        let config = self.config();
        if config.read(keys::OVERLAY_SMALL_LOG) && vr.engine.initialized() {
            let token = vr.engine.publication_token(Surface::Small);
            if let Ok(picture) = vr.subtitles.renderer.small_sample(&text) {
                let current = || config.read(keys::OVERLAY_SMALL_LOG);
                if current() && vr.engine.publication_current(Surface::Small, token) {
                    let _ = vr.engine.update_image(Surface::Small, &picture.pixels, picture.width, picture.height, token, &current);
                }
            }
        }
        if config.read(keys::OVERLAY_LARGE_LOG) && vr.engine.initialized() {
            let token = vr.engine.publication_token(Surface::Large);
            if let Ok(picture) = vr.subtitles.renderer.large_sample(&text, &astarot_vr_overlay::subtitle::local_time()) {
                let current = || config.read(keys::OVERLAY_LARGE_LOG);
                if current() && vr.engine.publication_current(Surface::Large, token) {
                    let _ = vr.engine.update_image(Surface::Large, &picture.pixels, picture.width, picture.height, token, &current);
                }
            }
        }
        ok(data.clone())
    }

    fn publish_large(&self, vr: &VrOverlay, picture: &LargePicture, current: &dyn Fn() -> bool) -> bool {
        let token = vr.engine.publication_token(Surface::Large);
        self.upload_large(vr, picture, token, current) == Ok(Some(true))
    }

    fn upload_large(&self, vr: &VrOverlay, picture: &LargePicture, token: engine::Token, current: &dyn Fn() -> bool)
    -> Result<Option<bool>, ()> {
        let canvas = &picture.canvas;
        let still = || current() && self.config().read(keys::OVERLAY_LARGE_LOG);
        vr.engine.upload_image(Surface::Large, &canvas.pixels, canvas.width, canvas.height, token, &still)
            .map_err(|_| self.step("overlay: showing the large log failed"))
    }

    // After the store rolls back a cancelled upload, redraw its latest history.
    // Reuse the upload token so a newer clear always wins.
    fn restore_large(&self, vr: &VrOverlay, token: engine::Token) -> Result<(), ()> {
        let mut result = Ok(None);
        vr.subtitles.redraw_large(&mut |picture| {
            result = self.upload_large(vr, picture, token, &|| true);
            result == Ok(Some(true))
        }).map_err(|_| ())?;
        result.map(|_| ())
    }

    /// Shows a sent, received or read message on the logs that are on (the message pipeline's
    /// `small_overlay` and `large_overlay` sinks). `current` says whether the message is still
    /// wanted (it turns false when the pipeline was cancelled). Returns when it was shown or
    /// dropped; a large log not shown keeps the message out of its history.
    #[allow(dead_code)]
    pub(crate) fn show_overlay_message(&self, message: &OverlayMessage, current: &dyn Fn() -> bool) {
        let _ = self.show_overlay_logs(message, true, true, current);
    }

    /// One log's sink of the message pipeline (`small_overlay` or `large_overlay` in
    /// `_processMessage`): the pipeline decides per log whether the message goes there. `Err`
    /// when the picture could not be made or shown (the sink raised in Python), so that the
    /// pipeline reports `MESSAGE_OUTPUT_FAILED` for that log.
    pub(crate) fn show_overlay_log(&self, small: bool, message: &OverlayMessage, current: &dyn Fn() -> bool) -> Result<(), ()> {
        self.show_overlay_logs(message, small, !small, current)
    }

    fn show_overlay_logs(&self, message: &OverlayMessage, small: bool, large: bool, current: &dyn Fn() -> bool) -> Result<(), ()> {
        let Some(vr) = self.vr() else { return Ok(()) };
        let config = self.config();
        if message.only_translated && message.translations.is_empty() {
            return Ok(());
        }
        let mut failed = false;
        let subtitle = message.subtitle();
        if small && message.small_log && config.read(keys::OVERLAY_SMALL_LOG) && vr.engine.initialized() {
            let token = vr.engine.publication_token(Surface::Small);
            match vr.subtitles.small_log(&subtitle, message.session.as_deref()) {
                Ok(picture) => {
                    let still = || current() && config.read(keys::OVERLAY_SMALL_LOG);
                    if still() && vr.engine.update_image(Surface::Small, &picture.pixels, picture.width, picture.height, token, &still).is_err() {
                        self.step("overlay: showing the small log failed");
                        failed = true;
                    }
                }
                Err(_) => {
                    self.step("overlay: the small log's picture is too large");
                    failed = true;
                }
            }
        }
        if large && config.read(keys::OVERLAY_LARGE_LOG) && vr.engine.initialized() && current() {
            let direction = if message.received { Direction::Receive } else { Direction::Send };
            let mut restore = None;
            let published = vr.subtitles.publish_message(direction, subtitle, &mut |picture| {
                let token = vr.engine.publication_token(Surface::Large);
                match self.upload_large(vr, picture, token, current) {
                    Ok(Some(true)) => return true,
                    Ok(Some(false)) => restore = Some(token),
                    Ok(None) => (),
                    Err(()) => failed = true,
                }
                false
            });
            if let Some(token) = restore {
                self.restore_large(vr, token)?;
            }
            if published.is_err() {
                self.step("overlay: the large log's picture is too large");
                failed = true;
            }
        }
        if failed { Err(()) } else { Ok(()) }
    }

    /// Adds or updates a realtime caption in the large log (`publishRealtimeCaptionOverlay`).
    /// `source` is "mic" or "speaker"; `state` "partial", "final", "translated" or "discarded".
    /// `Err` when the caption was refused or its picture could not be shown (Python raised, and
    /// the caption's `overlay_large` sink reported `MESSAGE_OUTPUT_FAILED`); the history then
    /// stays as it was shown.
    #[allow(clippy::too_many_arguments)]
    /// Queues a realtime caption's drawing on the large log ([`CaptionWorker`]); nothing without
    /// an overlay.
    pub(crate) fn queue_overlay_caption(&self, job: CaptionJob) {
        if let Some(vr) = self.vr() {
            vr.captions.push(job);
        }
    }

    /// Runs `draw` on the overlay's caption thread, after the captions queued before it; without
    /// an overlay, here and now.
    pub(crate) fn draw_after_captions(&self, draw: Box<dyn FnOnce() + Send>) {
        match self.vr() {
            Some(vr) => vr.captions.push(CaptionJob { partial_of: None, draw }),
            None => draw(),
        }
    }

    /// The number of the realtime caption queued last for the large log (0 before any, and
    /// without an overlay). A caption is queued before its row goes to the UI, so once a caption
    /// row was seen, this number is at least that caption's.
    pub fn overlay_captions_queued(&self) -> u64 {
        self.vr().map_or(0, |vr| vr.captions.last())
    }

    /// Whether every realtime caption queued up to `number` ([`Self::overlay_captions_queued`])
    /// was drawn on the large log or let go. Captions queued later may still wait: a recognition
    /// that goes on speaking never lets the queue run dry. Tests wait for this instead of a time.
    pub fn overlay_captions_drawn(&self, number: u64) -> bool {
        self.vr().is_none_or(|vr| vr.captions.drawn_through(number))
    }

    pub(crate) fn show_overlay_caption(
        &self,
        source: &str,
        namespace: &str,
        item: &str,
        state: &str,
        revision: u64,
        message: &OverlayMessage,
        current: &dyn Fn() -> bool,
    ) -> Result<(), ()> {
        let Some(vr) = self.vr() else { return Ok(()) };
        let config = self.config();
        if !(config.read(keys::OVERLAY_LARGE_LOG) && vr.engine.initialized() && current()) {
            return Ok(());
        }
        let Some(state) = CaptionState::parse(state) else {
            self.step("overlay: a caption update was refused");
            return Err(());
        };
        if message.only_translated && message.translations.is_empty() && state != CaptionState::Discarded {
            return Ok(());
        }
        let id: CaptionId = (source.to_string(), namespace.to_string(), item.to_string());
        let direction = if source == "mic" { Direction::Send } else { Direction::Receive };
        let subtitle = message.subtitle();
        let mut upload_failed = false;
        let mut restore = None;
        let result = vr.subtitles.try_publish_caption(id, state, revision, direction, subtitle, |picture| {
            let token = vr.engine.publication_token(Surface::Large);
            let sent = self.upload_large(vr, picture, token, current).map_err(|()| upload_failed = true)?;
            // Expiry can invalidate a partial without scheduling route cleanup.
            // Restore the store and the picture for every cancelled upload.
            if sent == Some(false) {
                restore = Some(token);
            }
            Ok(sent)
        });
        if result.is_err() {
            self.step("overlay: a caption update was refused");
            return Err(());
        }
        if let Some(token) = restore {
            self.restore_large(vr, token)?;
        }
        if upload_failed { Err(()) } else { Ok(()) }
    }

    /// The names the user gave the voices of a realtime session (#447): the large log draws
    /// them in place of the labels, also on the captions it shows already.
    pub(crate) fn name_overlay_speakers(&self, namespace: &str, names: Vec<(String, String)>) {
        let Some(vr) = self.vr() else { return };
        vr.subtitles.set_speaker_names(namespace, names, &mut |picture| self.publish_large(vr, picture, &|| true));
    }

    /// Drops the captions still being recognised for a source's namespace
    /// (`clearRealtimeCaptionOverlay`).
    pub(crate) fn discard_overlay_captions(&self, source: &str, namespace: &str) {
        let Some(vr) = self.vr() else { return };
        vr.subtitles.discard_captions(source, namespace, &mut |picture| self.publish_large(vr, picture, &|| true));
    }

    /// Drops the other party's captions still being recognised, in every session, once their
    /// route to the subtitles is off (#1077): a partial drawn before stays no longer. It runs on
    /// the caption thread, after the captions queued before it.
    pub(crate) fn discard_overlay_source_captions(self: &Arc<Self>, source: &'static str) {
        let Some(vr) = self.vr() else { return };
        let core = Arc::downgrade(self);
        let draw = Box::new(move || {
            let Some(core) = core.upgrade() else { return };
            let Some(vr) = core.vr() else { return };
            vr.subtitles.discard_source_captions(source, &mut |picture| core.publish_large(vr, picture, &|| true));
        });
        vr.captions.enqueue(CaptionJob { partial_of: None, draw }, Some(source));
    }

    /// What the overlay's thread reports (`_onOverlayFailure`, `_onVrPanelLayout`,
    /// `_onVrPanelLogOutOfView`, `_onVrPanelLauncherIntro`, `_onOverlayPositionChanged`,
    /// `_onVrPanelPointer`).
    fn on_overlay_event(&self, event: Event) {
        match event {
            Event::Failure(reason) => {
                let config = self.config();
                if reason == "runtime" {
                    let _ = config.write(keys::OVERLAY_SMALL_LOG, false);
                    let _ = config.write(keys::OVERLAY_LARGE_LOG, false);
                }
                let _ = config.write(keys::OVERLAY_VR_PANEL, false);
                if let Some(vr) = self.vr() {
                    vr.engine.set_vr_panel_enabled(false);
                    if !(config.read(keys::OVERLAY_SMALL_LOG) || config.read(keys::OVERLAY_LARGE_LOG)) {
                        vr.engine.shutdown();
                    }
                }
                let error = ErrorReply::new(UiErrorCode::OverlayRuntimeFailed, json!({ "reason": reason }));
                self.run(400, super::run_endpoint("message_output_error"), error.into_body());
            }
            Event::Layout(layout) => self.notify("vr_panel_layout", layout),
            Event::PanelOutOfView(out) => self.notify("vr_panel_log_out_of_view", json!(out)),
            Event::LauncherIntro(state) => self.notify("vr_panel_launcher_intro", json!(state)),
            Event::Position(surface, position) => self.on_overlay_position(surface, position),
            // `_onVrPanelPointer`: the hover position on the VR page, or null off it.
            Event::Pointer(xy) => self.notify("vr_panel_pointer", xy.map_or(Value::Null, |(x, y)| json!({ "x": x, "y": y }))),
        }
    }

    fn on_overlay_position(&self, surface: Surface, mut position: Value) {
        let clamp = |value: f64| round_decimal(value.clamp(0.4, 2.0), 2);
        let merge = |key: Setting<Value>, position: &Value| {
            let mut settings = self.config().read(key);
            if let (Some(settings), Some(position)) = (settings.as_object_mut(), position.as_object()) {
                for (k, v) in position {
                    settings.insert(k.clone(), v.clone());
                }
            }
            let _ = self.config().write(key, settings);
        };
        match surface {
            Surface::Small | Surface::Large => {
                let (key, scale, name) = if surface == Surface::Small {
                    (keys::OVERLAY_SMALL_LOG_SETTINGS, 1.0, "overlay_small_log_settings")
                } else {
                    (keys::OVERLAY_LARGE_LOG_SETTINGS, LARGE_LOG_SCALE, "overlay_large_log_settings")
                };
                let scaling = position["ui_scaling"].as_f64().unwrap_or(1.0) / scale;
                position["ui_scaling"] = json!(clamp(scaling));
                {
                    // The UI's settings change the same object (`set_log_settings`).
                    let _guard = self.vr_window_lock.lock().unwrap();
                    merge(key, &position);
                }
                self.apply_log_settings(surface);
                self.notify(name, self.config().read_json(key));
            }
            Surface::Panel => {
                {
                    let _guard = self.vr_window_lock.lock().unwrap();
                    merge(keys::OVERLAY_VR_PANEL_SETTINGS, &position);
                }
                self.notify("overlay_vr_panel_anchor", position["tracker"].clone());
            }
            Surface::Launcher => {
                let _guard = self.vr_window_lock.lock().unwrap();
                merge(keys::OVERLAY_VR_LAUNCHER_SETTINGS, &position);
            }
            Surface::Popup => {}
        }
    }
}

pub(crate) fn add(b: &mut Builder<'_>) {
    let core = b.core;
    Core::make_overlay(core);
    b.with("/run/send_text_overlay", OPEN, |core, data| core.send_text_overlay(data));
    b.with("/set/enable/overlay_small_log", OPEN, |core, _| core.enable_log(keys::OVERLAY_SMALL_LOG));
    b.with("/set/disable/overlay_small_log", OPEN, |core, _| core.disable_log(keys::OVERLAY_SMALL_LOG, Surface::Small));
    b.with("/run/vr_panel_tooltip", WAIT, |core, data| core.set_vr_panel_tooltip(data));
    b.command("/run/vr_panel_windows", WAIT, |core, windows| core.set_vr_panel_windows(windows));
    b.with("/run/vr_panel_recall_log", WAIT, |core, _| {
        if let Some(vr) = core.vr() {
            vr.engine.request_recall();
        }
        ok_true()
    });
    b.with("/run/vr_launcher_reset", WAIT, |core, _| core.reset_vr_launcher());
    b.with("/get/data/vr_panel_layout", OPEN, |core, _| ok(core.vr_panel_layout()));
    b.command("/run/vr_panel_layout_rendered", OPEN, |core, layout| core.set_vr_panel_layout_rendered(layout));
    b.with("/set/data/overlay_vr_panel_anchor", OPEN, |core, data| core.set_vr_panel_anchor(data));
    b.with("/set/data/overlay_vr_launcher_hand", OPEN, |core, data| core.set_vr_launcher_hand(data));
    for (name, on) in [("enable", true), ("disable", false)] {
        b.with(&format!("/set/{name}/overlay_vr_launcher_auto_hide"), OPEN, move |core, data| {
            let reply = switch(core, keys::OVERLAY_VR_LAUNCHER_AUTO_HIDE, on)(data);
            if let Some(vr) = core.vr() {
                vr.engine.set_launcher_auto_hide(on);
            }
            reply
        });
        b.with(&format!("/set/{name}/overlay_vr_panel_locked"), OPEN, move |core, data| {
            let reply = switch(core, keys::OVERLAY_VR_PANEL_LOCKED, on)(data);
            if let Some(vr) = core.vr() {
                vr.engine.set_panel_locked(on);
            }
            reply
        });
    }
    b.command("/set/data/overlay_vr_panel_opacity", OPEN, |core, opacity| core.set_vr_panel_opacity(opacity));
    b.command("/set/data/overlay_small_log_settings", OPEN, |core, settings| {
        core.set_log_settings(keys::OVERLAY_SMALL_LOG_SETTINGS, Surface::Small, settings)
    });
    b.with("/set/enable/overlay_vr_panel", OPEN, |core, _| core.enable_vr_panel());
    b.with("/set/disable/overlay_vr_panel", OPEN, |core, _| core.disable_vr_panel());
    b.with("/set/enable/overlay_large_log", OPEN, |core, _| core.enable_log(keys::OVERLAY_LARGE_LOG));
    b.with("/set/disable/overlay_large_log", OPEN, |core, _| core.disable_log(keys::OVERLAY_LARGE_LOG, Surface::Large));
    b.command("/set/data/overlay_large_log_settings", OPEN, |core, settings| {
        core.set_log_settings(keys::OVERLAY_LARGE_LOG_SETTINGS, Surface::Large, settings)
    });
    b.get("/get/data/overlay_font_family", OPEN, keys::OVERLAY_FONT_FAMILY);
    b.with("/set/data/overlay_font_family", OPEN, |core, data| core.set_overlay_font_family(data));
    b.with("/get/data/overlay_font_missing_languages", OPEN, |core, _| ok(core.overlay_font_missing_languages()));
}

#[cfg(test)]
mod tests {
    use super::{OverlayMessage, clamp_panel_size, mirror_hand};
    use serde_json::json;

    #[test]
    fn the_size_is_clamped_and_rounded_like_python() {
        assert_eq!(clamp_panel_size(100.0, 5000.0), (600, 1000));
        assert_eq!(clamp_panel_size(650.5, 401.5), (650, 402));
    }

    #[test]
    fn the_other_hand_mirrors_x_and_the_y_and_z_rotations() {
        let left = json!({"x_pos": 0.0641, "y_pos": -0.0416, "y_rotation": -22.0338, "z_rotation": -17.1646, "x_rotation": 9.3648, "tracker": "LeftHand"});
        let right = mirror_hand(&left);
        assert_eq!(right["x_pos"], json!(-0.0641));
        assert_eq!(right["y_pos"], json!(-0.0416));
        assert_eq!(right["y_rotation"], json!(22.0338));
        assert_eq!(right["z_rotation"], json!(17.1646));
        assert_eq!(right["x_rotation"], json!(9.3648));
        assert_eq!(right["tracker"], json!("RightHand"));
    }

    #[test]
    fn a_message_pairs_translations_with_their_languages_and_readings() {
        let message = OverlayMessage {
            message: "こんにちは".into(),
            source_language: Some("Japanese".into()),
            translations: vec!["Hello".into(), "Hola".into()],
            target_languages: vec!["English".into()],
            transliteration_message: json!([{"orig": "こんにちは", "hira": "こんにちは", "hepburn": "konnichiha"}]),
            transliteration_translation: json!([[{"orig": "Hello", "hira": "", "hepburn": ""}]]),
            ..OverlayMessage::default()
        };
        let all = message.subtitle();
        assert_eq!(all.original.as_deref(), Some("こんにちは"));
        assert_eq!(all.translations.len(), 1, "zip stops at the shorter list");
        assert_eq!(all.translations[0].readings.len(), 1);
        assert_eq!(all.readings[0].hepburn, "konnichiha");
        let only = OverlayMessage { only_translated: true, ..message }.subtitle();
        assert_eq!((only.original, only.language), (None, None));
    }

    #[test]
    fn disabling_the_large_log_during_upload_forgets_the_partial() {
        use astarot_vr_overlay::runtime::fake::FakeVr;
        let fake = FakeVr::running();
        let services = super::super::Services::default().with(|s| s.vr.runtime = std::sync::Arc::new(fake.clone()));
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), services);
        let _ = super::super::routes(&core);
        core.enable_log(super::keys::OVERLAY_SMALL_LOG);
        core.enable_log(super::keys::OVERLAY_LARGE_LOG);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !fake.built() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let spec = &super::super::messages::REALTIME_SPEAKER;
        let before = core.admit_message(spec, None, false).snapshot.partial_log_epoch;
        assert_eq!(before, Some(core.partial_log_epoch()));
        let large = fake.handle("ASTAROT1").unwrap();
        fake.with(|s| s.slow_pictures = Some(std::time::Duration::from_millis(200)));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let message = OverlayMessage { message: "partial".into(), ..Default::default() };
                core.show_overlay_caption("speaker", "n", "i", "partial", 1, &message, &|| true).unwrap();
            });
            while !fake.with(|s| s.captions.iter().any(|&(handle, _, h)| handle == large && h > 1)) {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            core.disable_log(super::keys::OVERLAY_LARGE_LOG, super::Surface::Large);
        });
        core.enable_log(super::keys::OVERLAY_LARGE_LOG);
        let after = core.admit_message(spec, None, false).snapshot.partial_log_epoch;
        assert_ne!(before, after);
        assert_eq!(after, Some(core.partial_log_epoch()));
        let vr = core.vr().unwrap();
        let mut size = None;
        vr.subtitles.redraw_large(&mut |picture| {
            size = Some((picture.canvas.width, picture.canvas.height));
            true
        }).unwrap();
        core.stop_overlay();
        assert_eq!(size, Some((1, 1)));
    }

    #[test]
    fn a_cancelled_final_without_a_partial_restores_the_picture_after_upload() {
        check_cancelled_upload(false, Some("final"));
    }

    #[test]
    fn an_expired_partial_restores_the_picture_without_route_cleanup() {
        check_cancelled_upload(false, Some("partial"));
    }

    #[test]
    fn a_cancelled_small_log_upload_clears_the_picture() {
        check_cancelled_upload(true, None);
    }

    #[test]
    fn a_cancelled_message_restores_the_large_log_after_upload() {
        check_cancelled_upload(false, None);
    }

    fn check_cancelled_upload(small: bool, caption: Option<&str>) {
        use astarot_vr_overlay::runtime::fake::FakeVr;
        let fake = FakeVr::running();
        let services = super::super::Services::default().with(|s| s.vr.runtime = std::sync::Arc::new(fake.clone()));
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), services);
        let _ = super::super::routes(&core);
        core.enable_log(if small { super::keys::OVERLAY_SMALL_LOG } else { super::keys::OVERLAY_LARGE_LOG });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !fake.built() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let handle = fake.handle(if small { "ASTAROT0" } else { "ASTAROT1" }).unwrap();
        // A previous partial of this utterance is already visible when the
        // next revision expires. Neither revision should survive the redraw.
        if caption == Some("partial") {
            let first = OverlayMessage { message: "earlier".into(), received: true, ..Default::default() };
            core.show_overlay_caption("speaker", "n", "i", "partial", 1, &first, &|| true).unwrap();
            assert!(!fake.calls_on(handle, "raw").last().unwrap().ends_with(" 1x1"));
        }
        let before = fake.calls_on(handle, "raw").len();
        let current = || fake.calls_on(handle, "raw").len() == before;
        let message = OverlayMessage { message: "final".into(), small_log: small, received: true, ..Default::default() };
        if let Some(state) = caption {
            core.show_overlay_caption("speaker", "n", "i", state, 2, &message, &current).unwrap();
        } else {
            core.show_overlay_log(small, &message, &current).unwrap();
        }
        let calls = fake.calls_on(handle, "raw");
        core.stop_overlay();
        assert!(calls[before..].iter().any(|call| !call.ends_with(" 1x1")));
        assert!(calls.last().unwrap().ends_with(" 1x1"), "{calls:?}");
    }

    #[test]
    fn a_new_partial_stays_after_the_route_cleanup() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core(dir.path(), super::super::Services::default());
        let _ = super::super::routes(&core);
        let (release, held) = channel();
        core.draw_after_captions(Box::new(move || held.recv_timeout(Duration::from_secs(10)).unwrap()));
        let (sent, drawn) = channel();
        let partial = |name: &'static str| {
            let sent = sent.clone();
            core.queue_overlay_caption(super::CaptionJob {
                partial_of: Some(("speaker".into(), "n".into(), "a".into())),
                draw: Box::new(move || sent.send(name).unwrap()),
            });
        };
        partial("old");
        core.discard_overlay_source_captions("speaker");
        let marker = sent.clone();
        core.draw_after_captions(Box::new(move || marker.send("cleared").unwrap()));
        partial("new");
        release.send(()).unwrap();
        assert_eq!(drawn.recv_timeout(Duration::from_secs(5)).unwrap(), "cleared");
        assert_eq!(drawn.recv_timeout(Duration::from_secs(5)).unwrap(), "new");
    }

    #[test]
    fn a_caption_queue_tells_when_the_captions_up_to_a_number_are_drawn() {
        // #861: tests wait for the captions they saw, while later ones keep coming.
        use super::{CaptionJob, CaptionWorker};
        use std::sync::mpsc::channel;
        use std::sync::{Arc, Mutex};
        let worker = CaptionWorker::default();
        let (release, held) = channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let (drawn_tx, drawn) = channel::<&'static str>();
        let job = |name: &'static str, partial: Option<&str>, hold: bool| {
            let (held, drawn) = (Arc::clone(&held), drawn_tx.clone());
            CaptionJob {
                partial_of: partial.map(|item| ("mic".to_string(), "n".to_string(), item.to_string())),
                draw: Box::new(move || {
                    if hold {
                        let _ = held.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5));
                    }
                    let _ = drawn.send(name);
                }),
            }
        };
        assert!(worker.drawn_through(0), "nothing queued yet");
        worker.push(job("first", None, true));
        worker.push(job("partial 1", Some("a"), false));
        worker.push(job("final", None, false));
        let through = worker.last();
        assert_eq!(through, 3);
        // A newer partial of the same caption takes the place of the one waiting: number 2 is let go.
        worker.push(job("partial 2", Some("a"), false));
        assert!(!worker.drawn_through(through), "the first is still being drawn");
        release.send(()).unwrap();
        let order: Vec<&str> = (0..3).map(|_| drawn.recv_timeout(std::time::Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(order, ["first", "partial 2", "final"]);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !worker.drawn_through(worker.last()) {
            assert!(std::time::Instant::now() < deadline, "the queue never ran dry");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(worker.drawn_through(through));
    }
}
