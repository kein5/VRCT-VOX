//! What the OS side asks of the running app: a second launch, the tray menu, a hotkey.
//!
//! These arrive on threads of their own (a D-Bus call, the tray's message loop). They never
//! touch a window from there. They leave an [`AppCommand`] in the inbox and wake the UI thread,
//! which carries the command out between frames, also while no window is drawing.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// A start in this process, even before the core assigns the session id. Zero
/// denotes no target. A new core run cannot reuse a previous run's menu item.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TalkTarget(u32);

impl TalkTarget {
    // dbusmenu reserves zero for the root and uses small ids for fixed items and separators.
    const FIRST_MENU_ID: u32 = 1000;

    pub fn allocate() -> Option<Self> {
        use std::sync::atomic::AtomicU32;
        static NEXT: AtomicU32 = AtomicU32::new(TalkTarget::FIRST_MENU_ID);
        NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n <= i32::MAX as u32).then_some(n + 1)
        }).ok().map(Self)
    }

    pub(crate) fn menu_id(self) -> i32 {
        self.0 as i32
    }
}

/// Controls on an existing conversation. Starting one requires consent in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TalkAction {
    Stop,
    Interrupt,
    EndTurn,
    Resume,
}

impl TalkAction {
    pub fn from_hotkey(name: &str) -> Option<Self> {
        match name {
            "talk_ai_stop" => Some(Self::Stop),
            "talk_ai_interrupt" => Some(Self::Interrupt),
            "talk_ai_end_turn" => Some(Self::EndTurn),
            "talk_ai_resume" => Some(Self::Resume),
            _ => None,
        }
    }
}

/// One thing the app is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCommand {
    /// Show the main window again, hidden or minimized, and bring it to the front.
    ShowMainWindow,
    /// The main window was asked to show itself by the OS side, which is all the showing there
    /// is to do: the UI thread only learns of it. It must not ask again, or a window the user
    /// closed meanwhile would come back.
    MainWindowShown,
    /// Open the settings.
    OpenSettings,
    /// Open the control panel, or bring it to the front when it is open.
    OpenControlPanel,
    /// Open the Quick Chat window, or bring it to the front when it is open.
    OpenQuickChat,
    /// Silence the voice that is playing.
    StopSpeech,
    /// The conversation visible when the user pressed the control.
    Talk(TalkAction, TalkTarget),
    /// Mute, or unmute while muted.
    ToggleMute,
    /// Turn Mic input on, or off while it is on, as the control panel's switch does.
    ToggleMicInput,
    /// End the app, as closing its last window does.
    Quit,
    /// End the app and start it again, for a setting that applies from the next start.
    Restart,
    /// A global hotkey was pressed: its action, as `HOTKEYS` names it.
    Hotkey(crate::hotkey::HotkeyId),
}

/// Wakes the UI thread so that it reads the inbox.
pub type AppWaker = Arc<dyn Fn() + Send + Sync>;

/// The inbox between the OS side and the UI thread. Cheap to share: clone the `Arc` it lives in.
#[derive(Default)]
pub struct AppCommands {
    queue: Mutex<VecDeque<AppCommand>>,
    waker: Mutex<Option<AppWaker>>,
    /// Whether the run that is ending is to be followed by a new one.
    restart: AtomicBool,
}

impl std::fmt::Debug for AppCommands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppCommands").field("waiting", &self.len()).finish_non_exhaustive()
    }
}

impl AppCommands {
    pub fn new() -> Self {
        Self::default()
    }

    /// Leaves `command` for the UI thread and wakes it. From any thread; never waits for the UI.
    /// A command sent before the UI set its waker stays in the inbox until the UI first reads it.
    pub fn send(&self, command: AppCommand) {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).push_back(command);
        // Cloned out of the lock: the waker runs code this type does not own.
        let waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    /// Wakes the UI thread with no command: its next turn carries out what waits for it.
    pub fn wake(&self) {
        let waker = self.waker.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    /// Sets what wakes the UI thread. The UI calls it once it can be woken.
    pub fn set_waker(&self, waker: AppWaker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    /// Takes every waiting command, oldest first. The UI thread calls it when it is woken.
    pub fn drain(&self) -> Vec<AppCommand> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect()
    }

    /// Notes that the app is to start again once this run has ended. The UI thread sets it as
    /// it quits for [`AppCommand::Restart`]; the host reads it after the window loop returned.
    pub fn mark_restart(&self) {
        self.restart.store(true, Ordering::SeqCst);
    }

    /// Whether the run that ended asked to be started again.
    pub fn restart_marked(&self) -> bool {
        self.restart.load(Ordering::SeqCst)
    }

    /// How many commands wait.
    pub fn len(&self) -> usize {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn commands_come_out_once_in_the_order_they_were_sent() {
        let commands = AppCommands::new();
        assert!(commands.is_empty());
        commands.send(AppCommand::ShowMainWindow);
        commands.send(AppCommand::Quit);
        assert_eq!(commands.len(), 2);
        assert_eq!(commands.drain(), [AppCommand::ShowMainWindow, AppCommand::Quit]);
        assert!(commands.drain().is_empty());
    }

    #[test]
    fn every_command_wakes_the_ui_from_any_thread() {
        let commands = Arc::new(AppCommands::new());
        let woken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&woken);
        commands.set_waker(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));

        let from_tray = Arc::clone(&commands);
        std::thread::spawn(move || {
            from_tray.send(AppCommand::StopSpeech);
            from_tray.send(AppCommand::ToggleMute);
        })
        .join()
        .unwrap();

        assert_eq!(woken.load(Ordering::SeqCst), 2);
        assert_eq!(commands.drain(), [AppCommand::StopSpeech, AppCommand::ToggleMute]);
    }

    #[test]
    fn a_command_sent_before_the_ui_can_be_woken_waits_in_the_inbox() {
        let commands = AppCommands::new();
        commands.send(AppCommand::ShowMainWindow);
        let woken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&woken);
        commands.set_waker(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(woken.load(Ordering::SeqCst), 0, "setting the waker wakes nothing");
        assert_eq!(commands.drain(), [AppCommand::ShowMainWindow]);
    }

    #[test]
    fn a_wake_with_no_command_wakes_the_ui_and_leaves_the_inbox_empty() {
        let commands = AppCommands::new();
        // No waker yet: nothing happens.
        commands.wake();
        let woken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&woken);
        commands.set_waker(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        commands.wake();
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        assert_eq!(commands.drain(), []);
    }

    #[test]
    fn a_restart_is_marked_only_when_asked_for() {
        let commands = AppCommands::new();
        assert!(!commands.restart_marked());
        commands.send(AppCommand::Restart);
        assert!(!commands.restart_marked(), "sending the command marks nothing: the UI does, as it quits");
        commands.mark_restart();
        assert!(commands.restart_marked());
    }

    #[test]
    fn the_waker_may_send_again_without_deadlock() {
        let commands = Arc::new(AppCommands::new());
        let inner = Arc::clone(&commands);
        let sent = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&sent);
        commands.set_waker(Arc::new(move || {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                inner.send(AppCommand::Quit);
            }
        }));
        commands.send(AppCommand::Restart);
        assert_eq!(commands.drain(), [AppCommand::Restart, AppCommand::Quit]);
    }
}
