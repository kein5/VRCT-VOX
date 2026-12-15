//! The language settings of the control panel: the three presets, the language you speak, the
//! languages to translate into, and the translator of each preset.
//!
//! The rules are the shipping app's (`LanguageSettings.tsx`, `useLanguageSettings.ts`,
//! `languageMutations.ts`) and the core's (`controller/languages.rs`):
//!
//! - There are three presets. Each has one language of your own and up to three targets. The
//!   first target is always in use; the second and third are added and removed in order, and a
//!   removed one keeps its language.
//! - Switching exchanges your language with the first target of the preset.
//! - A translator is offered for a preset only while it is available and takes every language
//!   the preset uses. The others are not offered here; a line says that there are some and
//!   where they are set up.
//! - One change at a time: while a change waits for the core's answer, the controls take no
//!   other. A refused change leaves the core's values, which are read again.
//!
//! Everything shown is the core's: the saved choices and the lists of what can be chosen are
//! read from it, and read again after every change.

use std::time::{Duration, Instant};

use astarot_i18n::errors;
use astarot_i18n::keys::config_page::translation as translation_text;
use serde_json::{Map, Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};

/// How often the choices are read while the section is open: another window (the VR panel) may
/// change them too.
pub const POLL_EVERY: Duration = Duration::from_millis(2000);
/// The presets, by the names the core gives them.
pub const PRESETS: [&str; 3] = ["1", "2", "3"];
/// The local translation's id, which stays `CTranslate2` in the settings.
pub const LOCAL_ENGINE: &str = "CTranslate2";

/// The translators the shipping app names, in its order (`translator_status` of `ui_configs.ts`).
/// i18n-exempt-start: names of translation engines and services
const ENGINE_NAMES: [(&str, &str); 12] = [
    (LOCAL_ENGINE, "AI translation (local)"),
    ("DeepL_API", "DeepL API"),
    ("Google_Cloud_API", "Google Cloud Translation"),
    ("Papago_API", "Papago (NAVER Cloud)"),
    ("Plamo_API", "Plamo API"),
    ("Gemini_API", "Gemini API"),
    ("OpenAI_API", "OpenAI API"),
    ("Groq_API", "Groq API"),
    ("OpenRouter_API", "OpenRouter API"),
    ("LMStudio", "LMStudio"),
    ("Ollama", "Ollama"),
    ("OpenAI_Compatible", "OpenAI Compatible"),
];
// i18n-exempt-end

/// A translator's name as the user sees it: the local one by the name of its section in the
/// settings, the others by their services.
pub fn engine_label(id: &str) -> String {
    if id == LOCAL_ENGINE {
        return translation_text::SECTION_LABEL_AI_TRANSLATION.to_string();
    }
    ENGINE_NAMES.iter().find(|(known, _)| *known == id).map_or_else(|| id.to_owned(), |(_, name)| (*name).to_owned())
}

/// A language and the country it is spoken in, as the core lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub language: String,
    pub country: String,
}

impl Language {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            language: value.get("language")?.as_str()?.to_owned(),
            country: value.get("country").and_then(Value::as_str).unwrap_or_default().to_owned(),
        })
    }

    /// The choice in the select: the language, with its country where it has one.
    pub fn label(&self) -> String {
        if self.country.is_empty() { self.language.clone() } else { format!("{} ({})", self.language, self.country) }
    }

    /// What names the choice among the others.
    pub fn key(&self) -> String {
        format!("{}\u{1f}{}", self.language, self.country)
    }
}

/// What the section shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LanguageView {
    /// The preset in use, 0 to 2.
    pub preset: usize,
    /// Your language, by its [key](Language::key).
    pub yours: String,
    /// The three targets by their keys, and whether each is in use.
    pub targets: Vec<(String, bool)>,
    /// Every language that can be chosen: its key and its label.
    pub languages: Vec<(String, String)>,
    /// The translator of the preset in use.
    pub engine: String,
    /// Every translator, in the shipping app's order: the ones that cannot be chosen now are
    /// listed too, and shown as such.
    pub engines: Vec<EngineChoice>,
    /// A change waits for the core's answer: the controls take no other.
    pub busy: bool,
}

/// A translator in the list of a preset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineChoice {
    pub id: String,
    /// Its name as the user sees it.
    pub name: String,
    /// Whether it can be chosen now. One that cannot does not work with these languages or
    /// the current settings (no key, not connected, no model).
    pub available: bool,
}

impl LanguageView {
    /// Whether some translators cannot be chosen for these languages or settings.
    pub fn some_engines_unavailable(&self) -> bool {
        self.engines.iter().any(|choice| !choice.available)
    }

    /// The name of the translator in use.
    pub fn engine_name(&self) -> String {
        self.engines.iter().find(|choice| choice.id == self.engine).map_or_else(|| engine_label(&self.engine), |choice| choice.name.clone())
    }

    /// Whether another target can be added, and whether the last one can be removed.
    pub fn can_add_target(&self) -> bool {
        self.targets.iter().skip(1).any(|(_, used)| !used)
    }

    pub fn can_remove_target(&self) -> bool {
        self.targets.iter().skip(1).any(|(_, used)| *used)
    }

    /// The label of a language by its key; the key's own language while the list is not in.
    pub fn label_of(&self, key: &str) -> String {
        self.languages
            .iter()
            .find(|(known, _)| known == key)
            .map_or_else(|| key.split('\u{1f}').next().unwrap_or_default().to_owned(), |(_, label)| label.clone())
    }

    /// Your language and the first target, for the line that names the pair.
    pub fn pair(&self) -> (String, String) {
        let to = self.targets.first().map(|(key, _)| self.label_of(key)).unwrap_or_default();
        (self.label_of(&self.yours), to)
    }
}

/// The saved choices, as the core answers them.
#[derive(Debug, Clone, PartialEq, Default)]
struct Saved {
    tab: Option<String>,
    yours: Option<Value>,
    targets: Option<Value>,
    engines: Option<Value>,
}

/// The language settings over a [`CoreLink`].
#[derive(Default)]
pub struct LanguageSettings {
    saved: Saved,
    languages: Vec<Language>,
    selectable_engines: Option<Vec<String>>,
    reads: [RequestSlot; 6],
    /// A change was answered and the core's values after it are not all in yet: until they
    /// are, nothing else is changed, since a change is made from the values shown.
    settling: bool,
    asked: Option<Instant>,
    /// The change on its way.
    write: RequestSlot,
    /// What the core refused of the last change, in words.
    refusal: Option<String>,
    was_ready: bool,
    /// The choices are to be read again before they are used: [`Self::refresh`] was called and
    /// not all of the reads sent after it are in.
    stale: bool,
    /// A read sent after [`Self::refresh`] failed: the choices are read again before they count
    /// as fresh.
    refresh_failed: bool,
}

const READS: [&str; 6] = [
    "selected_tab_no",
    "selected_your_languages",
    "selected_target_languages",
    "selected_translation_engines",
    "selectable_translation_engines",
    "selectable_language_list",
];

fn choice(value: Option<&Value>, tab: &str, slot: &str) -> Option<(Language, bool)> {
    let choice = value?.get(tab)?.get(slot)?;
    Some((Language::parse(choice)?, choice.get("enable").and_then(Value::as_bool) != Some(false)))
}

impl LanguageSettings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the core's choices have all been read once.
    pub fn is_loaded(&self) -> bool {
        self.saved.tab.is_some() && self.saved.yours.is_some() && self.saved.targets.is_some() && self.saved.engines.is_some()
    }

    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// Reads every choice again at the next [`Self::poll`]: another screen may have changed the
    /// preset in use since they were read. Until the new answers are in, [`Self::is_fresh`] is
    /// false.
    pub fn refresh(&mut self) {
        for slot in &mut self.reads {
            slot.cancel();
        }
        self.asked = None;
        self.stale = true;
        self.refresh_failed = false;
    }

    /// A read failed: the value of before stays. After a refresh it may be of another preset, and
    /// after a change the value of before the change.
    fn read_failed(&mut self) {
        self.refresh_failed |= self.stale || self.settling;
    }

    /// Every read sent is in. After a refresh, or after a change was answered, the choices are
    /// fresh, unless one of the reads failed: then they are all sent again at once.
    fn reads_in(&mut self) {
        if !(self.stale || self.settling) || self.asked.is_none() {
            return;
        }
        if self.refresh_failed {
            self.refresh_failed = false;
            self.asked = None;
        } else {
            self.stale = false;
            self.settling = false;
        }
    }

    /// Whether the choices are read, and read again since [`Self::refresh`] was last called and
    /// since the last change was answered: until then they may be the ones of before it.
    pub fn is_fresh(&self) -> bool {
        self.is_loaded() && !self.stale && !self.write.is_pending() && !self.settling
    }

    /// Once a frame while the section is shown: reads the choices when they are due, and takes
    /// the answers. Changes nothing. Returns how long until the next read.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, ..Self::default() };
        }
        if !ready {
            return None;
        }
        let mut failed = false;
        for (index, slot) in self.reads.iter_mut().enumerate() {
            let Some(reply) = slot.poll(link) else { continue };
            let Ok(answer) = reply.outcome else {
                failed = true;
                continue;
            };
            match index {
                0 => self.saved.tab = answer.as_str().map(str::to_owned),
                1 => self.saved.yours = Some(answer),
                2 => self.saved.targets = Some(answer),
                3 => self.saved.engines = Some(answer),
                4 => {
                    let ids = answer.as_array().map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_owned).collect());
                    self.selectable_engines = ids;
                }
                // Read each time: the core narrows the list when the recognition engine or its
                // model changes.
                _ => self.languages = answer.as_array().map(|list| list.iter().filter_map(Language::parse).collect()).unwrap_or_default(),
            }
        }
        if failed {
            self.read_failed();
        }
        if let Some(reply) = self.write.poll(link) {
            self.refusal = reply.outcome.err().map(|error| {
                let code = error.error_code().unwrap_or_default().to_owned();
                match errors::notice_key(&code).filter(|key| key.variables().is_empty()) {
                    Some(key) => key.to_string(),
                    None => errors::unexpected_error_key().message().arg("code", if code.is_empty() { reply.endpoint.clone() } else { code }).to_string(),
                }
            });
            // The core's values after the change, or after its refusal. A read on its way set
            // out before the answer and may tell the values of before: it is dropped.
            self.asked = None;
            self.settling = true;
            // The reads that failed were of before the change: the ones after it count.
            self.refresh_failed = false;
            for slot in &mut self.reads {
                slot.cancel();
            }
        }
        // Every read sent after the refresh, or after the change, is in.
        if self.reads.iter().all(|slot| !slot.is_pending()) {
            self.reads_in();
        }
        // Not while a change is on its way: its answer is followed by a read of its own.
        if !self.write.is_pending() && self.asked.is_none_or(|asked| now.saturating_duration_since(asked) >= POLL_EVERY) {
            self.asked = Some(now);
            for (index, name) in READS.iter().enumerate() {
                if !self.reads[index].is_pending() {
                    self.reads[index].send(link, &endpoint::get_data(name), None);
                }
            }
        }
        Some(self.asked.map_or(Duration::ZERO, |asked| (asked + POLL_EVERY).saturating_duration_since(now)))
    }

    /// What the section shows now; none until the core's choices are in.
    pub fn view(&self) -> Option<LanguageView> {
        if !self.is_loaded() {
            return None;
        }
        let tab = self.saved.tab.as_deref()?;
        let preset = PRESETS.iter().position(|name| *name == tab)?;
        let (yours, _) = choice(self.saved.yours.as_ref(), tab, "1")?;
        let targets: Vec<(String, bool)> = PRESETS
            .iter()
            .filter_map(|slot| choice(self.saved.targets.as_ref(), tab, slot))
            .enumerate()
            // The first target is always in use.
            .map(|(index, (language, used))| (language.key(), used || index == 0))
            .collect();
        let mut languages: Vec<(String, String)> = self.languages.iter().map(|language| (language.key(), language.label())).collect();
        // A saved language the list does not hold is still shown as what is chosen.
        for (key, label) in std::iter::once((yours.key(), yours.label())).chain(
            PRESETS.iter().filter_map(|slot| choice(self.saved.targets.as_ref(), tab, slot)).map(|(language, _)| (language.key(), language.label())),
        ) {
            if !languages.iter().any(|(known, _)| *known == key) {
                languages.push((key, label));
            }
        }
        let engine = self.saved.engines.as_ref().and_then(|engines| engines.get(tab)).and_then(Value::as_str).unwrap_or(LOCAL_ENGINE).to_owned();
        let selectable = self.selectable_engines.clone().unwrap_or_default();
        let can_choose = |id: &str| selectable.iter().any(|known| known == id);
        // Every translator this screen names, in its order, once the core has said which can be
        // chosen: before that none is listed as one that cannot.
        let mut engines: Vec<EngineChoice> = ENGINE_NAMES
            .iter()
            .filter(|_| self.selectable_engines.is_some())
            .map(|(id, _)| EngineChoice { id: (*id).to_owned(), name: engine_label(id), available: can_choose(id) })
            .collect();
        // One the core offers that this list does not name yet, and the one in use, are shown too.
        for id in selectable.iter().chain(std::iter::once(&engine)) {
            if !engines.iter().any(|choice| choice.id == *id) {
                engines.push(EngineChoice { id: id.clone(), name: engine_label(id), available: self.selectable_engines.is_none() || can_choose(id) });
            }
        }
        Some(LanguageView {
            preset,
            yours: yours.key(),
            targets,
            languages,
            engine,
            engines,
            busy: self.write.is_pending() || self.settling,
        })
    }

    fn language(&self, key: &str) -> Option<Language> {
        let found = self.languages.iter().find(|language| language.key() == key).cloned();
        found.or_else(|| {
            let mut parts = key.split('\u{1f}');
            Some(Language { language: parts.next()?.to_owned(), country: parts.next().unwrap_or_default().to_owned() })
        })
    }

    /// Sends a change, unless one is on its way or the core's choices are not in yet.
    fn change(&mut self, link: &CoreLink, endpoint: &str, value: Option<Value>) -> bool {
        if self.write.is_pending() || self.settling || !self.is_loaded() || !link.is_ready() {
            return false;
        }
        self.refusal = None;
        self.write.send(link, endpoint, value.as_ref());
        true
    }

    /// Chooses a preset, 0 to 2.
    pub fn set_preset(&mut self, link: &CoreLink, preset: usize) -> bool {
        let Some(name) = PRESETS.get(preset) else { return false };
        if self.saved.tab.as_deref() == Some(name) {
            return false;
        }
        self.change(link, &endpoint::set_data("selected_tab_no"), Some(json!(name)))
    }

    /// `slot` of the preset in use changed by `edit`, and nothing else: the core keeps every
    /// slot a change does not name, so a slot this screen read a while ago is not sent back
    /// over what another screen stored since.
    fn with_slot(saved: Option<&Value>, tab: &str, slot: &str, edit: impl FnOnce(&mut Map<String, Value>)) -> Option<Value> {
        let mut entry = saved?.get(tab)?.get(slot)?.as_object()?.clone();
        edit(&mut entry);
        Some(json!({ (tab): { (slot): entry } }))
    }

    /// Chooses your language of the preset in use, by its key.
    pub fn set_yours(&mut self, link: &CoreLink, key: &str) -> bool {
        let (Some(tab), Some(language)) = (self.saved.tab.clone(), self.language(key)) else { return false };
        let value = Self::with_slot(self.saved.yours.as_ref(), &tab, "1", |slot| {
            slot.insert("language".into(), json!(language.language));
            slot.insert("country".into(), json!(language.country));
        });
        value.is_some() && self.change(link, &endpoint::set_data("selected_your_languages"), value)
    }

    /// Chooses the language of a target, 0 to 2, by its key.
    pub fn set_target(&mut self, link: &CoreLink, target: usize, key: &str) -> bool {
        let (Some(tab), Some(slot), Some(language)) = (self.saved.tab.clone(), PRESETS.get(target), self.language(key)) else { return false };
        let value = Self::with_slot(self.saved.targets.as_ref(), &tab, slot, |entry| {
            entry.insert("language".into(), json!(language.language));
            entry.insert("country".into(), json!(language.country));
        });
        value.is_some() && self.change(link, &endpoint::set_data("selected_target_languages"), value)
    }

    /// Adds the next target, or removes the last one. A removed target keeps its language.
    pub fn set_target_count(&mut self, link: &CoreLink, add: bool) -> bool {
        let Some(view) = self.view() else { return false };
        // Adding uses the first slot after the first that is not in use; removing gives up the
        // last one in use. The slots are looked at one by one: the core also keeps a second
        // slot off with a third one on.
        let later = view.targets.iter().enumerate().skip(1);
        let found = if add { later.clone().find(|(_, (_, used))| !used) } else { later.clone().filter(|(_, (_, used))| *used).last() };
        let Some((target, _)) = found.filter(|(target, _)| *target < PRESETS.len()) else { return false };
        let Some(tab) = self.saved.tab.clone() else { return false };
        let value = Self::with_slot(self.saved.targets.as_ref(), &tab, PRESETS[target], |entry| {
            entry.insert("enable".into(), json!(add));
        });
        value.is_some() && self.change(link, &endpoint::set_data("selected_target_languages"), value)
    }

    /// Exchanges your language with the first target of the preset in use.
    pub fn swap(&mut self, link: &CoreLink) -> bool {
        self.change(link, &endpoint::run("swap_your_language_and_target_language"), None)
    }

    fn engine_change(&self, id: &str) -> Option<Value> {
        let tab = self.saved.tab.as_deref()?;
        let engines = self.saved.engines.as_ref()?.as_object()?;
        (engines.get(tab).and_then(Value::as_str) != Some(id)).then(|| json!({ (tab): id }))
    }

    /// Chooses the translator of the preset in use.
    pub fn set_engine(&mut self, link: &CoreLink, id: &str) -> bool {
        let Some(change) = self.engine_change(id) else { return false };
        self.change(link, &endpoint::set_data("selected_translation_engines"), Some(change))
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, tab: &str, yours: Value, targets: Value, engines: Value, selectable: &[&str], languages: &[(&str, &str)]) {
        self.saved = Saved { tab: Some(tab.to_owned()), yours: Some(yours), targets: Some(targets), engines: Some(engines) };
        self.selectable_engines = Some(selectable.iter().map(|id| (*id).to_owned()).collect());
        self.languages = languages.iter().map(|(language, country)| Language { language: (*language).to_owned(), country: (*country).to_owned() }).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> (Value, Value, Value) {
        let slot = |language: &str, country: &str, enable: bool| json!({ "language": language, "country": country, "enable": enable });
        let yours = json!({
            "1": { "1": slot("Japanese", "Japan", true) },
            "2": { "1": slot("English", "United States", true) },
            "3": { "1": slot("Japanese", "Japan", true) },
        });
        let tab = json!({ "1": slot("English", "United States", true), "2": slot("Korean", "South Korea", false), "3": slot("French", "France", false) });
        let targets = json!({ "1": tab.clone(), "2": tab.clone(), "3": tab });
        let engines = json!({ "1": "CTranslate2", "2": "DeepL_API", "3": "CTranslate2" });
        (yours, targets, engines)
    }

    fn settings() -> LanguageSettings {
        let mut settings = LanguageSettings::new();
        let (yours, targets, engines) = slots();
        settings.set_for_test("1", yours, targets, engines, &["CTranslate2", "DeepL_API"], &[("Japanese", "Japan"), ("English", "United States"), ("Korean", "South Korea")]);
        settings
    }

    #[test]
    fn choices_read_again_are_fresh_only_once_every_read_has_come_back() {
        let mut settings = settings();
        assert!(settings.is_fresh());
        settings.refresh();
        assert!(!settings.is_fresh());
        // The reads are sent; one of them fails: the choices stay as they were read before,
        // and are read again.
        settings.asked = Some(Instant::now());
        settings.read_failed();
        settings.reads_in();
        assert!(!settings.is_fresh());
        assert_eq!(settings.asked, None, "sent again at once");
        // Read again, every read back: fresh.
        settings.asked = Some(Instant::now());
        settings.reads_in();
        assert!(settings.is_fresh());
        // A read that fails while nothing was refreshed changes nothing.
        settings.read_failed();
        settings.reads_in();
        assert!(settings.is_fresh());
        // A change was answered and its reads are not in yet: the choices may be the ones of
        // before it.
        settings.settling = true;
        assert!(!settings.is_fresh());
        // One of those reads fails: read again, still not fresh.
        settings.asked = Some(Instant::now());
        settings.read_failed();
        settings.reads_in();
        assert!(!settings.is_fresh());
        assert_eq!(settings.asked, None, "sent again at once");
        // Read again, every read back: fresh.
        settings.asked = Some(Instant::now());
        settings.reads_in();
        assert!(settings.is_fresh());
    }

    #[test]
    fn nothing_is_shown_before_the_cores_choices_are_in() {
        assert_eq!(LanguageSettings::new().view(), None);
    }

    #[test]
    fn the_view_is_the_preset_in_use_with_its_languages_and_translator() {
        let _language = astarot_i18n::testing::use_language("en");
        let view = settings().view().expect("loaded");
        assert_eq!(view.preset, 0);
        assert_eq!(view.pair(), ("Japanese (Japan)".to_owned(), "English (United States)".to_owned()));
        let used: Vec<bool> = view.targets.iter().map(|(_, used)| *used).collect();
        assert_eq!(used, [true, false, false], "only the first target is in use");
        assert!(view.can_add_target() && !view.can_remove_target());
        // A saved language the list does not hold is still among the choices.
        assert!(view.languages.iter().any(|(_, label)| label == "French (France)"));
        assert_eq!(view.engine, "CTranslate2");
        // Every translator is listed, in the shipping app's order; the two the core offers can
        // be chosen, and the others are there as ones that cannot.
        assert_eq!(view.engines.len(), ENGINE_NAMES.len());
        let offered: Vec<&str> = view.engines.iter().filter(|choice| choice.available).map(|choice| choice.name.as_str()).collect();
        assert_eq!(offered, ["AI translation (local)", "DeepL API"], "the local one is named as its section of the settings");
        assert_eq!(view.engines[0].id, LOCAL_ENGINE);
        assert!(view.some_engines_unavailable());
        assert_eq!(view.engine_name(), "AI translation (local)");
        assert!(!view.busy);
    }

    #[test]
    fn the_translator_in_use_is_listed_also_when_it_cannot_be_chosen_or_has_no_name_here() {
        let mut settings = LanguageSettings::new();
        let (yours, targets, _) = slots();
        // In use, but not among the ones the core offers now (its key was removed).
        let engines = json!({ "1": "DeepL_API", "2": "CTranslate2", "3": "CTranslate2" });
        settings.set_for_test("1", yours.clone(), targets.clone(), engines, &["CTranslate2", "Brand_New_API"], &[]);
        let view = settings.view().expect("loaded");
        let of = |id: &str| view.engines.iter().find(|choice| choice.id == id).expect("listed").clone();
        assert!(!of("DeepL_API").available);
        assert!(of("CTranslate2").available);
        // One the core offers that this screen has no name for is listed last, by its id.
        assert_eq!(view.engines.last().map(|choice| (choice.name.as_str(), choice.available)), Some(("Brand_New_API", true)));
        assert_eq!(view.engines.iter().filter(|choice| choice.id == "DeepL_API").count(), 1);
    }

    #[test]
    fn the_first_target_is_in_use_whatever_was_saved() {
        let mut settings = LanguageSettings::new();
        let (yours, mut targets, engines) = slots();
        targets["1"]["1"]["enable"] = json!(false);
        settings.set_for_test("1", yours, targets, engines, &["CTranslate2"], &[]);
        assert!(settings.view().expect("loaded").targets[0].1);
    }

    #[test]
    fn a_slot_is_changed_in_the_preset_in_use_and_nowhere_else() {
        let (_, targets, _) = slots();
        let changed = LanguageSettings::with_slot(Some(&targets), "2", "2", |slot| {
            slot.insert("enable".into(), json!(true));
        })
        .expect("the slot is there");
        assert_eq!(changed, json!({ "2": { "2": { "language": "Korean", "country": "South Korea", "enable": true } } }));
        assert_eq!(LanguageSettings::with_slot(Some(&targets), "9", "1", |_| {}), None, "no such preset");
    }

    #[test]
    fn an_engine_change_names_only_the_preset_in_use() {
        let settings = settings();
        assert_eq!(settings.engine_change("CTranslate2"), None);
        assert_eq!(settings.engine_change("DeepL_API"), Some(json!({ "1": "DeepL_API" })));
    }

    #[test]
    fn a_translator_this_screen_does_not_name_is_shown_by_its_id() {
        assert_eq!(engine_label("Brand_New_API"), "Brand_New_API");
        assert_eq!(engine_label("Papago_API"), "Papago (NAVER Cloud)");
    }
}
