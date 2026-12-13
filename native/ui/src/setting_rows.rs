//! Rows of the settings that show a value the core keeps and ask the core to change it.
//!
//! The rules are the ones the shipping app's settings follow (`useSettingsLogics.ts`):
//!
//! - A row shows the saved value as it is now. It is read from the settings each frame, so a
//!   change another screen made shows without a request.
//! - A press asks the core for the change by the setting's endpoint, and the row takes no other
//!   press until the core has answered. Drawing a row sends nothing.
//! - A refusal is said under the row, in the words of its code, until the row is changed again.
//!   The row then shows the saved value again, which is what the core kept.
//!
//! [`Writes`] keeps the changes on their way and what was refused; the row functions draw one
//! row each with it.

use std::collections::HashMap;

use astarot_i18n::{Key, errors, tr};
use cpui::{Response, Ui};
use segal_cpui::{ReadoutTone, RowDescription, SegalTheme, SwitchOptions, lead_description, scaled_switch, setting_row_with_focus, setting_row_with_lead, status_readout};
use serde_json::Value;

use crate::core_link::{CoreError, CoreLink, RequestSlot, endpoint};
use crate::settings_frame::PageUi;

/// Why the core refused a change, in words: the notice of its code where it has one that needs
/// no value, else the general words with the code to report.
pub fn refusal_words(error: &CoreError, endpoint: &str) -> String {
    let code = error.error_code().unwrap_or_default();
    match errors::notice_key(code).filter(|key| key.variables().is_empty()) {
        Some(key) => key.to_string(),
        None => errors::unexpected_error_key().message().arg("code", if code.is_empty() { endpoint } else { code }).to_string(),
    }
}

/// The code of the core's refusal of an address of a server while a key is saved for it: the key
/// is to be entered again with the new address.
pub const CREDENTIAL_REENTRY_REQUIRED: &str = "CREDENTIAL_REENTRY_REQUIRED";

/// The changes of a page's rows on their way to the core, and what the core refused.
#[derive(Default)]
pub struct Writes {
    /// One request for each row that waits for its answer, by the row's id.
    pending: Vec<(&'static str, RequestSlot)>,
    /// What the core refused of a row's last change, in words.
    refusals: HashMap<&'static str, String>,
    /// The code of what the core refused of a row's last change, where it gave one.
    codes: HashMap<&'static str, String>,
    /// The rows whose change was answered and whose page has not looked yet
    /// ([`Self::take_ended`]).
    ended: Vec<&'static str>,
}

impl Writes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Once a frame: takes the answers that came. A row whose request is gone without an answer
    /// (the link was replaced under it) is free again. Answers whether a row's wait ended.
    pub fn poll(&mut self, link: &CoreLink) -> bool {
        let before = self.pending.len();
        let (refusals, codes, ended) = (&mut self.refusals, &mut self.codes, &mut self.ended);
        self.pending.retain_mut(|(id, slot)| match slot.poll(link) {
            Some(reply) => {
                if let Err(error) = &reply.outcome {
                    refusals.insert(*id, refusal_words(error, &reply.endpoint));
                    if let Some(code) = error.error_code() {
                        codes.insert(*id, code.to_owned());
                    }
                }
                if !ended.contains(id) {
                    ended.push(*id);
                }
                false
            }
            None => slot.is_pending(),
        });
        self.pending.len() != before
    }

    /// Asks the core for a change of the row `id`. Not sent while the core is not ready or the
    /// row's last change still waits. True when it was sent.
    pub fn send(&mut self, link: &CoreLink, id: &'static str, endpoint: &str, data: Option<&Value>) -> bool {
        if !link.is_ready() || self.is_pending(id) {
            return false;
        }
        self.clear_refusal(id);
        let mut slot = RequestSlot::new();
        slot.send(link, endpoint, data);
        self.pending.push((id, slot));
        true
    }

    /// Whether the core has answered a change of the row since this was last asked, saved or
    /// refused: once for each answer. For a row whose value is not in the settings and is read
    /// again after a change. It tells of an answer however short the wait was, also one that
    /// came and was taken between two frames.
    pub fn take_ended(&mut self, id: &str) -> bool {
        let before = self.ended.len();
        self.ended.retain(|row| *row != id);
        self.ended.len() != before
    }

    /// Whether any row's change still waits for the core's answer.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether the row's change still waits for the core's answer.
    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.iter().any(|(row, _)| *row == id)
    }

    /// A different control has accepted a new choice for this row.
    pub(crate) fn clear_refusal(&mut self, id: &str) {
        self.refusals.remove(id);
        self.codes.remove(id);
    }

    /// Why the row's last change was refused, until its next change.
    pub fn refusal(&self, id: &str) -> Option<&str> {
        self.refusals.get(id).map(String::as_str)
    }

    /// The code of the row's last refusal, where the core gave one, until its next change.
    pub fn refusal_code(&self, id: &str) -> Option<&str> {
        self.codes.get(id).map(String::as_str)
    }

    /// Takes a refusal as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn refuse_for_test(&mut self, id: &'static str, words: &str) {
        self.refusals.insert(id, words.to_owned());
    }

    /// Takes a change of the row as sent and not yet answered, for a screen drawn without a core.
    /// As [`Self::send`] does, it takes away the row's last refusal.
    #[doc(hidden)]
    pub fn hold_for_test(&mut self, id: &'static str) {
        self.clear_refusal(id);
        self.pending.push((id, RequestSlot::new()));
    }

    /// Takes the core's answer to a change held by [`Self::hold_for_test`] as given: saved, or
    /// refused with `refused`.
    #[doc(hidden)]
    pub fn answer_for_test(&mut self, id: &'static str, refused: Option<&str>) {
        self.pending.retain(|(row, _)| *row != id);
        if let Some(words) = refused {
            self.refusals.insert(id, words.to_owned());
        }
        if !self.ended.contains(&id) {
            self.ended.push(id);
        }
    }
}

/// A row with one switch: a setting that is on or off.
pub struct SwitchRow<'a> {
    /// The row's id among the settings the search finds ([`SETTINGS`](crate::settings_frame::SETTINGS)).
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The saved value.
    pub on: bool,
    /// The setting's name in its endpoints (`/set/enable/<name>`, `/set/disable/<name>`).
    pub name: &'static str,
    /// Why the setting cannot be changed now, in words: said under the switch, which takes no
    /// press meanwhile.
    pub blocked: Option<&'a str>,
}

/// A row with one switch whose name is followed by a sentence that stays on screen: what the
/// setting sends out of the PC, or what turning it on changes beyond the switch (`DESIGN.md`).
/// The details are the hint after that sentence, not after the name.
pub struct LeadSwitchRow<'a> {
    /// The row's id among the settings the search finds ([`SETTINGS`](crate::settings_frame::SETTINGS)).
    pub id: &'static str,
    pub label: Key,
    /// The sentence under the name, read before the switch is pressed.
    pub lead: Key,
    /// The hint after the sentence.
    pub details: Key,
    /// The saved value.
    pub on: bool,
    /// The setting's name in its endpoints (`/set/enable/<name>`, `/set/disable/<name>`).
    pub name: &'static str,
    /// Why the setting cannot be changed now, in words: said under the switch, which takes no
    /// press meanwhile.
    pub blocked: Option<&'a str>,
}

/// What a row with a switch says beside the switch.
enum SwitchWords {
    /// The row's description, as the hint of its name.
    Hint(Option<String>),
    /// A sentence that stays on screen under the name, with the details as its hint.
    Lead { lead: String, details: String },
}

/// Draws a row with a switch. A press asks the core for the other value.
pub fn switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: SwitchRow<'_>) {
    let words = SwitchWords::Hint(row.description.map(|key| key.to_string()));
    draw_switch_row(ui, theme, page, writes, link, row, words);
}

/// Draws a row with a switch and a sentence under its name ([`setting_row_with_lead`]). The
/// switch is described by the sentence, then the details. A press asks the core for the other
/// value.
pub fn switch_row_with_lead(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: LeadSwitchRow<'_>) {
    let words = SwitchWords::Lead { lead: row.lead.to_string(), details: row.details.to_string() };
    let row = SwitchRow { id: row.id, label: row.label, description: None, on: row.on, name: row.name, blocked: row.blocked };
    draw_switch_row(ui, theme, page, writes, link, row, words);
}

/// Draws a row with a switch that says `words` beside it; the row's own description is not read.
fn draw_switch_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &mut Writes, link: Option<&CoreLink>, row: SwitchRow<'_>, words: SwitchWords) {
    let label = row.label.to_string();
    // What the switch tells assistive technology: the hint's words, or the sentence, then the
    // details.
    let described = match &words {
        SwitchWords::Hint(description) => description.clone(),
        SwitchWords::Lead { lead, details } => Some(lead_description(lead, details)),
    };
    let ready = link.is_some_and(CoreLink::is_ready);
    let disabled = !ready || writes.is_pending(row.id) || row.blocked.is_some();
    let mut pressed = false;
    let control = |ui: &mut Ui<'_>| {
        let mut focused = false;
        ui.column().w_fill().items_end().gap(theme.spacing.xsmall).children(|ui| {
            let mut shown = row.on;
            let response = scaled_switch(ui, theme, &mut shown, "", SwitchOptions { disabled, name: Some(&label), description: described.as_deref(), ..SwitchOptions::default() });
            land(ui, page, row.id, &response, disabled);
            pressed = response.changed();
            focused = response.focused();
            said_under(ui, theme, row.blocked, writes.refusal(row.id));
        });
        focused
    };
    match &words {
        SwitchWords::Hint(description) => setting_row_with_focus(ui, theme, &label, description.as_deref(), control),
        SwitchWords::Lead { lead, details } => setting_row_with_lead(ui, theme, &label, lead, details, control),
    }
    if pressed
        && !disabled
        && let Some(link) = link
    {
        writes.send(link, row.id, &endpoint::set_enabled(row.name, !row.on), None);
        ui.request_repaint();
    }
}

/// Tells the page of a row's control: what a search result leads to and a stop of Tab, unless it
/// takes no keyboard now.
pub fn land(ui: &mut Ui<'_>, page: &mut PageUi<'_>, id: &str, control: &Response, disabled: bool) {
    if !disabled {
        page.reveal_target(ui, id, control);
    }
}

/// Under a row's control: why it cannot be changed now, and what the core refused of its last
/// change.
pub fn said_under(ui: &mut Ui<'_>, theme: &SegalTheme, blocked: Option<&str>, refusal: Option<&str>) {
    // A reason without words still blocks the row; nothing is said for it.
    if let Some(why) = blocked.filter(|why| !why.is_empty()) {
        status_readout(ui, theme, ReadoutTone::Warning, why);
    }
    if let Some(refusal) = refusal {
        status_readout(ui, theme, ReadoutTone::Failed, refusal);
    }
}

/// A row with one button that asks the core to do something once, such as putting a thing back
/// where it was.
pub struct ButtonRow<'a> {
    /// The row's id among the settings the search finds.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// What the button says.
    pub button: Key,
    /// Why it cannot be pressed now, in words.
    pub blocked: Option<&'a str>,
}

/// Draws a row with a button. Answers whether it was pressed: its host sends what it does, with
/// [`Writes::send`] under the row's id, so that the row waits for the answer and says a refusal.
pub fn button_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, writes: &Writes, ready: bool, row: ButtonRow<'_>) -> bool {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let disabled = !ready || writes.is_pending(row.id) || row.blocked.is_some();
    let mut pressed = false;
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            // The button's own words say what it does; its name adds what it does it to.
            let words = row.button.to_string();
            let said = [label.as_str(), words.as_str()].join(": ");
            let response = ui.button(&words).small().outline().disabled(disabled).aria_label(&said).row_description(description.as_deref()).response();
            land(ui, page, row.id, &response, disabled);
            pressed = response.clicked() && !disabled;
            focused = response.focused();
            said_under(ui, theme, row.blocked, writes.refusal(row.id));
        });
        focused
    });
    pressed
}

/// A row that leads to another page of the settings: what is set there, and the button that
/// opens it. Answers whether the button was pressed.
pub fn page_pointer(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, label: &str, description: Option<&str>, action: &str) -> bool {
    let mut pressed = false;
    setting_row_with_focus(ui, theme, label, description, |ui| {
        // The button says where it leads; its row says what is set there.
        let said = [label, action].join(": ");
        let response = ui.button(action).small().outline().aria_label(&said).row_description(description).response();
        page.tab_stop(&response);
        pressed = response.clicked();
        response.focused()
    });
    pressed
}

/// The values of a page's sliders that are not the saved ones: what a slider shows while it is
/// held, before it is let go.
#[derive(Debug, Default)]
pub struct Sliders {
    held: HashMap<&'static str, i64>,
}

impl Sliders {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the slider is held now, or was in the last frame.
    pub fn is_held(&self, id: &str) -> bool {
        self.held.contains_key(id)
    }

    /// The value the slider holds while it is held, before it is let go.
    pub fn held(&self, id: &str) -> Option<i64> {
        self.held.get(id).copied()
    }

    /// Forgets what was held: the page is no longer shown.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// Forgets what one slider holds: it is no longer drawn, and a value it held is not saved
    /// when it is drawn again.
    pub fn forget(&mut self, id: &str) {
        self.held.remove(id);
    }
}

/// A row with one slider: a setting that is a number in a range.
pub struct SliderRow<'a> {
    /// The row's id: among the settings the search finds, and among its page's sliders.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The value to show while the slider is not held: the saved one, or the one sent while the
    /// core has not answered.
    pub value: i64,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    /// The value in words, as it is shown beside the slider and read by assistive technology.
    pub said: &'a dyn Fn(i64) -> String,
    /// Whether the slider takes no change now: the core is not ready, or a change is on its way.
    pub disabled: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a slider. Answers the value to save, once: when the slider is let go on a
/// value other than the one shown before, or at once for a step by the keyboard or by assistive
/// technology, which holds nothing (DESIGN.md). Its host sends the change.
pub fn slider_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, sliders: &mut Sliders, row: SliderRow<'_>) -> Option<i64> {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let mut save = None;
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                let spec = SliderSpec { id: row.id, name: &label, description: description.as_deref(), value: row.value, min: row.min, max: row.max, step: row.step, said: row.said, disabled: row.disabled };
                let slid = slider_field(ui, page, sliders, spec);
                focused = slid.focused;
                save = slid.save;
                ui.text((row.said)(slid.shown)).text_color(theme.palette.secondary_text);
            });
            said_under(ui, theme, None, row.refusal);
        });
        focused
    });
    save
}

/// One slider of a page's [`Sliders`].
pub struct SliderSpec<'a> {
    /// The slider's id among its page's sliders: the row's id for a row with one slider.
    pub id: &'static str,
    /// The slider's name for assistive technology.
    pub name: &'a str,
    /// The description of the slider's row, which the slider carries for assistive technology.
    pub description: Option<&'a str>,
    /// The value to show while the slider is not held.
    pub value: i64,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    /// The value in words, as assistive technology reads it.
    pub said: &'a dyn Fn(i64) -> String,
    pub disabled: bool,
}

/// What a slider did in a frame.
pub struct Slid {
    pub focused: bool,
    /// The value it shows now: the held one while it is held.
    pub shown: i64,
    /// The value to save, once: when it is let go on another value than the one shown before,
    /// or at once for a step that holds nothing.
    pub save: Option<i64>,
}

/// Draws a slider, for a row that holds more than the slider. Its host sends the change.
pub fn slider_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, sliders: &mut Sliders, spec: SliderSpec<'_>) -> Slid {
    let saved = spec.value.clamp(spec.min, spec.max);
    let mut shown = sliders.held.get(spec.id).copied().unwrap_or(saved);
    let said = (spec.said)(shown);
    let response = ui.slider(&mut shown, spec.min..=spec.max).step(spec.step).disabled(spec.disabled).aria_label(spec.name).aria_value(&said).row_description(spec.description).response();
    land(ui, page, spec.id, &response, spec.disabled);
    if response.changed() {
        sliders.held.insert(spec.id, shown);
        // The words for the value were made before the slider took the change.
        ui.request_repaint();
    }
    let focused = response.focused();
    if response.pressed() {
        return Slid { focused, shown, save: None };
    }
    // Let go, or stepped without being held: saved when it is another value.
    let save = sliders.held.remove(spec.id).filter(|value| *value != saved && !spec.disabled);
    Slid { focused, shown, save }
}

/// A row with one choice among a few.
pub struct ChoiceRow<'a> {
    /// The row's id among the settings the search finds.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The choice to show: the saved one.
    pub value: &'a str,
    /// The choices: what is saved, and what is shown.
    pub options: &'a [(String, String)],
    /// Whether the row takes no change now.
    pub disabled: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a select. Answers the choice to save when another one was chosen. Its host
/// sends the change.
pub fn choice_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, row: ChoiceRow<'_>) -> Option<String> {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let mut chosen = row.value.to_owned();
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        let mut focused = false;
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            let response = ui.select(&mut chosen, row.options).w_fill().disabled(row.disabled).aria_label(&label).row_description(description.as_deref()).response();
            land(ui, page, row.id, &response, row.disabled);
            focused = response.focused();
            said_under(ui, theme, None, row.refusal);
        });
        focused
    });
    (chosen != row.value && !row.disabled).then_some(chosen)
}

/// What the text fields of a page hold while they are typed into.
///
/// The rules are the shipping app's for a text or a number entry (`useSettingsLogics.ts`): what
/// is typed is saved on Enter and when the keyboard leaves the field, a text that is the saved
/// one sends nothing, and Escape puts the saved text back. A text its page's check refuses is
/// not sent, and the reason is said under the field until it is typed over or given up.
#[derive(Debug, Default)]
pub struct Texts {
    fields: HashMap<&'static str, TextField>,
}

#[derive(Debug, Default)]
struct TextField {
    text: String,
    /// The saved value the text was last taken from.
    taken: Option<String>,
    /// Whether the field, or a control that stands with it, had the keyboard in the last frame.
    focused: bool,
    /// Why what is typed was not sent, in words.
    problem: Option<String>,
    /// Whether the text was sent and its answer was not taken into the field yet.
    sent: bool,
}

impl Texts {
    pub fn new() -> Self {
        Self::default()
    }

    /// After a field was drawn: the text to save, when Enter was pressed in it or the keyboard
    /// left it (`focused` is whether the field or a control that stands with it has the
    /// keyboard now) and the text is not the saved one.
    pub fn settle(&mut self, id: &'static str, saved: &str, focused: bool, submitted: bool) -> Option<String> {
        let field = self.fields.entry(id).or_default();
        let left = std::mem::replace(&mut field.focused, focused) && !focused;
        if !(submitted || left) {
            return None;
        }
        field.problem = None;
        // Leaving a field sends only what was typed into it: a field that kept the value it
        // took sends nothing, also when the core saved another value meanwhile. Enter sends
        // what the field holds when it differs from the saved value.
        let edited = field.taken.as_deref() != Some(field.text.as_str());
        ((submitted || edited) && field.text != saved).then(|| field.text.clone())
    }

    /// The text was sent: once the core has answered, the field takes the saved value again,
    /// also while it has the keyboard. After a refusal that is the value from before.
    pub fn sent(&mut self, id: &'static str) {
        self.fields.entry(id).or_default().sent = true;
    }

    /// Says under the field why its text was not sent, or stops saying it.
    pub fn set_problem(&mut self, id: &'static str, words: Option<String>) {
        self.fields.entry(id).or_default().problem = words;
    }

    /// Why the field's text was not sent.
    pub fn problem(&self, id: &str) -> Option<&str> {
        self.fields.get(id).and_then(|field| field.problem.as_deref())
    }

    /// Puts a text into the field, as if it was typed: a path a picker chose.
    pub fn put(&mut self, id: &'static str, text: &str) {
        let field = self.fields.entry(id).or_default();
        field.text = text.to_owned();
        field.problem = None;
    }

    /// What the field holds now.
    pub fn text(&self, id: &str) -> Option<&str> {
        self.fields.get(id).map(|field| field.text.as_str())
    }

    /// Whether the field holds another text than the saved one it was last given: it was typed
    /// into, or a picker's choice was put into it.
    pub fn is_changed(&self, id: &str) -> bool {
        self.fields.get(id).is_some_and(|field| field.taken.as_deref() != Some(field.text.as_str()))
    }

    /// One field is no longer drawn while its page is: it gives up the keyboard, and what was
    /// typed into it is dropped for the saved value.
    pub fn forget(&mut self, id: &str) {
        self.fields.remove(id);
    }

    /// The page is no longer shown: the fields that had the keyboard and were changed, with what
    /// they hold. The page saves them as when the keyboard leaves a field, since a field that
    /// is not drawn cannot notice that it left. A field that only had the keyboard sends
    /// nothing, as on leaving it.
    pub fn take_left(&mut self) -> Vec<(&'static str, String)> {
        let mut left = Vec::new();
        for (id, field) in &mut self.fields {
            if std::mem::take(&mut field.focused) && field.taken.as_deref() != Some(field.text.as_str()) {
                left.push((*id, field.text.clone()));
            }
        }
        left.sort_by_key(|(id, _)| *id);
        left
    }
}

/// One text field of a page's [`Texts`].
pub struct TextSpec<'a> {
    /// The field's id among its page's texts: the row's id for a row with one field.
    pub id: &'static str,
    /// The field's name for assistive technology.
    pub name: &'a str,
    /// The description of the field's row, which the field carries for assistive technology.
    pub description: Option<&'a str>,
    /// The saved value.
    pub saved: &'a str,
    /// The field's width; none fills the row.
    pub width: Option<f32>,

    /// Whether the field takes no typing now: the core is not ready.
    pub disabled: bool,
    /// Whether a change of the field waits for the core's answer: it keeps what was sent and
    /// takes no typing meanwhile.
    pub pending: bool,
}

/// Draws a text field. Answers whether it has the keyboard and whether Enter was pressed in it;
/// its host then asks [`Texts::settle`] for the text to save.
pub fn text_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, InputKind::Plain)
}

/// [`text_field`], for a filesystem path: monospace face so backslashes stay backslashes in
/// Japanese fonts (`DESIGN.md`), and a tooltip showing the full path when it is clipped inside the
/// input box.
pub fn path_text_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, InputKind::Path)
}

/// [`text_field`], that hides what is typed when `secret`: a key or a password.
pub fn text_field_with(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>, secret: bool) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, if secret { InputKind::Secret } else { InputKind::Plain })
}

pub(crate) fn multiline_field(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>) -> (bool, bool) {
    text_field_opts(ui, page, texts, spec, InputKind::Multiline)
}

enum InputKind { Plain, Secret, Path, Multiline }

fn text_field_opts(ui: &mut Ui<'_>, page: &mut PageUi<'_>, texts: &mut Texts, spec: TextSpec<'_>, kind: InputKind) -> (bool, bool) {
    let field = texts.fields.entry(spec.id).or_default();
    // What is typed is not replaced under the keyboard, nor what was sent while it waits. Once
    // what was sent is answered, the field shows what the core kept.
    let answered = !spec.pending && std::mem::take(&mut field.sent);
    if answered || (!spec.pending && !field.focused && field.taken.as_deref() != Some(spec.saved)) {
        // What was typed is given up for the saved value, and so is what was said of it.
        if field.text != spec.saved {
            field.problem = None;
        }
        field.text = spec.saved.to_owned();
        field.taken = Some(spec.saved.to_owned());
    }
    let disabled = spec.disabled || spec.pending;
    let before = field.text.clone();
    let input = ui.text_input(&mut field.text).disabled(disabled).aria_label(spec.name).row_description(spec.description);
    let input = match kind {
        InputKind::Plain => input,
        InputKind::Multiline => input.multiline(4),
        InputKind::Secret => input.password(),
        InputKind::Path if before.is_empty() => input.mono(),
        InputKind::Path => input.mono().tooltip(&before),
    };
    let response = match spec.width {
        Some(width) => input.w(width).response(),
        None => input.w_fill().response(),
    };

    if field.text != before {
        // Typed over: what was said of the text before no longer holds.
        field.problem = None;
    }
    land(ui, page, spec.id, &response, disabled);
    let focused = response.focused();
    // CPUI takes the keyboard out of the field on Escape, in the same frame.
    if (focused || response.lost_focus()) && ui.key_pressed(cpui::Key::Escape) {
        // The saved text again, and nothing is sent. It is what an edit is told from from now
        // on: a text typed after it that differs is an edit, even when it is the one before.
        field.text = spec.saved.to_owned();
        field.taken = Some(spec.saved.to_owned());
        field.problem = None;
        ui.request_repaint();
        return (focused, false);
    }
    (focused, response.submitted())
}

/// A row with one text field: a setting that is a text or a number.
pub struct TextRow<'a> {
    /// The row's id: among the settings the search finds, and among its page's texts.
    pub id: &'static str,
    pub label: Key,
    pub description: Option<Key>,
    /// The saved value, as the field shows it.
    pub saved: &'a str,
    pub width: f32,
    /// Whether the row takes no change now: the core is not ready.
    pub disabled: bool,
    /// Whether the row's last change waits for the core's answer.
    pub pending: bool,
    /// What the core refused of the last change, in words.
    pub refusal: Option<&'a str>,
}

/// Draws a row with a text field. Answers the text to save, once: on Enter or when the keyboard
/// leaves the field, when it is not the saved one. Its host checks the text, and sends it
/// ([`Texts::sent`]) or says why it is not sent ([`Texts::set_problem`]).
pub fn text_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, row: TextRow<'_>) -> Option<String> {
    let label = row.label.to_string();
    let description = row.description.map(|key| key.to_string());
    let (mut focused, mut submitted) = (false, false);
    setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            let spec = TextSpec { id: row.id, name: &label, description: description.as_deref(), saved: row.saved, width: Some(row.width), disabled: row.disabled, pending: row.pending };
            (focused, submitted) = text_field(ui, page, texts, spec);
            said_under(ui, theme, None, texts.problem(row.id).or(row.refusal));
        });
        focused
    });
    texts.settle(row.id, row.saved, focused, submitted)
}

/// A row with an API key.
pub struct KeyRow<'a> {
    /// The row's id: among the settings the search finds, and among its page's texts.
    pub id: &'static str,
    /// The key's name in its endpoints (`/set/data/<name>`, `/delete/data/<name>`).
    pub name: &'static str,
    pub label: Key,
    pub description: Option<&'a str>,
    /// Whether a key is saved. The key itself is never read.
    pub has_key: bool,
    /// Where the user gets a key, when the service has such a page.
    pub page_url: Option<&'static str>,
    /// An address of the service that the core did not save alone because a key is saved: a
    /// key typed now goes with it (`/set/data/<name>_and_url`), so that it never reaches the
    /// address saved before.
    pub pair_url: Option<&'a str>,
}

/// Where a typed key is sent, and with what: alone, or with the address it belongs to.
pub fn key_write(name: &str, pair_url: Option<&str>, typed: &str) -> (String, Value) {
    match pair_url {
        Some(url) => (endpoint::set_data(&format!("{name}_and_url")), serde_json::json!({ "url": url, "auth_key": typed })),
        None => (endpoint::set_data(name), serde_json::json!(typed)),
    }
}

/// Draws a row with an API key: whether one is saved, a field that hides what is typed, and the
/// way to delete the saved key. What is typed is sent on Enter and when the keyboard leaves the
/// field; an empty field keeps the saved key. Answers what was done ([`KeyAction`]).
#[allow(clippy::too_many_arguments)]
pub fn key_row(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, texts: &mut Texts, writes: &mut Writes, link: Option<&CoreLink>, ready: bool, row: KeyRow<'_>) -> KeyAction {
    use astarot_i18n::keys::config_page::common as common_text;
    use astarot_i18n::keys::cpui::settings::translation as key_text;

    let label = row.label.to_string();
    let pending = writes.is_pending(row.id);
    let refusal = writes.refusal(row.id).map(str::to_owned);
    let (mut focused, mut submitted, mut delete, mut get_key) = (false, false, false, false);
    let mut sent_with = None;
    setting_row_with_focus(ui, theme, &label, row.description, |ui| {
        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
            let state = if row.has_key { key_text::KEY_SAVED } else { key_text::KEY_NONE };
            ui.text(state.to_string()).w_fill().text_size(theme.typography.description).text_color(theme.palette.secondary_text);
            // Where the key typed next goes, while it is not the address saved.
            if let Some(url) = row.pair_url {
                let words = tr!(key_text::KEY_WITH_URL, url = url).to_string();
                ui.text(words).w_fill().text_size(theme.typography.description).text_color(theme.palette.state_failed);
            }
            let spec = TextSpec { id: row.id, name: &label, description: row.description, saved: "", width: None, disabled: !ready, pending };
            (focused, submitted) = text_field_with(ui, page, texts, spec, true);
            // One under the other: they keep their whole words in a narrow window.
            ui.column().gap(theme.spacing.xsmall).children(|ui| {
                if row.has_key {
                    let words = key_text::DELETE_KEY.to_string();
                    let said = [label.as_str(), words.as_str()].join(": ");
                    let off = !ready || pending;
                    let button = ui.button(&words).small().outline().disabled(off).aria_label(&said).row_description(row.description).response();
                    if !off {
                        page.tab_stop(&button);
                    }
                    delete = button.clicked() && !off;
                    focused |= button.focused();
                }
                if row.page_url.is_some() {
                    // Short on the button, so that it fits a narrow window; whole for
                    // assistive technology.
                    let said = [label.to_string(), common_text::OPEN_AUTH_KEY_WEBPAGE.to_string()].join(": ");
                    let button = ui.button(key_text::GET_KEY.to_string()).small().outline().aria_label(&said).row_description(row.description).response();
                    page.tab_stop(&button);
                    get_key = button.clicked();
                    focused |= button.focused();
                }
            });
            said_under(ui, theme, None, texts.problem(row.id).or(refusal.as_deref()));
        });
        focused
    });
    // Enter in an empty field deletes the saved key, as its button does; leaving an empty field
    // keeps it.
    if submitted && row.has_key && ready && !pending && texts.text(row.id).unwrap_or_default().trim().is_empty() {
        delete = true;
    }
    if let Some(typed) = texts.settle(row.id, "", focused, submitted)
        && !typed.trim().is_empty()
        && let Some(link) = link
    {
        let (endpoint, data) = key_write(row.name, row.pair_url, &typed);
        if writes.send(link, row.id, &endpoint, Some(&data)) {
            texts.sent(row.id);
            sent_with = row.pair_url.map(str::to_owned);
        }
    }
    if delete && let Some(link) = link {
        // What was typed over the saved key is given up with it: it is not sent later when the
        // keyboard leaves the row.
        texts.forget(row.id);
        writes.send(link, row.id, &format!("/delete/data/{}", row.name), None);
        ui.request_repaint();
    }
    KeyAction { get_key, sent_with }
}

/// What a key row did in a frame.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KeyAction {
    /// The page that gives keys was asked for: its host opens it.
    pub get_key: bool,
    /// A key was sent together with this address (`/set/data/<name>_and_url`). A key sent alone
    /// or a deletion leaves it `None`.
    pub sent_with: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_that_was_refused_says_so_until_it_is_changed_again() {
        let mut writes = Writes::new();
        assert_eq!(writes.refusal("a"), None);
        assert!(!writes.is_pending("a"));
        writes.refuse_for_test("a", "No.");
        assert_eq!(writes.refusal("a"), Some("No."));
        assert_eq!(writes.refusal("b"), None, "a refusal is its row's alone");
        writes.codes.insert("a", "settings_changed".into());
        writes.refuse_for_test("b", "Keep this.");
        writes.clear_refusal("a");
        assert!(writes.refusal("a").is_none() && writes.refusal_code("a").is_none());
        assert_eq!(writes.refusal("b"), Some("Keep this."));
    }

    #[test]
    fn a_text_is_saved_on_enter_or_when_the_keyboard_leaves_and_only_when_it_changed() {
        let mut texts = Texts::new();
        texts.put("port", "9001");
        // Typing, with the keyboard in the field: nothing to save yet.
        assert_eq!(texts.settle("port", "9000", true, false), None);
        // Enter.
        assert_eq!(texts.settle("port", "9000", true, true), Some("9001".to_owned()));
        // The keyboard leaves: once, and not again while it stays away.
        assert_eq!(texts.settle("port", "9000", false, false), Some("9001".to_owned()));
        assert_eq!(texts.settle("port", "9000", false, false), None);
        // The saved text sends nothing, on Enter or on leaving.
        assert_eq!(texts.settle("port", "9001", true, true), None);
        assert_eq!(texts.settle("port", "9001", false, false), None);

        // Why a text was not sent is said until the next try or until it is put right.
        texts.set_problem("port", Some("No.".to_owned()));
        assert_eq!(texts.problem("port"), Some("No."));
        assert_eq!(texts.problem("address"), None, "a problem is its field's alone");
        assert_eq!(texts.settle("port", "9000", true, true), Some("9001".to_owned()));
        assert_eq!(texts.problem("port"), None);
    }

    #[test]
    fn the_fields_that_had_the_keyboard_are_given_once_when_their_page_goes() {
        let mut texts = Texts::new();
        texts.put("port", "9001");
        texts.put("address", "127.0.0.2");
        texts.settle("port", "9000", true, false);
        texts.settle("address", "127.0.0.1", false, false);
        assert!(texts.is_changed("port"));
        assert_eq!(texts.take_left(), [("port", "9001".to_owned())]);
        assert!(texts.take_left().is_empty());
        assert_eq!(texts.text("address"), Some("127.0.0.2"));

        // A field that had the keyboard and still holds the saved text it was given sends
        // nothing: the path of the default folder is not written as a folder of the user's.
        let field = texts.fields.entry("folder").or_default();
        (field.text, field.taken) = ("C:\\logs".to_owned(), Some("C:\\logs".to_owned()));
        texts.settle("folder", "C:\\logs", true, false);
        assert!(!texts.is_changed("folder"));
        assert!(texts.take_left().is_empty());
    }

    /// P2 #13 of the impeccable critique: CPUI's switch keeps its 36 × 20 px target at any UI
    /// scaling, so every switch of these screens is `segal_cpui::scaled_switch`, whose target
    /// grows with the scaling.
    #[test]
    fn every_switch_takes_a_target_that_grows_with_the_ui_scaling() {
        // Put together here, so that this test does not find itself.
        let bare = ["ui", ".switch("].concat();
        let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut checked = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("the sources") {
                let path = entry.expect("a source").path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|extension| extension != "rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).expect("a source");
                // Read without spaces, so a call split over lines is found too.
                let code: String = source.chars().filter(|c| !c.is_whitespace()).collect();
                assert!(!code.contains(&bare), "{} places CPUI's switch on its own target", path.display());
                checked += 1;
            }
        }
        assert!(checked > 40, "the sources were read ({checked})");
    }
}
