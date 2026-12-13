//! System tray icon and companion menu boundary.

/// Current tray visual/operational state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrayState {
    #[default]
    AllOff,
    InUse {
        active_switches: usize,
    },
    Muted,
}

/// User actions emitted from the system tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    OpenMainWindow,
    OpenSettings,
    /// Open the control panel, or bring it to the front.
    OpenControlPanel,
    StopSpeech,
    StopTalk(crate::TalkTarget),
    ToggleMute,
    /// Turn Mic input on, or off while it is on, as the control panel's switch does.
    ToggleMicInput,
    Quit,
}

/// What became of a [`TrayAction`] handed to `Platform::tray_action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayOutcome {
    /// The platform took it on. For "open" this means a live main window was asked to show
    /// itself, not that it is on screen yet: the window does so on its own thread. A window
    /// that is destroyed before it gets there was being closed, and closing the main window
    /// ends the application, so there is nothing left to recover.
    Done,
    /// The application has to: the action is handed back.
    ForApp(TrayAction),
}

/// What the tray menu's voice items can do now. The menu shows them only once the app says so
/// with [`TrayService::set_voice`]: an item that could do nothing is not offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TrayVoice {
    /// Conversation generation and whether the proxy label applies.
    pub talk: Option<(crate::TalkTarget, bool)>,
    /// Whether there is a voice to silence.
    pub can_stop_speech: bool,
    /// Whether the route can be muted or unmuted.
    pub can_toggle_mute: bool,
    /// Whether the route is muted: the mute item carries a check mark.
    pub muted: bool,
    /// Whether Mic input is on; none until the core is ready and says so. The menu's Mic input
    /// item says what a press does, and cannot be pressed while this is none.
    pub mic_input: Option<bool>,
}

/// The words of the tray menu, in the UI language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayLabels {
    pub open_main: String,
    pub open_settings: String,
    pub open_panel: String,
    pub stop_talk: String,
    pub stop_proxy: String,
    pub stop_speech: String,
    pub mute: String,
    /// The Mic input item's words while Mic input is off, and while it is on.
    pub mic_on: String,
    pub mic_off: String,
    pub quit: String,
}

/// One line of the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuEntry {
    Item { action: TrayAction, label: String, enabled: bool, checked: bool },
    Separator,
}

/// The tray menu, top to bottom, as every tray backend shows it. The voice items come first,
/// so that the voice is silenced at once from the tray, and only while `voice` is known. Mic
/// input follows the windows, and can be pressed once the core has said whether it is on. The
/// control panel has a line of its own under them, as in the shipping app's menu.
pub fn tray_menu(labels: &TrayLabels, voice: Option<TrayVoice>) -> Vec<TrayMenuEntry> {
    let item = |action, label: &str, enabled, checked| TrayMenuEntry::Item {
        action,
        label: label.to_owned(),
        enabled,
        checked,
    };
    let mut menu = Vec::new();
    if let Some(voice) = voice {
        if let Some((generation, proxy)) = voice.talk.filter(|(id, _)| *id != crate::TalkTarget::default()) {
            let label = if proxy { &labels.stop_proxy } else { &labels.stop_talk };
            menu.push(item(TrayAction::StopTalk(generation), label, true, false));
        }
        menu.push(item(TrayAction::StopSpeech, &labels.stop_speech, voice.can_stop_speech, false));
        menu.push(item(TrayAction::ToggleMute, &labels.mute, voice.can_toggle_mute, voice.muted));
        menu.push(TrayMenuEntry::Separator);
    }
    menu.push(item(TrayAction::OpenMainWindow, &labels.open_main, true, false));
    menu.push(item(TrayAction::OpenSettings, &labels.open_settings, true, false));
    let mic = voice.and_then(|voice| voice.mic_input);
    let mic_words = if mic == Some(true) { &labels.mic_off } else { &labels.mic_on };
    menu.push(item(TrayAction::ToggleMicInput, mic_words, mic.is_some(), false));
    menu.push(TrayMenuEntry::Separator);
    menu.push(item(TrayAction::OpenControlPanel, &labels.open_panel, true, false));
    menu.push(TrayMenuEntry::Separator);
    menu.push(item(TrayAction::Quit, &labels.quit, true, false));
    menu
}

/// Receives what the user picked in the tray, on the tray's own thread.
pub type TrayHandler = std::sync::Arc<dyn Fn(TrayAction) + Send + Sync>;

/// OS tray icon integration boundary.
pub trait TrayService: Send + Sync {
    /// Whether an icon is in the tray. Closing the window keeps the app running only then.
    fn is_available(&self) -> bool;
    fn set_state(&self, state: TrayState);
    fn set_tooltip(&self, tooltip: &str);
    fn set_visible(&self, visible: bool);
    /// Updates the menu language without replacing the icon or changing the voice state.
    fn set_labels(&self, _labels: TrayLabels) {}
    /// Tells the menu what its voice items can do; `None` takes them out of the menu.
    fn set_voice(&self, voice: Option<TrayVoice>) {
        let _ = voice;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> TrayLabels {
        TrayLabels {
            open_main: "Open ASTAROT".into(),
            open_settings: "Open settings".into(),
            open_panel: "Open the ASTAROT control panel".into(),
            stop_talk: "End Talk AI".into(),
            stop_proxy: "End proxy conversation".into(),
            stop_speech: "Stop speech".into(),
            mute: "Mute".into(),
            mic_on: "Turn on mic input".into(),
            mic_off: "Turn off mic input".into(),
            quit: "Quit".into(),
        }
    }

    fn actions(menu: &[TrayMenuEntry]) -> Vec<Option<TrayAction>> {
        menu.iter()
            .map(|entry| match entry {
                TrayMenuEntry::Item { action, .. } => Some(*action),
                TrayMenuEntry::Separator => None,
            })
            .collect()
    }

    #[test]
    fn the_menu_opens_the_windows_and_quits_and_offers_no_voice_item_it_cannot_serve() {
        let menu = tray_menu(&labels(), None);
        assert_eq!(
            actions(&menu),
            [
                Some(TrayAction::OpenMainWindow),
                Some(TrayAction::OpenSettings),
                Some(TrayAction::ToggleMicInput),
                None,
                Some(TrayAction::OpenControlPanel),
                None,
                Some(TrayAction::Quit)
            ]
        );
        // Mic input is in its place before the core is ready, and cannot be pressed until then.
        assert!(menu.iter().all(|entry| match entry {
            TrayMenuEntry::Item { action: TrayAction::ToggleMicInput, enabled, label, .. } => !*enabled && label == "Turn on mic input",
            TrayMenuEntry::Item { enabled, checked, .. } => *enabled && !*checked,
            TrayMenuEntry::Separator => true,
        }));
    }

    #[test]
    fn the_mic_input_item_says_what_a_press_does() {
        let voice = |mic_input| Some(TrayVoice { mic_input, ..TrayVoice::default() });
        let mic = |menu: Vec<TrayMenuEntry>| {
            menu.into_iter().find_map(|entry| match entry {
                TrayMenuEntry::Item { action: TrayAction::ToggleMicInput, label, enabled, .. } => Some((label, enabled)),
                _ => None,
            })
        };
        assert_eq!(mic(tray_menu(&labels(), voice(Some(false)))), Some(("Turn on mic input".into(), true)));
        assert_eq!(mic(tray_menu(&labels(), voice(Some(true)))), Some(("Turn off mic input".into(), true)));
        assert_eq!(mic(tray_menu(&labels(), voice(None))), Some(("Turn on mic input".into(), false)));
    }

    #[test]
    fn the_voice_items_come_first_and_show_what_they_can_do() {
        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: true, mic_input: None };
        let menu = tray_menu(&labels(), Some(voice));
        assert_eq!(
            actions(&menu),
            [
                Some(TrayAction::StopSpeech),
                Some(TrayAction::ToggleMute),
                None,
                Some(TrayAction::OpenMainWindow),
                Some(TrayAction::OpenSettings),
                Some(TrayAction::ToggleMicInput),
                None,
                Some(TrayAction::OpenControlPanel),
                None,
                Some(TrayAction::Quit)
            ]
        );
        assert_eq!(
            menu[0],
            TrayMenuEntry::Item { action: TrayAction::StopSpeech, label: "Stop speech".into(), enabled: false, checked: false }
        );
        assert_eq!(
            menu[1],
            TrayMenuEntry::Item { action: TrayAction::ToggleMute, label: "Mute".into(), enabled: true, checked: true }
        );
    }
}
