//! Saved phrases: eight slots of text written once and sent again with one press, from the
//! slot's hotkey or from the control panel. The page of the settings that writes them, and what
//! sends them.
//!
//! The rules are the shipping app's (`SavedPhrases.tsx`, `savedPhrases.ts`,
//! `useSavedPhraseRecording.ts`, `SavedPhrasesController.tsx`):
//!
//! - The page and the sending exist only while the experimental feature `saved_phrases` is on.
//! - Each slot has its phrase, saved by itself (`/set/data/saved_phrases`, `{slot: {text}}`) on
//!   Enter or when the keyboard leaves it: one line of at most [`MAX_CHARS`] characters.
//! - Each slot may have audio that plays in place of reading the phrase aloud: a WAV file chosen
//!   with the system's picker (`/run/import_saved_phrases_audio`, the core keeps a copy), or the
//!   phrase read aloud and recorded (`/run/record_saved_phrases_audio`, asked again every half
//!   second while it runs and stopped with `/run/stop_saved_phrases_recording`). Remove takes it
//!   away (`/run/remove_saved_phrases_audio`). Nothing records by itself.
//! - Each slot has a hotkey (the slot's id in `HOTKEYS`). The hotkeys are paused while the page
//!   is shown, as on the Hotkeys page.
//! - A phrase is sent as typed text is (`/run/send_message_box`), naming its slot when it has
//!   audio. A slot with audio and no words plays its audio alone (`/run/play_saved_phrases_audio`),
//!   and a refusal of that is told. A slot with neither is told to be empty.
//!
//! The page changes nothing by being shown.

use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::{hotkeys as hotkeys_text, saved_phrases as text};
use astarot_i18n::keys::cpui::settings::{hotkeys, saved_phrases as own_text};
use astarot_i18n::keys::path_picker;
use astarot_i18n::{Key, tr};
use astarot_platform::{DialogKey, DialogOutcome, DialogService, FileFilter, HotkeyService, PickKind, PickRequest};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::hotkeys_page::HotkeysPage;
use crate::message_box::CHATBOX_MAX_LENGTH;
use crate::notices::{Notice, NoticeTone};
use crate::setting_rows::{TextSpec, Texts, Writes, said_under, text_field};
use crate::settings_frame::{PageUi, sections};

/// The slots, as the core names them (`SAVED_PHRASE_IDS`).
pub const SLOTS: [&str; 8] =
    ["saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4", "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8"];
/// The longest phrase the core keeps, in characters.
pub const MAX_CHARS: usize = 500;
/// The longest audio a slot takes, in seconds.
pub const AUDIO_MAX_SECONDS: u32 = 30;
/// The longest label of a phrase's button on the control panel, in characters.
pub const LABEL_MAX_CHARS: usize = 80;
/// How often a recording is asked about while it runs.
pub const RECORDING_EVERY: Duration = Duration::from_millis(500);

/// The audio refusals that have words of their own (`config_page.saved_phrases.audio.errors`).
const AUDIO_ERRORS: [&str; 12] = [
    "saved_phrases_off",
    "saved_phrase_audio_request_invalid",
    "saved_phrase_audio_unreadable",
    "saved_phrase_audio_unsupported",
    "saved_phrase_audio_empty",
    "saved_phrase_audio_too_long",
    "saved_phrase_audio_too_large",
    "saved_phrase_audio_write_failed",
    "saved_phrase_audio_missing",
    "saved_phrase_audio_muted",
    "saved_phrase_audio_speech_off",
    "saved_phrase_audio_stopped",
];

/// Whether the Saved phrases feature is on.
pub fn is_on(config: &Config) -> bool {
    config.read_json(keys::EXPERIMENTAL_FEATURES).get("saved_phrases").and_then(Value::as_bool).unwrap_or(false)
}

/// The slot's number, 1 to 8, for a slot's id.
pub fn slot_number(id: &str) -> Option<usize> {
    SLOTS.iter().position(|slot| *slot == id).map(|index| index + 1)
}

/// What a slot's audio is.
#[derive(Debug, Clone, PartialEq)]
pub enum Audio {
    /// A file the user chose: its name and how long it plays.
    File { name: String, ms: u64 },
    /// The phrase recorded: the words it said and whether the voice changer converted it.
    Recording { text: String, converted: bool, ms: u64 },
}

impl Audio {
    fn seconds(&self) -> String {
        let ms = match self {
            Audio::File { ms, .. } | Audio::Recording { ms, .. } => *ms,
        };
        format!("{:.1}", ms.max(100) as f64 / 1000.0)
    }
}

/// A slot as the core keeps it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Slot {
    pub text: String,
    pub audio: Option<Audio>,
}

/// Each slot as saved, in order.
pub fn slots(config: &Config) -> Vec<Slot> {
    let saved = config.read_json(keys::SAVED_PHRASES);
    SLOTS.iter().map(|id| slot_of(&saved, id)).collect()
}

/// The slot `id` of a saved `SAVED_PHRASES`.
pub fn slot_of(saved: &Value, id: &str) -> Slot {
    let slot = &saved[id];
    let text = slot["text"].as_str().unwrap_or_default().to_owned();
    let audio = &slot["audio"];
    let ms = audio["ms"].as_u64();
    let audio = match (audio["file"].as_str(), audio["source"].as_str(), ms) {
        (Some(_), Some("file"), Some(ms)) => audio["name"].as_str().map(|name| Audio::File { name: name.to_owned(), ms }),
        (Some(_), Some("recording"), Some(ms)) => match (audio["text"].as_str(), audio["converted"].as_bool()) {
            (Some(said), Some(converted)) => Some(Audio::Recording { text: said.to_owned(), converted, ms }),
            _ => None,
        },
        _ => None,
    };
    Slot { text, audio }
}

/// Why the core would refuse a phrase, as a key of the page's words; none when it takes it: one
/// line of at most [`MAX_CHARS`] characters.
pub fn phrase_problem(text: &str) -> Option<Key> {
    if text.chars().any(astarot_core::config::schema::breaks_a_line) {
        return Some(text::errors::LINE_BREAK);
    }
    (text.chars().count() > MAX_CHARS).then_some(text::errors::TOO_LONG)
}

/// What the control panel shows of a phrase: one line, at most [`LABEL_MAX_CHARS`] characters,
/// cut with an ellipsis.
pub fn label_of(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let characters: Vec<char> = line.chars().collect();
    if characters.len() <= LABEL_MAX_CHARS {
        return line;
    }
    let cut: String = characters[..LABEL_MAX_CHARS - 1].iter().collect();
    format!("{}…", cut.trim_end())
}

/// What the control panel's button shows of a slot: its words, or, for a slot with audio and no
/// words, the name of its file or the words it was recorded from.
pub fn button_label(slot: &Slot) -> String {
    if !slot.text.trim().is_empty() {
        return label_of(&slot.text);
    }
    match &slot.audio {
        Some(Audio::File { name, .. }) => label_of(name),
        Some(Audio::Recording { text, .. }) => label_of(text),
        None => String::new(),
    }
}

/// The words of an audio refusal's code.
fn audio_error_words(code: &str) -> String {
    let known = AUDIO_ERRORS.contains(&code);
    let key = Key::find(&format!("config_page.saved_phrases.audio.errors.{}", if known { code } else { "failed" }));
    key.map(|key| key.message().arg("max", AUDIO_MAX_SECONDS.to_string()).to_string()).unwrap_or_else(|| code.to_owned())
}

/// The words of a recording's failure.
fn recording_error_words(code: &str) -> String {
    match Key::find(&format!("config_page.saved_phrases.audio.recording_errors.{code}")).filter(|key| code != "failed" && key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => text::audio::recording_errors::FAILED.message().arg("code", code.to_owned()).to_string(),
    }
}

/// What the page knows of the recording.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recording {
    /// The slot being recorded, or whose recording was asked for and not answered yet.
    pub slot: Option<&'static str>,
    /// The stage the core says: `speaking`, `converting` or `saving`; none while it is asked.
    pub stage: Option<String>,
    /// Why the last recording of a slot failed, in words, with the slot.
    pub failed: Option<(&'static str, String)>,
    /// The run of the last recording the core told the end of.
    last_run: Option<u64>,
}

impl Recording {
    /// Takes the core's `{state, slot, stage, last_run, last_slot, outcome, error_code}`.
    fn take(&mut self, status: &Value) {
        let slot = |value: &Value| value.as_str().and_then(|slot| SLOTS.iter().copied().find(|known| *known == slot));
        if status["state"] == "recording" {
            self.slot = slot(&status["slot"]).or(self.slot);
            self.stage = status["stage"].as_str().map(str::to_owned);
            return;
        }
        self.slot = None;
        self.stage = None;
        let run = status["last_run"].as_u64();
        if run.is_some() && run != self.last_run {
            self.last_run = run;
            if status["outcome"] == "failed"
                && let Some(slot) = slot(&status["last_slot"])
            {
                let code = status["error_code"].as_str().unwrap_or("failed");
                self.failed = Some((slot, recording_error_words(code)));
            }
        }
    }
}

/// The picker of a slot's audio.
fn picker(slot: &str) -> DialogKey {
    DialogKey::new(format!("saved-phrase-audio-{slot}"))
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct SavedPhrasesPage {
    details_open: bool,
    writes: Writes,
    texts: Texts,
    /// The recording: asked for, run, and asked about while it runs.
    recording: Recording,
    record: RequestSlot,
    status_read: RequestSlot,
    status_asked: Option<Instant>,
    /// A change of a slot's audio on its way (a file chosen, a removal), with its slot.
    audio_change: Option<(&'static str, RequestSlot)>,
    /// Why the last change of a slot's audio was refused, in words, with the slot.
    audio_problem: Option<(&'static str, String)>,
    /// The picker was not there when asked.
    picker_missing: bool,
    /// A recording pressed for while the slot's phrase was being saved: it starts once the
    /// core has saved the phrase, so that it reads the words just typed.
    record_after_save: Option<&'static str>,
}

impl SavedPhrasesPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the page knows of the recording.
    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    /// Once a frame while the page is shown: takes the core's answers and a file chosen in the
    /// picker, and asks how a recording goes while one runs. Returns how long until the next ask.
    pub fn poll(&mut self, link: &CoreLink, dialogs: &dyn DialogService, now: Instant) -> Option<Duration> {
        // A core that has ended answers nothing more: a recording it ran has ended with it, and
        // nothing is asked of it again.
        if link.exit_code().is_some() {
            self.recording.slot = None;
            self.recording.stage = None;
            self.record.cancel();
            self.status_read.cancel();
            self.audio_change = None;
            self.record_after_save = None;
            return None;
        }
        self.writes.poll(link);
        // A recording that waited for its phrase's save starts once the core has saved it, and
        // not at all when it refused it or the words were not sent.
        if let Some(slot) = self.record_after_save
            && !self.writes.is_pending(slot)
            && !self.texts.is_changed(slot)
        {
            self.record_after_save = None;
            if self.writes.refusal(slot).is_none() && self.texts.problem(slot).is_none() && self.recording.slot.is_none() {
                self.start_recording(link, slot);
            }
        } else if let Some(slot) = self.record_after_save
            && !self.writes.is_pending(slot)
            && self.texts.problem(slot).is_some()
        {
            self.record_after_save = None;
        }
        for slot in SLOTS {
            match dialogs.take_outcome(&picker(slot)) {
                Some(DialogOutcome::Picked(paths)) => {
                    if let Some(path) = paths.first() {
                        self.change_audio(link, slot, "import_saved_phrases_audio", json!({ "slot": slot, "path": path.to_string_lossy() }));
                    }
                }
                Some(DialogOutcome::Unavailable) => self.picker_missing = true,
                Some(DialogOutcome::Cancelled) | None => {}
            }
        }
        self.take_audio_answer(link);
        if let Some(reply) = self.record.poll(link) {
            match &reply.outcome {
                Ok(status) => self.recording.take(status),
                Err(error) => {
                    let slot = self.recording.slot.take();
                    let code = error.error_code().unwrap_or("failed");
                    if let Some(slot) = slot {
                        self.recording.failed = Some((slot, recording_error_words(code)));
                    }
                }
            }
        }
        if let Some(reply) = self.status_read.poll(link)
            && let Ok(status) = &reply.outcome
        {
            self.recording.take(status);
        }
        // A recording that waits for its phrase's save is looked at again in the next frame: the
        // field takes the saved text there, and the recording can start.
        if self.record_after_save.is_some() {
            return Some(Duration::from_millis(50));
        }
        // Asked about only while it runs.
        if self.recording.slot.is_none() || self.record.is_pending() {
            return None;
        }
        let due = self.status_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= RECORDING_EVERY);
        if due && !self.status_read.is_pending() {
            self.status_asked = Some(now);
            self.status_read.send(link, &endpoint::get_data("saved_phrases_recording"), None);
        }
        Some(RECORDING_EVERY)
    }

    /// Whether a change still waits for the core's answer: a phrase's words, or its audio taken
    /// in or removed.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.take_audio_answer(link);
        self.writes.has_pending() || self.audio_change.is_some()
    }

    /// Takes the answer to the audio taken in or removed, and why it failed.
    fn take_audio_answer(&mut self, link: &CoreLink) {
        if let Some((slot, change)) = &mut self.audio_change
            && let Some(reply) = change.poll(link)
        {
            if let Err(error) = &reply.outcome {
                self.audio_problem = Some((slot, audio_error_words(error.error_code().unwrap_or("failed"))));
            }
            self.audio_change = None;
        }
    }

    /// The page is no longer shown: a phrase typed and not saved yet is saved now, as when the
    /// keyboard leaves its field. A recording that waited for that save does not start: only
    /// this page shows that the microphone records, and its Stop.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        self.record_after_save = None;
        for (id, typed) in self.texts.take_left() {
            let _ = config;
            self.save_text(id, &typed, link);
        }
    }

    fn save_text(&mut self, id: &'static str, typed: &str, link: Option<&CoreLink>) {
        if let Some(problem) = phrase_problem(typed) {
            self.texts.set_problem(id, Some(problem.message().arg("max", MAX_CHARS.to_string()).to_string()));
            return;
        }
        let Some(link) = link else { return };
        let mut change = serde_json::Map::new();
        change.insert(id.to_owned(), json!({ "text": typed }));
        if self.writes.send(link, id, &endpoint::set_data("saved_phrases"), Some(&Value::Object(change))) {
            self.texts.sent(id);
        }
    }

    fn start_recording(&mut self, link: &CoreLink, slot: &'static str) {
        self.recording.failed = None;
        self.audio_problem = None;
        self.recording.slot = Some(slot);
        self.recording.stage = None;
        self.record.send(link, &endpoint::run("record_saved_phrases_audio"), Some(&json!({ "slot": slot })));
    }

    fn change_audio(&mut self, link: &CoreLink, slot: &'static str, name: &str, data: Value) {
        if self.audio_change.is_some() || !link.is_ready() {
            return;
        }
        self.audio_problem = None;
        let mut change = RequestSlot::new();
        change.send(link, &endpoint::run(name), Some(&data));
        self.audio_change = Some((slot, change));
    }

    /// Draws the page. `hotkeys_page` draws each slot's key; the hotkeys are paused while the page
    /// is shown.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
        dialogs: &dyn DialogService,
        hotkeys_page: &mut HotkeysPage,
        hotkeys: &dyn HotkeyService,
    ) {
        hotkeys_page.pause(hotkeys);
        let ready = link.is_some_and(CoreLink::is_ready);
        let saved = slots(config);
        page.section(ui, sections::SAVED_PHRASES, |ui, page| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(own_text::LEAD.to_string()).text_color(theme.palette.text);
                let details = ui.toggle(&mut self.details_open, astarot_i18n::keys::cpui::PHRASE_DETAILS.to_string()).small().outline().response();
                page.tab_stop(&details);
                if self.details_open {
                    ui.text(tr!(own_text::LEAD_DETAILS, max = CHATBOX_MAX_LENGTH, seconds = AUDIO_MAX_SECONDS))
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.description_text);
                }
                crate::hotkeys_page::desktop_controls(ui, theme, page, hotkeys);
                if hotkeys.is_supported() {
                    status_readout(ui, theme, ReadoutTone::Info, &hotkeys_text::DISABLED_NOTICE.to_string());
                } else {
                    status_readout(ui, theme, ReadoutTone::Warning, &hotkeys::UNSUPPORTED.to_string());
                }
                if self.picker_missing {
                    status_readout(ui, theme, ReadoutTone::Warning, &path_picker::FILE_PICKER_UNAVAILABLE.to_string());
                }
                setting_group(ui, theme, &text::SECTION_LABEL.to_string(), |ui| {
                    for (index, id) in SLOTS.into_iter().enumerate() {
                        let number = index + 1;
                        let slot = &saved[index];
                        // Each slot's rows are named by its number, so each field has a name of
                        // its own.
                        let label = tr!(text::slot::LABEL, number = number).to_string();
                        let (mut focused, mut submitted) = (false, false);
                        setting_row_with_focus(ui, theme, &label, None, |ui| {
                            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                                let spec = TextSpec { id, name: &label, description: None, saved: &slot.text, width: None, disabled: !ready, pending: self.writes.is_pending(id) };
                                (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                                said_under(ui, theme, None, self.texts.problem(id).or(self.writes.refusal(id)));
                            });
                            focused
                        });
                        if let Some(typed) = self.texts.settle(id, &slot.text, focused, submitted) {
                            self.save_text(id, &typed, link);
                        }
                        self.audio_row(ui, theme, page, id, number, slot, link, ready, dialogs);
                        hotkeys_page.action_row(ui, theme, page, id, config, link, hotkeys);
                    }
                });
            });
        });
    }

    /// A slot's audio: what plays, and the buttons that choose a file, record and remove.
    #[allow(clippy::too_many_arguments)]
    fn audio_row(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        id: &'static str,
        number: usize,
        slot: &Slot,
        link: Option<&CoreLink>,
        ready: bool,
        dialogs: &dyn DialogService,
    ) {
        let label = tr!(text::audio::LABEL, number = number).to_string();
        let recording_here = self.recording.slot == Some(id) || self.record_after_save == Some(id);
        // A recording that runs, or waits for its phrase's save, in another slot.
        let recording_elsewhere = (self.recording.slot.is_some() && self.recording.slot != Some(id))
            || self.record_after_save.is_some_and(|slot| slot != id);
        let busy = self.audio_change.is_some() || self.record.is_pending();
        let status = if recording_here {
            match self.recording.stage.as_deref() {
                Some("speaking") => text::audio::stages::SPEAKING.to_string(),
                Some("converting") => text::audio::stages::CONVERTING.to_string(),
                Some("saving") => text::audio::stages::SAVING.to_string(),
                _ => text::audio::stages::PENDING.to_string(),
            }
        } else {
            match &slot.audio {
                None => text::audio::NONE.to_string(),
                Some(audio @ Audio::File { name, .. }) => tr!(text::audio::CHOSEN, name = name.as_str(), seconds = audio.seconds()).to_string(),
                Some(audio @ Audio::Recording { text: said, converted, .. }) => {
                    let recorded = if *converted {
                        tr!(text::audio::RECORDED_CONVERTED, seconds = audio.seconds()).to_string()
                    } else {
                        tr!(text::audio::RECORDED, seconds = audio.seconds()).to_string()
                    };
                    if said.trim() != slot.text.trim() { format!("{recorded} {}", text::audio::STALE) } else { recorded }
                }
            }
        };
        let problem = match (&self.audio_problem, &self.recording.failed) {
            (Some((slot, words)), _) if *slot == id => Some(words.clone()),
            (_, Some((slot, words))) if *slot == id && !recording_here => Some(words.clone()),
            _ => None,
        };
        setting_row_with_focus(ui, theme, &label, Some(&status), |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                ui.text(&status).text_size(theme.typography.description).text_color(theme.palette.description_text);
                ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                    let locked = !ready || busy || recording_here;
                    let choose_off = locked || !dialogs.is_available() || dialogs.is_pending(&picker(id));
                    let choose_words = path_picker::CHOOSE_FILE.to_string();
                    let choose = ui.button(&choose_words).small().outline().disabled(choose_off).aria_label([label.as_str(), choose_words.as_str()].join(": ")).aria_description(&status).response();
                    if !choose_off {
                        page.tab_stop(&choose);
                    }
                    focused |= choose.focused();
                    if choose.clicked() && !choose_off {
                        let request = PickRequest::new(PickKind::File).title(choose_words.clone()).filter(FileFilter::new("WAV", &["wav"]));
                        if dialogs.request(picker(id), request).is_err() && !dialogs.is_pending(&picker(id)) {
                            self.picker_missing = true;
                        }
                    }
                    if recording_here {
                        let stop_off = !ready || self.record.is_pending();
                        let stop = ui
                            .button(text::audio::STOP.to_string())
                            .small()
                            .outline()
                            .disabled(stop_off)
                            .aria_label(tr!(text::audio::STOP_FOR, number = number).to_string())
                            .aria_description(&status)
                            .response();
                        if !stop_off {
                            page.tab_stop(&stop);
                        }
                        focused |= stop.focused();
                        if stop.clicked() && !stop_off {
                            if self.record_after_save == Some(id) {
                                // Not started yet: it is only taken back.
                                self.record_after_save = None;
                            } else if let Some(link) = link {
                                link.send(&endpoint::run("stop_saved_phrases_recording"), None);
                            }
                        }
                    } else {
                        // Recording reads the phrase's words: a slot without them has nothing to
                        // record.
                        let record_off = !ready || busy || recording_elsewhere || slot.text.trim().is_empty();
                        let record = ui
                            .button(text::audio::RECORD.to_string())
                            .small()
                            .outline()
                            .disabled(record_off)
                            .aria_label(tr!(text::audio::RECORD_FOR, number = number).to_string())
                            .aria_description(&status)
                            .response();
                        if !record_off {
                            page.tab_stop(&record);
                        }
                        focused |= record.focused();
                        if record.clicked()
                            && !record_off
                            && let Some(link) = link
                        {
                            // The phrase typed and not saved yet is saved first: the recording
                            // reads the words the core has.
                            if self.writes.is_pending(id) || self.texts.is_changed(id) {
                                self.recording.failed = None;
                                self.record_after_save = Some(id);
                            } else {
                                self.start_recording(link, id);
                            }
                        }
                    }
                    if slot.audio.is_some() {
                        let remove = ui
                            .button(text::audio::REMOVE.to_string())
                            .small()
                            .outline()
                            .disabled(locked)
                            .aria_label(tr!(text::audio::REMOVE_FOR, number = number).to_string())
                            .aria_description(&status)
                            .response();
                        if !locked {
                            page.tab_stop(&remove);
                        }
                        focused |= remove.focused();
                        if remove.clicked()
                            && !locked
                            && let Some(link) = link
                        {
                            self.change_audio(link, id, "remove_saved_phrases_audio", json!({ "slot": id }));
                        }
                    }
                });
                said_under(ui, theme, None, problem.as_deref());
            });
            focused
        });
    }
}

/// Sends the saved phrases, for their hotkeys and the control panel's buttons.
#[derive(Default)]
pub struct PhraseSender {
    /// The plays of slots without words on their way, with their slot.
    plays: Vec<(&'static str, RequestSlot)>,
    count: u64,
}

impl PhraseSender {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends the slot `id`'s phrase as typed text, naming the slot when it has audio, or plays
    /// the audio of a slot without words. A slot with neither is told to be empty. Nothing is
    /// sent while the feature is off or the core is not ready. Answers whether something went.
    pub fn send(&mut self, config: &Config, link: &CoreLink, id: &str, notices: &mut crate::notices::Notices) -> bool {
        let Some(number) = slot_number(id) else { return false };
        if !is_on(config) || !link.is_ready() {
            return false;
        }
        let slot_id = SLOTS[number - 1];
        let slot = slot_of(&config.read_json(keys::SAVED_PHRASES), slot_id);
        if !slot.text.trim().is_empty() {
            // Kept by an older version that allowed it: a phrase that is not one line is not sent.
            if phrase_problem(&slot.text).is_some() {
                return false;
            }
            self.count += 1;
            let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            let mut request = json!({ "id": format!("cpui-phrase-{}-{}", since_epoch.as_millis(), self.count), "message": slot.text });
            if slot.audio.is_some() {
                request["saved_phrase"] = json!(slot_id);
            }
            link.send(&endpoint::run("send_message_box"), Some(&request));
            return true;
        }
        if slot.audio.is_some() {
            let mut play = RequestSlot::new();
            play.send(link, &endpoint::run("play_saved_phrases_audio"), Some(&json!({ "slot": slot_id })));
            self.plays.push((slot_id, play));
            return true;
        }
        notices.add(Notice {
            tone: NoticeTone::Warning,
            text: tr!(text::EMPTY_NOTICE, number = number).to_string(),
            key: "saved_phrase_empty".into(),
            sticky: false,
            replaces: None,
        });
        false
    }

    /// Takes the answers to the plays: a refusal is told, as nothing else shows that the press
    /// did nothing. A stop pressed before it played is not.
    pub fn poll(&mut self, link: &CoreLink, notices: &mut crate::notices::Notices) {
        self.plays.retain_mut(|(slot, play)| {
            let Some(reply) = play.poll(link) else { return play.is_pending() };
            if let Err(error) = &reply.outcome {
                let code = error.error_code().unwrap_or("failed");
                if code != "saved_phrase_audio_stopped" {
                    let reason = audio_error_words(code);
                    let number = slot_number(slot).unwrap_or(0);
                    notices.add(Notice {
                        tone: NoticeTone::Warning,
                        text: tr!(text::audio::PLAY_NOTICE, number = number, reason = reason.as_str()).to_string(),
                        key: "saved_phrase_audio".into(),
                        sticky: false,
                        replaces: None,
                    });
                }
            }
            false
        });
    }

    /// Whether a play still waits for its answer.
    pub fn is_waiting(&self) -> bool {
        !self.plays.is_empty()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slots_are_the_cores() {
        assert_eq!(SLOTS.to_vec(), astarot_core::config::schema::SAVED_PHRASE_IDS.to_vec());
        assert_eq!(slot_number("saved_phrase_3"), Some(3));
        assert_eq!(slot_number("saved_phrase_9"), None);
    }

    #[test]
    fn a_phrase_is_one_line_of_at_most_500_characters() {
        assert_eq!(phrase_problem("おはよう"), None);
        assert_eq!(phrase_problem(&"あ".repeat(500)), None);
        assert_eq!(phrase_problem(&"あ".repeat(501)), Some(text::errors::TOO_LONG));
        assert_eq!(phrase_problem("a\nb"), Some(text::errors::LINE_BREAK));
        assert_eq!(phrase_problem("a\tb"), Some(text::errors::LINE_BREAK));
        assert_eq!(phrase_problem("a\u{2028}b"), Some(text::errors::LINE_BREAK), "Unicode's line separator");
        assert_eq!(phrase_problem("a\u{2029}b"), Some(text::errors::LINE_BREAK), "and its paragraph separator");
    }

    #[test]
    fn the_panel_label_is_one_line_cut_with_an_ellipsis() {
        assert_eq!(label_of("  よろしく  お願いします "), "よろしく お願いします");
        let long = "あ".repeat(100);
        let label = label_of(&long);
        assert_eq!(label.chars().count(), 80);
        assert!(label.ends_with('…'));
    }

    #[test]
    fn a_slot_with_audio_and_no_words_is_named_by_its_audio_on_the_panel() {
        let words = Slot { text: "  やあ ".into(), audio: Some(Audio::File { name: "laughter.wav".into(), ms: 900 }) };
        assert_eq!(button_label(&words), "やあ", "its words where it has them");
        let file = Slot { text: String::new(), audio: Some(Audio::File { name: "laughter.wav".into(), ms: 900 }) };
        assert_eq!(button_label(&file), "laughter.wav");
        let recorded = Slot { text: " ".into(), audio: Some(Audio::Recording { text: "前の文".into(), converted: false, ms: 900 }) };
        assert_eq!(button_label(&recorded), "前の文");
    }

    #[test]
    fn a_slot_is_read_with_its_audio_as_the_core_keeps_it() {
        let saved = json!({
            "saved_phrase_1": { "text": "やあ", "audio": { "file": "a.wav", "source": "file", "name": "hello.wav", "ms": 1234 } },
            "saved_phrase_2": { "text": "", "audio": { "file": "b.wav", "source": "recording", "text": "前の文", "converted": true, "ms": 50 } },
            "saved_phrase_3": { "text": "x", "audio": { "file": "c.wav", "source": "file", "ms": 1 } },
        });
        assert_eq!(slot_of(&saved, "saved_phrase_1"), Slot { text: "やあ".into(), audio: Some(Audio::File { name: "hello.wav".into(), ms: 1234 }) });
        let second = slot_of(&saved, "saved_phrase_2");
        assert_eq!(second.audio, Some(Audio::Recording { text: "前の文".into(), converted: true, ms: 50 }));
        assert_eq!(second.audio.as_ref().map(Audio::seconds).as_deref(), Some("0.1"), "at least a tenth of a second");
        assert_eq!(slot_of(&saved, "saved_phrase_3").audio, None, "a file without its name is no audio");
        assert_eq!(slot_of(&saved, "saved_phrase_4"), Slot::default());
    }

    #[test]
    fn a_recordings_end_is_taken_once_and_its_failure_is_said_for_its_slot() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut recording = Recording::default();
        recording.take(&json!({ "state": "recording", "slot": "saved_phrase_2", "stage": "speaking", "last_run": null }));
        assert_eq!((recording.slot, recording.stage.as_deref()), (Some("saved_phrase_2"), Some("speaking")));
        recording.take(&json!({ "state": "idle", "last_run": 1, "last_slot": "saved_phrase_2", "outcome": "failed", "error_code": "saved_phrase_recording_speech_off" }));
        assert_eq!(recording.slot, None);
        let (slot, words) = recording.failed.clone().expect("said");
        assert_eq!(slot, "saved_phrase_2");
        assert!(words.starts_with("Turn on Text to speech"), "{words}");
        // The same end read again is not said again once it was cleared.
        recording.failed = None;
        recording.take(&json!({ "state": "idle", "last_run": 1, "last_slot": "saved_phrase_2", "outcome": "failed", "error_code": "x" }));
        assert_eq!(recording.failed, None);
        // A code without words of its own is said with the code.
        recording.take(&json!({ "state": "idle", "last_run": 2, "last_slot": "saved_phrase_1", "outcome": "failed", "error_code": "odd_code" }));
        assert!(recording.failed.expect("said").1.contains("odd_code"));
    }
}
