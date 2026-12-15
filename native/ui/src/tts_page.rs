//! The Text to speech (TTS) page of the settings: what is read aloud and where it plays, the
//! engine that reads Japanese and the servers of speech.cpp, the engines one installs, the models
//! that read on this PC, the way to the voice route, and under "More settings" the monitor and the
//! microphone's speech.
//!
//! The rules are the shipping app's (`VoiceSettings.tsx`, `TtsEngine.tsx`, `SpeechServers.tsx`),
//! as far as this screen goes:
//!
//! - Every value is a field of one object, `VOICE_SETTINGS`. A change sends only the fields it
//!   changes, each a string, and the core answers with the whole object it saved. One change is
//!   on its way at a time; the rows take no other change meanwhile. A refusal is said under the
//!   form, in the words of its code.
//! - A choice is saved when it is made, a text on Enter and when the keyboard leaves its field,
//!   and the monitor's volume when its slider is let go. Escape puts the saved text back.
//! - Choosing another engine forgets the voice chosen for the engine before. Turning the
//!   conversion on also stops mixing the direct input with speech, in the same change.
//! - An installed engine is checked, and its voices listed, only when the user asks: with
//!   "Check again", or by choosing the engine. Opening the page reaches no engine.
//! - A model of speech.cpp is downloaded only from its review, after the consent
//!   ([`ModelDownloads`]).
//!
//! Showing the page plays nothing, changes no route and downloads nothing: it reads the saved
//! settings, the output devices and the state of the bundled servers, all from the core.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, TARGET_SLOTS, TabSlots, keys};
use astarot_i18n::errors::{self, ErrorContext};
use astarot_i18n::keys::config_page::tts as page_text;
use astarot_i18n::keys::cpui::settings::tts as own_text;
use astarot_i18n::keys::{model_downloads as download_text, realtime as realtime_text, source_models, speech_servers, voice, voice_ui};
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Map, Value, json};

use crate::core_link::voice_settings::{TtsPatch, TtsWrite};
use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::model_downloads::{ModelDownloads, RowAction};
use crate::setting_rows::{ChoiceRow, SliderRow, Sliders, SwitchRow, TextSpec, Texts, Writes, choice_row, land, page_pointer, refusal_words, said_under, slider_row, switch_row, text_field};
use crate::settings_frame::{PageId, PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const MODE: &str = "tts.mode";
    pub const TARGET_SLOT: &str = "tts.target_slot";
    pub const OUTPUT_DEVICE: &str = "tts.output_device";
    pub const ENGINE: &str = "tts.engine";
    pub const JAPANESE_SERVER: &str = "tts.japanese_server";
    pub const JAPANESE_MODEL: &str = "tts.japanese_model";
    pub const JAPANESE_VOICE: &str = "tts.japanese_voice";
    pub const MULTILINGUAL_SERVER: &str = "tts.multilingual_server";
    pub const MULTILINGUAL_MODEL: &str = "tts.multilingual_model";
    pub const MULTILINGUAL_VOICE: &str = "tts.multilingual_voice";
    pub const ENGINE_URL: &str = "tts.engine_url";
    pub const ENGINE_VOICE: &str = "tts.engine_voice";
    pub const JAPANESE_URL: &str = "tts.japanese_url";
    pub const MULTILINGUAL_URL: &str = "tts.multilingual_url";
    pub const SERVERS: &str = "tts.servers";
    pub const START_AT_LAUNCH: &str = "tts.start_at_launch";
    pub const DOWNLOADS: &str = "tts.downloads";
    pub const MONITOR: &str = "tts.monitor";
    pub const MONITOR_DEVICE: &str = "tts.monitor_device";
    pub const MONITOR_VOLUME: &str = "tts.monitor_volume";
    pub const MIC_MODE: &str = "tts.mic_mode";
    pub const DIRECT_POLICY: &str = "tts.direct_policy";
    pub const CONVERSION: &str = "tts.conversion";
}

/// The engine that reads with speech.cpp, the engine the choice falls back to.
pub const SPEECHCPP: &str = "speechcpp";
/// In-app VOICEVOX (ADR-019): offered here only while it is the saved choice.
pub const VOICEVOX_CORE: &str = "voicevox_core";

/// An engine the user installs and runs (ADR-008): its id, its name, the field of its address,
/// the address it listens on by default, and its pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstalledEngine {
    pub id: &'static str,
    pub name: &'static str,
    pub url_field: &'static str,
    pub example: &'static str,
    pub site: &'static str,
    pub terms: Option<&'static str>,
}

/// The installed engines, in the order the shipping page lists them (`TTS_ENGINES`).
pub const INSTALLED_ENGINES: [InstalledEngine; 4] = [
    InstalledEngine { id: "voicevox", name: "VOICEVOX", url_field: "voicevox_url", example: "http://127.0.0.1:50021", site: "https://voicevox.hiroshiba.jp/", terms: Some("https://voicevox.hiroshiba.jp/term/") },
    InstalledEngine { id: "coeiroink", name: "COEIROINK", url_field: "coeiroink_url", example: "http://127.0.0.1:50032", site: "https://coeiroink.com/", terms: Some("https://coeiroink.com/terms") },
    InstalledEngine { id: "aivis", name: "AivisSpeech", url_field: "aivis_url", example: "http://127.0.0.1:10101", site: "https://aivis-project.com/", terms: None },
    InstalledEngine { id: "sharevox", name: "SHAREVOX", url_field: "sharevox_url", example: "http://127.0.0.1:50025", site: "https://www.sharevox.app/", terms: None },
];

/// The installed engine an id names; none for speech.cpp and in-app VOICEVOX.
pub fn installed_engine(id: &str) -> Option<InstalledEngine> {
    INSTALLED_ENGINES.into_iter().find(|engine| engine.id == id)
}

/// The fields of the voice chosen for an engine: a choice of another engine empties them.
const VOICE_FIELDS: [&str; 3] = ["engine_voice_id", "engine_voice_speaker", "engine_voice_style"];

/// The fields that change when the engine is chosen: the engine, and the voice of the engine
/// before, which is forgotten.
pub fn engine_change(engine: &str) -> Value {
    let mut fields = Map::new();
    fields.insert("japanese_engine".into(), json!(engine));
    for field in VOICE_FIELDS {
        fields.insert(field.into(), json!(""));
    }
    Value::Object(fields)
}

/// The fields that change when the conversion is chosen. Turned on, it also stops mixing the
/// direct input with speech, which the core refuses together with the conversion.
pub fn conversion_change(conversion: &str, direct_policy: &str) -> Value {
    if conversion == "on" && direct_policy == "mix" {
        json!({ "conversion": "on", "direct_policy": "suppress" })
    } else {
        json!({ "conversion": conversion })
    }
}

/// A voice name as it is saved: an empty field is no reference recording (`none`). `None` when
/// the core would refuse it: longer than 128 characters, or with a control character.
pub fn voice_to_save(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.chars().count() > 128 || typed.chars().any(char::is_control) {
        return None;
    }
    Some(if typed.is_empty() { "none".to_owned() } else { typed.to_owned() })
}

/// A saved voice name as its field shows it: no reference recording is an empty field.
pub fn voice_shown(saved: &str) -> &str {
    if saved == "none" { "" } else { saved }
}

/// The output devices the monitor may play on, as the core checks them: not one of the app's
/// own virtual devices under any of its names, and not the output speech plays on. On the
/// managed route speech plays on the route itself, so the external output saved before stays a
/// place for the monitor.
pub fn monitor_devices<'a>(devices: &'a [(String, String)], output: &str, routing: &str) -> Vec<&'a (String, String)> {
    devices
        .iter()
        .filter(|(id, _)| !id.starts_with("vrct.") && !astarot_app_identity::audio_route::is_route_name(id))
        .filter(|(id, _)| routing == "managed" || id != output)
        .collect()
}

/// Whether speech has to have an output device: something is read aloud, and the route is not
/// the managed one, which brings its own.
pub fn output_required(voice: &Value) -> bool {
    let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    (of("mode") != "off" || of("mic_mode") != "off") && of("routing") != "managed" && of("output_device").is_empty()
}

/// The page over a [`CoreLink`].
pub struct TtsPage {
    writes: Writes,
    texts: Texts,
    sliders: Sliders,
    downloads: ModelDownloads,
    /// Which catalog groups under "On your PC (speech.cpp)" are unfolded.
    japanese_open: bool,
    multilingual_open: bool,
    /// The change of the settings on its way, and why the last one was refused.
    voice_write: TtsWrite,
    voice_refusal: Option<String>,
    /// The output devices the core listed, and why it could not list them.
    devices: RequestSlot,
    device_list: Option<Vec<(String, String)>>,
    device_error: Option<String>,
    /// The state of the bundled speech.cpp servers.
    servers: RequestSlot,
    server_state: Option<Value>,
    /// The last check of an installed engine, and its answer.
    engine_check: RequestSlot,
    engine_result: Option<Value>,
    /// The engine and the address the last check asked: its answer belongs to them only.
    engine_checked: Option<(String, String)>,
    /// An engine whose check waits for a change of its address being saved: "Check again" was
    /// pressed as the address was changed.
    check_after_save: Option<&'static str>,
    checks_sent: u64,
    /// Whether the page's reads were sent since it was shown.
    asked: bool,
    /// What the rows of the download list answered in this frame, for the review/apply after them.
    pressed: RowAction,
    /// The last instant passed to [`Self::poll`], used for apply requests sent from `show_engines`.
    last_now: Option<Instant>,
    /// A link that could not be opened, said with its address.
    link_failed: Option<String>,
    was_ready: bool,
}

impl Default for TtsPage {
    fn default() -> Self {
        Self {
            writes: Writes::default(),
            texts: Texts::default(),
            sliders: Sliders::default(),
            downloads: ModelDownloads::default(),
            japanese_open: true,
            multilingual_open: true,
            voice_write: TtsWrite::default(),
            voice_refusal: None,
            devices: RequestSlot::default(),
            device_list: None,
            device_error: None,
            servers: RequestSlot::default(),
            server_state: None,
            engine_check: RequestSlot::default(),
            engine_result: None,
            engine_checked: None,
            check_after_save: None,
            checks_sent: 0,
            asked: false,
            pressed: RowAction::default(),
            last_now: None,
            link_failed: None,
            was_ready: false,
        }
    }
}

impl TtsPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The downloads of the page's models.
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// Continues driving an in-flight download or apply step even while the user views another page.
    pub fn poll_background(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        if !self.downloads.has_workflow() {
            return None;
        }
        self.last_now = Some(now);
        self.downloads.poll_with(link, Some(config), now)
    }

    /// Whether a change of the settings waits for the core's answer.
    pub fn is_saving(&self) -> bool {
        self.voice_write.is_pending()
    }

    /// At the end of the app: whether a change sent from the page still waits for the core's
    /// answer. The app waits for it before it stops the core.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        let _ = self.voice_write.poll(link);
        // Also a switch of the page's own rows, such as starting the server at start.
        self.writes.poll(link);
        self.voice_write.is_pending() || self.writes.has_pending()
    }

    /// The last answer of an engine's check.
    pub fn engine_result(&self) -> Option<&Value> {
        self.engine_result.as_ref()
    }

    /// Once a frame while the page is shown: sends the page's reads once it is shown, and takes
    /// the answers. Returns how long until the next look.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            self.downloads.reset_for_link();
            *self = Self { was_ready: ready, downloads: std::mem::take(&mut self.downloads), ..Self::default() };
        }
        if !ready {
            return None;
        }
        self.last_now = Some(now);
        if !self.asked {
            self.asked = true;
            self.read_devices(link);
            self.read_servers(link);
            // Shown again: a model may have been downloaded from another page meanwhile.
            self.downloads.read_state_again();
        }
        self.writes.poll(link);
        if let Some(reply) = self.voice_write.poll(link) {
            self.voice_refusal = reply.err().map(|error| voice_words(&error, TtsWrite::ENDPOINT));
        }
        if let Some(reply) = self.devices.poll(link) {
            match reply.outcome {
                Ok(answer) => {
                    let listed = answer.get("devices").and_then(Value::as_array).cloned().unwrap_or_default();
                    let pairs: Vec<(String, String)> = listed
                        .iter()
                        .filter_map(|device| Some((device.get("id")?.as_str()?.to_owned(), device.get("label").and_then(Value::as_str).unwrap_or_default().to_owned())))
                        .collect();
                    self.device_list = Some(pairs);
                    self.device_error = answer.get("error").and_then(Value::as_str).filter(|code| !code.is_empty()).map(|code| voice_code_words(code));
                }
                Err(error) => {
                    self.device_list = Some(Vec::new());
                    self.device_error = Some(voice_words(&error, &reply.endpoint));
                }
            }
        }
        if let Some(reply) = self.servers.poll(link) {
            self.server_state = reply.outcome.ok();
        }
        if let Some(reply) = self.engine_check.poll(link) {
            self.engine_result = Some(reply.outcome.unwrap_or_else(|error| json!({ "connected": false, "error_code": error.error_code().unwrap_or_default() })));
        }
        let wait = self.downloads.poll_with(link, Some(config), now);
        let waiting = self.voice_write.is_pending() || self.devices.is_pending() || self.servers.is_pending() || self.engine_check.is_pending();
        match (wait, waiting) {
            (Some(wait), _) => Some(wait),
            (None, true) => Some(Duration::from_millis(100)),
            (None, false) => None,
        }
    }

    /// The page is no longer shown: what was typed and not saved is saved now, as when the
    /// keyboard leaves its field, and the page reads again when it is shown next. Its host calls
    /// this for every frame that draws another page.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        let voice = config.get("VOICE_SETTINGS");
        let mut fields = Map::new();
        for (id, typed) in self.texts.take_left() {
            if let Some((field, value)) = text_change(id, &typed, &voice) {
                fields.insert(field.into(), json!(value));
            }
        }
        if !fields.is_empty()
            && let Some(link) = link
        {
            self.send_voice(link, Value::Object(fields));
        }
        self.sliders.clear();
        self.asked = false;
    }

    fn read_devices(&mut self, link: &CoreLink) {
        self.devices.send(link, &endpoint::get_data("voice_output_devices"), None);
    }

    fn read_servers(&mut self, link: &CoreLink) {
        self.servers.send(link, &endpoint::get_data("speech_server_state"), None);
    }

    /// Checks an installed engine at its saved address, and lists its voices.
    fn check_engine(&mut self, link: &CoreLink, engine: &str, url: &str) {
        self.checks_sent += 1;
        let request = json!({ "engine": engine, "url": url, "request_id": format!("cpui-tts-{}", self.checks_sent) });
        self.engine_check.send(link, &endpoint::get_data("tts_engine_voices"), Some(&request));
        self.engine_result = None;
        self.engine_checked = Some((engine.to_owned(), url.to_owned()));
    }

    /// Sends a change of the settings: only the fields it changes. Not while another one waits.
    fn send_voice(&mut self, link: &CoreLink, fields: Value) -> bool {
        if !link.is_ready() || self.voice_write.is_pending() {
            return false;
        }
        let Some(patch) = TtsPatch::new(fields) else {
            self.voice_refusal = Some(voice_code_words("VOICE_SETTINGS_INVALID"));
            return false;
        };
        self.voice_refusal = None;
        self.voice_write.send(link, patch);
        true
    }

    /// Draws what is read aloud, where it plays and the engine that reads Japanese: the rows the
    /// virtual microphone's row follows.
    pub fn show_main(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let voice = config.get("VOICE_SETTINGS");
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let ready = link.is_some_and(CoreLink::is_ready);
        let off = !ready || self.voice_write.is_pending();
        let mut change: Option<Value> = None;

        page.section(ui, sections::TTS_MAIN, |ui, page| {
            setting_group(ui, theme, &astarot_i18n::keys::cpui::TTS_GROUP.to_string(), |ui| {
                describe(ui, theme, &own_text::DESCRIPTION.to_string());
                let modes = [("off", voice::OFF), ("original", voice::ORIGINAL), ("translated", voice::TRANSLATED)].map(|(id, name)| (id.to_owned(), name.to_string()));
                let mode = of("mode");
                if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { id: rows::MODE, label: voice::MODE, description: None, value: &mode, options: &modes, disabled: off, refusal: None }) {
                    change = Some(json!({ "mode": chosen }));
                }
                // The slot matters only while something translated is read.
                let translated = of("mode") == "translated" || of("mic_mode") == "translated";
                let tab = config.read(keys::SELECTED_TAB_NO);
                let targets = config.read(keys::SELECTED_TARGET_LANGUAGES);
                let slots = translation_slots(targets.tab(&tab));
                let slot = of("target_slot");
                if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { id: rows::TARGET_SLOT, label: voice::TARGET_SLOT, description: None, value: &slot, options: &slots, disabled: off || !translated, refusal: None }) {
                    change = Some(json!({ "target_slot": chosen }));
                }
                if let Some(fields) = self.show_output(ui, theme, page, &voice, link, off) {
                    change = Some(fields);
                }
                if output_required(&voice) {
                    status_readout(ui, theme, ReadoutTone::Warning, &voice_ui::OUTPUT_REQUIRED.to_string());
                }
            });
        });

        if let (Some(fields), Some(link)) = (change, link)
            && self.send_voice(link, fields)
        {
            ui.request_repaint();
        }
    }

    /// Draws the engine that reads Japanese and the servers of speech.cpp with their voices: the
    /// rows that follow the virtual microphone's row.
    pub fn show_engines(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let voice = config.get("VOICE_SETTINGS");
        let ready = link.is_some_and(CoreLink::is_ready);
        let off = !ready || self.voice_write.is_pending();
        let mut change: Option<Value> = None;

        page.section(ui, sections::TTS_ENGINE, |ui, page| {
            setting_group(ui, theme, &tr!(speech_servers::JAPANESE).to_string(), |ui| {
                let engine = engine_of(&voice);
                let mut engines: Vec<(String, String)> = vec![(SPEECHCPP.to_owned(), voice_ui::engine::SPEECHCPP.to_string())];
                if engine == VOICEVOX_CORE {
                    engines.push((VOICEVOX_CORE.to_owned(), voice_ui::engine::VOICEVOX_CORE.to_string()));
                }
                engines.extend(INSTALLED_ENGINES.iter().map(|engine| (engine.id.to_owned(), engine.name.to_owned())));
                let description = if engine == VOICEVOX_CORE {
                    voice_ui::engine::DESCRIPTION_VOICEVOX_CORE
                } else if installed_engine(&engine).is_some() {
                    voice_ui::engine::DESCRIPTION
                } else {
                    voice_ui::engine::DESCRIPTION_SPEECHCPP
                };
                let row = ChoiceRow { id: rows::ENGINE, label: voice_ui::engine::LABEL, description: Some(description), value: &engine, options: &engines, disabled: off, refusal: None };
                if let Some(chosen) = choice_row(ui, theme, page, row) {
                    change = Some(engine_change(&chosen));
                    // The engine chosen is checked at once, as the shipping page does: the user
                    // asked for it.
                    if let (Some(link), Some(installed)) = (link, installed_engine(&chosen)) {
                        let url = voice.get(installed.url_field).and_then(Value::as_str).unwrap_or(installed.example).to_owned();
                        self.check_engine(link, installed.id, &url);
                    }
                }
                // The Japanese server of speech.cpp matters only while speech.cpp reads Japanese.
                if engine == SPEECHCPP {
                    if let Some(fields) = self.show_server(ui, theme, page, config, link, &voice, off, Role::Japanese) {
                        change = Some(fields);
                    }
                }
            });
            setting_group(ui, theme, &tr!(speech_servers::MULTILINGUAL).to_string(), |ui| {
                if let Some(fields) = self.show_server(ui, theme, page, config, link, &voice, off, Role::Multilingual) {
                    change = Some(fields);
                }
            });
            said_under(ui, theme, None, self.voice_refusal.as_deref());
        });

        if let (Some(fields), Some(link)) = (change, link)
            && self.send_voice(link, fields)
        {
            ui.request_repaint();
        }
    }

    /// The output device, with the button that lists the devices again. Answers the change.
    fn show_output(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, link: Option<&CoreLink>, off: bool) -> Option<Value> {
        let saved = voice.get("output_device").and_then(Value::as_str).unwrap_or_default().to_owned();
        // The managed route brings its own output.
        let managed = voice.get("routing").and_then(Value::as_str) == Some("managed");
        let options = device_options(self.device_list.as_deref().unwrap_or_default(), &saved, voice::SELECT_OUTPUT);
        let label = voice::OUTPUT_DEVICE.to_string();
        let description = voice_ui::OUTPUT_HINT.to_string();
        let disabled = off || managed || self.device_list.is_none();
        let mut chosen = saved.clone();
        let mut refresh = false;
        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let response = ui.select(&mut chosen, &options).w_fill().disabled(disabled).aria_label(&label).aria_description(&description).response();
                land(ui, page, rows::OUTPUT_DEVICE, &response, disabled);
                focused |= response.focused();
                let words = voice::REFRESH.to_string();
                let busy = link.is_none_or(|link| !link.is_ready()) || self.devices.is_pending();
                let button = ui.button(&words).small().outline().disabled(busy).aria_label(&[label.as_str(), words.as_str()].join(": ")).aria_description(&description).response();
                if !busy {
                    page.tab_stop(&button);
                }
                refresh = button.clicked() && !busy;
                focused |= button.focused();
                if let Some(error) = &self.device_error {
                    status_readout(ui, theme, ReadoutTone::Failed, error);
                }
            });
            focused
        });
        if refresh && let Some(link) = link {
            self.read_devices(link);
            ui.request_repaint();
        }
        (chosen != saved && !disabled).then(|| json!({ "output_device": chosen }))
    }

    /// The server of a role of speech.cpp, its model (when bundled), and its voice. Answers the change.
    #[allow(clippy::too_many_arguments)]
    fn show_server(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, voice: &Value, off: bool, role: Role) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let server = if of(role.server_field()) == "external" { "external" } else { "bundled" }.to_owned();
        let servers = [("bundled", speech_servers::BUNDLED), ("external", speech_servers::EXTERNAL)].map(|(id, name)| (id.to_owned(), name.to_string()));
        let mut change = None;
        let row = ChoiceRow { id: role.server_row(), label: role.server_label(), description: None, value: &server, options: &servers, disabled: off, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ (role.server_field()): chosen }));
        }
        // When using the bundled server, let the user choose among downloaded catalog models for this profile.
        if model_row_visible(role.model_row(), voice) {
            self.show_profile_model(ui, theme, page, config, link, role);
        }
        // The voice: a name the server's model knows, or none for no reference recording.
        let saved = of(role.voice_field());
        let shown = voice_shown(&saved).to_owned();
        let label = role.voice_label().to_string();
        let description = voice_ui::VOICE_LIST_HINT.to_string();
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let spec = TextSpec { id: role.voice_row(), name: &label, description: Some(&description), saved: &shown, width: None, disabled: off, pending: self.voice_write.is_pending() };
                (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                said_under(ui, theme, None, self.texts.problem(role.voice_row()));
            });
            focused
        });
        if let Some(typed) = self.texts.settle(role.voice_row(), &shown, focused, submitted) {
            match voice_to_save(&typed) {
                Some(name) if name != saved => {
                    self.texts.sent(role.voice_row());
                    change = Some(json!({ (role.voice_field()): name }));
                }
                Some(_) => self.texts.sent(role.voice_row()),
                None => self.texts.set_problem(role.voice_row(), Some(own_text::VOICE_INVALID.to_string())),
            }
        }
        change
    }

    /// Draws the rest of the page after the virtual microphone's row: the installed engines and
    /// the external servers, the models on this PC, the way to the voice route, and "More
    /// settings". Answers the page the user asked to go to.
    #[allow(clippy::too_many_arguments)]
    pub fn show_rest(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) -> Option<PageId> {
        let voice = config.get("VOICE_SETTINGS");
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let ready = link.is_some_and(CoreLink::is_ready);
        let off = !ready || self.voice_write.is_pending();
        let engine = engine_of(&voice);
        let mut change: Option<Value> = None;
        let mut open: Option<&'static str> = None;
        let mut go_to = None;

        // What the user runs: an installed engine, and the servers of speech.cpp started apart.
        let installed = installed_engine(&engine);
        let japanese_external = engine == SPEECHCPP && of("japanese_server") == "external";
        let multilingual_external = of("multilingual_server") == "external";
        if installed.is_some() || japanese_external || multilingual_external {
            page.section(ui, sections::TTS_EXTERNAL, |ui, page| {
                setting_group(ui, theme, &tr!(page_text::external_section::LABEL).to_string(), |ui| {
                    describe(ui, theme, &page_text::external_section::DESC.to_string());
                    if let Some(installed) = installed {
                        let (fields, link_asked) = self.show_installed(ui, theme, page, &voice, link, off, installed);
                        change = change.take().or(fields);
                        open = open.or(link_asked);
                    }
                    for (role, shown) in [(Role::Japanese, japanese_external), (Role::Multilingual, multilingual_external)] {
                        if shown && let Some(fields) = self.show_url(ui, theme, page, &voice, off, role.url_row(), role.url_field(), role.url_label(), "http://127.0.0.1:8080") {
                            change = Some(fields);
                        }
                    }
                });
            });
        }

        page.section(ui, sections::TTS_LOCAL, |ui, page| {
            setting_group(ui, theme, &tr!(page_text::local_section::LABEL).to_string(), |ui| {
                describe(ui, theme, &page_text::local_section::DESC.to_string());
                self.show_servers(ui, theme, page, link, engine == SPEECHCPP);
                let on = config.get("START_SPEECH_SERVERS_AT_LAUNCH").as_bool() == Some(true);
                let row = SwitchRow { id: rows::START_AT_LAUNCH, label: speech_servers::START_AT_LAUNCH, description: Some(speech_servers::START_AT_LAUNCH_HELP), on, name: "start_speech_servers_at_launch", blocked: None };
                switch_row(ui, theme, page, &mut self.writes, link, row);
                describe(ui, theme, &download_text::HELP.to_string());
                if let Some(refusal) = self.downloads.refusal() {
                    status_readout(ui, theme, ReadoutTone::Failed, &refusal);
                }
                self.downloads.use_devices(config);
                let mut action = RowAction::default();
                if self.downloads.models().is_empty() {
                    action.merge(self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), None));
                } else {
                    ModelDownloads::layout_switch(ui, theme, config, &mut |control| page.tab_stop(control));
                    action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "japanese", &mut self.japanese_open));
                    action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "multilingual", &mut self.multilingual_open));
                }
                self.pressed.merge(action);
            });
        });

        // The route the voice takes, set on the Device page.
        page.section(ui, sections::TTS_ROUTE, |ui, page| {
            setting_group(ui, theme, &tr!(voice::ROUTING).to_string(), |ui| {
                let route = if of("routing") == "managed" { voice::ROUTING_MANAGED } else { voice::ROUTING_EXTERNAL };
                let current = tr!(voice_ui::ROUTE_CURRENT, route = route.to_string()).to_string();
                if page_pointer(ui, theme, page, &voice::ROUTING.to_string(), Some(&current), &voice_ui::EDIT_ROUTE.to_string()) {
                    go_to = Some(PageId::Device);
                }
            });
        });

        page.advanced(ui, |ui, page| {
            page.section(ui, sections::TTS_MONITOR, |ui, page| {
                setting_group(ui, theme, &tr!(voice_ui::MONITOR_HEADING).to_string(), |ui| {
                    describe(ui, theme, &voice::MONITOR_HINT.to_string());
                    if let Some(fields) = self.show_monitor(ui, theme, page, &voice, off) {
                        change = Some(fields);
                    }
                });
            });
            page.section(ui, sections::TTS_MIC, |ui, page| {
                setting_group(ui, theme, &tr!(voice::MIC_MODE).to_string(), |ui| {
                    if let Some(fields) = self.show_mic(ui, theme, page, &voice, off) {
                        change = Some(fields);
                    }
                    said_under(ui, theme, None, self.voice_refusal.as_deref());
                });
            });
        });

        if let Some(url) = &self.link_failed {
            status_readout(ui, theme, ReadoutTone::Failed, &tr!(download_text::LINK_ERROR).to_string());
            // i18n-exempt: a URL to copy
            ui.text(url).mono().w_fill().text_size(theme.typography.description).selectable();
        }
        if let Some(url) = open {
            self.link_failed = urls.open(url).is_err().then(|| url.to_owned());
            ui.request_repaint();
        }
        if let (Some(fields), Some(link)) = (change, link)
            && self.send_voice(link, fields)
        {
            ui.request_repaint();
        }
        let pressed = std::mem::take(&mut self.pressed);
        self.downloads.after_rows(ui, theme, Some(config), link, urls, now, pressed);
        go_to
    }

    /// The downloaded speech.cpp model chosen for a bundled TTS profile (`japanese` or
    /// `multilingual`), applied through `/run/check_model_download` and `/run/apply_model_download`.
    fn show_profile_model(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, role: Role) {
        let target = role.profile();
        let saved_path = config
            .get("SPEECH_SERVER_SETTINGS")
            .get("profiles")
            .and_then(|profiles| profiles.get(target))
            .and_then(|profile| profile.get("model"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let downloaded: Vec<(String, String)> = self.downloads.downloaded_models(target).into_iter().map(|model| (model.id.clone(), model.name.clone())).collect();
        let matched = self.downloads.find_by_path(target, &saved_path).map(|model| model.id.clone());
        let mut options: Vec<(String, String)> = Vec::new();
        let value = if let Some(id) = matched {
            id
        } else if saved_path.trim().is_empty() {
            options.push((String::new(), source_models::UNSET.to_string()));
            String::new()
        } else {
            options.push((saved_path.clone(), realtime_text::LISTENING_OWN_FILE.to_string()));
            saved_path.clone()
        };
        options.extend(downloaded.iter().cloned());
        let ready = link.is_some_and(CoreLink::is_ready);
        let busy_message = link.filter(|link| link.backend().core().model_target_busy(target))
            .map(|_| crate::model_downloads::error_words("model_target_busy"));
        let disabled = !ready || self.downloads.is_busy() || downloaded.is_empty() || busy_message.is_some();
        let description = if downloaded.is_empty() && !self.downloads.models().is_empty() { own_text::MODEL_NONE } else { own_text::MODEL_DESC };
        let row = ChoiceRow {
            id: role.model_row(),
            label: role.model_label(),
            description: Some(description),
            value: &value,
            options: &options,
            disabled,
            refusal: busy_message.as_deref(),
        };
        if let Some(chosen) = choice_row(ui, theme, page, row)
            && downloaded.iter().any(|(id, _)| *id == chosen)
            && let Some(link) = link
        {
            let now = self.last_now.unwrap_or_else(Instant::now);
            self.downloads.use_model(link, &chosen, false, config, now);
            ui.request_repaint();
        }
    }

    /// An installed engine: its pages, its address with the button that checks it, what the
    /// check found, and its voice. Answers the change and the page to open.
    #[allow(clippy::too_many_arguments)]
    fn show_installed(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, link: Option<&CoreLink>, off: bool, engine: InstalledEngine) -> (Option<Value>, Option<&'static str>) {
        let mut open = None;
        ui.column().gap(theme.spacing.xsmall).children(|ui| {
            let site = tr!(voice_ui::engine::SITE, engine = engine.name).to_string();
            let button = ui.button(&site).small().outline().response();
            page.tab_stop(&button);
            if button.clicked() {
                open = Some(engine.site);
            }
            if let Some(terms) = engine.terms {
                let words = voice_ui::engine::TERMS.to_string();
                let button = ui.button(&words).small().outline().aria_label(&[engine.name, words.as_str()].join(": ")).response();
                page.tab_stop(&button);
                if button.clicked() {
                    open = Some(terms);
                }
            }
        });
        let mut change = self.show_url(ui, theme, page, voice, off, rows::ENGINE_URL, engine.url_field, voice_ui::engine::URL, engine.example);

        // The check: at the saved address, only when it is asked for.
        let checking = self.engine_check.is_pending();
        // The answer of a check of this engine at the address saved now: after a change of the
        // address, the voices of the address before are not offered.
        let saved_url = voice.get(engine.url_field).and_then(Value::as_str).unwrap_or(engine.example).to_owned();
        let asked_here = self.engine_checked.as_ref().is_some_and(|(id, url)| id == engine.id && *url == saved_url);
        let result = self.engine_result.clone().filter(|result| asked_here && result.get("engine").is_none_or(|id| id.as_str() == Some(engine.id)));
        let ready = link.is_some_and(CoreLink::is_ready);
        let words = voice_ui::engine::RECHECK.to_string();
        let disabled = !ready || checking;
        let mut recheck = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            let button = ui.button(&words).small().outline().disabled(disabled).aria_label(&[engine.name, words.as_str()].join(": ")).response();
            if !disabled {
                page.tab_stop(&button);
            }
            recheck = button.clicked() && !disabled;
            let (tone, said) = match &result {
                _ if checking => (ReadoutTone::Info, voice_ui::engine::CHECKING.to_string()),
                None => (ReadoutTone::Info, own_text::CHECK_ON_REQUEST.to_string()),
                Some(result) if result.get("connected").and_then(Value::as_bool) == Some(true) => {
                    let version = result.get("version").and_then(Value::as_str).unwrap_or_default();
                    (ReadoutTone::Active, tr!(voice_ui::engine::CONNECTED, engine = engine.name, version = version).to_string())
                }
                Some(result) if result.get("error_code").and_then(Value::as_str) == Some("tts_engine_url_invalid") => (ReadoutTone::Failed, voice_ui::errors::TTS_ENGINE_URL_INVALID.to_string()),
                Some(_) => (ReadoutTone::Warning, voice_ui::engine::NOT_CONNECTED.to_string()),
            };
            status_readout(ui, theme, tone, &said);
        });
        // "Check again" pressed as the address was changed checks the new address once it is
        // saved; a refused address is said, and nothing is checked.
        if recheck && (change.is_some() || self.voice_write.is_pending()) {
            self.check_after_save = Some(engine.id);
        } else if recheck && let Some(link) = link {
            self.check_engine(link, engine.id, &saved_url);
            ui.request_repaint();
        }
        if self.check_after_save == Some(engine.id) && change.is_none() && !self.voice_write.is_pending() {
            self.check_after_save = None;
            if self.voice_refusal.is_none()
                && let Some(link) = link
            {
                self.check_engine(link, engine.id, &saved_url);
                ui.request_repaint();
            }
        }

        // The voice, among the ones the check listed. The saved one stays while the engine is
        // off or has changed its list.
        let voices: Vec<Value> = result.as_ref().filter(|result| result.get("connected").and_then(Value::as_bool) == Some(true)).and_then(|result| result.get("voices")?.as_array().cloned()).unwrap_or_default();
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let saved = of("engine_voice_id");
        let mut options: Vec<(String, String)> = vec![(String::new(), voice_ui::engine::VOICE_UNSET.to_string())];
        if !saved.is_empty() && !voices.iter().any(|listed| listed.get("id").and_then(Value::as_str) == Some(saved.as_str())) {
            options.push((saved.clone(), tr!(voice_ui::engine::VOICE_SAVED, speaker = of("engine_voice_speaker"), style = of("engine_voice_style")).to_string()));
        }
        for listed in &voices {
            let part = |name: &str| listed.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
            options.push((part("id"), tr!(own_text::ENGINE_VOICE, speaker = part("speaker"), style = part("style")).to_string()));
        }
        let row = ChoiceRow { id: rows::ENGINE_VOICE, label: voice_ui::engine::VOICE, description: None, value: &saved, options: &options, disabled: off || options.len() < 2, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            let listed = voices.iter().find(|listed| listed.get("id").and_then(Value::as_str) == Some(chosen.as_str()));
            let part = |name: &str| listed.and_then(|listed| listed.get(name)?.as_str()).unwrap_or_default().to_owned();
            change = Some(json!({ "engine_voice_id": chosen, "engine_voice_speaker": part("speaker"), "engine_voice_style": part("style") }));
        }
        if result.as_ref().is_some_and(|result| result.get("connected").and_then(Value::as_bool) == Some(true)) && voices.is_empty() {
            // Reached, but the list could not be read: that is said, not that it has no voice.
            let list_failed = result.as_ref().and_then(|result| result.get("error_code")).is_some_and(|code| code.as_str().is_some_and(|code| !code.is_empty()));
            if list_failed {
                status_readout(ui, theme, ReadoutTone::Warning, &own_text::VOICES_FAILED.to_string());
            } else {
                describe(ui, theme, &voice_ui::engine::NO_VOICES.to_string());
            }
        }
        (change, open)
    }

    /// An address of a server or an engine, saved on Enter and when the keyboard leaves it.
    #[allow(clippy::too_many_arguments)]
    fn show_url(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, off: bool, row: &'static str, field: &'static str, label: Key, example: &str) -> Option<Value> {
        let saved = voice.get(field).and_then(Value::as_str).unwrap_or_default().to_owned();
        let name = label.to_string();
        let description = if row == rows::ENGINE_URL { voice_ui::engine::URL_HINT.to_string() } else { tr!(voice_ui::EXAMPLE, value = example).to_string() };
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &name, Some(&description), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let spec = TextSpec { id: row, name: &name, description: Some(&description), saved: &saved, width: None, disabled: off, pending: self.voice_write.is_pending() };
                (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                said_under(ui, theme, None, self.texts.problem(row));
            });
            focused
        });
        let typed = self.texts.settle(row, &saved, focused, submitted)?;
        self.texts.sent(row);
        let typed = typed.trim().to_owned();
        (typed != saved).then(|| json!({ field: typed }))
    }

    /// The state of the bundled servers, with the button that reads it again.
    fn show_servers(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, japanese: bool) {
        let label = speech_servers::SETUP_TITLE.to_string();
        let mut reload = false;
        setting_row_with_focus(ui, theme, &label, None, |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let state = self.server_state.clone().unwrap_or(Value::Null);
                let mut roles = Vec::new();
                if japanese {
                    roles.push(Role::Japanese);
                }
                roles.push(Role::Multilingual);
                for role in roles {
                    let words = server_state_words(state.get(role.profile()).and_then(|profile| profile.get("state")).and_then(Value::as_str));
                    let said = tr!(own_text::SERVER_STATE, server = role.heading().to_string(), state = words.to_string()).to_string();
                    let tone = match state.get(role.profile()).and_then(|profile| profile.get("state")).and_then(Value::as_str) {
                        Some("ready") => ReadoutTone::Active,
                        Some("failed") => ReadoutTone::Failed,
                        _ => ReadoutTone::Info,
                    };
                    status_readout(ui, theme, tone, &said);
                }
                let words = speech_servers::RELOAD.to_string();
                let busy = link.is_none_or(|link| !link.is_ready()) || self.servers.is_pending();
                let button = ui.button(&words).small().outline().disabled(busy).response();
                if !busy {
                    page.tab_stop(&button);
                }
                reload = button.clicked() && !busy;
                focused |= button.focused();
            });
            focused
        });
        if reload && let Some(link) = link {
            self.read_servers(link);
            ui.request_repaint();
        }
    }

    /// The monitor: whether speech plays on one's own speakers too, where, and how loud.
    fn show_monitor(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, off: bool) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut change = None;
        let monitor = if of("monitor") == "on" { "on" } else { "off" }.to_owned();
        let choices = [("off", voice::MONITOR_OFF), ("on", voice::MONITOR_ON)].map(|(id, name)| (id.to_owned(), name.to_string()));
        if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { id: rows::MONITOR, label: voice::MONITOR, description: None, value: &monitor, options: &choices, disabled: off, refusal: None }) {
            change = Some(json!({ "monitor": chosen }));
        }
        let on = monitor == "on";
        let devices = self.device_list.clone().unwrap_or_default();
        let output = of("output_device");
        let playable: Vec<(String, String)> = monitor_devices(&devices, &output, &of("routing")).into_iter().cloned().collect();
        let saved = of("monitor_device");
        let mut options = device_options(&playable, &saved, voice::MONITOR_DEFAULT);
        // A saved output that is connected but is the speech output now: said as such, not as
        // disconnected, with the way out.
        let same_as_output = devices.iter().find(|(id, _)| *id == saved && !playable.iter().any(|(playable, _)| playable == id));
        if let Some((id, label)) = same_as_output {
            let device = if label.is_empty() { id.clone() } else { label.clone() };
            if let Some(option) = options.iter_mut().find(|(option, _)| option == id) {
                option.1 = tr!(own_text::MONITOR_SAME_AS_OUTPUT, device = device).to_string();
            }
        }
        let row = ChoiceRow { id: rows::MONITOR_DEVICE, label: voice::MONITOR_DEVICE, description: None, value: &saved, options: &options, disabled: off || self.device_list.is_none(), refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "monitor_device": chosen }));
        }
        if same_as_output.is_some() {
            status_readout(ui, theme, ReadoutTone::Warning, &own_text::MONITOR_CHOOSE_OTHER.to_string());
        }
        let volume = of("monitor_volume").parse::<i64>().unwrap_or(100);
        let said = |value: i64| {
            // i18n-exempt: a percentage
            format!("{value}%")
        };
        let row = SliderRow { id: rows::MONITOR_VOLUME, label: voice::MONITOR_VOLUME, description: None, value: volume, min: 0, max: 100, step: 5, said: &said, disabled: off || !on, refusal: None };
        if let Some(value) = slider_row(ui, theme, page, &mut self.sliders, row) {
            change = Some(json!({ "monitor_volume": value.to_string() }));
        }
        change
    }

    /// The microphone's speech: what is read of it, what happens to the direct input meanwhile,
    /// and whether it goes through the voice conversion.
    fn show_mic(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, voice: &Value, off: bool) -> Option<Value> {
        let of = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let mut change = None;
        let modes = [("off", voice::OFF), ("original", voice::ORIGINAL), ("translated", voice::TRANSLATED)].map(|(id, name)| (id.to_owned(), name.to_string()));
        let mic_mode = of("mic_mode");
        if let Some(chosen) = choice_row(ui, theme, page, ChoiceRow { id: rows::MIC_MODE, label: voice::MIC_MODE, description: Some(voice::MIC_HINT), value: &mic_mode, options: &modes, disabled: off, refusal: None }) {
            change = Some(json!({ "mic_mode": chosen }));
        }
        // Mixing the direct input with speech is not offered while the conversion is on: the
        // core refuses the two together.
        let conversion = if of("conversion") == "on" { "on" } else { "off" }.to_owned();
        let policy = of("direct_policy");
        let mut policies = vec![("suppress".to_owned(), voice::DIRECT_SUPPRESS.to_string())];
        if conversion != "on" || policy == "mix" {
            policies.push(("mix".to_owned(), voice::DIRECT_MIX.to_string()));
        }
        let row = ChoiceRow { id: rows::DIRECT_POLICY, label: voice::DIRECT_POLICY, description: None, value: &policy, options: &policies, disabled: off, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(json!({ "direct_policy": chosen }));
        }
        let conversions = [("off", voice::CONVERSION_OFF), ("on", voice::CONVERSION_ON)].map(|(id, name)| (id.to_owned(), name.to_string()));
        let row = ChoiceRow { id: rows::CONVERSION, label: voice::CONVERSION, description: Some(voice::CONVERSION_HINT), value: &conversion, options: &conversions, disabled: off, refusal: None };
        if let Some(chosen) = choice_row(ui, theme, page, row) {
            change = Some(conversion_change(&chosen, &policy));
        }
        change
    }
}

/// A role of speech.cpp: the server that reads Japanese, and the one that reads the other
/// languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Japanese,
    Multilingual,
}

impl Role {
    fn profile(self) -> &'static str {
        match self {
            Role::Japanese => "japanese",
            Role::Multilingual => "multilingual",
        }
    }
    fn heading(self) -> Key {
        match self {
            Role::Japanese => speech_servers::JAPANESE,
            Role::Multilingual => speech_servers::MULTILINGUAL,
        }
    }
    fn server_field(self) -> &'static str {
        match self {
            Role::Japanese => "japanese_server",
            Role::Multilingual => "multilingual_server",
        }
    }
    fn server_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_SERVER,
            Role::Multilingual => rows::MULTILINGUAL_SERVER,
        }
    }
    fn server_label(self) -> Key {
        match self {
            Role::Japanese => speech_servers::JAPANESE_SELECTION,
            Role::Multilingual => speech_servers::MULTILINGUAL_SELECTION,
        }
    }
    fn model_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_MODEL,
            Role::Multilingual => rows::MULTILINGUAL_MODEL,
        }
    }
    fn model_label(self) -> Key {
        match self {
            Role::Japanese => own_text::JAPANESE_MODEL,
            Role::Multilingual => own_text::MULTILINGUAL_MODEL,
        }
    }
    fn voice_field(self) -> &'static str {
        match self {
            Role::Japanese => "japanese_voice",
            Role::Multilingual => "multilingual_voice",
        }
    }
    fn voice_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_VOICE,
            Role::Multilingual => rows::MULTILINGUAL_VOICE,
        }
    }
    fn voice_label(self) -> Key {
        match self {
            Role::Japanese => voice::JAPANESE_VOICE,
            Role::Multilingual => voice::MULTILINGUAL_VOICE,
        }
    }
    fn url_field(self) -> &'static str {
        match self {
            Role::Japanese => "japanese_url",
            Role::Multilingual => "multilingual_url",
        }
    }
    fn url_row(self) -> &'static str {
        match self {
            Role::Japanese => rows::JAPANESE_URL,
            Role::Multilingual => rows::MULTILINGUAL_URL,
        }
    }
    fn url_label(self) -> Key {
        match self {
            Role::Japanese => voice::JAPANESE_URL,
            Role::Multilingual => voice::MULTILINGUAL_URL,
        }
    }
}

/// What a text field's text changes, as the settings save it: its field and its value. `None`
/// when nothing changes or the text would be refused.
fn text_change(id: &str, typed: &str, voice: &Value) -> Option<(&'static str, String)> {
    let saved = |name: &str| voice.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let field = match id {
        rows::JAPANESE_VOICE => "japanese_voice",
        rows::MULTILINGUAL_VOICE => "multilingual_voice",
        rows::JAPANESE_URL => "japanese_url",
        rows::MULTILINGUAL_URL => "multilingual_url",
        rows::ENGINE_URL => installed_engine(&engine_of(voice))?.url_field,
        _ => return None,
    };
    let value = if field.ends_with("_voice") { voice_to_save(typed)? } else { typed.trim().to_owned() };
    (value != saved(field)).then_some((field, value))
}

/// The search and the page must agree on which model selectors are drawn.
pub(crate) fn model_row_visible(id: &str, voice: &Value) -> bool {
    match id {
        rows::JAPANESE_MODEL => engine_of(voice) == SPEECHCPP && voice["japanese_server"] != "external",
        rows::MULTILINGUAL_MODEL => voice["multilingual_server"] != "external",
        _ => true,
    }
}

/// The engine that reads Japanese: speech.cpp when none is saved.
fn engine_of(voice: &Value) -> String {
    voice.get("japanese_engine").and_then(Value::as_str).filter(|engine| !engine.is_empty()).unwrap_or(SPEECHCPP).to_owned()
}

/// The choices of a device: none first, then the devices, and a saved one that is not listed.
fn device_options(devices: &[(String, String)], saved: &str, none: Key) -> Vec<(String, String)> {
    let mut options = vec![(String::new(), none.to_string())];
    options.extend(devices.iter().map(|(id, label)| (id.clone(), if label.is_empty() { id.clone() } else { label.clone() })));
    if !saved.is_empty() && !devices.iter().any(|(id, _)| id == saved) {
        options.push((saved.to_owned(), [voice::DISCONNECTED.to_string(), saved.to_owned()].join(": ")));
    }
    options
}

/// The words of a server's state.
fn server_state_words(state: Option<&str>) -> Key {
    match state {
        Some("stopped") => speech_servers::STATE_STOPPED,
        Some("preparing") => speech_servers::STATE_PREPARING,
        Some("ready") => speech_servers::STATE_READY,
        Some("stopping") => speech_servers::STATE_STOPPING,
        Some("failed") => speech_servers::STATE_FAILED,
        _ => speech_servers::STATE_UNKNOWN,
    }
}

/// Why the core refused a change of the speech settings, in the words of its code: the voice's
/// lists first, then the route's.
fn voice_words(error: &crate::core_link::CoreError, endpoint: &str) -> String {
    let code = error.error_code().unwrap_or_default();
    match errors::error_key(code, ErrorContext::Voice, &["voice_setup_errors"]).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => refusal_words(error, endpoint),
    }
}

/// The words of a code the core gave in an answer, not as a refusal.
fn voice_code_words(code: &str) -> String {
    match errors::error_key(code, ErrorContext::Voice, &[]).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => code.to_owned(),
    }
}

/// Keep the saved slot numbers stable when the current preset changes.
fn translation_slots(targets: &TabSlots) -> Vec<(String, String)> {
    TARGET_SLOTS.into_iter().map(|slot| {
        let name = match targets.get(slot).filter(|target| target.enable) {
            Some(target) => crate::language_settings::Language {
                language: target.language.clone(),
                country: target.country.clone(),
            }.label(),
            None => astarot_i18n::keys::cpui::SLOT_UNSET.to_string(),
        };
        (slot.to_owned(), format!("{slot} · {name}"))
    }).collect()
}

/// A line under a group's heading that says what the group is for.
fn describe(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str) {
    ui.text(words).w_fill().text_size(theme.typography.description).text_color(theme.palette.description_text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_search_results_follow_the_engine_and_each_server() {
        let mut voice = json!({});
        assert!(model_row_visible(rows::JAPANESE_MODEL, &voice));
        assert!(model_row_visible(rows::MULTILINGUAL_MODEL, &voice));
        voice["japanese_engine"] = json!("voicevox");
        assert!(!model_row_visible(rows::JAPANESE_MODEL, &voice));
        assert!(model_row_visible(rows::MULTILINGUAL_MODEL, &voice));
        voice = json!({"japanese_server":"external","multilingual_server":"external"});
        assert!(!model_row_visible(rows::JAPANESE_MODEL, &voice));
        assert!(!model_row_visible(rows::MULTILINGUAL_MODEL, &voice));
        assert!(model_row_visible(rows::ENGINE, &voice));
    }

    #[test]
    fn choosing_an_engine_forgets_the_voice_of_the_engine_before() {
        assert_eq!(engine_change("voicevox"), json!({ "japanese_engine": "voicevox", "engine_voice_id": "", "engine_voice_speaker": "", "engine_voice_style": "" }));
        assert_eq!(installed_engine("voicevox").map(|engine| engine.url_field), Some("voicevox_url"));
        assert_eq!(installed_engine(SPEECHCPP), None);
        assert_eq!(installed_engine(VOICEVOX_CORE), None);
    }

    #[test]
    fn turning_the_conversion_on_stops_the_mix_in_the_same_change() {
        assert_eq!(conversion_change("on", "mix"), json!({ "conversion": "on", "direct_policy": "suppress" }));
        assert_eq!(conversion_change("on", "suppress"), json!({ "conversion": "on" }));
        assert_eq!(conversion_change("off", "mix"), json!({ "conversion": "off" }));
    }

    #[test]
    fn a_voice_name_is_saved_as_the_core_takes_it() {
        assert_eq!(voice_to_save(""), Some("none".to_owned()));
        assert_eq!(voice_to_save("  ryan "), Some("ryan".to_owned()));
        assert_eq!(voice_to_save(&"a".repeat(128)), Some("a".repeat(128)));
        assert_eq!(voice_to_save(&"a".repeat(129)), None);
        assert_eq!(voice_to_save("two\nlines"), None);
        assert_eq!(voice_shown("none"), "");
        assert_eq!(voice_shown("ryan"), "ryan");
    }

    #[test]
    fn the_monitor_does_not_play_on_the_output_or_the_apps_own_devices() {
        let devices = vec![("speakers".to_owned(), "Speakers".to_owned()), ("vrct.virtual".to_owned(), "Virtual".to_owned()), ("cable".to_owned(), "Cable".to_owned())];
        let ids: Vec<&str> = monitor_devices(&devices, "cable", "external").iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["speakers"]);
        // The app's devices under their current names are left out too.
        let managed = format!("{}tts", astarot_app_identity::audio_route::NODE_PREFIX.current());
        let devices = vec![("speakers".to_owned(), "Speakers".to_owned()), (managed.clone(), "Route".to_owned()), ("cable".to_owned(), "Cable".to_owned())];
        let ids: Vec<&str> = monitor_devices(&devices, "cable", "external").iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["speakers"]);
        // On the managed route speech plays on the route: the external output saved before is
        // a place for the monitor.
        let ids: Vec<&str> = monitor_devices(&devices, "cable", "managed").iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["speakers", "cable"]);
    }

    #[test]
    fn an_output_is_needed_while_something_is_read_on_the_external_route() {
        assert!(!output_required(&json!({ "mode": "off", "mic_mode": "off", "routing": "external", "output_device": "" })));
        assert!(output_required(&json!({ "mode": "original", "mic_mode": "off", "routing": "external", "output_device": "" })));
        assert!(output_required(&json!({ "mode": "off", "mic_mode": "translated", "routing": "external", "output_device": "" })));
        assert!(!output_required(&json!({ "mode": "original", "mic_mode": "off", "routing": "managed", "output_device": "" })));
        assert!(!output_required(&json!({ "mode": "original", "mic_mode": "off", "routing": "external", "output_device": "cable" })));
    }

    #[test]
    fn a_text_changes_its_own_field_only_when_it_differs() {
        let voice = json!({ "japanese_engine": "voicevox", "voicevox_url": "http://127.0.0.1:50021", "multilingual_voice": "ryan" });
        assert_eq!(text_change(rows::ENGINE_URL, " http://127.0.0.1:50022 ", &voice), Some(("voicevox_url", "http://127.0.0.1:50022".to_owned())));
        assert_eq!(text_change(rows::ENGINE_URL, "http://127.0.0.1:50021", &voice), None);
        assert_eq!(text_change(rows::MULTILINGUAL_VOICE, "", &voice), Some(("multilingual_voice", "none".to_owned())));
        assert_eq!(text_change(rows::MULTILINGUAL_VOICE, "ryan", &voice), None);
        // speech.cpp reads Japanese: no installed engine's address to change.
        assert_eq!(text_change(rows::ENGINE_URL, "http://127.0.0.1:1", &json!({ "japanese_engine": "speechcpp" })), None);
    }

    #[test]
    fn a_device_that_is_not_listed_stays_as_disconnected() {
        let _language = astarot_i18n::testing::use_language("en");
        let devices = vec![("speakers".to_owned(), "Speakers".to_owned())];
        let options = device_options(&devices, "gone", voice::SELECT_OUTPUT);
        assert_eq!(options[0], (String::new(), "Select an output".to_owned()));
        assert_eq!(options[1], ("speakers".to_owned(), "Speakers".to_owned()));
        assert_eq!(options[2], ("gone".to_owned(), "Disconnected: gone".to_owned()));
    }

    #[test]
    fn tts_uses_saved_enable_flags_without_renumbering_slots() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut targets = astarot_core::config::TargetLanguages::default();
        let tab = targets.tab_mut("1").unwrap();
        assert_eq!(translation_slots(tab)[0].1, "1 · English (United States)");
        tab.get_mut("1").unwrap().enable = false;
        tab.get_mut("3").unwrap().enable = true;
        let slots = translation_slots(tab);
        assert_eq!(slots[0], ("1".into(), "1 · Not set".into()));
        assert_eq!(slots[1], ("2".into(), "2 · Not set".into()));
        assert_eq!(slots[2], ("3".into(), "3 · English (United States)".into()));
    }
}
