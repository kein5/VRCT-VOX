//! The Experimental features page of the settings: the features that are still being tried out,
//! each off until it is turned on here, and the avatar link's parts and names.
//!
//! The rules are the shipping app's (`ExperimentalFeatures.tsx`, `AvatarParameters.tsx`,
//! `experimentalFeatures.ts`, `avatarParameters.ts`):
//!
//! - One switch for each feature shown in CPUI, saved one at a time
//!   with `/set/data/experimental_features` (`{id: on}`). What turning a feature on changes beyond
//!   it is said in a sentence under the feature's name, where it is read before the switch is
//!   pressed, and what the feature does is the hint after that sentence.
//! - With Saved phrases on, a row leads to the page it adds.
//! - With the avatar link on, its three parts follow, each with its switch, saved with
//!   `/set/data/avatar_parameters` (`{part: on}`). While a part is on, the names of its
//!   parameters follow, each saved by itself (`{names: {part: name}}`) on Enter or when the
//!   keyboard leaves it. A name the core would refuse is not sent, and why is said under it.
//!   An empty name is a value that is not sent or heard.
//!
//! The page changes nothing by being shown.

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::experimental_features as text;
use astarot_i18n::keys::config_page::experimental_features::items::avatar_parameters as avatar_text;
use astarot_i18n::keys::cpui::settings::experimental_features as own_text;
use astarot_i18n::Key;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, SwitchOptions, lead_description, scaled_switch, setting_group, setting_row_with_focus, setting_row_with_lead, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, endpoint};
use crate::setting_rows::{TextRow, Texts, Writes, land, page_pointer, said_under, text_row};
use crate::settings_frame::{PageId, PageUi, sections};

/// The proxy switch is available only after opting in to Talk AI.
pub const FEATURES: &[(&str, Key, Key, Key)] = &[
    ("saved_phrases", text::items::saved_phrases::LABEL, own_text::SAVED_PHRASES_DESC, text::items::saved_phrases::LEAD),
    ("talk_ai_conversation", text::items::talk_ai_conversation::LABEL, text::items::talk_ai_conversation::DESC, text::items::talk_ai_conversation::LEAD),
    ("talk_ai_proxy", text::items::talk_ai_proxy::LABEL, text::items::talk_ai_proxy::DESC, text::items::talk_ai_proxy::LEAD),
    ("avatar_parameters", avatar_text::LABEL, avatar_text::DESC, avatar_text::LEAD),
];

/// The avatar link's parts, with their words, and the parameters each part names.
pub const AVATAR_SWITCHES: [(&str, Key, Key, &[&str]); 3] = [
    ("state", avatar_text::state::LABEL, avatar_text::state::DESC, &["speaking", "translating", "rvc"]),
    (
        "controls",
        avatar_text::controls::LABEL,
        avatar_text::controls::DESC,
        &["toggle_translation", "toggle_tts", "toggle_captions", "your_language", "target_language"],
    ),
    ("proxy", avatar_text::proxy::LABEL, avatar_text::proxy::DESC, &["proxy"]),
];

/// Each parameter's default name, as the core has it (`AVATAR_PARAMETER_NAMES`).
pub const AVATAR_DEFAULT_NAMES: [(&str, &str); 9] = [
    ("speaking", "ASTAROT/Speaking"),
    ("translating", "ASTAROT/Translating"),
    ("rvc", "ASTAROT/RVC"),
    ("toggle_translation", "ASTAROT/Toggle/Translation"),
    ("toggle_tts", "ASTAROT/Toggle/TTS"),
    ("toggle_captions", "ASTAROT/Toggle/Captions"),
    ("your_language", "ASTAROT/Lang/Mine"),
    ("target_language", "ASTAROT/Lang/Theirs"),
    ("proxy", "ASTAROT/Proxy"),
];

/// `{key: value}`.
fn one(key: &str, value: Value) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(key.to_owned(), value);
    Value::Object(map)
}

/// The longest name the core keeps (`AVATAR_PARAMETER_MAX_CHARS`).
pub const AVATAR_NAME_MAX_CHARS: usize = 64;

/// The row of a feature's switch, by its id among the settings the search finds.
pub fn feature_row_id(feature: &str) -> &'static str {
    match feature {
        "saved_phrases" => "experimental_features.saved_phrases",
        "talk_ai_conversation" => "experimental_features.talk_ai_conversation",
        "talk_ai_proxy" => "experimental_features.talk_ai_proxy",
        "avatar_parameters" => "experimental_features.avatar_parameters",
        _ => "experimental_features.other",
    }
}

/// The row of a part's switch of the avatar link.
pub fn avatar_switch_row_id(part: &str) -> &'static str {
    match part {
        "state" => "experimental_features.avatar_parameters.state",
        "controls" => "experimental_features.avatar_parameters.controls",
        "proxy" => "experimental_features.avatar_parameters.proxy",
        _ => "experimental_features.avatar_parameters.other",
    }
}

/// The row of a parameter's name.
pub fn avatar_name_row_id(part: &str) -> &'static str {
    match part {
        "speaking" => "avatar_parameter_speaking",
        "translating" => "avatar_parameter_translating",
        "rvc" => "avatar_parameter_rvc",
        "toggle_translation" => "avatar_parameter_toggle_translation",
        "toggle_tts" => "avatar_parameter_toggle_tts",
        "toggle_captions" => "avatar_parameter_toggle_captions",
        "your_language" => "avatar_parameter_your_language",
        "target_language" => "avatar_parameter_target_language",
        "proxy" => "avatar_parameter_proxy",
        _ => "avatar_parameter_other",
    }
}

/// The name and the description of a parameter's row.
pub fn avatar_name_words(part: &str) -> (Key, Key) {
    use avatar_text::names;
    match part {
        "speaking" => (names::speaking::LABEL, names::speaking::DESC),
        "translating" => (names::translating::LABEL, names::translating::DESC),
        "rvc" => (names::rvc::LABEL, names::rvc::DESC),
        "toggle_translation" => (names::toggle_translation::LABEL, names::toggle_translation::DESC),
        "toggle_tts" => (names::toggle_tts::LABEL, names::toggle_tts::DESC),
        "toggle_captions" => (names::toggle_captions::LABEL, names::toggle_captions::DESC),
        "your_language" => (names::your_language::LABEL, names::your_language::DESC),
        "target_language" => (names::target_language::LABEL, names::target_language::DESC),
        _ => (names::proxy::LABEL, names::proxy::DESC),
    }
}

/// Whether the feature `id` is on in the saved `EXPERIMENTAL_FEATURES`.
pub fn is_feature_on(features: &Value, id: &str) -> bool {
    features.get(id).and_then(Value::as_bool).unwrap_or(false)
}

/// The avatar link's setting as the core keeps it, with the defaults where it says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarParameters {
    pub state: bool,
    pub controls: bool,
    pub proxy: bool,
    /// Each part's name, in the order of [`AVATAR_DEFAULT_NAMES`].
    pub names: Vec<(&'static str, String)>,
}

impl AvatarParameters {
    pub fn of(value: &Value) -> Self {
        let flag = |part: &str| value.get(part).and_then(Value::as_bool).unwrap_or(true);
        let names = AVATAR_DEFAULT_NAMES
            .iter()
            .map(|(part, default)| {
                let name = value.get("names").and_then(|names| names.get(part)).and_then(Value::as_str).unwrap_or(default);
                (*part, name.to_owned())
            })
            .collect();
        Self { state: flag("state"), controls: flag("controls"), proxy: flag("proxy"), names }
    }

    pub fn switch(&self, part: &str) -> bool {
        match part {
            "state" => self.state,
            "controls" => self.controls,
            _ => self.proxy,
        }
    }

    pub fn name(&self, part: &str) -> &str {
        self.names.iter().find(|(name, _)| *name == part).map_or("", |(_, name)| name.as_str())
    }
}

/// Why the core would refuse `name` for a parameter whose other parts are named `others`, as a
/// key of the page's words; none when it takes it. An empty name is always taken: that value is
/// not sent or heard.
pub fn avatar_name_problem(name: &str, others: &[&str]) -> Option<Key> {
    if name.is_empty() {
        return None;
    }
    if name.chars().count() > AVATAR_NAME_MAX_CHARS {
        return Some(avatar_text::errors::TOO_LONG);
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')) {
        return Some(avatar_text::errors::CHARACTERS);
    }
    if name.starts_with('/') || name.ends_with('/') || name.contains("//") {
        return Some(avatar_text::errors::SLASH);
    }
    if others.contains(&name) {
        return Some(avatar_text::errors::TAKEN);
    }
    None
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct ExperimentalPage {
    writes: Writes,
    texts: Texts,
}

impl ExperimentalPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Once a frame while the page is shown: takes the core's answers.
    pub fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
    }

    /// Whether a change still waits for the core's answer.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// The page is no longer shown: a name typed and not saved yet is saved now, as when the
    /// keyboard leaves its field.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        let left = self.texts.take_left();
        if left.is_empty() {
            return;
        }
        let saved = AvatarParameters::of(&config.read_json(keys::AVATAR_PARAMETERS));
        for (id, typed) in left {
            if let Some((part, _)) = AVATAR_DEFAULT_NAMES.iter().find(|(part, _)| avatar_name_row_id(part) == id) {
                self.save_name(part, id, &typed, &saved, link);
            }
        }
    }

    /// The changes of the rows on their way, for a test that refuses one.
    #[doc(hidden)]
    pub fn writes_mut(&mut self) -> &mut Writes {
        &mut self.writes
    }

    /// Sends a name typed for `part`, or says why it is not sent.
    fn save_name(&mut self, part: &str, id: &'static str, typed: &str, saved: &AvatarParameters, link: Option<&CoreLink>) {
        let others: Vec<&str> = saved.names.iter().filter(|(other, _)| *other != part).map(|(_, name)| name.as_str()).collect();
        if let Some(problem) = avatar_name_problem(typed, &others) {
            self.texts.set_problem(id, Some(problem.message().arg("max", AVATAR_NAME_MAX_CHARS.to_string()).to_string()));
            return;
        }
        let Some(link) = link else { return };
        if self.writes.send(link, id, &endpoint::set_data("avatar_parameters"), Some(&json!({ "names": one(part, json!(typed)) }))) {
            self.texts.sent(id);
        }
    }

    /// Draws the page. Returns the page of the settings its pointer was pressed for.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) -> Option<PageId> {
        let mut open = None;
        let ready = link.is_some_and(CoreLink::is_ready);
        let features = config.read_json(keys::EXPERIMENTAL_FEATURES);
        let avatar = AvatarParameters::of(&config.read_json(keys::AVATAR_PARAMETERS));
        page.section(ui, sections::EXPERIMENTAL_FEATURES, |ui, page| {
            setting_group(ui, theme, &text::SECTION_LABEL.to_string(), |ui| {
                // The heading's note: these features are tried out, and off until turned on.
                status_readout(ui, theme, ReadoutTone::Info, &text::NOTICE.to_string());
                for &(id, label, description, lead) in FEATURES {
                    if id == "talk_ai_proxy" && !is_feature_on(&features, "talk_ai_conversation") {
                        continue;
                    }
                    let on = is_feature_on(&features, id);
                    let row = feature_row_id(id);
                    if let Some(on) = self.switch(ui, theme, page, row, label, description, Some(lead), on, ready) {
                        if let Some(link) = link {
                            self.writes.send(link, row, &endpoint::set_data("experimental_features"), Some(&one(id, json!(on))));
                        }
                        ui.request_repaint();
                    }
                    if !on {
                        continue;
                    }
                    if id == "saved_phrases" {
                        let label = text::items::saved_phrases::page::LABEL.to_string();
                        let description = text::items::saved_phrases::page::DESC.to_string();
                        let action = astarot_i18n::keys::config_page::side_menu_labels::SAVED_PHRASES.to_string();
                        if page_pointer(ui, theme, page, &label, Some(&description), &action) {
                            open = Some(PageId::SavedPhrases);
                        }
                    }
                    if id == "avatar_parameters" {
                        self.avatar(ui, theme, page, &avatar, link, ready);
                    }
                }
            });
        });
        open
    }

    /// The avatar link's parts and, under each part that is on, its parameters' names.
    fn avatar(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, avatar: &AvatarParameters, link: Option<&CoreLink>, ready: bool) {
        for (part, label, description, names) in AVATAR_SWITCHES {
            let on = avatar.switch(part);
            let row = avatar_switch_row_id(part);
            if let Some(on) = self.switch(ui, theme, page, row, label, description, None, on, ready) {
                if let Some(link) = link {
                    self.writes.send(link, row, &endpoint::set_data("avatar_parameters"), Some(&one(part, json!(on))));
                }
                ui.request_repaint();
            }
            if !on {
                for name in names {
                    self.texts.forget(avatar_name_row_id(name));
                }
                continue;
            }
            for name in names {
                let id = avatar_name_row_id(name);
                let (label, description) = avatar_name_words(name);
                let typed = text_row(
                    ui,
                    theme,
                    page,
                    &mut self.texts,
                    TextRow {
                        id,
                        label,
                        description: Some(description),
                        saved: avatar.name(name),
                        width: 320.0,
                        disabled: !ready,
                        pending: self.writes.is_pending(id),
                        refusal: self.writes.refusal(id),
                    },
                );
                if let Some(typed) = typed {
                    self.save_name(name, id, &typed, avatar, link);
                }
            }
        }
    }

    /// A row with one switch. With a `lead`, the sentence stays on screen under the row's name and
    /// `description` is the hint after it ([`setting_row_with_lead`]); else `description` is the
    /// hint of the name. Answers the value a press asks for.
    #[allow(clippy::too_many_arguments)]
    fn switch(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        id: &'static str,
        label: Key,
        description: Key,
        lead: Option<Key>,
        on: bool,
        ready: bool,
    ) -> Option<bool> {
        let label = label.to_string();
        let description = description.to_string();
        let lead = lead.map(|lead| lead.to_string());
        // What turning the feature on changes beyond it stays on screen under the row's name, and
        // what the feature does is the hint after that sentence (DESIGN.md: what a switch changes
        // beyond itself). The switch is described by the sentence, then the details, as the
        // shipping app's row reads its lead and its hint.
        let described = match &lead {
            Some(lead) => lead_description(lead, &description),
            None => description.clone(),
        };
        let disabled = !ready || self.writes.is_pending(id);
        let mut pressed = false;
        let writes = &self.writes;
        let control = |ui: &mut Ui<'_>| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let mut shown = on;
                let response = scaled_switch(ui, theme, &mut shown, "", SwitchOptions { disabled, name: Some(&label), description: Some(&described), ..SwitchOptions::default() });
                land(ui, page, id, &response, disabled);
                pressed = response.changed() && !disabled;
                focused = response.focused();
                said_under(ui, theme, None, writes.refusal(id));
            });
            focused
        };
        match &lead {
            Some(lead) => setting_row_with_lead(ui, theme, &label, lead, &description, control),
            None => setting_row_with_focus(ui, theme, &label, Some(&description), control),
        }
        pressed.then_some(!on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_match_the_core() {
        let ids: Vec<&str> = FEATURES.iter().map(|(id, ..)| *id).collect();
        let core_ids = astarot_core::config::schema::EXPERIMENTAL_FEATURE_IDS;
        assert!(core_ids.contains(&"talk_ai_proxy"));
        assert_eq!(ids, core_ids);
        let parts: Vec<&str> = AVATAR_DEFAULT_NAMES.iter().map(|(part, _)| *part).collect();
        let core: Vec<&str> = astarot_core::config::schema::AVATAR_PARAMETER_NAMES.iter().map(|(part, _)| *part).collect();
        assert_eq!(parts, core);
        assert_eq!(AVATAR_DEFAULT_NAMES.to_vec(), astarot_core::config::schema::AVATAR_PARAMETER_NAMES.to_vec());
        // Every part is under one switch.
        let mut grouped: Vec<&str> = AVATAR_SWITCHES.iter().flat_map(|(_, _, _, names)| names.iter().copied()).collect();
        grouped.sort_unstable();
        let mut all = parts.clone();
        all.sort_unstable();
        assert_eq!(grouped, all);
    }

    #[test]
    fn a_name_is_checked_as_the_core_checks_it() {
        assert_eq!(avatar_name_problem("", &["", ""]), None, "empty turns the value off, and may repeat");
        assert_eq!(avatar_name_problem("ASTAROT/Speaking", &[]), None);
        assert_eq!(avatar_name_problem(&"a".repeat(65), &[]), Some(avatar_text::errors::TOO_LONG));
        assert_eq!(avatar_name_problem("日本語", &[]), Some(avatar_text::errors::CHARACTERS));
        assert_eq!(avatar_name_problem("a b", &[]), Some(avatar_text::errors::CHARACTERS));
        for slash in ["/a", "a/", "a//b"] {
            assert_eq!(avatar_name_problem(slash, &[]), Some(avatar_text::errors::SLASH), "{slash}");
        }
        assert_eq!(avatar_name_problem("ASTAROT/RVC", &["ASTAROT/RVC"]), Some(avatar_text::errors::TAKEN));
        // The same rule as the core's.
        for name in ["", "ASTAROT/Speaking", "a.b-c_d/e", "/a", "a//b", "日本語"] {
            assert_eq!(avatar_name_problem(name, &[]).is_none(), astarot_core::config::schema::is_valid_avatar_parameter_name(name), "{name}");
        }
    }

    #[test]
    fn the_saved_link_is_read_with_the_defaults_where_it_says_nothing() {
        let read = AvatarParameters::of(&json!({ "controls": false, "names": { "rvc": "Mine/RVC", "speaking": 3 } }));
        assert!(read.state && !read.controls && read.proxy);
        assert_eq!(read.name("rvc"), "Mine/RVC");
        assert_eq!(read.name("speaking"), "ASTAROT/Speaking", "a name that is not text is the default");
        assert!(is_feature_on(&json!({ "avatar_parameters": true }), "avatar_parameters"));
        assert!(!is_feature_on(&json!({ "avatar_parameters": "true" }), "avatar_parameters"));
    }
}
