//! What the app's windows show of the core's state, read in one piece and numbered (#1352).
//!
//! The former Tauri shell drew seven windows. The tray, the control panel, the hexagram and Quick
//! Chat show a few settings (the theme, the UI language and size, the hexagram's switch, edge and
//! monitor, the saved phrases, how Quick Chat sends) and whether the core is ready; the settings
//! window shows every setting. Before #1352 each window got them its own way: the main window
//! reported what it had heard, each start-up read `config.json`, and the settings window read every
//! line the core sent. Now the core is the one source:
//!
//! - [`UiSnapshot`] is the state at one generation: the typed slices the shell reads, and on
//!   request the answers of every `/get/data/` read the settings pages show.
//! - Every change the windows can see is a [`UiChange`] with the next generation: each line the
//!   core sends (an answer or a notification), and the start-up ending or the run ending. A
//!   change says which typed slices it changed; the line itself is the change of the reads.
//!
//! The generation only grows, across runs too: the shell gives each run the one to start from
//! ([`Options::first_generation`](crate::Options::first_generation)). A window that read a
//! snapshot at a generation skips the changes up to it and takes the ones after it, which may
//! repeat what it read but never go back.
//!
//! Before the core runs, the shell reads the same typed slices from the saved file
//! ([`Slices::saved`], through [`BootstrapConfig`](crate::config::bootstrap::BootstrapConfig)).

use crate::config::Config;
use crate::config::bootstrap::{SavedWindow, Theme, WindowGeometry};
use crate::config::schema::SAVED_PHRASE_IDS;
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex};

/// Who hears the changes: the shell. It is called in the order of the generations, one at a time,
/// while the core holds the order of its lines; it must not read a snapshot from inside the call.
pub type Observer = Arc<dyn Fn(&UiChange) + Send + Sync>;

/// The core's state as the windows show it, at [`UiSnapshot::generation`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UiSnapshot {
    pub generation: u64,
    #[serde(flatten)]
    pub slices: Slices,
    /// Every `/get/data/` read the start-up sends (`/run/initialization_complete`), read now: what
    /// the settings window shows when it opens. Only when asked for, and only once the core is
    /// ready; `None` otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Map<String, Value>>,
}

/// The typed slices of a [`UiSnapshot`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Slices {
    pub status: Status,
    pub appearance: Appearance,
    pub companion: Companion,
    pub quick_chat: QuickChat,
    pub windows: Windows,
}

/// Where the main window and the settings window were last put, as saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Windows {
    /// `MAIN_WINDOW_GEOMETRY`; `None` when it is not an object.
    #[serde(skip)]
    pub main: Option<WindowGeometry>,
    /// `SETTINGS_WINDOW_GEOMETRY` (#1236).
    #[serde(skip)]
    pub settings: Option<WindowGeometry>,
}

impl Windows {
    pub fn of(&self, window: SavedWindow) -> Option<WindowGeometry> {
        match window {
            SavedWindow::Main => self.main,
            SavedWindow::Settings => self.settings,
        }
    }
}

/// Whether the core is ready.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    /// The start-up has ended and every endpoint is open. False before a run and after it ends.
    pub ready: bool,
}

/// How every window looks.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Appearance {
    /// `UI_LANGUAGE`.
    pub language: String,
    /// `UI_SCALING`, in percent.
    pub ui_scaling: i64,
    /// `FONT_FAMILY`.
    pub font_family: String,
    /// `THEME` (#965); `None` when it is not one [`Theme::is_valid`] allows.
    pub theme: Option<Theme>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { language: DEFAULT_LANGUAGE.into(), ui_scaling: DEFAULT_UI_SCALING, font_family: DEFAULT_FONT.into(), theme: None }
    }
}

/// The tray companion's hexagram (#355) and the control panel's saved phrases (#445).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Companion {
    /// `TRAY_COMPANION_HEXAGRAM`: the hexagram is on.
    pub hexagram: bool,
    /// `TRAY_COMPANION_EDGE`: `right`, `left`, `top` or `bottom`.
    pub edge: String,
    /// `TRAY_COMPANION_MONITOR`: the system's name for the monitor; empty for the primary one.
    pub monitor: String,
    /// `TRAY_COMPANION_WHEEL_HINT_SHOWN` (#536).
    pub wheel_hint_shown: bool,
    /// `TRAY_COMPANION_POSITION`: `start`, `center` or `end` along the edge (#1502).
    pub position: String,
    /// `TRAY_COMPANION_ROTATION`: how far the hexagram was turned, in points (0 to 5, #1502).
    pub rotation: u8,
    /// The saved phrases with words in them, in their order, while their experimental feature is
    /// on; none while it is off.
    pub saved_phrases: Vec<SavedPhrase>,
}

impl Default for Companion {
    fn default() -> Self {
        Self {
            hexagram: false, edge: DEFAULT_EDGE.into(), monitor: String::new(), wheel_hint_shown: false, position: DEFAULT_POSITION.into(),
            rotation: 0, saved_phrases: Vec::new(),
        }
    }
}

/// A saved phrase the control panel offers: its slot, and its words on one line.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SavedPhrase {
    pub id: String,
    pub label: String,
    /// The slot plays its audio in place of reading its words aloud (#1746).
    pub audio: bool,
}

/// How Quick Chat sends.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct QuickChat {
    /// Enter sends (`SEND_MESSAGE_BUTTON_TYPE` is not `show_and_disable_enter_key`).
    pub enter_to_send: bool,
    /// `AUTO_CLEAR_MESSAGE_BOX`.
    pub clear_on_send: bool,
}

impl Default for QuickChat {
    fn default() -> Self {
        Self { enter_to_send: true, clear_on_send: true }
    }
}

/// Which parts of a [`UiSnapshot`] a [`UiChange`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed(u8);

impl Changed {
    pub const NOTHING: Changed = Changed(0);
    pub const STATUS: Changed = Changed(1);
    pub const APPEARANCE: Changed = Changed(1 << 1);
    pub const COMPANION: Changed = Changed(1 << 2);
    pub const QUICK_CHAT: Changed = Changed(1 << 3);
    pub const WINDOWS: Changed = Changed(1 << 5);
    /// The reads of [`UiSnapshot::settings`]: each line the core sends may change them, and the
    /// line says how.
    pub const SETTINGS: Changed = Changed(1 << 4);

    pub fn contains(self, other: Changed) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether it changed any part of `other`.
    pub fn touches(self, other: Changed) -> bool {
        self.0 & other.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for Changed {
    type Output = Changed;
    fn bitor(self, other: Changed) -> Changed {
        Changed(self.0 | other.0)
    }
}

impl std::ops::BitOrAssign for Changed {
    fn bitor_assign(&mut self, other: Changed) {
        self.0 |= other.0;
    }
}

/// One change the windows can see, numbered.
#[derive(Clone, Debug, PartialEq)]
pub struct UiChange {
    pub generation: u64,
    pub changed: Changed,
    /// The typed slices after it.
    pub slices: Slices,
    /// The line the core sent, when the change is one; `None` for the start-up ending or the run
    /// ending.
    pub line: Option<UiLine>,
}

/// A line the core sent, with what the shell routes it by.
#[derive(Clone, Debug, PartialEq)]
pub struct UiLine {
    /// The line as the UI reads it (`docs/spec/ipc-protocol.md`).
    pub text: String,
    pub status: u16,
    pub endpoint: Option<String>,
    /// The request's origin, repeated (`settings`, `vr_panel`); `None` for the main window's and
    /// for a notification.
    pub origin: Option<String>,
}

const DEFAULT_LANGUAGE: &str = "en";
const DEFAULT_UI_SCALING: i64 = 100;
const DEFAULT_FONT: &str = "Yu Gothic UI";
const DEFAULT_EDGE: &str = "right";
const EDGES: [&str; 4] = ["right", "left", "top", "bottom"];
const DEFAULT_POSITION: &str = "center";
const POSITIONS: [&str; 3] = ["start", "center", "end"];
/// The sizes the windows take (`UI_SCALING`, in percent).
const UI_SCALING_RANGE: std::ops::RangeInclusive<i64> = 40..=200;
const MAX_LANGUAGE: usize = 16;
const MAX_FONT: usize = 256;
const MAX_MONITOR: usize = 256;
/// What the control panel shows of a phrase (`SAVED_PHRASE_LABEL_MAX_CHARS` in
/// `src-ui/logics/savedPhrases/savedPhrases.ts`).
pub const SAVED_PHRASE_LABEL_MAX_CHARS: usize = 80;
const NO_ENTER: &str = "show_and_disable_enter_key";
const SAVED_PHRASES_FEATURE: &str = "saved_phrases";

fn plain_text(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.chars().any(char::is_control)
}

/// What the control panel shows of a phrase: one line, at most `max` characters, cut with an
/// ellipsis (`savedPhraseLabel` in `savedPhrases.ts`).
pub fn saved_phrase_label(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let cut: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

impl Slices {
    /// The slices as the settings hold them: `get` gives a setting's value by its name. A value of
    /// another shape gives the setting's default, so the saved file before the start reads as the
    /// core would read it.
    pub fn read(ready: bool, get: impl Fn(&str) -> Option<Value>) -> Self {
        let text = |name: &str| get(name).and_then(|value| value.as_str().map(str::to_owned));
        let flag = |name: &str, default: bool| get(name).and_then(|value| value.as_bool()).unwrap_or(default);
        let language = text("UI_LANGUAGE")
            .filter(|tag| !tag.is_empty() && tag.len() <= MAX_LANGUAGE && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
            .unwrap_or_else(|| DEFAULT_LANGUAGE.into());
        let ui_scaling = get("UI_SCALING").and_then(|value| value.as_i64()).filter(|size| UI_SCALING_RANGE.contains(size)).unwrap_or(DEFAULT_UI_SCALING);
        let font_family = text("FONT_FAMILY").filter(|font| !font.trim().is_empty() && plain_text(font, MAX_FONT)).unwrap_or_else(|| DEFAULT_FONT.into());
        let theme = get("THEME").and_then(|value| serde_json::from_value::<Theme>(value).ok()).filter(Theme::is_valid);
        let edge = text("TRAY_COMPANION_EDGE").filter(|edge| EDGES.contains(&edge.as_str())).unwrap_or_else(|| DEFAULT_EDGE.into());
        let monitor = text("TRAY_COMPANION_MONITOR").filter(|name| plain_text(name, MAX_MONITOR)).unwrap_or_default();
        let position = text("TRAY_COMPANION_POSITION").filter(|place| POSITIONS.contains(&place.as_str())).unwrap_or_else(|| DEFAULT_POSITION.into());
        let rotation = get("TRAY_COMPANION_ROTATION").and_then(|value| value.as_u64()).filter(|turns| *turns < 6).map_or(0, |turns| turns as u8);
        let phrases_on = get("EXPERIMENTAL_FEATURES").and_then(|features| features.get(SAVED_PHRASES_FEATURE)?.as_bool()) == Some(true);
        let saved = get("SAVED_PHRASES");
        let saved_phrases = if phrases_on {
            SAVED_PHRASE_IDS
                .iter()
                .filter_map(|id| {
                    let slot = saved.as_ref()?.get(*id)?;
                    let text = slot.get("text")?.as_str()?;
                    // The slot's audio as the core reads a saved slot's (#1746).
                    let audio = crate::config::schema::saved_phrase(id, slot).and_then(|phrase| phrase.get("audio").cloned());
                    // A slot with only its audio is shown by the name of its file, or by the words
                    // it was recorded from.
                    let shown = if text.trim().is_empty() {
                        let audio = audio.as_ref()?;
                        audio.get("name").or_else(|| audio.get("text"))?.as_str()?
                    } else {
                        text
                    };
                    Some(SavedPhrase { id: (*id).into(), label: saved_phrase_label(shown, SAVED_PHRASE_LABEL_MAX_CHARS), audio: audio.is_some() })
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            status: Status { ready },
            appearance: Appearance { language, ui_scaling, font_family, theme },
            companion: Companion {
                hexagram: flag("TRAY_COMPANION_HEXAGRAM", false),
                edge,
                monitor,
                wheel_hint_shown: flag("TRAY_COMPANION_WHEEL_HINT_SHOWN", false),
                position,
                rotation,
                saved_phrases,
            },
            quick_chat: QuickChat {
                enter_to_send: text("SEND_MESSAGE_BUTTON_TYPE").is_none_or(|kind| kind != NO_ENTER),
                clear_on_send: flag("AUTO_CLEAR_MESSAGE_BOX", true),
            },
            windows: Windows {
                main: get(SavedWindow::Main.key()).as_ref().and_then(crate::config::bootstrap::geometry),
                settings: get(SavedWindow::Settings.key()).as_ref().and_then(crate::config::bootstrap::geometry),
            },
        }
    }

    /// The slices of the settings saved in a file's text, before the core runs: not ready. Text
    /// that is not a JSON object gives every default.
    pub fn saved(saved: &Map<String, Value>) -> Self {
        Self::read(false, |name| saved.get(name).cloned())
    }

    /// Which slices differ between `self` and `other`.
    pub fn changed_from(&self, other: &Slices) -> Changed {
        let mut changed = Changed::NOTHING;
        if self.status != other.status {
            changed |= Changed::STATUS;
        }
        if self.appearance != other.appearance {
            changed |= Changed::APPEARANCE;
        }
        if self.companion != other.companion {
            changed |= Changed::COMPANION;
        }
        if self.quick_chat != other.quick_chat {
            changed |= Changed::QUICK_CHAT;
        }
        if self.windows != other.windows {
            changed |= Changed::WINDOWS;
        }
        changed
    }
}

struct FeedState {
    generation: u64,
    ready: bool,
    last: Slices,
}

/// Numbers the changes of one run and tells the observer of each, in order. Every line the core
/// sends passes through it ([`Feed::send`]).
pub(crate) struct Feed {
    config: Arc<Config>,
    observer: Option<Observer>,
    state: Mutex<FeedState>,
}

impl Feed {
    pub(crate) fn new(config: Arc<Config>, observer: Option<Observer>, first_generation: u64) -> Self {
        let last = Slices::read(false, |name| Some(config.get(name)));
        Self { config, observer, state: Mutex::new(FeedState { generation: first_generation, ready: false, last }) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FeedState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn slices(&self, ready: bool) -> Slices {
        Slices::read(ready, |name| Some(self.config.get(name)))
    }

    /// The next change: numbered, its slices read again and compared, told to the observer.
    fn advance(&self, state: &mut FeedState, line: Option<UiLine>) {
        state.generation += 1;
        let Some(observer) = &self.observer else { return };
        let slices = self.slices(state.ready);
        let mut changed = slices.changed_from(&state.last);
        if line.as_ref().is_some_and(|line| line.status == 200) {
            changed |= Changed::SETTINGS;
        }
        state.last = slices.clone();
        observer(&UiChange { generation: state.generation, changed, slices, line });
    }

    /// One line the core sends: to `sink`, then, numbered, to the observer. One at a time, so the
    /// lines reach the sink in the order of their generations.
    pub(crate) fn send(&self, text: String, status: u16, endpoint: Option<&str>, origin: Option<&Value>, sink: &(dyn Fn(String) + Send + Sync)) {
        let mut state = self.lock();
        let line = self.observer.is_some().then(|| UiLine {
            text: text.clone(),
            status,
            endpoint: endpoint.map(str::to_owned),
            origin: origin.and_then(Value::as_str).map(str::to_owned),
        });
        sink(text);
        self.advance(&mut state, line);
    }

    /// The start-up has ended (true), or the run has (false).
    pub(crate) fn set_ready(&self, ready: bool) {
        let mut state = self.lock();
        if state.ready == ready {
            return;
        }
        state.ready = ready;
        self.advance(&mut state, None);
    }

    /// The generation now and the typed slices at it.
    pub(crate) fn current(&self) -> (u64, Slices) {
        let state = self.lock();
        (state.generation, self.slices(state.ready))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(pairs: Value) -> Map<String, Value> {
        pairs.as_object().unwrap().clone()
    }

    #[test]
    fn a_saved_file_reads_as_the_core_reads_its_settings() {
        let slices = Slices::saved(&values(json!({
            "UI_LANGUAGE": "ja", "UI_SCALING": 125, "FONT_FAMILY": "Noto Sans JP",
            "THEME": { "preset": "midnight", "custom": { "base": "#14203a", "accent": "#6ea8fe" } },
            "TRAY_COMPANION_HEXAGRAM": true, "TRAY_COMPANION_EDGE": "left", "TRAY_COMPANION_MONITOR": "\\\\.\\DISPLAY2",
            "TRAY_COMPANION_WHEEL_HINT_SHOWN": true, "TRAY_COMPANION_POSITION": "end", "TRAY_COMPANION_ROTATION": 4,
            "SEND_MESSAGE_BUTTON_TYPE": "show_and_disable_enter_key", "AUTO_CLEAR_MESSAGE_BOX": false,
        })));
        assert!(!slices.status.ready);
        assert_eq!(slices.appearance.language, "ja");
        assert_eq!(slices.appearance.ui_scaling, 125);
        assert_eq!(slices.appearance.font_family, "Noto Sans JP");
        assert_eq!(slices.appearance.theme.as_ref().map(|theme| theme.preset.as_str()), Some("midnight"));
        assert_eq!(slices.companion, Companion {
            hexagram: true, edge: "left".into(), monitor: "\\\\.\\DISPLAY2".into(), wheel_hint_shown: true, position: "end".into(),
            rotation: 4, saved_phrases: vec![],
        });
        assert_eq!(slices.quick_chat, QuickChat { enter_to_send: false, clear_on_send: false });
    }

    #[test]
    fn a_value_of_another_shape_gives_the_default() {
        assert_eq!(Slices::saved(&Map::new()), Slices::default());
        let odd = Slices::saved(&values(json!({
            "UI_LANGUAGE": "en\"; alert(1)", "UI_SCALING": 999, "FONT_FAMILY": "a\nb",
            "THEME": { "preset": "bad preset", "custom": { "base": "#14203a", "accent": "#6ea8fe" } },
            "TRAY_COMPANION_HEXAGRAM": "yes", "TRAY_COMPANION_EDGE": "middle", "TRAY_COMPANION_MONITOR": "a\nb",
            "TRAY_COMPANION_POSITION": "middle", "TRAY_COMPANION_ROTATION": 6,
            "SEND_MESSAGE_BUTTON_TYPE": 3, "AUTO_CLEAR_MESSAGE_BOX": "no",
        })));
        assert_eq!(odd, Slices::default());
    }

    #[test]
    fn the_saved_phrases_show_only_while_their_feature_is_on_each_on_one_line() {
        let saved = json!({
            "saved_phrase_1": { "text": "こんにちは" }, "saved_phrase_2": { "text": "  " },
            "saved_phrase_3": { "text": format!("a  b\tc {}", "x".repeat(100)) },
        });
        let off = Slices::saved(&values(json!({ "SAVED_PHRASES": saved, "EXPERIMENTAL_FEATURES": { "saved_phrases": false } })));
        assert!(off.companion.saved_phrases.is_empty());
        let on = Slices::saved(&values(json!({ "SAVED_PHRASES": saved, "EXPERIMENTAL_FEATURES": { "saved_phrases": true } })));
        let labels: Vec<_> = on.companion.saved_phrases.iter().map(|phrase| (phrase.id.as_str(), phrase.label.clone())).collect();
        assert!(on.companion.saved_phrases.iter().all(|phrase| !phrase.audio));
        assert_eq!(labels[0], ("saved_phrase_1", "こんにちは".to_string()));
        assert_eq!(labels.len(), 2, "an empty phrase is no button");
        assert_eq!(labels[1].0, "saved_phrase_3");
        assert!(labels[1].1.starts_with("a b c x"));
        assert_eq!(labels[1].1.chars().count(), SAVED_PHRASE_LABEL_MAX_CHARS);
        assert!(labels[1].1.ends_with('…'));
    }

    #[test]
    fn a_saved_phrase_with_audio_says_so_and_one_with_only_audio_shows_its_files_name() {
        let audio = |slot: &str, name: &str| json!({ "file": format!("{slot}-0123456789abcdef.wav"), "source": "file", "name": name, "ms": 1200 });
        let saved = json!({
            "saved_phrase_1": { "text": "こんにちは", "audio": audio("saved_phrase_1", "hello.wav") },
            "saved_phrase_2": { "text": "", "audio": audio("saved_phrase_2", "laughter.wav") },
            // A name of two lines is not the core's: no button either.
            "saved_phrase_4": { "text": "", "audio": audio("saved_phrase_4", "a\nb.wav") },
            // Audio the core would not read: another slot's file. The slot has no words, so no button.
            "saved_phrase_3": { "text": "", "audio": audio("saved_phrase_4", "x.wav") },
            "saved_phrase_5": { "text": "またね", "audio": { "file": "../../etc/passwd" } },
        });
        let on = Slices::saved(&values(json!({ "SAVED_PHRASES": saved, "EXPERIMENTAL_FEATURES": { "saved_phrases": true } })));
        let shown: Vec<_> = on.companion.saved_phrases.iter().map(|phrase| (phrase.id.as_str(), phrase.label.as_str(), phrase.audio)).collect();
        assert_eq!(shown, vec![
            ("saved_phrase_1", "こんにちは", true),
            ("saved_phrase_2", "laughter.wav", true),
            ("saved_phrase_5", "またね", false),
        ]);
        // A recording whose words were cleared from the phrase afterwards: shown by them.
        let recorded = json!({ "saved_phrase_6": { "text": "", "audio": {
            "file": "saved_phrase_6-0123456789abcdef.wav", "source": "recording", "text": "おつかれさま", "converted": true, "ms": 900 } } });
        let on = Slices::saved(&values(json!({ "SAVED_PHRASES": recorded, "EXPERIMENTAL_FEATURES": { "saved_phrases": true } })));
        assert_eq!(on.companion.saved_phrases.iter().map(|phrase| (phrase.label.as_str(), phrase.audio)).collect::<Vec<_>>(), vec![("おつかれさま", true)]);
    }

    #[test]
    fn a_label_is_one_line_cut_with_an_ellipsis() {
        assert_eq!(saved_phrase_label(" a \n b ", 80), "a b");
        // Any white space, the ideographic space among it, as the UI's label took it (#445).
        assert_eq!(saved_phrase_label("  こんにちは \u{3000} はじめまして ", 80), "こんにちは はじめまして");
        assert_eq!(saved_phrase_label("abcdef", 4), "abc…");
        assert_eq!(saved_phrase_label("ab cdef", 4), "ab…");
        assert_eq!(saved_phrase_label("あいう", 3), "あいう");
    }

    #[test]
    fn a_change_names_the_slices_it_changed() {
        let before = Slices::default();
        let mut after = before.clone();
        assert!(after.changed_from(&before).is_empty());
        after.appearance.language = "ja".into();
        after.quick_chat.clear_on_send = false;
        let changed = after.changed_from(&before);
        assert!(changed.contains(Changed::APPEARANCE | Changed::QUICK_CHAT));
        assert!(!changed.touches(Changed::STATUS | Changed::COMPANION));
    }
}
