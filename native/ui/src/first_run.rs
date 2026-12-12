//! The first-run setup: where and what the app is used for, and what each feature still needs.
//!
//! The rules are the shipping app's (`FirstRunSetupController.tsx`, `FirstRunUsesStep.tsx`,
//! `src-ui/logics/setup/`), as far as this screen goes:
//!
//! - It opens by itself once, on a new install: while `FIRST_RUN_SETUP_AUTO_OPEN` is on, once
//!   the core is ready and the usage data notice is answered or put away. Opening it turns that
//!   setting off (`/set/disable/first_run_setup_auto_open`). The core turns it off for settings
//!   saved before it existed, so an update never opens it.
//! - The first step saves each choice as it is made: the language of the screen, where the app
//!   is used and what for. It turns nothing on, opens no microphone and downloads nothing. One
//!   checkbox, unticked, offers the display settings the choices suggest (captions on the
//!   desktop or in VR, larger text); "Next" applies them only when it is ticked.
//! - The second step says what was found (the microphone, the virtual microphone, speech
//!   recognition) and, for each feature the uses need, leads to its page. This screen downloads
//!   nothing here: the pages show each model's license, size and hardware warning, and download
//!   only after the consent there. Going to a page closes the setup.
//! - "Later" and Escape close it and write nothing. "Done" ends the suggestion
//!   (`/set/disable/first_run_setup`); nothing is turned on.
//! - It opens again from the Speech recognition page while speech recognition is not set up,
//!   and from there only by a press.

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::page_link;
use astarot_i18n::keys::cpui::first_run as own_text;
use astarot_i18n::keys::first_run_setup as text;
use astarot_i18n::tr;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, dialog, focus_when_shown, status_readout};
use serde_json::{Value, json};

use crate::appearance_page::LANGUAGES;
use crate::tab_stops::TabStops;
use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::settings_frame::usage::{Environment, Purpose, picked_purposes, toggle_purpose};
use crate::settings_frame::PageId;

const SETUP_DIALOG: &str = "first-run-setup";
/// What "larger text" sets, at least: the desktop captions' size and opacity, the window's size.
pub const LARGER_TEXT_FONT_SIZE: u64 = 36;
pub const LARGER_TEXT_OPACITY: f64 = 0.8;
pub const LARGER_TEXT_UI_SCALING: i64 = 120;

/// The step the setup shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    /// The language and the uses.
    #[default]
    Uses,
    /// What was found, and where each feature is prepared.
    Prepare,
}

/// Where speech recognition stands, from the saved settings (`recognitionState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recognition {
    /// The settings are not known yet.
    Unknown,
    /// A cloud engine is chosen.
    Cloud,
    /// speech.cpp, on a server of the user's own.
    OwnServer,
    /// speech.cpp on the bundled server, with a model and a voice activity model.
    Ready,
    /// Nothing usable yet: no engine, or the bundled server without its models. Which is
    /// missing: the model, or only the voice activity model.
    NeedsSetup { model: bool, vad: bool },
}

fn blank(value: &Value) -> bool {
    value.as_str().is_none_or(|text| text.trim().is_empty())
}

/// Where speech recognition stands, as the shipping app reads it: the engine
/// (`SELECTED_TRANSCRIPTION_ENGINE`), the realtime server (`REALTIME_ASR_SETTINGS.server`) and
/// the paths of the bundled server (`SPEECH_SERVER_SETTINGS.profiles.asr`).
pub fn recognition_of(config: &Config) -> Recognition {
    let engine: Option<String> = config.read(keys::SELECTED_TRANSCRIPTION_ENGINE);
    let Some(engine) = engine.filter(|engine| !engine.is_empty()) else {
        let paths = &config.read_json(keys::SPEECH_SERVER_SETTINGS)["profiles"]["asr"];
        return Recognition::NeedsSetup { model: blank(&paths["model"]), vad: blank(&paths["vad_model"]) };
    };
    if engine != "SpeechCpp" {
        return Recognition::Cloud;
    }
    let realtime = config.read_json(keys::REALTIME_ASR_SETTINGS);
    let paths = &config.read_json(keys::SPEECH_SERVER_SETTINGS)["profiles"]["asr"];
    match realtime.get("server").and_then(Value::as_str) {
        None => Recognition::Unknown,
        Some("external") => Recognition::OwnServer,
        Some(server) => {
            let (model, vad) = (blank(&paths["model"]), blank(&paths["vad_model"]));
            if server == "bundled" && !model && !vad { Recognition::Ready } else { Recognition::NeedsSetup { model, vad } }
        }
    }
}

/// What the uses ask the second step to look at (`setupFocus`). Everything, or uses not known
/// yet, looks at everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Focus {
    pub recognition: bool,
    pub translation: bool,
    pub speech: bool,
    pub rvc: bool,
    pub ocr: bool,
    pub mic: bool,
    pub virtual_mic: bool,
}

pub fn focus_of(picked: Option<&[Purpose]>) -> Focus {
    let Some(picked) = picked.filter(|picked| !picked.contains(&Purpose::All)) else {
        return Focus { recognition: true, translation: true, speech: true, rvc: true, ocr: true, mic: true, virtual_mic: true };
    };
    let has = |purpose: Purpose| picked.contains(&purpose);
    // The main switches of each use (`usagePresets.ts`): translation sends, hears and
    // translates; nonverbal speaks by text, hears and reads; the voice changer changes the
    // voice; accessibility hears and reads.
    let send = has(Purpose::Translation);
    let receive = has(Purpose::Translation) || has(Purpose::Nonverbal) || has(Purpose::Accessibility);
    let speech = has(Purpose::Nonverbal);
    let rvc = has(Purpose::VoiceChanger);
    Focus {
        recognition: send || receive,
        translation: has(Purpose::Translation),
        speech,
        rvc,
        ocr: has(Purpose::Nonverbal) || has(Purpose::Accessibility),
        mic: send || rvc,
        virtual_mic: speech || rvc,
    }
}

/// A display setting the first step may offer (`displayDefaults`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayDefault {
    DesktopCaptions,
    VrCaptions,
    LargerText,
}

/// The display settings offered for the place and the uses chosen: only those that would change
/// something. `desktop_captions` is whether the desktop captions are on now, where this PC can
/// show them; `None` where it cannot, and then they are not offered.
pub fn display_defaults(config: &Config, desktop_captions: Option<bool>) -> Vec<DisplayDefault> {
    let environment = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT));
    let picked = picked_purposes(&config.read(keys::USAGE_PRESETS));
    let desktop = environment != Environment::Vr;
    let vr = environment != Environment::Desktop;
    let mut offered = Vec::new();
    if desktop && desktop_captions == Some(false) {
        offered.push(DisplayDefault::DesktopCaptions);
    }
    let vr_captions: bool = config.read(keys::OVERLAY_SMALL_LOG);
    if vr && !vr_captions {
        offered.push(DisplayDefault::VrCaptions);
    }
    if picked.as_deref().is_some_and(|picked| picked.contains(&Purpose::Accessibility)) {
        let scaling: i64 = config.read(keys::UI_SCALING);
        let look = config.read_json(keys::OVERLAY_DESKTOP_SETTINGS);
        let size = look.get("font_size").and_then(Value::as_u64);
        let opacity = look.get("opacity").and_then(Value::as_f64);
        let smaller = scaling < LARGER_TEXT_UI_SCALING
            || (desktop && (size.is_some_and(|size| size < LARGER_TEXT_FONT_SIZE) || opacity.is_some_and(|opacity| opacity < LARGER_TEXT_OPACITY)));
        if smaller {
            offered.push(DisplayDefault::LargerText);
        }
    }
    offered
}

/// The desktop captions' look with "larger text": the size and the opacity at least those of
/// [`LARGER_TEXT_FONT_SIZE`] and [`LARGER_TEXT_OPACITY`], the rest as saved.
pub fn larger_desktop_look(saved: &Value) -> Value {
    let mut look = if saved.is_object() { saved.clone() } else { json!({}) };
    let size = look.get("font_size").and_then(Value::as_u64).unwrap_or(0).max(LARGER_TEXT_FONT_SIZE);
    let opacity = look.get("opacity").and_then(Value::as_f64).unwrap_or(0.0).max(LARGER_TEXT_OPACITY);
    look["font_size"] = json!(size);
    look["opacity"] = json!(opacity);
    look
}

/// The change the larger look sends: its size and opacity alone. The other parts go as null,
/// which the core keeps as they are when it applies it, so that a change of the captions page
/// answered meanwhile is not written back ([`crate::desktop_captions::change_of`]).
pub fn larger_desktop_change(saved: &Value) -> Value {
    let look = larger_desktop_look(saved);
    let mut change = crate::desktop_captions::change_of("font_size", look["font_size"].clone());
    change["opacity"] = look["opacity"].clone();
    change
}

/// What the found rows of the second step are told by the host, which holds what they come from.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The microphone the settings name; none when there is none.
    pub mic: Option<String>,
    /// Whether a virtual cable was found, where the virtual microphone can be looked for and its
    /// list was read.
    pub virtual_mic: Option<bool>,
    /// Whether the desktop captions are on, where this PC can show them.
    pub desktop_captions: Option<bool>,
}

/// What the host is to do after a frame of the setup.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Open this page: the setup was closed for it.
    pub open_page: Option<PageId>,
    /// Open the virtual microphone's guide: the setup was closed for it.
    pub open_virtual_mic_guide: bool,
    /// The display settings to turn on, from "Next" with the checkbox ticked.
    pub display: Vec<DisplayDefault>,
}

/// The first-run setup over a [`CoreLink`].
#[derive(Default)]
pub struct FirstRun {
    /// `FIRST_RUN_SETUP_PENDING`: the setup is still suggested. None until the core answered.
    pending: Option<bool>,
    /// `FIRST_RUN_SETUP_AUTO_OPEN`: it still opens by itself once. None until the core answered.
    auto_open: Option<bool>,
    read_pending: RequestSlot,
    read_auto_open: RequestSlot,
    asked: bool,
    /// The write that ends the suggestion, or the one that stops it opening by itself.
    end: RequestSlot,
    stop_auto_open: RequestSlot,
    language: RequestSlot,
    /// The display settings "Next" turns on in the core: the captions in VR, the desktop
    /// captions' look.
    vr_captions: RequestSlot,
    desktop_look: RequestSlot,
    opened: bool,
    /// Whether the dialog was drawn open: one that is closed after that was closed by the user.
    shown: bool,
    step: Step,
    display_ticked: bool,
    was_ready: bool,
    /// The dialog's controls in Tab order, so that Tab reaches those scrolled out of view in a
    /// low window too; made a closed round once it is first drawn.
    stops: TabStops,
    stops_closed: bool,
}

impl FirstRun {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.opened
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// Whether the setup is still suggested: the line that opens it is the primary one then.
    pub fn is_suggested(&self) -> bool {
        self.pending == Some(true)
    }

    /// Opens the setup at its first step, as a press does.
    pub fn open(&mut self) {
        self.opened = true;
        self.shown = false;
        self.step = Step::Uses;
        self.display_ticked = false;
    }

    /// Closes the setup without writing anything ("Later", Escape, going to a page).
    pub fn close(&mut self) {
        self.opened = false;
        self.shown = false;
    }

    /// Takes the core's flags as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, pending: bool, auto_open: bool) {
        self.pending = Some(pending);
        self.auto_open = Some(auto_open);
        self.asked = true;
    }

    /// Once a frame: reads the two flags once the core is ready, and opens the setup by itself
    /// when it still does that and the usage data notice is settled (`notice_settled`).
    pub fn poll(&mut self, link: &CoreLink, notice_settled: bool) {
        let ready = link.is_ready();
        if ready != self.was_ready {
            // Asked again of a core that came anew; what is open stays open.
            *self = Self { was_ready: ready, opened: self.opened, shown: self.shown, step: self.step, display_ticked: self.display_ticked, ..Self::default() };
        }
        if !ready {
            return;
        }
        if let Some(reply) = self.read_pending.poll(link)
            && let Ok(value) = reply.outcome
        {
            self.pending = value.as_bool().or(self.pending);
        }
        if let Some(reply) = self.read_auto_open.poll(link)
            && let Ok(value) = reply.outcome
        {
            // A write that turned it off already stands over what was read before it.
            self.auto_open = if self.auto_open == Some(false) { Some(false) } else { value.as_bool().or(self.auto_open) };
        }
        if let Some(reply) = self.end.poll(link)
            && let Ok(value) = reply.outcome
        {
            self.pending = value.as_bool().or(self.pending);
        }
        let _ = self.stop_auto_open.poll(link);
        let _ = self.language.poll(link);
        let _ = self.vr_captions.poll(link);
        let _ = self.desktop_look.poll(link);
        if !self.asked {
            self.asked = true;
            self.read_pending.send(link, &endpoint::get_data("first_run_setup"), None);
            self.read_auto_open.send(link, &endpoint::get_data("first_run_setup_auto_open"), None);
        }
        if self.auto_open == Some(true) && notice_settled && !self.opened && !self.read_auto_open.is_pending() {
            self.auto_open = Some(false);
            self.stop_auto_open.send(link, &endpoint::set_enabled("first_run_setup_auto_open", false), None);
            self.open();
        }
        // Opened by hand before it opened by itself: that was its first showing, and it does
        // not open by itself after "Later" either. Also while its flag is still being read.
        if self.opened && self.auto_open != Some(false) && !self.stop_auto_open.is_pending() {
            self.auto_open = Some(false);
            self.stop_auto_open.send(link, &endpoint::set_enabled("first_run_setup_auto_open", false), None);
        }
    }

    /// Draws the setup while it is open. `config` is read for the uses and written as they are
    /// chosen, as the uses at the top of the settings are.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, link: Option<&CoreLink>, found: &Found) -> Outcome {
        let mut outcome = Outcome::default();
        let open = ui.is_dialog_open(SETUP_DIALOG);
        if !self.opened {
            if open {
                ui.close_dialog(SETUP_DIALOG);
            }
            return outcome;
        }
        if !open {
            if self.shown {
                // Closed by Escape or a press outside: as "Later".
                self.close();
                return outcome;
            }
            self.shown = true;
            ui.open_dialog(SETUP_DIALOG);
        }
        let title = tr!(text::TITLE).to_string();
        let mut close = false;
        if !self.stops_closed {
            self.stops = TabStops::new().closed();
            self.stops_closed = true;
        }
        self.stops.begin();
        dialog(ui, theme, SETUP_DIALOG, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| match self.step {
                Step::Uses => self.show_uses(ui, theme, config, link, found, &mut outcome, &mut close),
                Step::Prepare => self.show_prepare(ui, theme, config, link, found, &mut outcome, &mut close),
            });
        });
        // Tab goes round every control of the step, also the ones scrolled out of view.
        self.stops.end_dialog(ui);
        if close || outcome.open_page.is_some() || outcome.open_virtual_mic_guide {
            self.close();
            ui.close_dialog(SETUP_DIALOG);
        }
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    fn show_uses(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, link: Option<&CoreLink>, found: &Found, outcome: &mut Outcome, close: &mut bool) {
        let small = theme.typography.description;
        let quiet = theme.palette.description_text;
        ui.text(tr!(text::uses::HEADING)).text_size(theme.typography.subheading);
        ui.text(tr!(text::uses::LEAD)).text_size(small);

        // The language of the screen, in each language's own name: the label is in both on
        // purpose, so that it is found whichever language the screen is in.
        let ready = link.is_some_and(CoreLink::is_ready);
        let saved: String = config.read(keys::UI_LANGUAGE);
        let mut language = saved.clone();
        // i18n-exempt: the label stands in both languages, as in the shipping app
        ui.text("UI Language / 言語").text_size(small).text_color(quiet);
        ui.row().gap(theme.spacing.medium).children(|ui| {
            for (id, name) in LANGUAGES {
                let words = (*name).to_owned();
                let off = !ready || self.language.is_pending();
                let choice = ui.radio(&mut language, (*id).to_owned(), &words).disabled(off).response();
                if !off {
                    self.stops.add(&choice);
                }
            }
        });
        if language != saved
            && let Some(link) = link
        {
            self.language.send(link, &endpoint::set_data("ui_language"), Some(&json!(language)));
        }

        // Where the app is used.
        let saved = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT));
        let mut environment = saved;
        ui.text(tr!(text::uses::ENVIRONMENT)).text_size(small).text_color(quiet);
        ui.column().gap(theme.spacing.xsmall).children(|ui| {
            for choice in Environment::ALL {
                let words = choice.label().to_string();
                let response = ui.radio(&mut environment, choice, &words).tooltip(choice.description()).response();
                self.stops.add(&response);
            }
        });
        if environment != saved {
            let _ = config.write(keys::USAGE_ENVIRONMENT, environment.id().to_owned());
            ui.request_repaint();
        }

        // What it is used for: the specific uses, and "everything" apart from them.
        let picked = picked_purposes(&config.read(keys::USAGE_PRESETS));
        let everything = picked.as_deref().is_none_or(|picked| picked.contains(&Purpose::All));
        let mut toggled: Option<Purpose> = None;
        ui.text(tr!(text::uses::PURPOSES)).text_size(small).text_color(quiet);
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            for purpose in Purpose::ALL.into_iter().filter(|purpose| *purpose != Purpose::All) {
                let mut checked = !everything && picked.as_deref().is_some_and(|picked| picked.contains(&purpose));
                // The last use picked stays: something is always picked.
                let last = checked && picked.as_deref().is_some_and(|picked| picked.len() == 1);
                let words = format!("{} — {}", purpose.label(), purpose.description());
                let response = wrapped_checkbox(ui, theme, &mut checked, &words, last);
                if !last {
                    self.stops.add(&response);
                }
                if response.changed() {
                    toggled = Some(purpose);
                }
            }
            let mut all = everything;
            let all_words = tr!(text::uses::EVERYTHING).to_string();
            let response = wrapped_checkbox(ui, theme, &mut all, &all_words, false);
            self.stops.add(&response);
            if response.changed() {
                toggled = Some(Purpose::All);
            }
        });
        if let Some(purpose) = toggled {
            let current = if everything { None } else { picked.as_deref() };
            // Unticking "everything" goes back to translation alone, as a new install has it.
            let next: Vec<Purpose> = match (purpose, everything) {
                (Purpose::All, true) => vec![Purpose::Translation],
                _ => toggle_purpose(current.or(Some(&[])), purpose),
            };
            let ids: Vec<String> = next.into_iter().map(|purpose| purpose.id().to_owned()).collect();
            let _ = config.write(keys::USAGE_PRESETS, ids);
            ui.request_repaint();
        }

        // The display settings the choices suggest, behind one checkbox that starts unticked.
        let offers = display_defaults(config, found.desktop_captions);
        if offers.is_empty() {
            self.display_ticked = false;
        } else {
            let separator = tr!(text::uses::LIST_SEPARATOR).to_string();
            let items: Vec<String> = offers
                .iter()
                .map(|offer| match offer {
                    DisplayDefault::DesktopCaptions => tr!(text::uses::display_default::DESKTOP_CAPTIONS).to_string(),
                    DisplayDefault::VrCaptions => tr!(text::uses::display_default::VR_CAPTIONS).to_string(),
                    DisplayDefault::LargerText => tr!(text::uses::display_default::LARGER_TEXT).to_string(),
                })
                .collect();
            let words = tr!(text::uses::DISPLAY_DEFAULTS, items = items.join(&separator)).to_string();
            let response = wrapped_checkbox(ui, theme, &mut self.display_ticked, &words, false);
            self.stops.add(&response);
        }

        ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
            let later = ui.button(tr!(text::LATER)).outline().response();
            self.stops.add(&later);
            if later.clicked() {
                *close = true;
            }
            let next = ui.button(tr!(text::uses::NEXT)).primary().response();
            self.stops.add(&next);
            focus_when_shown(ui, &next);
            if next.clicked() {
                if self.display_ticked {
                    self.turn_on(config, link, &offers);
                    outcome.display = offers.clone();
                }
                self.step = Step::Prepare;
            }
        });
    }

    /// Turns on in the core what the ticked checkbox offered: the captions in VR, and the
    /// desktop captions' larger look where the app is used on the desktop. The host turns on the
    /// desktop captions and the window's size ([`Outcome::display`]).
    fn turn_on(&mut self, config: &Config, link: Option<&CoreLink>, offers: &[DisplayDefault]) {
        let Some(link) = link.filter(|link| link.is_ready()) else { return };
        if offers.contains(&DisplayDefault::VrCaptions) {
            self.vr_captions.send(link, &endpoint::set_enabled("overlay_small_log", true), None);
        }
        let desktop = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT)) != Environment::Vr;
        if offers.contains(&DisplayDefault::LargerText) && desktop {
            let change = larger_desktop_change(&config.read_json(keys::OVERLAY_DESKTOP_SETTINGS));
            self.desktop_look.send(link, &endpoint::set_data("overlay_desktop_settings"), Some(&change));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_prepare(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, link: Option<&CoreLink>, found: &Found, outcome: &mut Outcome, close: &mut bool) {
        let small = theme.typography.description;
        let picked = picked_purposes(&config.read(keys::USAGE_PRESETS));
        let focus = focus_of(picked.as_deref());
        let recognition = recognition_of(config);

        let mut first_focus: Option<cpui::Response> = None;

        // What was found: read only.
        ui.text(tr!(text::found::HEADING)).text_size(theme.typography.subheading);
        if focus.mic {
            let (tone, words) = match &found.mic {
                Some(name) => (ReadoutTone::Active, name.clone()),
                None => (ReadoutTone::Failed, tr!(text::found::MIC_MISSING).to_string()),
            };
            status_readout(ui, theme, tone, &format!("{}: {words}", tr!(text::found::MIC)));
        }
        if focus.virtual_mic
            && let Some(cable) = found.virtual_mic
        {
            let (tone, words) = if cable {
                (ReadoutTone::Active, tr!(text::found::VIRTUAL_MIC_FOUND).to_string())
            } else {
                (ReadoutTone::Failed, tr!(text::found::VIRTUAL_MIC_MISSING).to_string())
            };
            status_readout(ui, theme, tone, &format!("{}: {words}", tr!(text::found::VIRTUAL_MIC)));
            if !cable {
                let guide = ui.button(tr!(text::found::VIRTUAL_MIC_OPEN)).outline().response();
                self.stops.add(&guide);
                first_focus.get_or_insert(guide);
                if guide.clicked() {
                    outcome.open_virtual_mic_guide = true;
                }
            }
        }
        if focus.recognition {
            let (tone, words) = match recognition {
                Recognition::Unknown => (ReadoutTone::Info, tr!(text::found::RECOGNITION_UNKNOWN).to_string()),
                Recognition::Cloud => (ReadoutTone::Info, tr!(text::found::RECOGNITION_CLOUD).to_string()),
                Recognition::OwnServer => (ReadoutTone::Info, tr!(text::found::RECOGNITION_OWN_SERVER).to_string()),
                Recognition::Ready => (ReadoutTone::Active, tr!(text::found::RECOGNITION_READY).to_string()),
                Recognition::NeedsSetup { model: true, .. } => (ReadoutTone::Failed, tr!(text::found::RECOGNITION_NEEDS_SETUP).to_string()),
                Recognition::NeedsSetup { vad: true, .. } => (ReadoutTone::Failed, tr!(text::found::RECOGNITION_MISSING_VAD).to_string()),
                Recognition::NeedsSetup { .. } => (ReadoutTone::Failed, tr!(text::found::RECOGNITION_NEEDS_SETUP).to_string()),
            };
            status_readout(ui, theme, tone, &format!("{}: {words}", tr!(text::found::RECOGNITION)));
        }

        // Where each feature the uses need is prepared: its page, which asks for the consent.
        ui.text(tr!(own_text::PREPARE_HEADING)).text_size(theme.typography.subheading);
        ui.text(tr!(own_text::PREPARE_LEAD)).text_size(small);
        let stops = &mut self.stops;
        let mut lead_to = |ui: &mut Ui<'_>, heading: String, what: Option<String>, page: PageId, action: Option<String>| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                ui.text(heading).font_weight(cpui::FontWeight::SEMIBOLD);
                if let Some(what) = what {
                    ui.text(what).text_size(small);
                }
                let name = page.label().to_string();
                let words = match action {
                    Some(action) => tr!(page_link::DO, action = action, page = name).to_string(),
                    None => tr!(page_link::OPEN, page = name).to_string(),
                };
                let button = ui.button(&words).outline().response();
                stops.add(&button);
                first_focus.get_or_insert(button);
                if button.clicked() {
                    outcome.open_page = Some(page);
                }
            });
        };
        if focus.recognition && !matches!(recognition, Recognition::Cloud | Recognition::OwnServer) {
            let what = (recognition == Recognition::Ready).then(|| tr!(text::recognition::FINISHED).to_string());
            lead_to(ui, tr!(text::recognition::HEADING).to_string(), what, PageId::Transcription, None);
        }
        if focus.translation {
            lead_to(ui, tr!(text::translation::HEADING).to_string(), None, PageId::Translation, None);
        }
        if focus.rvc {
            lead_to(ui, tr!(text::rvc::HEADING).to_string(), Some(tr!(own_text::RVC_SETUP).to_string()), PageId::Rvc, Some(tr!(text::rvc::ACTION).to_string()));
        }
        if focus.ocr {
            lead_to(ui, tr!(text::ocr::HEADING).to_string(), Some(tr!(text::ocr::WHAT).to_string()), PageId::Ocr, Some(tr!(text::ocr::ACTION).to_string()));
        }
        if focus.speech {
            lead_to(ui, tr!(text::speech::HEADING).to_string(), None, PageId::Tts, None);
        }

        ui.text(tr!(own_text::DONE_HINT)).text_size(small).text_color(theme.palette.description_text);
        ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
            let later = ui.button(tr!(text::LATER)).outline().response();
            self.stops.add(&later);
            first_focus.get_or_insert(later);
            if later.clicked() {
                *close = true;
            }
            let done = ui.button(tr!(text::DONE)).primary().response();
            self.stops.add(&done);
            if done.clicked() {
                // Ends the suggestion; nothing is turned on.
                if let Some(link) = link.filter(|link| link.is_ready()) {
                    self.end.send(link, &endpoint::set_enabled("first_run_setup", false), None);
                }
                *close = true;
            }
        });
        // Focus the first control near the top of the step rather than Done at the foot, so
        // CPUI does not scroll "What was found" out of view when the step opens.
        if let Some(first) = first_focus {
            focus_when_shown(ui, &first);
        }
    }
}

/// A checkbox whose label wraps inside its container instead of overflowing the dialog's edge.
/// Clicking anywhere on the label toggles the checkbox and moves keyboard focus to it.
fn wrapped_checkbox(ui: &mut Ui<'_>, theme: &SegalTheme, checked: &mut bool, words: &str, disabled: bool) -> cpui::Response {
    let (mut response, target) = ui
        .row()
        .w_fill()
        .gap(theme.spacing.small)
        .items_start()
        .disabled(disabled)
        .children_with_response(|ui| {
            let response = ui.checkbox(checked, "").aria_label(words).disabled(disabled).response();
            let color = if disabled { theme.palette.description_text } else { theme.palette.text };
            ui.text(words).w_fill().text_color(color);
            response
        });
    let let_go = target.released() || response.released();
    let across = let_go && !response.clicked() && (target.hovered() || response.hovered());
    if (target.clicked() || across) && !disabled {
        *checked = !*checked;
        response.mark_changed();
        ui.focus(&response);
        ui.request_repaint();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uses_say_what_the_second_step_looks_at() {
        let everything = focus_of(None);
        assert!(everything.recognition && everything.translation && everything.speech && everything.rvc && everything.ocr && everything.mic && everything.virtual_mic);
        assert_eq!(focus_of(Some(&[Purpose::All])), everything);

        let translation = focus_of(Some(&[Purpose::Translation]));
        assert!(translation.recognition && translation.translation && translation.mic);
        assert!(!translation.speech && !translation.rvc && !translation.ocr && !translation.virtual_mic);

        let nonverbal = focus_of(Some(&[Purpose::Nonverbal]));
        assert!(nonverbal.recognition && nonverbal.speech && nonverbal.ocr && nonverbal.virtual_mic);
        assert!(!nonverbal.mic && !nonverbal.translation && !nonverbal.rvc);

        let voice = focus_of(Some(&[Purpose::VoiceChanger]));
        assert!(voice.rvc && voice.mic && voice.virtual_mic);
        assert!(!voice.recognition && !voice.translation && !voice.speech && !voice.ocr);

        let access = focus_of(Some(&[Purpose::Accessibility]));
        assert!(access.recognition && access.ocr);
        assert!(!access.mic && !access.speech && !access.translation && !access.rvc && !access.virtual_mic);
    }

    #[test]
    fn larger_text_raises_only_what_is_smaller() {
        let look = larger_desktop_look(&json!({ "font_size": 24, "opacity": 0.9, "position": "top" }));
        assert_eq!(look, json!({ "font_size": 36, "opacity": 0.9, "position": "top" }));
        let look = larger_desktop_look(&json!({ "font_size": 48, "opacity": 0.5 }));
        assert_eq!(look, json!({ "font_size": 48, "opacity": 0.8 }));
        // What is sent: the two parts it raises, and nothing of the place or the time.
        let change = larger_desktop_change(&json!({ "font_size": 24, "opacity": 0.9, "position": "top", "display_duration": 6 }));
        assert_eq!(change, json!({ "font_size": 36, "opacity": 0.9, "position": null, "display_duration": null }));
    }
}
