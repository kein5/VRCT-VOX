//! The Chat reading (OCR) page of the settings: whether chat reading can run and what it does
//! now, the language it reads, the models it needs, and where and how often it reads.
//!
//! The rules are the shipping app's (`Ocr.tsx`, `OcrStatus.tsx`, `OcrModels.tsx`,
//! `OcrRegions.tsx`, `ocrReadiness.ts`):
//!
//! - The status says what chat reading does, or, while it is off, the first thing that keeps it
//!   from running. It is read when the page is shown, after a change that may change it, after
//!   "Check again", and when a model's download ends; what it reads now is read every second.
//!   Both are read only while the page is shown.
//! - The models it needs for the language are listed with their license and size. A model is
//!   downloaded only from its review, after the consent ([`ModelDownloads`]): showing the page
//!   starts nothing. The chatbox detector is optional, and its switch takes a press only once
//!   its model is on this PC.
//! - Where it reads is a part of the window, and a part of the headset's view where chat reading
//!   can read the headset. A slider that moves the left or top edge narrows the area first.
//! - Every change reaches a running chat reading without a restart.
//!
//! Sharing a window (Wayland) is not part of this screen: the app has no way to share one yet.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::ocr as text;
use astarot_i18n::keys::cpui::settings::ocr as own_text;
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::model_downloads::{ModelDownloads, RowAction};
use crate::setting_rows::{
    ChoiceRow, SliderRow, SliderSpec, Sliders, SwitchRow, TextRow, Texts, Writes, choice_row, land, said_under, slider_field, slider_row, switch_row, text_row,
};
use crate::settings_frame::{PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const STATUS: &str = "ocr.status";
    pub const SOURCE_LANGUAGE: &str = "ocr.source_language";
    pub const MODELS: &str = "ocr.models";
    pub const DETECTOR: &str = "ocr.detector";
    pub const REGION: &str = "ocr.region";
    pub const VR_REGION: &str = "ocr.vr_region";
    pub const CHATBOX_FILTER: &str = "ocr.chatbox_filter";
    pub const WINDOW_TITLE: &str = "ocr.window_title";
    pub const POLL_INTERVAL: &str = "ocr.poll_interval_ms";
    pub const MIN_CONFIDENCE: &str = "ocr.min_confidence";
    pub const MIN_TEXT_LENGTH: &str = "ocr.bubble_min_text_length";
}

/// How often what chat reading does is read while the page is shown.
pub const CAPTURE_EVERY: Duration = Duration::from_millis(1000);
/// The detector the app's own model is, as chat reading names the one it uses.
const OWN_DETECTOR: &str = "vrct-vox-chatbox";
/// The smallest side of a reading area, as a part of the whole.
const MIN_SIDE: f64 = 0.02;

/// A reading area: its left and top edge, its width and height, each a part of the whole.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Region {
    pub const WHOLE: Region = Region { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };

    /// The area a saved value names; the whole for one that cannot be read.
    pub fn of(value: &Value) -> Self {
        let part = |name: &str| value.get(name).and_then(Value::as_f64);
        match (part("x"), part("y"), part("width"), part("height")) {
            (Some(x), Some(y), Some(width), Some(height)) => Self { x, y, width, height },
            _ => Self::WHOLE,
        }
    }

    pub fn to_value(self) -> Value {
        json!({ "x": self.x, "y": self.y, "width": self.width, "height": self.height })
    }

    pub fn is_whole(self) -> bool {
        self == Self::WHOLE
    }
}

/// One of the four sliders of a reading area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Top,
    Width,
    Height,
}

impl Edge {
    const ALL: [Edge; 4] = [Edge::Left, Edge::Top, Edge::Width, Edge::Height];

    fn label(self) -> Key {
        match self {
            Self::Left => text::region::X,
            Self::Top => text::region::Y,
            Self::Width => text::region::WIDTH,
            Self::Height => text::region::HEIGHT,
        }
    }

    /// The slider's range in percent.
    fn min(self) -> i64 {
        match self {
            Self::Left | Self::Top => 0,
            Self::Width | Self::Height => 2,
        }
    }
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

/// The area after one slider moved to `percent` (`ocrReadiness.ts`): an edge that moves narrows
/// the area first, and the area stays inside the whole with each side at least 2 %.
pub fn region_with(region: Region, edge: Edge, percent: i64) -> Region {
    let value = percent as f64 / 100.0;
    let mut out = region;
    match edge {
        Edge::Left => {
            out.x = value.clamp(0.0, 1.0 - MIN_SIDE);
            out.width = out.width.min(1.0 - out.x).max(MIN_SIDE);
        }
        Edge::Top => {
            out.y = value.clamp(0.0, 1.0 - MIN_SIDE);
            out.height = out.height.min(1.0 - out.y).max(MIN_SIDE);
        }
        // A saved area may reach past 98 % by a rounding: the side keeps at least 2 % then.
        Edge::Width => out.width = value.clamp(MIN_SIDE, (1.0 - out.x).max(MIN_SIDE)),
        Edge::Height => out.height = value.clamp(MIN_SIDE, (1.0 - out.y).max(MIN_SIDE)),
    }
    // Rounded, each side keeps within the whole from its rounded start: a saved area whose sum
    // was 1 must not reach past it by a rounding of a side that did not move.
    let (x, y) = (round4(out.x), round4(out.y));
    let within = |start: f64, side: f64| {
        let side = round4(side);
        if start + side > 1.0 { ((1.0 - start) * 10_000.0).floor() / 10_000.0 } else { side }
    };
    Region { x, y, width: within(x, out.width), height: within(y, out.height) }
}

/// A slider's value of an area, in whole percent.
fn percent_of(region: Region, edge: Edge) -> i64 {
    let value = match edge {
        Edge::Left => region.x,
        Edge::Top => region.y,
        Edge::Width => region.width,
        Edge::Height => region.height,
    };
    (value * 100.0).round() as i64
}

fn texts_of(value: &Value, name: &str) -> Vec<String> {
    value.get(name).and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

/// What the status says: its tone and its words (`ocrReadiness.ts`).
pub fn status_words(readiness: Option<&Value>, capture: Option<&Value>) -> (ReadoutTone, String) {
    let Some(capture) = capture else {
        return (ReadoutTone::Info, text::capture_source::CHECKING.to_string());
    };
    let said = |name: &str| capture.get(name).and_then(Value::as_str).unwrap_or_default();
    let active = capture.get("active").and_then(Value::as_bool) == Some(true);
    if !active || said("state") == "stopped" {
        // Off: the first thing that keeps it from running.
        let (tone, status) = match readiness {
            None => (ReadoutTone::Warning, text::readiness::CHECKING.to_string()),
            Some(readiness) => {
                let flag = |name: &str| readiness.get(name).and_then(Value::as_bool) == Some(true);
                let check = readiness.get("capture").and_then(Value::as_str).unwrap_or_default();
                if !flag("engine") {
                    (ReadoutTone::Warning, text::readiness::ENGINE_UNAVAILABLE.to_string())
                } else if !flag("language_supported") {
                    (ReadoutTone::Warning, text::readiness::LANGUAGE_UNSUPPORTED.to_string())
                } else if !texts_of(readiness, "missing_models").is_empty() {
                    (ReadoutTone::Warning, text::readiness::MODELS_MISSING.to_string())
                } else if check == "capture_unavailable" {
                    // Not the shipping words: they lead to sharing a window, which this screen
                    // cannot do yet.
                    (ReadoutTone::Warning, own_text::CAPTURE_UNAVAILABLE.to_string())
                } else if check == "window_not_found" {
                    let title = readiness.get("window_title").and_then(Value::as_str).unwrap_or_default();
                    (ReadoutTone::Warning, tr!(text::readiness::WINDOW_NOT_FOUND, title = title).to_string())
                } else {
                    (ReadoutTone::Info, own_text::READY.to_string())
                }
            }
        };
        return (tone, tr!(text::capture_source::STOPPED, status = status).to_string());
    }
    let shared = said("source") == "window" && said("shared_window") == "active";
    let (tone, status) = match said("state") {
        "reading" => (ReadoutTone::Active, text::runtime::READING),
        "retrying" => {
            let words = match said("stage") {
                "capture" if said("shared_window") == "ended" => own_text::SHARED_WINDOW_ENDED,
                "capture" => text::runtime::FAILED_CAPTURE,
                "detector" => text::runtime::FAILED_DETECTOR,
                "recognition" => text::runtime::FAILED_RECOGNITION,
                _ => text::runtime::FAILED_TICK,
            };
            (ReadoutTone::Failed, words)
        }
        _ => (ReadoutTone::Warning, text::runtime::WAITING),
    };
    let status = status.to_string();
    let words = if said("source") == "vr" {
        tr!(text::capture_source::VR, status = status)
    } else if shared {
        tr!(text::capture_source::SHARED, status = status)
    } else {
        tr!(text::capture_source::WINDOW, status = status)
    };
    (tone, words.to_string())
}

/// What the chatbox detector does, as the key of its status line (`Ocr.tsx`).
pub fn detector_status(readiness: &Value, capture: Option<&Value>, preferred: bool) -> Key {
    let installed = readiness.get("detector_installed").and_then(Value::as_bool) == Some(true);
    let said = |name: &str| capture.and_then(|capture| capture.get(name)).and_then(Value::as_str).unwrap_or_default();
    let running = capture.and_then(|capture| capture.get("active")).and_then(Value::as_bool) == Some(true) && said("state") != "stopped";
    let in_use = said("detector") == OWN_DETECTOR
        || readiness.get("runtime").and_then(|runtime| runtime.get("detector")).and_then(Value::as_str) == Some(OWN_DETECTOR);
    if !installed {
        text::detector::STATUS_MISSING
    } else if !preferred {
        text::detector::STATUS_OFF
    } else if running && in_use && said("state") == "reading" {
        text::detector::STATUS_ON
    } else if running && in_use {
        text::detector::STATUS_PAUSED
    } else if running {
        text::detector::STATUS_RESTART
    } else {
        text::detector::STATUS_READY
    }
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct OcrPage {
    writes: Writes,
    texts: Texts,
    sliders: Sliders,
    readiness: Option<Value>,
    capture: Option<Value>,
    readiness_read: RequestSlot,
    capture_read: RequestSlot,
    capture_asked: Option<Instant>,
    /// Whether the page asked since it was shown.
    asked: bool,
    /// The readiness is to be read again once the read on its way has answered.
    again: bool,
    downloads: ModelDownloads,
    /// The models whose download ran in the last frame: one that ends asks the readiness again.
    running: BTreeSet<String>,
    was_ready: bool,
}

/// A language chat reading reads, in the language of the screen; a name this screen does not
/// know is shown as the core gave it. The saved value stays the core's name.
pub fn ocr_language_name(language: &str) -> String {
    use astarot_i18n::keys::cpui::settings::ocr_languages as names;
    match language {
        "Arabic" => names::ARABIC.to_string(),
        "Hindi" => names::HINDI.to_string(),
        "Korean" => names::KOREAN.to_string(),
        "Russian" => names::RUSSIAN.to_string(),
        "Thai" => names::THAI.to_string(),
        "Ukrainian" => names::UKRAINIAN.to_string(),
        other => other.to_owned(),
    }
}

impl OcrPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The readiness and what chat reading does, as read last.
    pub fn readiness(&self) -> Option<&Value> {
        self.readiness.as_ref()
    }

    pub fn capture(&self) -> Option<&Value> {
        self.capture.as_ref()
    }

    /// The models' downloads of the page.
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, readiness: Option<Value>, capture: Option<Value>) {
        self.readiness = readiness;
        self.capture = capture;
    }

    /// The models the language needs and the detector, as the readiness names them.
    fn model_ids(&self) -> Vec<String> {
        let Some(readiness) = &self.readiness else { return Vec::new() };
        let mut ids = texts_of(readiness, "required_models");
        ids.extend(readiness.get("detector_model").and_then(Value::as_str).map(str::to_owned));
        ids
    }

    fn ask_readiness(&mut self, link: &CoreLink) {
        if self.readiness_read.is_pending() {
            self.again = true;
        } else {
            self.readiness_read.send(link, &endpoint::get_data("ocr_readiness"), None);
        }
    }

    /// Once a frame while the page is shown: reads the readiness once and what chat reading does
    /// every second, takes the answers, and reads the readiness again after a change that may
    /// change it. Returns how long until the next look.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, ..Self::default() };
        }
        if !ready {
            return None;
        }
        self.writes.poll(link);
        if !self.asked {
            self.asked = true;
            self.ask_readiness(link);
            // Shown again: a model may have been downloaded from another page meanwhile.
            self.downloads.read_state_again();
        }
        if let Some(reply) = self.readiness_read.poll(link) {
            if let Ok(answer) = reply.outcome {
                self.readiness = Some(answer);
            }
            if std::mem::take(&mut self.again) {
                self.readiness_read.send(link, &endpoint::get_data("ocr_readiness"), None);
            }
        }
        if let Some(Ok(answer)) = self.capture_read.poll(link).map(|reply| reply.outcome) {
            self.capture = Some(answer);
        }
        // A change of what the readiness says reads it again.
        let mut changed = false;
        for row in [rows::SOURCE_LANGUAGE, rows::WINDOW_TITLE, rows::DETECTOR] {
            changed |= self.writes.take_ended(row);
        }
        // So does a download that ended: its model may be on this PC now.
        let wait = self.downloads.poll(link, now);
        let running: BTreeSet<String> = self.model_ids().into_iter().filter(|id| self.downloads.job(id).is_some_and(|job| job.is_active())).collect();
        changed |= self.running.iter().any(|id| !running.contains(id));
        self.running = running;
        if changed {
            self.ask_readiness(link);
        }
        let due = self.capture_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= CAPTURE_EVERY);
        if due && !self.capture_read.is_pending() {
            self.capture_asked = Some(now);
            self.capture_read.send(link, &endpoint::get_data("ocr_capture_status"), None);
        }
        let next = self.capture_asked.map_or(CAPTURE_EVERY, |asked| (asked + CAPTURE_EVERY).saturating_duration_since(now));
        // A read that is due while the one before still waits for its answer is not sent: the
        // next look is a whole period away, not at once and again (its answer redraws anyway).
        let next = if next.is_zero() && self.capture_read.is_pending() { CAPTURE_EVERY } else { next };
        Some(wait.map_or(next, |wait| wait.min(next)))
    }

    /// Whether a change of the page still waits for the core's answer: the app waits for it
    /// before the core stops.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// The page is no longer shown: a window name that was typed and not saved yet is saved now,
    /// and nothing more is read until it is shown again. Its host calls this for every frame
    /// that draws another page; it sends at most once.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        for (id, typed) in self.texts.take_left() {
            if id == rows::WINDOW_TITLE {
                self.save_window_title(&typed, config, link);
            }
        }
        // CT-43: a locally rejected name belongs only to the edit on this page.
        if self.texts.problem(rows::WINDOW_TITLE).is_some() {
            self.texts.forget(rows::WINDOW_TITLE);
        }
        self.sliders.clear();
        self.asked = false;
        self.capture_asked = None;
    }

    fn save_window_title(&mut self, typed: &str, config: &Config, link: Option<&CoreLink>) {
        let trimmed = typed.trim();
        if trimmed.is_empty() {
            self.texts.set_problem(rows::WINDOW_TITLE, Some(text::window_title::errors::EMPTY.to_string()));
            return;
        }
        if trimmed == config.read(keys::OCR_WINDOW_TITLE) {
            self.texts.sent(rows::WINDOW_TITLE);
            return;
        }
        if let Some(link) = link
            && self.writes.send(link, rows::WINDOW_TITLE, &endpoint::set_data("ocr_window_title"), Some(&json!(trimmed)))
        {
            self.texts.sent(rows::WINDOW_TITLE);
        }
    }

    /// Draws the page.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let mut pressed = RowAction::default();

        page.section(ui, sections::OCR_STATUS, |ui, page| {
            setting_group(ui, theme, &astarot_i18n::keys::cpui::OCR_GROUP.to_string(), |ui| {
                ui.text(tr!(own_text::SECTION_DESC)).text_size(theme.typography.description).text_color(theme.palette.description_text);
                self.show_status(ui, theme, page, link);
                self.show_language(ui, theme, page, config, ready, link);
            });
        });

        // The models the language needs: drawn while it is not known yet which, or while some are.
        let required = self.readiness.as_ref().map(|readiness| texts_of(readiness, "required_models"));
        if required.as_ref().is_none_or(|ids| !ids.is_empty()) {
            page.section(ui, sections::OCR_MODELS, |ui, page| {
                setting_group(ui, theme, &tr!(text::models::TITLE).to_string(), |ui| {
                    ui.text(tr!(text::models::DESC)).text_size(theme.typography.description).text_color(theme.palette.description_text);
                    match &required {
                        None => status_readout(ui, theme, ReadoutTone::Info, &text::readiness::CHECKING.to_string()),
                        Some(ids) => {
                            ui.text(tr!(text::models::REQUIRED)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                            if let Some(refusal) = self.downloads.refusal() {
                                status_readout(ui, theme, ReadoutTone::Failed, &refusal);
                            }
                            ModelDownloads::layout_switch(ui, theme, config, &mut |control| page.tab_stop(control));
                            pressed.merge(self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), Some(ids)));
                        }
                    }
                });
            });
        }

        let shown = page.advanced(ui, |ui, page| {
            page.section(ui, sections::OCR_DETECTION, |ui, page| {
                setting_group(ui, theme, &tr!(text::DETECTION).to_string(), |ui| {
                    if let Some(found) = self.show_detector(ui, theme, page, config, link) {
                        pressed.merge(found);
                    }
                    let vr = self.capture.as_ref().is_some_and(|capture| texts_of(capture, "available_sources").iter().any(|source| source == "vr"));
                    if vr {
                        ui.text(tr!(text::region::SOURCE_SWITCH)).text_size(theme.typography.description).text_color(theme.palette.description_text);
                    }
                    self.show_region(ui, theme, page, config, link, false);
                    if vr {
                        self.show_region(ui, theme, page, config, link, true);
                    }
                    switch_row(
                        ui,
                        theme,
                        page,
                        &mut self.writes,
                        link,
                        SwitchRow {
                            id: rows::CHATBOX_FILTER,
                            label: text::chatbox_filter::LABEL,
                            description: Some(text::chatbox_filter::DESC),
                            on: config.read(keys::OCR_CHATBOX_FILTER),
                            name: "ocr_chatbox_filter",
                            blocked: None,
                        },
                    );
                });
            });
            page.section(ui, sections::OCR_CAPTURE, |ui, page| {
                setting_group(ui, theme, &tr!(text::CAPTURE_TARGET).to_string(), |ui| {
                    let saved: String = config.read(keys::OCR_WINDOW_TITLE);
                    let pending = self.writes.is_pending(rows::WINDOW_TITLE);
                    let refusal = self.writes.refusal(rows::WINDOW_TITLE).map(str::to_owned);
                    let typed = text_row(
                        ui,
                        theme,
                        page,
                        &mut self.texts,
                        TextRow {
                            id: rows::WINDOW_TITLE,
                            label: text::window_title::LABEL,
                            description: Some(text::window_title::DESC),
                            saved: &saved,
                            width: 240.0,
                            disabled: !ready,
                            pending,
                            refusal: refusal.as_deref(),
                        },
                    );
                    if let Some(typed) = typed {
                        self.save_window_title(&typed, config, link);
                    }
                });
            });
            page.section(ui, sections::OCR_PERFORMANCE, |ui, page| {
                setting_group(ui, theme, &tr!(text::PERFORMANCE).to_string(), |ui| self.show_performance(ui, theme, page, config, link));
            });
        });
        // "More settings" is closed: a window name typed there and not saved yet is saved now,
        // as when the page is left (its field is no longer drawn to save it).
        if shown.is_none() {
            for (id, typed) in self.texts.take_left() {
                if id == rows::WINDOW_TITLE {
                    self.save_window_title(&typed, config, link);
                }
            }
        }

        self.downloads.after_rows(ui, theme, Some(config), link, urls, now, pressed);
    }

    /// What chat reading does, and "Check again".
    fn show_status(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>) {
        let (tone, words) = status_words(self.readiness.as_ref(), self.capture.as_ref());
        let ready = link.is_some_and(CoreLink::is_ready);
        let mut again = false;
        ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
            status_readout(ui, theme, tone, &words);
            let disabled = !ready || self.readiness_read.is_pending();
            let response = ui.button(tr!(text::models::REFRESH)).small().outline().disabled(disabled).response();
            land(ui, page, rows::STATUS, &response, disabled);
            again = response.clicked() && !disabled;
        });
        if again && let Some(link) = link {
            self.ask_readiness(link);
            ui.request_repaint();
        }
    }

    /// The language of the chat bubbles.
    fn show_language(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, ready: bool, link: Option<&CoreLink>) {
        let saved: String = config.read(keys::OCR_SOURCE_LANGUAGE);
        let name = |language: &str| if language == "auto" { text::source_language::AUTO.to_string() } else { ocr_language_name(language) };
        let mut options: Vec<(String, String)> = config.read(keys::SELECTABLE_OCR_SOURCE_LANGUAGE_LIST).iter().map(|language| (language.clone(), name(language))).collect();
        // A saved language that is not offered any more is still shown by its name.
        if !options.iter().any(|(id, _)| *id == saved) {
            options.insert(0, (saved.clone(), name(&saved)));
        }
        let refusal = self.writes.refusal(rows::SOURCE_LANGUAGE).map(str::to_owned);
        let chosen = choice_row(
            ui,
            theme,
            page,
            ChoiceRow {
                id: rows::SOURCE_LANGUAGE,
                label: text::source_language::LABEL,
                description: Some(text::source_language::DESC),
                value: &saved,
                options: &options,
                disabled: !ready || self.writes.is_pending(rows::SOURCE_LANGUAGE),
                refusal: refusal.as_deref(),
            },
        );
        if let (Some(language), Some(link)) = (chosen, link) {
            self.writes.send(link, rows::SOURCE_LANGUAGE, &endpoint::set_data("ocr_source_language"), Some(&json!(language)));
            ui.request_repaint();
        }
    }

    /// The chatbox detector: its switch, what it does, and its model. Answers what its model's
    /// row asked for.
    fn show_detector(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
    ) -> Option<RowAction> {
        let readiness = self.readiness.clone()?;
        let model = readiness.get("detector_model").and_then(Value::as_str).filter(|model| !model.is_empty())?.to_owned();
        let installed = readiness.get("detector_installed").and_then(Value::as_bool) == Some(true);
        let preferred: bool = config.read(keys::OCR_USE_CHATBOX_DETECTOR);
        // Until its model is on this PC the switch takes no press, and shows off.
        let status = detector_status(&readiness, self.capture.as_ref(), preferred).to_string();
        switch_row(
            ui,
            theme,
            page,
            &mut self.writes,
            link,
            SwitchRow {
                id: rows::DETECTOR,
                label: text::detector::LABEL,
                description: Some(text::detector::DESC),
                on: installed && preferred,
                name: "ocr_use_chatbox_detector",
                blocked: (!installed).then_some(""),
            },
        );
        let tone = if installed && preferred { ReadoutTone::Active } else { ReadoutTone::Info };
        status_readout(ui, theme, tone, &status);
        ui.text(tr!(text::detector::MODELS_TITLE)).font_weight(cpui::FontWeight::SEMIBOLD);
        ui.text(tr!(text::detector::OPTIONAL)).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        ModelDownloads::layout_switch(ui, theme, config, &mut |control| page.tab_stop(control));
        Some(self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), Some(&[model])))
    }

    /// A reading area: of the window, or of the headset's view.
    fn show_region(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, vr: bool) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let (row, name, label, description, reset) = if vr {
            (rows::VR_REGION, "ocr_vr_capture_region", text::region::VR_LABEL, text::region::VR_DESC, text::region::VR_RESET)
        } else {
            (rows::REGION, "ocr_capture_region", text::region::WINDOW_LABEL, text::region::DESC, text::region::RESET)
        };
        let saved = Region::of(&config.read(if vr { keys::OCR_VR_CAPTURE_REGION } else { keys::OCR_CAPTURE_REGION }));
        let pending = self.writes.is_pending(row);
        let label = label.to_string();
        let description = description.to_string();
        let mut changed = None;
        let mut put_back = false;
        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                for edge in Edge::ALL {
                    let edge_label = edge.label().to_string();
                    let slider_id: &'static str = match (vr, edge) {
                        (false, Edge::Left) => "ocr.region_x",
                        (false, Edge::Top) => "ocr.region_y",
                        (false, Edge::Width) => "ocr.region_width",
                        (false, Edge::Height) => "ocr.region_height",
                        (true, Edge::Left) => "ocr.vr_region_x",
                        (true, Edge::Top) => "ocr.vr_region_y",
                        (true, Edge::Width) => "ocr.vr_region_width",
                        (true, Edge::Height) => "ocr.vr_region_height",
                    };
                    let said_name = [label.as_str(), edge_label.as_str()].join(": ");
                    let said = |percent: i64| format!("{percent}%");
                    ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                        ui.text(&edge_label).text_size(theme.typography.description);
                        let spec = SliderSpec {
                            id: slider_id,
                            name: &said_name,
                            description: Some(&description),
                            value: percent_of(saved, edge),
                            min: edge.min(),
                            max: 100,
                            step: 1,
                            said: &said,
                            disabled: !ready || pending,
                        };
                        let slid = slider_field(ui, page, &mut self.sliders, spec);
                        focused |= slid.focused;
                        if let Some(percent) = slid.save {
                            changed = Some(region_with(saved, edge, percent));
                        }
                        ui.text(said(slid.shown)).text_color(theme.palette.secondary_text);
                    });
                }
                let off = !ready || pending || saved.is_whole();
                let response = ui.button(reset.to_string()).small().outline().disabled(off).aria_description(&description).response();
                land(ui, page, row, &response, off);
                focused |= response.focused();
                put_back = response.clicked() && !off;
                said_under(ui, theme, None, self.writes.refusal(row));
            });
            focused
        });
        let wanted = if put_back { Some(Region::WHOLE) } else { changed.filter(|region| *region != saved) };
        if let (Some(region), Some(link)) = (wanted, link) {
            self.writes.send(link, row, &endpoint::set_data(name), Some(&region.to_value()));
            ui.request_repaint();
        }
    }

    /// How often it reads, the confidence it keeps, and the shortest text it keeps.
    fn show_performance(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let interval: i64 = config.read(keys::OCR_POLL_INTERVAL_MS);
        let confidence: f64 = config.read(keys::OCR_MIN_CONFIDENCE);
        let length: i64 = config.read(keys::OCR_BUBBLE_MIN_TEXT_LENGTH);
        let milliseconds = |value: i64| format!("{value} ms");
        let hundredths = |value: i64| format!("{:.2}", value as f64 / 100.0);
        let count = |value: i64| value.to_string();
        let sliders: [(&'static str, Key, Key, i64, i64, i64, i64, &dyn Fn(i64) -> String); 3] = [
            (rows::POLL_INTERVAL, text::poll_interval_ms::LABEL, text::poll_interval_ms::DESC, interval, 100, 5000, 50, &milliseconds),
            (rows::MIN_CONFIDENCE, text::min_confidence::LABEL, text::min_confidence::DESC, (confidence * 100.0).round() as i64, 10, 99, 1, &hundredths),
            (rows::MIN_TEXT_LENGTH, text::bubble_min_text_length::LABEL, text::bubble_min_text_length::DESC, length, 1, 50, 1, &count),
        ];
        for (id, label, description, value, min, max, step, said) in sliders {
            let refusal = self.writes.refusal(id).map(str::to_owned);
            let saved = slider_row(
                ui,
                theme,
                page,
                &mut self.sliders,
                SliderRow { id, label, description: Some(description), value, min, max, step, said, disabled: !ready || self.writes.is_pending(id), refusal: refusal.as_deref() },
            );
            let (Some(saved), Some(link)) = (saved, link) else { continue };
            let (name, data) = match id {
                rows::POLL_INTERVAL => ("ocr_poll_interval_ms", json!(saved)),
                rows::MIN_CONFIDENCE => ("ocr_min_confidence", json!(saved as f64 / 100.0)),
                _ => ("ocr_bubble_min_text_length", json!(saved)),
            };
            self.writes.send(link, id, &endpoint::set_data(name), Some(&data));
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_that_moves_narrows_the_area_first_and_the_area_stays_whole() {
        let whole = Region::WHOLE;
        assert_eq!(region_with(whole, Edge::Left, 30), Region { x: 0.3, y: 0.0, width: 0.7, height: 1.0 });
        assert_eq!(region_with(whole, Edge::Top, 100), Region { x: 0.0, y: 0.98, width: 1.0, height: 0.02 }, "a side keeps 2 %");
        let narrow = Region { x: 0.2, y: 0.0, width: 0.5, height: 1.0 };
        assert_eq!(region_with(narrow, Edge::Width, 100), Region { x: 0.2, y: 0.0, width: 0.8, height: 1.0 }, "no wider than what is left");
        assert_eq!(region_with(narrow, Edge::Width, 1), Region { x: 0.2, y: 0.0, width: 0.02, height: 1.0 });
        assert_eq!(region_with(narrow, Edge::Left, 10), Region { x: 0.1, y: 0.0, width: 0.5, height: 1.0 }, "the width stays where it fits");
        assert_eq!(percent_of(Region { x: 0.333, y: 0.0, width: 0.5, height: 1.0 }, Edge::Left), 33);
        assert_eq!(Region::of(&json!({ "x": 0.1 })), Region::WHOLE, "an area that cannot be read is the whole");
        // The core keeps an area that reaches past 98 % by a rounding: its side stays 2 %.
        let past = Region { x: 0.980_000_5, y: 0.980_000_5, width: 0.02, height: 0.02 };
        assert_eq!(region_with(past, Edge::Width, 50).width, 0.02);
        assert_eq!(region_with(past, Edge::Height, 50).height, 0.02);
    }

    fn readiness(missing: &[&str], capture: &str) -> Value {
        json!({ "engine": true, "language_supported": true, "missing_models": missing, "capture": capture, "window_title": "VRChat" })
    }

    #[test]
    fn a_rounding_of_a_side_that_did_not_move_keeps_the_area_within_the_whole() {
        // A valid saved area whose sum is 1 at five places: rounding it must not pass 1.
        let saved = Region { x: 0.12345, y: 0.2, width: 0.87655, height: 0.5 };
        let out = region_with(saved, Edge::Top, 30);
        assert!(out.x + out.width <= 1.0 + 1e-9, "{out:?}");
        assert_eq!(out.y, 0.3);
        let out = region_with(Region { x: 0.2, y: 0.12345, width: 0.5, height: 0.87655 }, Edge::Left, 25);
        assert!(out.y + out.height <= 1.0 + 1e-9, "{out:?}");
    }

    #[test]
    fn the_status_names_the_first_thing_that_keeps_chat_reading_from_running() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(status_words(None, None).1, "Checking chat reading status…");
        let off = json!({ "active": false, "state": "stopped" });
        let (tone, words) = status_words(Some(&readiness(&["ppocrv6-small"], "ok")), Some(&off));
        assert_eq!(tone, ReadoutTone::Warning);
        assert!(words.contains("Download the recognition models below"), "{words}");
        let words = status_words(Some(&readiness(&[], "window_not_found")), Some(&off)).1;
        assert!(words.contains("The 'VRChat' window was not found."), "{words}");
        let (tone, words) = status_words(Some(&readiness(&[], "ok")), Some(&off));
        assert_eq!(tone, ReadoutTone::Info);
        assert!(words.starts_with("Chat reading is off. Ready."), "{words}");

        let reading = json!({ "active": true, "source": "window", "state": "reading" });
        assert_eq!(status_words(None, Some(&reading)), (ReadoutTone::Active, "Desktop window: Chat reading is running.".to_owned()));
        let failing = json!({ "active": true, "source": "vr", "state": "retrying", "stage": "detector" });
        let (tone, words) = status_words(None, Some(&failing));
        assert_eq!(tone, ReadoutTone::Failed);
        assert!(words.starts_with("SteamVR headset view (left eye): The chatbox detector failed."), "{words}");
    }

    #[test]
    fn the_detector_says_whether_it_is_used() {
        let installed = json!({ "detector_installed": true, "detector_model": "chatbox" });
        let reading = json!({ "active": true, "state": "reading", "detector": OWN_DETECTOR });
        assert_eq!(detector_status(&json!({ "detector_installed": false }), None, true), text::detector::STATUS_MISSING);
        assert_eq!(detector_status(&installed, None, false), text::detector::STATUS_OFF);
        assert_eq!(detector_status(&installed, None, true), text::detector::STATUS_READY);
        assert_eq!(detector_status(&installed, Some(&reading), true), text::detector::STATUS_ON);
        let waiting = json!({ "active": true, "state": "waiting", "detector": OWN_DETECTOR });
        assert_eq!(detector_status(&installed, Some(&waiting), true), text::detector::STATUS_PAUSED);
        let without = json!({ "active": true, "state": "reading", "detector": null });
        assert_eq!(detector_status(&installed, Some(&without), true), text::detector::STATUS_RESTART);
    }
}
