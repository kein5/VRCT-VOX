//! OS integration boundaries for the CPUI ASTAROT desktop application.
//!
//! Each OS-specific capability (system tray, global hotkeys, native dialogs, automatic updates,
//! accessibility preferences, and the window work of a custom title bar) is defined behind a trait so UI code stays testable and
//! platform-agnostic. Phase 1 provides the trait boundaries, safe no-op implementations, and a
//! minimal OS reduced-motion probe.

pub mod accessibility;
pub mod app_commands;
pub mod dialog;
pub mod hotkey;
#[cfg(target_os = "linux")]
pub mod hotkey_portal;
pub mod hotkey_x11;
pub mod noop;
pub mod opener;
#[cfg(target_os = "linux")]
pub mod portal;
pub mod screen_share;
pub mod tray;
pub mod tray_sni;
pub mod updater;
pub mod wait;
pub mod window_chrome;

use std::sync::Arc;

pub use accessibility::{AccessibilityService, OsAccessibility};
pub use app_commands::{AppCommand, AppCommands, AppWaker, TalkAction, TalkTarget};
pub use dialog::{
    DialogKey, DialogOutcome, DialogRequestError, DialogService, FileFilter, MAIN_WINDOW_SCOPE,
    PickKind, PickRequest, QueuedDialogs,
};
pub use hotkey::{
    Chord, ChordKey, HotkeyBinding, HotkeyError, HotkeyHandler, HotkeyId, HotkeyRequest, HotkeyService,
    HotkeyThread,
};
pub use noop::{NoopDialogs, NoopHotkeys, NoopTray, NoopUpdater, StaticAccessibility};
pub use opener::{OpenUrlError, RecordingUrlOpener, ScopedUrlOpener, UrlOpener, UrlScope, system_url_opener};
pub use screen_share::{
    NoopScreenShare, ScreenShareEnded, ScreenShareEndedHandler, ScreenShareError, ScreenShareReply,
    ScreenShareService, ScreenShareStarted, ScreenShareSupport,
};
pub use tray::{
    TrayAction, TrayHandler, TrayLabels, TrayMenuEntry, TrayOutcome, TrayService, TrayState, TrayVoice,
    tray_menu,
};
pub use updater::{UpdateChannel, UpdateCheckResult, UpdateFetchProgress, UpdateFetchResult, UpdateInstallResult, UpdateMode, UpdateService};
pub use window_chrome::{
    ChromeButton, ChromeInput, ChromeMetrics, ChromeWaker, NoopWindowChrome, WindowChrome, WindowRect, WorkArea,
};

/// Aggregated handle to OS platform services injected into the CPUI application layer.
#[derive(Clone)]
pub struct Platform {
    pub tray: Arc<dyn TrayService>,
    pub hotkeys: Arc<dyn HotkeyService>,
    pub dialogs: Arc<dyn DialogService>,
    pub updater: Arc<dyn UpdateService>,
    pub accessibility: Arc<dyn AccessibilityService>,
    /// Opens the links the app shows, and only those, in the user's browser.
    pub urls: Arc<dyn UrlOpener>,
    /// Window work for a title bar the app draws itself; a no-op until the host sets one.
    pub chrome: Arc<dyn WindowChrome>,
    /// Sharing one window with the app through the desktop's dialog (Wayland). Not supported
    /// anywhere until its portal is implemented.
    pub screen_share: Arc<dyn ScreenShareService>,
    /// What the OS side asks of the running app (a second launch, the tray, a hotkey), for the
    /// UI thread to carry out.
    pub commands: Arc<AppCommands>,
}

impl Platform {
    /// Creates a minimal platform bundle using OS-aware accessibility detection and safe no-op
    /// implementations for tray, hotkeys, dialogs, and updates (Phase 1 foundation).
    pub fn detect(current_version: impl Into<String>) -> Self {
        Self {
            tray: Arc::new(NoopTray::default()),
            hotkeys: Arc::new(NoopHotkeys),
            dialogs: Arc::new(NoopDialogs),
            updater: Arc::new(NoopUpdater::new(current_version)),
            accessibility: Arc::new(OsAccessibility),
            urls: Arc::new(system_url_opener()),
            chrome: Arc::new(NoopWindowChrome),
            screen_share: Arc::new(NoopScreenShare),
            commands: Arc::new(AppCommands::new()),
        }
    }

    /// Creates a fully deterministic no-op platform bundle for headless and unit tests.
    pub fn noop(current_version: impl Into<String>, reduced_motion: bool) -> Self {
        Self {
            tray: Arc::new(NoopTray::default()),
            hotkeys: Arc::new(NoopHotkeys),
            dialogs: Arc::new(NoopDialogs),
            updater: Arc::new(NoopUpdater::new(current_version)),
            accessibility: Arc::new(StaticAccessibility::new(reduced_motion)),
            // Opens nothing: a headless run must not start a browser.
            urls: Arc::new(RecordingUrlOpener::default()),
            chrome: Arc::new(NoopWindowChrome),
            screen_share: Arc::new(NoopScreenShare),
            commands: Arc::new(AppCommands::new()),
        }
    }
}

impl Platform {
    /// Carries out what the user picked in the tray menu, as far as the platform can by itself.
    ///
    /// "Open" shows the main window again, hidden or minimized, through [`WindowChrome`]: the
    /// way back from closing to the tray. May be called from the tray's own thread: the window
    /// is asked and shows itself, so the caller is never held up by it. The other actions
    /// belong to the application and come back as [`TrayOutcome::ForApp`].
    pub fn tray_action(&self, action: TrayAction) -> TrayOutcome {
        match action {
            TrayAction::OpenMainWindow if self.chrome.show_window() => TrayOutcome::Done,
            // No window to show here: the application opens one its own way.
            other => TrayOutcome::ForApp(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chrome with a window to show.
    struct ShowsWindow(std::sync::atomic::AtomicU32);

    impl WindowChrome for ShowsWindow {
        fn sync(&self, _metrics: ChromeMetrics, _waker: &ChromeWaker) -> ChromeInput {
            ChromeInput::default()
        }
        fn hide_window(&self) -> bool {
            true
        }
        fn show_window(&self) -> bool {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            true
        }
    }

    #[test]
    fn tray_open_shows_the_main_window_through_the_chrome() {
        let chrome = Arc::new(ShowsWindow(Default::default()));
        let mut platform = Platform::noop("0.8.0-cpui", false);
        platform.chrome = chrome.clone();
        // From the tray's own thread, as a tray menu calls back.
        let from_tray = platform.clone();
        let outcome = std::thread::spawn(move || from_tray.tray_action(TrayAction::OpenMainWindow)).join().unwrap();
        assert_eq!(outcome, TrayOutcome::Done);
        assert_eq!(chrome.0.load(std::sync::atomic::Ordering::SeqCst), 1);

        // The rest of the menu is the application's.
        for action in [
            TrayAction::OpenSettings,
            TrayAction::OpenControlPanel,
            TrayAction::StopSpeech,
            TrayAction::ToggleMute,
            TrayAction::Quit,
        ] {
            assert_eq!(platform.tray_action(action), TrayOutcome::ForApp(action));
        }
        assert_eq!(chrome.0.load(std::sync::atomic::Ordering::SeqCst), 1, "only Open shows the window");
    }

    #[test]
    fn tray_open_without_a_window_to_show_goes_back_to_the_application() {
        let platform = Platform::noop("0.8.0-cpui", false);
        assert_eq!(
            platform.tray_action(TrayAction::OpenMainWindow),
            TrayOutcome::ForApp(TrayAction::OpenMainWindow)
        );
    }

    #[test]
    fn noop_platform_respects_reduced_motion_and_version() {
        let platform = Platform::noop("0.8.0-cpui", true);
        assert!(platform.accessibility.prefers_reduced_motion());
        assert_eq!(platform.updater.current_version(), "0.8.0-cpui");
        assert!(!platform.tray.is_available());
        assert!(!platform.hotkeys.is_supported());
        assert!(!platform.updater.can_self_update());
        assert!(!platform.screen_share.support().supported);
        // Links are checked against the app's scope, and none reaches a browser.
        assert_eq!(platform.urls.open("https://example.com/"), Err(OpenUrlError::NotAllowed));
        assert_eq!(platform.urls.open("https://github.com/kein5/astarot"), Ok(()));
    }
}
