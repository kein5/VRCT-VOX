//! The Hotkeys page of the settings: the keys that work while another program, such as VRChat,
//! has the keyboard.
//!
//! The actions this app carries out ([`SERVED`]) follow these rules:
//!
//! - Every action has one row: the keys it has, a button that waits for new keys, and a button
//!   that clears them. The keys are saved in `HOTKEYS` through the core, one action at a time.
//! - The keys are taken as a chord: the modifiers held (Ctrl, Shift, Alt) and one other key. A
//!   single key is taken too. Esc and Tab are never taken: Esc stops waiting, and Tab moves on.
//! - Keys another action has already are refused. Windows and X11 also try the key before
//!   saving it. Wayland submits one batch and shows what the desktop actually assigned.
//! - The hotkeys are paused while the page is shown, so that a key pressed here only sets a key.
//!   They are bound again, as saved, when another page is shown or the window closes.
//!
//! The page changes no key by being shown.

use astarot_core::config::{Config, keys, schema::TALK_AI_HOTKEYS};
use astarot_i18n::keys::config_page::hotkeys as text;
use astarot_i18n::keys::cpui::settings::hotkeys as own_text;
use astarot_i18n::keys::config_page::saved_phrases as phrase_text;
use astarot_i18n::keys::{main_page, quick_chat};
use astarot_i18n::tr;
use astarot_platform::hotkey::ShortcutStatus;
use astarot_platform::{Chord, HotkeyBinding, HotkeyError, HotkeyId, HotkeyService};
use cpui::{Key, KeyCode, Shortcut, Ui};
use segal_cpui::{ReadoutTone, RowDescription, SegalTheme, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, endpoint};
use crate::setting_rows::{Writes, land, said_under};
use crate::settings_frame::{PageUi, sections};

/// The hotkey actions (the names in `HOTKEYS`) this app carries out. Only these are bound and
/// shown: a key bound for nothing would be taken from every other program for no effect.
pub const SERVED: [&str; 13] = [
    "stop_voice",
    "toggle_voice_mute",
    "open_quick_chat",
    "toggle_vrct_visibility",
    "toggle_translation",
    "toggle_transcription_send",
    "toggle_transcription_receive",
    "toggle_tts",
    "toggle_rvc",
    "talk_ai_stop",
    "talk_ai_interrupt",
    "talk_ai_end_turn",
    "talk_ai_resume",
];

/// Bind Talk AI and saved phrases only while their features are on.
pub fn served_actions(config: &Config) -> Vec<&'static str> {
    let mut served = SERVED.to_vec();
    let features = config.read(keys::EXPERIMENTAL_FEATURES);
    if !features.talk_ai_enabled() {
        served.retain(|action| !TALK_AI_HOTKEYS.contains(action));
    } else if !features.talk_ai_proxy_enabled() {
        served.retain(|&action| action != "talk_ai_resume");
    }
    if crate::saved_phrases_page::is_on(config) {
        served.extend(crate::saved_phrases_page::SLOTS);
    }
    served
}

/// The actions of the "Stop and mute" part, first on the page.
const STOP: [&str; 2] = ["stop_voice", "toggle_voice_mute"];
/// The action of the "Quick Chat" part, in the page's "More settings" fold.
const QUICK_CHAT: &str = "open_quick_chat";
const QUICK_CHAT_KEYS: [&str; 3] = ["Ctrl", "Shift", "Q"];

fn quick_chat_conflict(saved: &Value) -> Option<String> {
    let chord = Chord::from_keys(&QUICK_CHAT_KEYS).expect("valid Quick Chat default");
    taken_by(saved, QUICK_CHAT, &chord)
}

pub(crate) fn quick_chat_default(saved: &Value) -> Option<Value> {
    quick_chat_conflict(saved).is_none().then(|| json!(QUICK_CHAT_KEYS))
}
/// The actions of the "Window and feature toggles" part, in the page's "More settings" fold.
const TOGGLES: [&str; 6] = ["toggle_vrct_visibility", "toggle_translation", "toggle_transcription_send", "toggle_transcription_receive", "toggle_tts", "toggle_rvc"];

/// How long after the key that started a wait the same key still counts as held: longer than
/// a keyboard's delay before it repeats.
const REPEAT_GAP: std::time::Duration = std::time::Duration::from_millis(1200);

/// Whether `key` presses a button: the key that may have started a wait for keys.
fn is_starter_key(key: KeyCode) -> bool {
    matches!(key, KeyCode::Named(Key::Enter | Key::Space) | KeyCode::Char(' '))
}

/// The id the keys are tried under before they are saved: none of the actions'.
const TRIAL: &str = "hotkeys_page.trial";

/// The row of an action, by its id among the settings the search finds.
pub fn row_id(action: &str) -> &'static str {
    match action {
        "stop_voice" => "hotkeys.stop_voice",
        "toggle_voice_mute" => "hotkeys.toggle_voice_mute",
        "open_quick_chat" => "hotkeys.open_quick_chat",
        "toggle_vrct_visibility" => "hotkeys.toggle_vrct_visibility",
        "toggle_translation" => "hotkeys.toggle_translation",
        "toggle_transcription_send" => "hotkeys.toggle_transcription_send",
        "toggle_transcription_receive" => "hotkeys.toggle_transcription_receive",
        "toggle_tts" => "hotkeys.toggle_tts",
        "toggle_rvc" => "hotkeys.toggle_rvc",
        "saved_phrase_1" => "hotkeys.saved_phrase_1",
        "saved_phrase_2" => "hotkeys.saved_phrase_2",
        "saved_phrase_3" => "hotkeys.saved_phrase_3",
        "saved_phrase_4" => "hotkeys.saved_phrase_4",
        "saved_phrase_5" => "hotkeys.saved_phrase_5",
        "saved_phrase_6" => "hotkeys.saved_phrase_6",
        "saved_phrase_7" => "hotkeys.saved_phrase_7",
        "saved_phrase_8" => "hotkeys.saved_phrase_8",
        "talk_ai_stop" => "hotkeys.talk_ai_stop",
        "talk_ai_interrupt" => "hotkeys.talk_ai_interrupt",
        "talk_ai_end_turn" => "hotkeys.talk_ai_end_turn",
        "talk_ai_resume" => "hotkeys.talk_ai_resume",
        _ => "hotkeys.other",
    }
}

/// The name of an action, as its row says it.
pub fn action_label(action: &str) -> String {
    match action {
        "stop_voice" => text::stop_voice::LABEL.to_string(),
        "toggle_voice_mute" => text::toggle_voice_mute::LABEL.to_string(),
        "open_quick_chat" => quick_chat::LABEL.to_string(),
        "talk_ai_stop" => text::talk_ai_stop::LABEL.to_string(),
        "talk_ai_interrupt" => text::talk_ai_interrupt::LABEL.to_string(),
        "talk_ai_end_turn" => text::talk_ai_end_turn::LABEL.to_string(),
        "talk_ai_resume" => text::talk_ai_resume::LABEL.to_string(),
        "toggle_vrct_visibility" => text::toggle_vrct_visibility::LABEL.to_string(),
        "toggle_translation" => tr!(text::toggle_translation::LABEL, translation = main_page::TRANSLATION.to_string()).to_string(),
        "toggle_transcription_send" => {
            tr!(text::toggle_transcription_send::LABEL, transcription_send = main_page::TRANSCRIPTION_SEND.to_string()).to_string()
        }
        "toggle_transcription_receive" => {
            tr!(text::toggle_transcription_receive::LABEL, transcription_receive = main_page::TRANSCRIPTION_RECEIVE.to_string()).to_string()
        }
        "toggle_tts" => tr!(text::toggle_voice_switch::LABEL, name = main_page::TTS.to_string()).to_string(),
        "toggle_rvc" => tr!(text::toggle_voice_switch::LABEL, name = main_page::RVC.to_string()).to_string(),
        other => match crate::saved_phrases_page::slot_number(other) {
            Some(number) => tr!(phrase_text::hotkey::LABEL, number = number).to_string(),
            None => other.to_owned(),
        },
    }
}

/// The key names saved for `action`, when every part is a name.
pub fn saved_keys(saved: &Value, action: &str) -> Option<Vec<String>> {
    saved.get(action)?.as_array()?.iter().map(|name| name.as_str().map(str::to_owned)).collect()
}

/// Key names as the page shows them: joined with " + ".
pub fn shown_keys(names: &[String]) -> String {
    names.join(" + ")
}

/// The key names a key press gives, as the shipping screen records them: the modifiers in the
/// order Ctrl, Shift, Alt, then the key. None for Esc and Tab, which are never taken, and for a
/// key no hotkey can use.
pub fn names_of(shortcut: &Shortcut) -> Option<Vec<String>> {
    let key = match shortcut.key {
        KeyCode::Char(' ') => "Space".to_owned(),
        KeyCode::Char(character) if character.is_ascii_alphabetic() => character.to_ascii_uppercase().to_string(),
        KeyCode::Char(character) if character.is_ascii_graphic() => character.to_string(),
        KeyCode::Char(_) => return None,
        KeyCode::Named(named) => match named {
            Key::Space => "Space",
            Key::Enter => "Enter",
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Insert => "Insert",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Up => "ArrowUp",
            Key::Down => "ArrowDown",
            Key::Left => "ArrowLeft",
            Key::Right => "ArrowRight",
            Key::F1 => "F1",
            Key::F2 => "F2",
            Key::F3 => "F3",
            Key::F4 => "F4",
            Key::F5 => "F5",
            Key::F6 => "F6",
            Key::F7 => "F7",
            Key::F8 => "F8",
            Key::F9 => "F9",
            Key::F10 => "F10",
            Key::F11 => "F11",
            Key::F12 => "F12",
            _ => return None,
        }
        .to_owned(),
    };
    let mut names = Vec::new();
    for (held, name) in [(shortcut.mods.ctrl, "Ctrl"), (shortcut.mods.shift, "Shift"), (shortcut.mods.alt, "Alt")] {
        if held {
            names.push(name.to_owned());
        }
    }
    names.push(key);
    Some(names)
}

/// The action other than `action` whose saved keys are the same chord as `chord`.
pub fn taken_by(saved: &Value, action: &str, chord: &Chord) -> Option<String> {
    let actions = saved.as_object()?;
    actions.iter().filter(|(name, _)| name.as_str() != action).find_map(|(name, _)| {
        let names = saved_keys(saved, name)?;
        (Chord::from_keys(&names).ok()? == *chord).then(|| name.clone())
    })
}

/// Replace the saved keys of the actions in `served`. A desktop portal reports
/// its grants asynchronously through `DesktopShortcuts::status`.
/// `saved` is the `HOTKEYS` setting. Answers the actions whose key could not be bound, with why:
/// the caller tells the user or the log, and the other keys stay bound.
pub fn bind_saved_hotkeys(service: &dyn HotkeyService, saved: &Value, served: &[&str]) -> Vec<(String, HotkeyError)> {
    let desktop = service.desktop();
    let mut batch: Vec<(HotkeyBinding, String)> = Vec::new();
    if desktop.is_none() {
        service.unregister_all();
    }
    let mut failed = Vec::new();
    for action in served {
        // `null`, or an action this version of the settings does not have: no key.
        let Some(names) = saved.get(action).and_then(Value::as_array) else { continue };
        // Every part has to be a key name. Leaving out one that is not would bind what is left
        // (`["Ctrl", "T", 7]` as Ctrl+T): a key taken from other programs that nobody chose.
        let Some(names) = names.iter().map(Value::as_str).collect::<Option<Vec<&str>>>() else {
            failed.push(((*action).to_owned(), HotkeyError::InvalidAccelerator("not key names".to_owned())));
            continue;
        };
        // Read as key names first, so that the forms older settings stored (a space for Space,
        // what Shift typed for a symbol) become the chord they meant; joining them with `+`
        // would not read back.
        let bound = Chord::from_keys(&names).and_then(|chord| {
            let binding = HotkeyBinding { id: HotkeyId((*action).to_owned()), accelerator: chord.accelerator() };
            if desktop.is_none() {
                return service.register(binding);
            }
            if batch.iter().any(|(other, _)| other.accelerator == binding.accelerator) {
                return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
            }
            let label = match crate::saved_phrases_page::slot_number(action) {
                Some(number) => tr!(phrase_text::HOTKEY_ACTION, number = number).to_string(),
                None => action_label(action),
            };
            batch.push((binding, label));
            Ok(())
        });
        if let Err(error) = bound {
            failed.push(((*action).to_owned(), error));
        }
    }
    if let Some(desktop) = desktop {
        desktop.replace(batch);
    }
    failed
}

pub(crate) fn desktop_controls(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, hotkeys: &dyn HotkeyService) {
    let Some(desktop) = hotkeys.desktop() else { return };
    status_readout(ui, theme, ReadoutTone::Info, &own_text::DESKTOP_HINT.to_string());
    match desktop.status() {
        ShortcutStatus::Empty => {}
        ShortcutStatus::Pending => status_readout(ui, theme, ReadoutTone::Info, &own_text::DESKTOP_PENDING.to_string()),
        ShortcutStatus::Active { configurable: true, .. } => {
            let configure = ui.button(own_text::DESKTOP_CONFIGURE.to_string()).small().outline().response();
            page.tab_stop(&configure);
            if configure.clicked() { desktop.configure(); }
        }
        ShortcutStatus::Active { .. } => status_readout(ui, theme, ReadoutTone::Info, &own_text::DESKTOP_SETTINGS.to_string()),
        status => {
            let words = match status {
                ShortcutStatus::Cancelled => own_text::DESKTOP_CANCELLED.to_string(),
                ShortcutStatus::RegistrationFailed => own_text::DESKTOP_ID_FAILED.to_string(),
                _ => own_text::DESKTOP_FAILED.to_string(),
            };
            status_readout(ui, theme, ReadoutTone::Warning, &words);
            let retry = ui.button(own_text::DESKTOP_RETRY.to_string()).small().outline().response();
            page.tab_stop(&retry);
            if retry.clicked() { desktop.retry(); }
        }
    }
}

/// What the page says under a row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
    /// The keys were refused before anything was sent.
    Refused(String),
}

/// The page over a [`CoreLink`] and the app's hotkeys.
#[derive(Default)]
pub struct HotkeysPage {
    writes: Writes,
    /// The action whose row waits for keys.
    recording: Option<&'static str>,
    /// The key that started the wait (Enter or Space, pressed on the row's button), and when it
    /// came last: it repeats while it is held, and is not taken as the keys to use. None when
    /// the pointer started the wait.
    starter: Option<(KeyCode, std::time::Instant)>,
    /// What was said under a row, by its action.
    said: Option<(&'static str, Said)>,
    /// Whether the hotkeys were paused for the page.
    paused: bool,
    /// The actions whose saved keys could not be bound the last time, with the keys.
    unbound: Vec<(String, String)>,
    /// The button that opens Quick Chat was pressed: its host opens the window.
    open_quick_chat: bool,
}

impl HotkeysPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The action whose row waits for keys.
    pub fn recording(&self) -> Option<&'static str> {
        self.recording
    }

    /// Whether the hotkeys are paused for the page.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Whether the button that opens Quick Chat was pressed since the last call.
    pub fn take_open_quick_chat(&mut self) -> bool {
        std::mem::take(&mut self.open_quick_chat)
    }

    /// Once a frame while the page is shown: takes the core's answers.
    pub fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
    }

    /// Whether a change of the keys still waits for the core's answer: the app waits for it
    /// before it stops the core, so that a change made just before quitting is saved.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// The page is no longer shown, or the window closes: the hotkeys are bound again as saved,
    /// and a row that waited for keys stops waiting. Its host calls this for every frame that
    /// draws another page, and while the window is hidden; it binds once after the page was
    /// shown. A change still on its way to the core is waited for: the keys are bound as the
    /// core saved them, or as they were when it refused.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        self.recording = None;
        if !self.paused {
            return;
        }
        if let Some(link) = link {
            self.writes.poll(link);
            if self.writes.has_pending() {
                return;
            }
        }
        self.paused = false;
        let saved = config.hotkeys().hotkeys;
        self.unbound = bind_saved_hotkeys(hotkeys, &saved, &served_actions(config))
            .into_iter()
            .map(|(action, _)| {
                let keys = saved_keys(&saved, &action).map(|names| shown_keys(&names)).unwrap_or_default();
                (action, keys)
            })
            .collect();
    }

    /// Another page that sets keys is shown (the Saved phrases page): the hotkeys are paused
    /// while it is, as for this page, and bound again by [`Self::left`] when it goes.
    pub fn pause(&mut self, hotkeys: &dyn HotkeyService) {
        if !self.paused {
            if let Some(desktop) = hotkeys.desktop() {
                desktop.pause();
            } else {
                hotkeys.unregister_all();
            }
            self.paused = true;
        }
    }

    /// The row of `action`'s keys, drawn on another page that sets keys while the hotkeys are
    /// paused ([`Self::pause`]): the Saved phrases page draws each phrase's key with it.
    #[allow(clippy::too_many_arguments)]
    pub fn action_row(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, action: &'static str, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        let saved = config.hotkeys().hotkeys;
        let ready = link.is_some_and(CoreLink::is_ready);
        let busy = self.writes.has_pending();
        self.row(ui, theme, page, action, &saved, link, hotkeys, ready, busy);
    }

    /// Binds the saved keys of the actions served now again, where the page is not shown and the
    /// actions served changed: the Saved phrases feature was turned on or off.
    pub fn rebind(&mut self, config: &Config, hotkeys: &dyn HotkeyService) {
        if self.paused {
            return;
        }
        let saved = config.hotkeys().hotkeys;
        let served = served_actions(config);
        self.unbound = bind_saved_hotkeys(hotkeys, &saved, &served)
            .into_iter()
            .map(|(action, _)| {
                let keys = saved_keys(&saved, &action).map(|names| shown_keys(&names)).unwrap_or_default();
                (action, keys)
            })
            .collect();
    }

    /// Takes the keys `names` for `action`: checks them, tries them, and sends them.
    fn take(&mut self, action: &'static str, names: Vec<String>, saved: &Value, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        let label = action_label(action);
        let in_use = |keys: &str| tr!(text::ERROR_IN_USE, action_name = &label, hotkey = keys).to_string();
        let keys = shown_keys(&names);
        let Ok(chord) = Chord::from_keys(&names) else {
            self.said = Some((action, Said::Refused(own_text::KEY_UNUSABLE.to_string())));
            return;
        };
        if taken_by(saved, action, &chord).is_some() {
            self.said = Some((action, Said::Refused(in_use(&keys))));
            return;
        }
        // On Windows and X11, the keys are tried first: the system or another
        // program may hold them. The page's own keys are dropped while it is shown.
        if hotkeys.is_supported() && hotkeys.desktop().is_none() {
            let trial = HotkeyId(TRIAL.to_owned());
            match hotkeys.register(HotkeyBinding { id: trial.clone(), accelerator: chord.accelerator() }) {
                Ok(()) => {
                    let _ = hotkeys.unregister(&trial);
                }
                Err(_) => {
                    self.said = Some((action, Said::Refused(in_use(&keys))));
                    return;
                }
            }
        }
        self.send(action, json!(names), link);
    }

    fn send(&mut self, action: &'static str, keys: Value, link: Option<&CoreLink>) {
        let Some(link) = link.filter(|link| link.is_ready()) else { return };
        let mut change = serde_json::Map::new();
        change.insert(action.to_owned(), keys);
        if self.writes.send(link, row_id(action), &endpoint::set_data("hotkeys"), Some(&Value::Object(change))) {
            self.said = None;
            self.unbound.retain(|(unbound, _)| unbound != action);
        }
    }

    /// Draws the page. Hotkeys are paused while it is shown.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        self.pause(hotkeys);
        let saved = config.hotkeys().hotkeys;
        let ready = link.is_some_and(CoreLink::is_ready);
        // One change at a time: every row waits while one is on its way.
        let busy = SERVED.iter().any(|action| self.writes.is_pending(row_id(action)));

        page.section(ui, sections::HOTKEYS_STOP, |ui, page| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                status_readout(ui, theme, ReadoutTone::Info, &text::DISABLED_NOTICE.to_string());
                desktop_controls(ui, theme, page, hotkeys);
                if !hotkeys.is_supported() {
                    status_readout(ui, theme, ReadoutTone::Warning, &own_text::UNSUPPORTED.to_string());
                }
                setting_group(ui, theme, &text::SECTION_LABEL_STOP.to_string(), |ui| {
                    for action in STOP {
                        self.row(ui, theme, page, action, &saved, link, hotkeys, ready, busy);
                    }
                });
            });
        });
        page.advanced(ui, |ui, page| {
            page.section(ui, sections::HOTKEYS_QUICK_CHAT, |ui, page| {
                setting_group(ui, theme, &text::SECTION_LABEL_QUICK_CHAT.to_string(), |ui| {
                    self.row(ui, theme, page, QUICK_CHAT, &saved, link, hotkeys, ready, busy);
                    // The window opens from here too, with or without a key: as its hotkey
                    // opens it, while the hotkeys are paused for this page.
                    let open = ui.button(quick_chat::OPEN.to_string()).small().outline().response();
                    page.tab_stop(&open);
                    if open.clicked() {
                        self.open_quick_chat = true;
                    }
                });
            });
            let features = config.read(keys::EXPERIMENTAL_FEATURES);
            if features.talk_ai_enabled() {
                page.section(ui, sections::HOTKEYS_TALK, |ui, page| {
                    let title = astarot_i18n::keys::config_page::side_menu_labels::TALK_AI.to_string();
                    setting_group(ui, theme, &title, |ui| {
                        for action in TALK_AI_HOTKEYS {
                            if action == "talk_ai_resume" {
                                if features.talk_ai_proxy_enabled() {
                                    page.section(ui, sections::HOTKEYS_PROXY, |ui, page| {
                                        self.row(ui, theme, page, action, &saved, link, hotkeys, ready, busy);
                                    });
                                }
                            } else {
                                self.row(ui, theme, page, action, &saved, link, hotkeys, ready, busy);
                            }
                        }
                    });
                });
            }
            page.section(ui, sections::HOTKEYS_TOGGLES, |ui, page| {
                setting_group(ui, theme, &text::SECTION_LABEL_TOGGLES.to_string(), |ui| {
                    for action in TOGGLES {
                        self.row(ui, theme, page, action, &saved, link, hotkeys, ready, busy);
                    }
                });
            });
        });
    }

    /// The row of one action: its keys, the button that waits for new ones, and the one that
    /// clears them.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        action: &'static str,
        saved: &Value,
        link: Option<&CoreLink>,
        hotkeys: &dyn HotkeyService,
        ready: bool,
        busy: bool,
    ) {
        let label = action_label(action);
        let keys = saved_keys(saved, action);
        let id = row_id(action);
        let recording = self.recording == Some(action);
        let disabled = !ready || busy;
        let description = (action == QUICK_CHAT).then(|| quick_chat::SHORTCUT_HINT.to_string());
        setting_row_with_focus(ui, theme, &label, description.as_deref(), |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                    let words = if recording {
                        text::INPUT_PLACEHOLDER.to_string()
                    } else {
                        keys.as_deref().map(shown_keys).unwrap_or_else(|| text::UNASSIGNED_PLACEHOLDER.to_string())
                    };
                    let said = [label.as_str(), words.as_str()].join(": ");
                    let field = ui.button(&words).small().outline().disabled(disabled).aria_label(&said).row_description(description.as_deref()).response();
                    land(ui, page, id, &field, disabled);
                    focused |= field.focused();
                    if recording {
                        self.listen(ui, action, &field, saved, link, hotkeys);
                    } else if field.clicked() && !disabled {
                        // The button waits for keys; it keeps the keyboard, so that the keys
                        // pressed next come to it.
                        self.recording = Some(action);
                        // Started by the keyboard: the key that pressed the button is noted.
                        let started_by = ui
                            .input()
                            .shortcuts
                            .iter()
                            .find(|shortcut| shortcut.mods == cpui::Mods::default() && is_starter_key(shortcut.key))
                            .map(|shortcut| shortcut.key);
                        self.starter = started_by.map(|key| (key, std::time::Instant::now()));
                        self.said = None;
                        ui.focus(&field);
                    }
                    let clear_words = tr!(quick_chat::CLEAR_SHORTCUT, action = &label).to_string();
                    // A saved value this screen cannot read is still keys to clear: only an
                    // action with none saved has nothing to clear.
                    let cannot_clear = disabled || saved.get(action).is_none_or(Value::is_null);
                    let clear = ui.button(own_text::CLEAR.to_string()).small().outline().disabled(cannot_clear).aria_label(&clear_words).row_description(description.as_deref()).response();
                    if !cannot_clear {
                        page.tab_stop(&clear);
                    }
                    focused |= clear.focused();
                    if clear.clicked() && !cannot_clear {
                        self.recording = None;
                        self.send(action, Value::Null, link);
                    }
                });
                if let Some(ShortcutStatus::Active { assigned, .. }) = hotkeys.desktop().map(|desktop| desktop.status()) {
                    if let Some(actual) = assigned.get(action) {
                        let words = tr!(own_text::DESKTOP_ASSIGNED, keys = actual).to_string();
                        status_readout(ui, theme, ReadoutTone::Info, &words);
                    } else if keys.is_some() {
                        status_readout(ui, theme, ReadoutTone::Warning, &own_text::DESKTOP_UNASSIGNED.to_string());
                    }
                }
                if self.recording == Some(action) {
                    status_readout(ui, theme, ReadoutTone::Info, &own_text::RECORDING_HINT.to_string());
                }
                let refused = match &self.said {
                    Some((said_for, Said::Refused(words))) if *said_for == action => Some(words.as_str()),
                    _ => None,
                };
                said_under(ui, theme, refused, self.writes.refusal(id));
                if action == QUICK_CHAT && keys.is_none() && let Some(owner) = quick_chat_conflict(saved) {
                    let words = tr!(own_text::QUICK_CHAT_CONFLICT, action = action_label(&owner)).to_string();
                    status_readout(ui, theme, ReadoutTone::Info, &words);
                }
                if let Some((_, keys)) = self.unbound.iter().find(|(unbound, _)| unbound == action) {
                    let words = tr!(text::ERROR_FAILED_TO_REGISTER_AT_LAUNCH, action_name = &label, hotkey = keys).to_string();
                    status_readout(ui, theme, ReadoutTone::Warning, &words);
                }
            });
            focused
        });
    }

    /// While the row of `action` waits for keys: takes the first key pressed with the modifiers
    /// held, or stops waiting on Esc, on Tab, on a press of the pointer elsewhere, or on a press
    /// of the button itself.
    fn listen(&mut self, ui: &mut Ui<'_>, action: &'static str, field: &cpui::Response, saved: &Value, link: Option<&CoreLink>, hotkeys: &dyn HotkeyService) {
        // The first key of the frame that counts ends the wait. The key that started the wait,
        // alone, within REPEAT_GAP of its last coming, is that key repeating while it is held:
        // it is passed over, and the keys after it in the same frame are looked at. Pressed
        // again after a pause, or any other key, is taken.
        let shortcuts: Vec<Shortcut> = ui.input().shortcuts.clone();
        let mut first: Option<Shortcut> = None;
        let mut repeated = false;
        for shortcut in shortcuts {
            if shortcut.mods == cpui::Mods::default()
                && let Some((key, seen)) = self.starter
                && shortcut.key == key
            {
                let now = std::time::Instant::now();
                if now.duration_since(seen) < REPEAT_GAP {
                    self.starter = Some((key, now));
                    repeated = true;
                    continue;
                }
            }
            first = Some(shortcut);
            break;
        }
        if let Some(shortcut) = first {
            self.recording = None;
            if !matches!(shortcut.key, KeyCode::Named(Key::Escape | Key::Tab)) {
                match names_of(&shortcut) {
                    Some(names) => self.take(action, names, saved, link, hotkeys),
                    None => self.said = Some((action, Said::Refused(own_text::KEY_UNUSABLE.to_string()))),
                }
            }
            return;
        }
        let pointer_elsewhere = ui.input().pressed && !field.hovered();
        // A repeat of the starting key also presses the button it rests on: that press is the
        // repeat passed over, and the wait goes on. The pointer still ends it.
        let pointer_used = ui.input().pressed || ui.input().released;
        let pressed_by_repeat = repeated && !pointer_used;
        if pointer_elsewhere || (field.clicked() && !pressed_by_repeat) {
            self.recording = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use cpui::Mods;

    use super::*;

    fn press(key: impl Into<KeyCode>, ctrl: bool, shift: bool, alt: bool) -> Shortcut {
        Shortcut { mods: Mods { cmd: false, ctrl, alt, shift }, key: key.into() }
    }

    #[test]
    fn a_press_is_named_as_the_shipping_screen_records_it() {
        assert_eq!(names_of(&press('q', true, true, false)), Some(vec!["Ctrl".into(), "Shift".into(), "Q".into()]));
        assert_eq!(names_of(&press('/', false, true, true)), Some(vec!["Shift".into(), "Alt".into(), "/".into()]));
        assert_eq!(names_of(&press(Key::F5, false, false, false)), Some(vec!["F5".into()]));
        assert_eq!(names_of(&press(Key::Up, true, false, false)), Some(vec!["Ctrl".into(), "ArrowUp".into()]));
        assert_eq!(names_of(&press(' ', true, false, false)), Some(vec!["Ctrl".into(), "Space".into()]));
        assert_eq!(names_of(&press(Key::Escape, false, false, false)), None);
        assert_eq!(names_of(&press(Key::Tab, false, false, false)), None);
        assert_eq!(names_of(&press(Key::Copy, true, false, false)), None);
        // Every name it gives is one the hotkeys read.
        for shortcut in [press('q', true, true, false), press(Key::PageDown, false, false, true), press('1', true, false, false)] {
            assert!(Chord::from_keys(&names_of(&shortcut).unwrap()).is_ok(), "{shortcut:?}");
        }
    }

    #[test]
    fn the_same_chord_saved_for_another_action_is_found_in_any_form() {
        let saved = json!({ "toggle_tts": ["Shift", "Ctrl", "T"], "stop_voice": null, "toggle_rvc": ["Ctrl", "R", 3] });
        let chord = Chord::from_keys(&["Ctrl", "Shift", "T"]).unwrap();
        assert_eq!(taken_by(&saved, "toggle_translation", &chord).as_deref(), Some("toggle_tts"));
        // Its own keys are not another action's.
        assert_eq!(taken_by(&saved, "toggle_tts", &chord), None);
        assert_eq!(taken_by(&saved, "toggle_translation", &Chord::from_keys(&["Ctrl", "R"]).unwrap()), None);
    }

    #[test]
    fn every_served_action_has_a_row_and_a_name() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut ids: Vec<&str> = SERVED.iter().map(|action| row_id(action)).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SERVED.len());
        assert!(!ids.contains(&"hotkeys.other"));
        assert_eq!(STOP.len() + 1 + TOGGLES.len() + TALK_AI_HOTKEYS.len(), SERVED.len());
        assert!(SERVED.contains(&QUICK_CHAT));
        assert_eq!(action_label(QUICK_CHAT), "Open quick chat");
        assert_eq!(action_label("toggle_translation"), "Toggle Translation");
        assert_eq!(action_label("toggle_rvc"), "Toggle Voice changer (RVC)");
    }
}
