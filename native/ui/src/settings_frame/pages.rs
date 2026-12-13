//! The pages of the settings and their groups, as the Tauri UI declares them.
//!
//! The source of truth is `src-ui/logics/catalog/settingsPages.ts`: sixteen pages in four groups,
//! in the order a conversation uses them. This table repeats it, and a test of this crate reads
//! that file and fails when the two differ. A page's name is the text of
//! `config_page.side_menu_labels.<id>`, and a group's heading that of
//! `config_page.side_menu_groups.<id>`, the keys the Tauri UI shows.

use astarot_i18n::Key;
use astarot_i18n::keys::config_page::{side_menu_groups, side_menu_labels};
use cpui::IconName;

/// A group of the settings menu, in the menu's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageGroup {
    Conversation,
    VoiceAndReading,
    Comfort,
    App,
}

impl PageGroup {
    /// Every group, in the menu's order.
    pub const ALL: [PageGroup; 4] =
        [PageGroup::Conversation, PageGroup::VoiceAndReading, PageGroup::Comfort, PageGroup::App];

    /// The id the Tauri UI knows the group by.
    pub const fn id(self) -> &'static str {
        match self {
            PageGroup::Conversation => "conversation",
            PageGroup::VoiceAndReading => "voice_and_reading",
            PageGroup::Comfort => "comfort",
            PageGroup::App => "app",
        }
    }

    /// The group's heading in the menu.
    pub const fn label(self) -> Key {
        match self {
            PageGroup::Conversation => side_menu_groups::CONVERSATION,
            PageGroup::VoiceAndReading => side_menu_groups::VOICE_AND_READING,
            PageGroup::Comfort => side_menu_groups::COMFORT,
            PageGroup::App => side_menu_groups::APP,
        }
    }

    /// The group's pages, in the menu's order.
    pub fn pages(self) -> impl Iterator<Item = PageId> {
        PAGES.iter().filter(move |page| page.group == self).map(|page| page.id)
    }
}

/// A page of the settings, in the menu's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PageId {
    /// The page the settings open on before another was chosen: the first one in the menu.
    #[default]
    Translation,
    Transcription,
    Vrchat,
    Vr,
    TalkAi,
    SavedPhrases,
    Tts,
    Rvc,
    Ocr,
    Device,
    Appearance,
    Hotkeys,
    Updater,
    AdvancedSettings,
    ExperimentalFeatures,
    AboutVrct,
}

/// What the catalog says of one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSpec {
    pub id: PageId,
    pub group: PageGroup,
    /// In the menu whatever the uses picked.
    pub always: bool,
    /// Behind "More pages" at the menu's foot while specific uses are picked.
    pub tucked: bool,
    /// The experimental feature the page exists with: off, the page is in neither the menu nor
    /// the settings.
    pub feature: Option<&'static str>,
    /// A page under development, kept in the catalog but hidden from navigation and
    /// search in the shipping CPUI app.
    pub hidden: bool,
}

const fn page(id: PageId, group: PageGroup, always: bool) -> PageSpec {
    PageSpec { id, group, always, tucked: false, feature: None, hidden: false }
}

/// Every page, in the menu's order (`SETTINGS_PAGES` of the Tauri UI's catalog).
pub const PAGES: [PageSpec; 16] = [
    page(PageId::Translation, PageGroup::Conversation, false),
    page(PageId::Transcription, PageGroup::Conversation, false),
    page(PageId::Vrchat, PageGroup::Conversation, false),
    page(PageId::Vr, PageGroup::Conversation, false),
    PageSpec { hidden: true, ..page(PageId::TalkAi, PageGroup::Conversation, true) },
    PageSpec { feature: Some("saved_phrases"), ..page(PageId::SavedPhrases, PageGroup::Conversation, true) },
    page(PageId::Tts, PageGroup::VoiceAndReading, false),
    page(PageId::Rvc, PageGroup::VoiceAndReading, false),
    page(PageId::Ocr, PageGroup::VoiceAndReading, false),
    page(PageId::Device, PageGroup::Comfort, false),
    page(PageId::Appearance, PageGroup::Comfort, true),
    page(PageId::Hotkeys, PageGroup::Comfort, true),
    page(PageId::Updater, PageGroup::App, true),
    PageSpec { tucked: true, ..page(PageId::AdvancedSettings, PageGroup::App, true) },
    PageSpec { tucked: true, ..page(PageId::ExperimentalFeatures, PageGroup::App, true) },
    page(PageId::AboutVrct, PageGroup::App, true),
];

impl PageId {
    /// The id the Tauri UI and the saved settings know the page by.
    pub const fn id(self) -> &'static str {
        match self {
            PageId::Translation => "translation",
            PageId::Transcription => "transcription",
            PageId::Vrchat => "vrchat",
            PageId::Vr => "vr",
            PageId::TalkAi => "talk_ai",
            PageId::SavedPhrases => "saved_phrases",
            PageId::Tts => "tts",
            PageId::Rvc => "rvc",
            PageId::Ocr => "ocr",
            PageId::Device => "device",
            PageId::Appearance => "appearance",
            PageId::Hotkeys => "hotkeys",
            PageId::Updater => "updater",
            PageId::AdvancedSettings => "advanced_settings",
            PageId::ExperimentalFeatures => "experimental_features",
            PageId::AboutVrct => "about_vrct",
        }
    }

    /// The page of an id, or `None` for an id that names no page.
    pub fn from_id(id: &str) -> Option<PageId> {
        PAGES.iter().map(|page| page.id).find(|page| page.id() == id)
    }

    /// Every page, in the menu's order.
    pub fn all() -> impl Iterator<Item = PageId> {
        PAGES.iter().map(|page| page.id)
    }

    /// What the catalog says of the page.
    pub fn spec(self) -> &'static PageSpec {
        PAGES.iter().find(|page| page.id == self).expect("every page is in the table")
    }

    /// The page's name in the menu, in the search and at the head of the page.
    pub const fn label(self) -> Key {
        match self {
            PageId::Translation => side_menu_labels::TRANSLATION,
            PageId::Transcription => side_menu_labels::TRANSCRIPTION,
            PageId::Vrchat => side_menu_labels::VRCHAT,
            PageId::Vr => side_menu_labels::VR,
            PageId::TalkAi => side_menu_labels::TALK_AI,
            PageId::SavedPhrases => side_menu_labels::SAVED_PHRASES,
            PageId::Tts => side_menu_labels::TTS,
            PageId::Rvc => side_menu_labels::RVC,
            PageId::Ocr => side_menu_labels::OCR,
            PageId::Device => side_menu_labels::DEVICE,
            PageId::Appearance => side_menu_labels::APPEARANCE,
            PageId::Hotkeys => side_menu_labels::HOTKEYS,
            PageId::Updater => side_menu_labels::UPDATER,
            PageId::AdvancedSettings => side_menu_labels::ADVANCED_SETTINGS,
            PageId::ExperimentalFeatures => side_menu_labels::EXPERIMENTAL_FEATURES,
            PageId::AboutVrct => side_menu_labels::ABOUT_VRCT,
        }
    }

    /// The page's icon in the menu. The Tauri UI draws its own pictures; these are the nearest
    /// of CPUI's set.
    pub const fn icon(self) -> IconName {
        match self {
            PageId::Translation => IconName::Globe,
            PageId::Transcription => IconName::Mic,
            PageId::Vrchat => IconName::MessageSquare,
            PageId::Vr => IconName::Monitor,
            PageId::TalkAi => IconName::Sparkle,
            PageId::SavedPhrases => IconName::Send,
            PageId::Tts => IconName::VolumeHigh,
            PageId::Rvc => IconName::MusicNote,
            PageId::Ocr => IconName::Eye,
            PageId::Device => IconName::Headphones,
            PageId::Appearance => IconName::Palette,
            PageId::Hotkeys => IconName::Keyboard,
            PageId::Updater => IconName::Refresh,
            PageId::AdvancedSettings => IconName::Code,
            PageId::ExperimentalFeatures => IconName::Lightbulb,
            PageId::AboutVrct => IconName::Info,
        }
    }
}

/// A feature's name and the short name it carries in brackets at its end, as
/// `splitFeatureLabel` of the Tauri UI splits it: "Text to speech (TTS)" is "Text to speech" and
/// "(TTS)". The menu shows the name on one line and keeps the whole in the tooltip and the
/// accessible name. A label without such an end, or with a bracket elsewhere, stays whole.
pub fn split_feature_label(label: &str) -> (&str, Option<&str>) {
    const OPEN: [char; 2] = ['(', '（'];
    const CLOSE: [char; 2] = [')', '）'];
    let is_bracket = |c: char| OPEN.contains(&c) || CLOSE.contains(&c);
    let whole = (label, None);
    let Some(before_close) = label.strip_suffix(CLOSE) else {
        return whole;
    };
    let Some(open) = before_close.rfind(OPEN) else {
        return whole;
    };
    let inside = &before_close[open..];
    let inside = &inside[inside.chars().next().map_or(0, char::len_utf8)..];
    let name = label[..open].trim_end();
    if inside.is_empty() || inside.contains(is_bracket) || name.is_empty() || name.contains(is_bracket) {
        return whole;
    }
    (name, Some(&label[open..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_page_is_the_first_of_the_menu() {
        assert_eq!(PageId::default(), PAGES[0].id);
        assert_eq!(PageId::all().count(), 16);
        for page in PageId::all() {
            assert_eq!(PageId::from_id(page.id()), Some(page));
        }
        assert_eq!(PageId::from_id("others"), None);
    }

    #[test]
    fn every_group_has_its_pages_in_one_run() {
        // The menu draws group after group: a page of a group never stands among another's.
        let groups: Vec<PageGroup> = PAGES.iter().map(|page| page.group).collect();
        let mut runs = groups.clone();
        runs.dedup();
        assert_eq!(runs, PageGroup::ALL);
        assert_eq!(PageGroup::ALL.iter().map(|group| group.pages().count()).collect::<Vec<_>>(), [6, 3, 3, 4]);
    }

    #[test]
    fn a_feature_label_splits_before_its_bracket() {
        assert_eq!(split_feature_label("Text to speech (TTS)"), ("Text to speech", Some("(TTS)")));
        assert_eq!(split_feature_label("テキスト読み上げ（TTS）"), ("テキスト読み上げ", Some("（TTS）")));
        assert_eq!(split_feature_label("VRChat"), ("VRChat", None));
        assert_eq!(split_feature_label("(TTS)"), ("(TTS)", None));
        assert_eq!(split_feature_label("A (b) (c)"), ("A (b) (c)", None));
        assert_eq!(split_feature_label("A ()"), ("A ()", None));
        assert_eq!(split_feature_label(""), ("", None));
    }
}
