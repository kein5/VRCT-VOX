//! The uses picked at the top of the settings menu, and the pages they show.
//!
//! A use only chooses what is shown: nothing here turns a
//! feature on or off, and no device, route or model changes.
//!
//! - Several purposes can be picked; a page any of them shows is in the menu. "Everything" and the
//!   specific purposes never stay picked together.
//! - The page open now is in the menu whatever is picked, and so is a page that holds a setting
//!   the user turned on or changed ([`surfaced_pages`]).
//! - While specific purposes are picked, Advanced and Experimental wait behind "More pages".
//! - Where the app is used (VR, the desktop or both) chooses parts inside the pages, not the
//!   pages of the menu.

use astarot_core::config::{Config, keys};
use astarot_i18n::Key;
use astarot_i18n::keys::config_page::usage_presets::{environments, items};
use serde_json::{Value, json};

use super::pages::{PAGES, PageId};

/// What the app is used for (`USAGE_PRESETS`), in the order the list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Purpose {
    Translation,
    Nonverbal,
    VoiceChanger,
    Accessibility,
    /// Everything, as before the uses.
    All,
}

impl Purpose {
    pub const ALL: [Purpose; 5] =
        [Purpose::Translation, Purpose::Nonverbal, Purpose::VoiceChanger, Purpose::Accessibility, Purpose::All];

    /// The id the setting saves.
    pub const fn id(self) -> &'static str {
        match self {
            Purpose::Translation => "translation",
            Purpose::Nonverbal => "nonverbal",
            Purpose::VoiceChanger => "voice_changer",
            Purpose::Accessibility => "accessibility",
            Purpose::All => "all",
        }
    }

    pub fn from_id(id: &str) -> Option<Purpose> {
        Purpose::ALL.into_iter().find(|purpose| purpose.id() == id)
    }

    pub const fn label(self) -> Key {
        match self {
            Purpose::Translation => items::translation::LABEL,
            Purpose::Nonverbal => items::nonverbal::LABEL,
            Purpose::VoiceChanger => items::voice_changer::LABEL,
            Purpose::Accessibility => items::accessibility::LABEL,
            Purpose::All => items::all::LABEL,
        }
    }

    /// What the purpose is for, said in its tooltip.
    pub const fn description(self) -> Key {
        match self {
            Purpose::Translation => items::translation::DESC,
            Purpose::Nonverbal => items::nonverbal::DESC,
            Purpose::VoiceChanger => items::voice_changer::DESC,
            Purpose::Accessibility => items::accessibility::DESC,
            Purpose::All => items::all::DESC,
        }
    }

    /// The pages the purpose shows, beside the ones that are always shown.
    pub fn pages(self) -> &'static [PageId] {
        use PageId::{Device, Ocr, Rvc, Transcription, Translation, Tts, Vr, Vrchat};
        match self {
            Purpose::Translation => &[Translation, Transcription, Vrchat, Vr, Device],
            Purpose::Nonverbal => &[Tts, Ocr, Transcription, Vrchat, Vr, Device],
            Purpose::VoiceChanger => &[Rvc, Device],
            Purpose::Accessibility => &[Transcription, Ocr, Vr, Device],
            Purpose::All => &ALL_PAGES,
        }
    }
}

const ALL_PAGES: [PageId; 16] = {
    let mut pages = [PageId::Translation; 16];
    let mut index = 0;
    while index < PAGES.len() {
        pages[index] = PAGES[index].id;
        index += 1;
    }
    pages
};

/// Where the app is used (`USAGE_ENVIRONMENT`), in the order the list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Environment {
    Vr,
    Desktop,
    /// What a new install and an unknown value count as: nothing is hidden for either.
    #[default]
    Both,
}

impl Environment {
    pub const ALL: [Environment; 3] = [Environment::Vr, Environment::Desktop, Environment::Both];

    /// The id the setting saves.
    pub const fn id(self) -> &'static str {
        match self {
            Environment::Vr => "vr",
            Environment::Desktop => "desktop",
            Environment::Both => "both",
        }
    }

    /// The environment as saved, or [`Environment::Both`] for a value this version cannot read.
    pub fn from_saved(id: &str) -> Environment {
        Environment::ALL.into_iter().find(|environment| environment.id() == id).unwrap_or_default()
    }

    pub const fn label(self) -> Key {
        match self {
            Environment::Vr => environments::vr::LABEL,
            Environment::Desktop => environments::desktop::LABEL,
            Environment::Both => environments::both::LABEL,
        }
    }

    pub const fn description(self) -> Key {
        match self {
            Environment::Vr => environments::vr::DESC,
            Environment::Desktop => environments::desktop::DESC,
            Environment::Both => environments::both::DESC,
        }
    }
}

/// The purposes as saved, in the list's order, or `None` when the value names none this version
/// knows: until they are known nothing is hidden. A saved list that mixes "Everything" with
/// specific purposes is "Everything", so nothing in sight goes away.
pub fn picked_purposes<S: AsRef<str>>(saved: &[S]) -> Option<Vec<Purpose>> {
    let picked: Vec<Purpose> =
        Purpose::ALL.into_iter().filter(|purpose| saved.iter().any(|id| id.as_ref() == purpose.id())).collect();
    if picked.is_empty() {
        None
    } else if picked.contains(&Purpose::All) {
        Some(vec![Purpose::All])
    } else {
        Some(picked)
    }
}

/// Both screens compare and store under the same config lock. On a conflict the next
/// frame reads the newer choice, and the menu must not report a successful write.
pub(crate) fn save_environment(config: &Config, expected: Environment, next: Environment) -> bool {
    matches!(
        config.write_json_when(keys::USAGE_ENVIRONMENT, |saved| (saved == expected.id()).then(|| json!(next.id()))),
        Ok(Some(_))
    )
}

pub(crate) fn save_purposes(config: &Config, expected: &[Purpose], next: &[Purpose]) -> bool {
    let ids = |purposes: &[Purpose]| purposes.iter().map(|purpose| purpose.id()).collect::<Vec<_>>();
    let expected = json!(ids(expected));
    matches!(
        config.write_json_when(keys::USAGE_PRESETS, |saved| (*saved == expected).then(|| json!(ids(next)))),
        Ok(Some(_))
    )
}

/// The purposes after one is picked or unpicked. "Everything" clears the specific ones, and a
/// specific one clears "Everything". The last one picked stays: something is always picked.
pub fn toggle_purpose(picked: Option<&[Purpose]>, purpose: Purpose) -> Vec<Purpose> {
    let current: Vec<Purpose> = picked.map_or_else(|| vec![Purpose::All], <[Purpose]>::to_vec);
    if purpose == Purpose::All {
        return vec![Purpose::All];
    }
    let was_picked = current.contains(&purpose);
    let next: Vec<Purpose> = Purpose::ALL
        .into_iter()
        .filter(|other| *other != Purpose::All)
        .filter(|other| if *other == purpose { !was_picked } else { current.contains(other) })
        .collect();
    if next.is_empty() { current } else { next }
}

/// Whether specific purposes are picked: known, and not "Everything".
pub fn is_specific(picked: Option<&[Purpose]>) -> bool {
    picked.is_some_and(|picked| !picked.contains(&Purpose::All))
}

/// Whether a page is behind "More pages" for the purposes picked.
pub fn is_page_tucked(picked: Option<&[Purpose]>, page: PageId) -> bool {
    is_specific(picked) && page.spec().tucked
}

/// Whether a page is in the menu. `keep`: the page stays whatever the purposes: the page open
/// now, a page that holds a setting the user turned on or changed, or one "More pages" shows.
pub fn is_page_shown(picked: Option<&[Purpose]>, page: PageId, keep: bool) -> bool {
    let Some(purposes) = picked.filter(|_| !keep) else {
        return true;
    };
    if is_page_tucked(picked, page) {
        return false;
    }
    page.spec().always || purposes.iter().any(|purpose| purpose.pages().contains(&page))
}

/// Whether a page exists: unimplemented stub pages are hidden, and a page of an experimental
/// feature exists only while the feature is on. `features` is the saved `EXPERIMENTAL_FEATURES`.
pub fn is_page_available(page: PageId, features: &Value) -> bool {
    let spec = page.spec();
    !spec.hidden && spec.feature.is_none_or(|feature| features.get(feature).and_then(Value::as_bool) == Some(true))
}

/// VRChat's own address and port, which count as not changed.
const OSC_DEFAULT_ADDRESS: &str = "127.0.0.1";
const OSC_DEFAULT_PORT: i64 = 9000;

/// The settings that keep a page in the menu while they are on or changed from their default
/// (`TuckedPageSettings` of the Tauri UI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceSettings {
    pub websocket: bool,
    pub obs_browser_source: bool,
    pub auto_export_logs: bool,
    pub osc_ip_address: String,
    pub osc_port: i64,
    pub osc_query: bool,
    pub rvc_block_ms: i64,
    /// Whether an experimental feature is on.
    pub experimental_feature: bool,
    pub vr_panel: bool,
}

impl Default for SurfaceSettings {
    /// Nothing set up: every setting at its default.
    fn default() -> Self {
        Self {
            websocket: false,
            obs_browser_source: false,
            auto_export_logs: false,
            osc_ip_address: OSC_DEFAULT_ADDRESS.to_owned(),
            osc_port: OSC_DEFAULT_PORT,
            osc_query: true,
            rvc_block_ms: 0,
            experimental_feature: false,
            vr_panel: false,
        }
    }
}

impl SurfaceSettings {
    /// Reads the settings. It only reads: nothing is asked of the core and nothing is written.
    pub fn read(config: &Config) -> Self {
        let features = config.read_json(keys::EXPERIMENTAL_FEATURES);
        Self {
            websocket: config.read(keys::WEBSOCKET_SERVER),
            obs_browser_source: config.read(keys::OBS_BROWSER_SOURCE),
            auto_export_logs: config.read(keys::LOGGER_FEATURE),
            osc_ip_address: config.read(keys::OSC_IP_ADDRESS),
            osc_port: config.read(keys::OSC_PORT),
            osc_query: config.read(keys::OSC_QUERY),
            rvc_block_ms: config.read(keys::RVC_BLOCK_MS),
            experimental_feature: features
                .as_object()
                .is_some_and(|features| features.values().any(|on| on.as_bool() == Some(true))),
            vr_panel: config.read(keys::OVERLAY_VR_PANEL),
        }
    }

    /// Whether the user set up something on Advanced: a connection turned on, logs written out,
    /// VRChat's address or OSCQuery changed, or the RVC block chosen.
    fn advanced_set_up(&self) -> bool {
        self.websocket
            || self.obs_browser_source
            || self.auto_export_logs
            || (!self.osc_ip_address.is_empty() && self.osc_ip_address != OSC_DEFAULT_ADDRESS)
            || self.osc_port != OSC_DEFAULT_PORT
            || !self.osc_query
            || self.rvc_block_ms != 0
    }
}

/// The pages that hold a setting the user turned on or changed: they stay in the menu whatever
/// the purposes. The VR page while the VR UI is on, and the pages behind "More pages". In the
/// menu's order.
pub fn surfaced_pages(settings: &SurfaceSettings) -> Vec<PageId> {
    let mut pages = Vec::new();
    if settings.vr_panel {
        pages.push(PageId::Vr);
    }
    if settings.advanced_set_up() {
        pages.push(PageId::AdvancedSettings);
    }
    if settings.experimental_feature {
        pages.push(PageId::ExperimentalFeatures);
    }
    pages
}

/// What the menu shows: the uses picked, and the settings that keep a page in sight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    /// The purposes picked, or `None` while they are not known.
    pub purposes: Option<Vec<Purpose>>,
    pub environment: Environment,
    /// The saved `EXPERIMENTAL_FEATURES`.
    pub features: Value,
    pub surfaced: Vec<PageId>,
}

impl Usage {
    /// Reads the uses and what they depend on from the settings. It only reads.
    pub fn read(config: &Config) -> Self {
        Self {
            purposes: picked_purposes(&config.read(keys::USAGE_PRESETS)),
            environment: Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT)),
            features: config.read_json(keys::EXPERIMENTAL_FEATURES),
            surfaced: surfaced_pages(&SurfaceSettings::read(config)),
        }
    }

    /// The purposes picked, for the helpers of this module.
    pub fn picked(&self) -> Option<&[Purpose]> {
        self.purposes.as_deref()
    }

    /// Whether the page exists now ([`is_page_available`]).
    pub fn has_page(&self, page: PageId) -> bool {
        is_page_available(page, &self.features)
    }

    /// Whether the page stays in the menu whatever the purposes: the page open now, or one that
    /// holds a setting the user turned on or changed.
    fn kept(&self, page: PageId, open: PageId) -> bool {
        page == open || self.surfaced.contains(&page)
    }

    /// The pages of the menu, in its order. `open` is the page shown now; `more_pages` is whether
    /// "More pages" is showing what the purposes leave behind it.
    pub fn menu_pages(&self, open: PageId, more_pages: bool) -> Vec<PageId> {
        let picked = self.picked();
        PageId::all()
            .filter(|page| self.has_page(*page))
            .filter(|page| {
                let keep = self.kept(*page, open) || (more_pages && is_page_tucked(picked, *page));
                is_page_shown(picked, *page, keep)
            })
            .collect()
    }

    /// How many pages wait behind "More pages": none while "Everything" is picked.
    pub fn tucked_count(&self, open: PageId) -> usize {
        let picked = self.picked();
        PageId::all()
            .filter(|page| self.has_page(*page) && is_page_tucked(picked, *page) && !self.kept(*page, open))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(purposes: &[Purpose]) -> Usage {
        Usage {
            purposes: Some(purposes.to_vec()),
            environment: Environment::Both,
            features: json!({}),
            surfaced: Vec::new(),
        }
    }

    fn ids(pages: &[PageId]) -> Vec<&'static str> {
        pages.iter().map(|page| page.id()).collect()
    }

    #[test]
    fn the_saved_purposes_are_read_in_the_lists_order() {
        assert_eq!(picked_purposes(&["voice_changer", "translation"]), Some(vec![Purpose::Translation, Purpose::VoiceChanger]));
        // "Everything" with a specific purpose is "Everything".
        assert_eq!(picked_purposes(&["translation", "all"]), Some(vec![Purpose::All]));
        // A value that names none this version knows hides nothing.
        assert_eq!(picked_purposes(&["basic"]), None);
        assert_eq!(picked_purposes::<&str>(&[]), None);
        assert_eq!(Environment::from_saved("desktop"), Environment::Desktop);
        assert_eq!(Environment::from_saved("moon"), Environment::Both);
    }

    #[test]
    fn everything_and_the_specific_purposes_exclude_each_other() {
        use Purpose::{Accessibility, All, Translation, VoiceChanger};
        assert_eq!(toggle_purpose(Some(&[All]), Translation), [Translation]);
        assert_eq!(toggle_purpose(Some(&[Translation]), VoiceChanger), [Translation, VoiceChanger]);
        assert_eq!(toggle_purpose(Some(&[Translation, VoiceChanger]), Translation), [VoiceChanger]);
        assert_eq!(toggle_purpose(Some(&[VoiceChanger, Accessibility]), All), [All]);
        // The last one picked cannot be unpicked.
        assert_eq!(toggle_purpose(Some(&[VoiceChanger]), VoiceChanger), [VoiceChanger]);
        assert_eq!(toggle_purpose(Some(&[All]), All), [All]);
        // Not known yet: picking starts from "Everything".
        assert_eq!(toggle_purpose(None, Accessibility), [Accessibility]);
    }

    #[test]
    fn everything_shows_every_page_that_exists() {
        let everything = usage(&[Purpose::All]);
        // Talk AI is hidden until its controls are ready, and Saved phrases exists only while its
        // experimental feature is on.
        assert_eq!(everything.menu_pages(PageId::Translation, false).len(), 14 + usize::from(cfg!(feature = "talk-preview")));
        assert_eq!(everything.menu_pages(PageId::Translation, false).contains(&PageId::TalkAi), cfg!(feature = "talk-preview"));
        assert_eq!(everything.tucked_count(PageId::Translation), 0);
        let with_phrases = Usage { features: json!({ "saved_phrases": true }), ..everything };
        let visible: Vec<PageId> = PageId::all().filter(|page| !page.spec().hidden).collect();
        assert_eq!(with_phrases.menu_pages(PageId::Translation, false), visible);
        // Not known yet: nothing available is hidden.
        let unknown = Usage { purposes: None, ..usage(&[]) };
        assert_eq!(unknown.menu_pages(PageId::Translation, false).len(), 14 + usize::from(cfg!(feature = "talk-preview")));
    }

    #[test]
    fn a_purpose_shows_its_pages_and_the_ones_always_shown() {
        let changer = usage(&[Purpose::VoiceChanger]);
        let expected = |mut pages: Vec<&'static str>| {
            if cfg!(feature = "talk-preview") {
                pages.insert(0, "talk_ai");
            }
            pages
        };
        assert_eq!(
            ids(&changer.menu_pages(PageId::Rvc, false)),
            expected(vec!["rvc", "device", "appearance", "hotkeys", "updater", "about_vrct"])
        );
        // Advanced and Experimental wait behind "More pages", which shows them in their group.
        assert_eq!(changer.tucked_count(PageId::Rvc), 2);
        assert_eq!(
            ids(&changer.menu_pages(PageId::Rvc, true)),
            expected(vec!["rvc", "device", "appearance", "hotkeys", "updater", "advanced_settings", "experimental_features", "about_vrct"])
        );
        // Several purposes: what any of them shows.
        let both = usage(&[Purpose::Translation, Purpose::VoiceChanger]);
        assert!(both.menu_pages(PageId::Rvc, false).contains(&PageId::Translation));
        assert!(!both.menu_pages(PageId::Rvc, false).contains(&PageId::Tts));
    }

    #[test]
    fn the_page_open_now_and_a_page_with_a_changed_setting_stay_in_the_menu() {
        let changer = usage(&[Purpose::VoiceChanger]);
        // Opened by the search: in the menu while it is open.
        assert!(changer.menu_pages(PageId::Ocr, false).contains(&PageId::Ocr));
        assert!(!changer.menu_pages(PageId::Rvc, false).contains(&PageId::Ocr));
        // A tucked page that is open no longer counts among "More pages".
        assert_eq!(changer.tucked_count(PageId::AdvancedSettings), 1);

        let set_up = SurfaceSettings { osc_port: 9100, vr_panel: true, ..SurfaceSettings::default() };
        assert_eq!(surfaced_pages(&set_up), [PageId::Vr, PageId::AdvancedSettings]);
        assert_eq!(surfaced_pages(&SurfaceSettings::default()), []);
        let experimental = SurfaceSettings { experimental_feature: true, ..SurfaceSettings::default() };
        assert_eq!(surfaced_pages(&experimental), [PageId::ExperimentalFeatures]);
        let surfaced = Usage { surfaced: surfaced_pages(&set_up), ..changer };
        let pages = surfaced.menu_pages(PageId::Rvc, false);
        assert!(pages.contains(&PageId::Vr) && pages.contains(&PageId::AdvancedSettings));
        assert_eq!(surfaced.tucked_count(PageId::Rvc), 1);
    }
}
