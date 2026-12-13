//! What the Settings app does with the commands the OS side leaves in `Platform::commands`: a
//! second launch, the tray menu.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform};
use astarot_platform::{
    AppCommand, ChromeInput, ChromeMetrics, ChromeWaker, Platform, WindowChrome,
};
use astarot_ui::SettingsApp;
use astarot_ui::settings::CommandEffect;
use segal_cpui::FontConfig;

fn open_temp_config(dir: &Path) -> Arc<Config> {
    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

/// A window host that can show its window again, as the Windows one can.
#[derive(Default)]
struct ShowingChrome {
    shown: AtomicU32,
}

impl WindowChrome for ShowingChrome {
    fn sync(&self, _metrics: ChromeMetrics, _waker: &ChromeWaker) -> ChromeInput {
        ChromeInput::default()
    }
    fn hide_window(&self) -> bool {
        true
    }
    fn show_window(&self) -> bool {
        self.shown.fetch_add(1, Ordering::SeqCst);
        true
    }
}

fn app_with(platform: Platform, dir: &Path) -> (SettingsApp, Arc<Config>) {
    let config = open_temp_config(dir);
    let app = SettingsApp::new(Arc::clone(&config), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    (app, config)
}

#[test]
fn a_second_launch_raises_the_window_through_cpui_where_the_host_cannot() {
    let dir = tempfile::tempdir().expect("tempdir");
    // No window host, as on Linux: CPUI brings the window to the front.
    let (mut app, config) = app_with(Platform::noop("0.8.0-cpui-test", false), dir.path());
    assert_eq!(app.apply_command(AppCommand::ShowMainWindow), CommandEffect::FocusMainWindow);
    // The settings are in this window until they have one of their own.
    assert_eq!(app.apply_command(AppCommand::OpenSettings), CommandEffect::FocusMainWindow);
    config.close();
}

#[test]
fn a_window_host_that_shows_its_window_is_asked_instead() {
    let dir = tempfile::tempdir().expect("tempdir");
    let chrome = Arc::new(ShowingChrome::default());
    let mut platform = Platform::noop("0.8.0-cpui-test", false);
    platform.chrome = chrome.clone();
    let (mut app, config) = app_with(platform, dir.path());
    assert_eq!(app.apply_command(AppCommand::ShowMainWindow), CommandEffect::None);
    assert_eq!(chrome.shown.load(Ordering::SeqCst), 1);
    config.close();
}

#[test]
fn quit_ends_the_window_loop_and_only_restart_asks_for_a_new_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let platform = Platform::noop("0.8.0-cpui-test", false);
    let commands = Arc::clone(&platform.commands);
    let (mut app, config) = app_with(platform, dir.path());

    assert_eq!(app.apply_command(AppCommand::Quit), CommandEffect::Quit);
    assert!(!commands.restart_marked(), "a quit is not followed by a new run");

    assert_eq!(app.apply_command(AppCommand::Restart), CommandEffect::Quit);
    assert!(commands.restart_marked());
    config.close();
}

#[test]
fn the_voice_commands_change_nothing_while_the_screen_has_no_such_controls() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut app, config) = app_with(Platform::noop("0.8.0-cpui-test", false), dir.path());
    let before = app.snapshot();
    assert_eq!(app.apply_command(AppCommand::StopSpeech), CommandEffect::None);
    assert_eq!(app.apply_command(AppCommand::ToggleMute), CommandEffect::None);
    assert_eq!(app.snapshot(), before);
    config.close();
}

#[test]
fn commands_sent_from_another_thread_wait_for_the_ui_thread() {
    let platform = Platform::noop("0.8.0-cpui-test", false);
    let from_dbus = Arc::clone(&platform.commands);
    std::thread::spawn(move || from_dbus.send(AppCommand::ShowMainWindow)).join().unwrap();
    assert_eq!(platform.commands.drain(), [AppCommand::ShowMainWindow]);
}

#[test]
fn the_visibility_hotkey_minimizes_in_the_next_frame_and_other_actions_are_left_alone() {
    use astarot_platform::HotkeyId;

    let dir = tempfile::tempdir().expect("tempdir");
    let (mut app, config) = app_with(Platform::noop("0.8.0-cpui-test", false), dir.path());
    let hotkey = |action: &str| AppCommand::Hotkey(HotkeyId(action.to_owned()));

    assert!(!app.minimize_requested());
    assert_eq!(app.apply_command(hotkey("toggle_vrct_visibility")), CommandEffect::None);
    assert!(app.minimize_requested(), "the window is minimized by the frame that follows");
    // The tray showed the window meanwhile: the minimize is taken back, and the window is not
    // asked to show a second time.
    assert_eq!(app.apply_command(AppCommand::MainWindowShown), CommandEffect::None);
    assert!(!app.minimize_requested());

    // Without a running core there is nothing to switch, and nothing breaks.
    let before = app.snapshot();
    assert_eq!(app.apply_command(hotkey("toggle_translation")), CommandEffect::None);
    assert_eq!(app.apply_command(hotkey("toggle_tts")), CommandEffect::None);
    assert_eq!(app.apply_command(hotkey("toggle_transcription_send")), CommandEffect::None);
    assert_eq!(app.apply_command(hotkey("toggle_rvc")), CommandEffect::None);
    // All four actions are served, but none starts a session without a core.
    for name in astarot_core::config::schema::TALK_AI_HOTKEYS {
        assert!(SettingsApp::SERVED_HOTKEYS.contains(&name));
        assert_eq!(app.apply_command(hotkey(name)), CommandEffect::None);
    }
    assert_eq!(app.snapshot(), before);

    assert!(SettingsApp::SERVED_HOTKEYS.contains(&"toggle_vrct_visibility"));
    // The microphone's hotkey is served now that the control panel shows its switch, says why
    // it cannot turn on, and has the stop and the mute beside it.
    assert!(SettingsApp::SERVED_HOTKEYS.contains(&"toggle_transcription_send"));
    config.close();
}

#[test]
fn quick_chats_hotkey_and_the_hotkeys_pages_button_open_its_window_without_a_core() {
    use astarot_platform::HotkeyId;

    let dir = tempfile::tempdir().expect("tempdir");
    let (mut app, config) = app_with(Platform::noop("0.8.0-cpui-test", false), dir.path());
    // Bound as the other served keys are: its key works while a game has the keyboard.
    assert!(SettingsApp::SERVED_HOTKEYS.contains(&"open_quick_chat"));
    let before = app.snapshot();
    // The window opens also before the core is ready: what is typed waits there until it is.
    assert_eq!(app.apply_command(AppCommand::Hotkey(HotkeyId("open_quick_chat".into()))), CommandEffect::OpenQuickChat);
    assert_eq!(app.apply_command(AppCommand::OpenQuickChat), CommandEffect::OpenQuickChat);
    // Opening it changes no setting, sends nothing and shows no other window.
    assert_eq!(app.snapshot(), before);
    assert_eq!(app.quick_chat_draft(), "");
    assert!(!app.quick_chat_sending());
    config.close();
}

/// A window host that knows the primary monitor's work area, as the Windows one does.
struct AreaChrome;

impl WindowChrome for AreaChrome {
    fn sync(&self, _metrics: ChromeMetrics, _waker: &ChromeWaker) -> ChromeInput {
        ChromeInput::default()
    }
    fn hide_window(&self) -> bool {
        false
    }
    fn show_window(&self) -> bool {
        false
    }
    fn work_area(&self) -> Option<astarot_platform::WorkArea> {
        Some(astarot_platform::WorkArea {
            rect: astarot_platform::WindowRect { x: 0, y: 0, width: 1920, height: 1040 },
            scale: 1.0,
        })
    }
}

#[test]
fn the_control_panel_opens_beside_the_tray_where_the_work_area_is_known() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut platform = Platform::noop("0.8.0-cpui-test", false);
    platform.chrome = Arc::new(AreaChrome);
    let (app, config) = app_with(platform, dir.path());
    let options = app.control_panel_options();
    let (x, y) = options.position.expect("a place in the work area");
    // In the bottom right corner, the whole window inside the area.
    assert!(x + options.size.0 < 1920.0 && x > 1920.0 - options.size.0 - 60.0, "{x}");
    assert!(y + options.size.1 < 1040.0 && y > 1040.0 - options.size.1 - 90.0, "{y}");
    // Still a window with the system's title bar (decided before).
    assert!(options.decorations && !options.integrated_title_bar);
    config.close();

    // Where the work area is not known, the system places it.
    let dir = tempfile::tempdir().expect("tempdir");
    let (app, config) = app_with(Platform::noop("0.8.0-cpui-test", false), dir.path());
    assert_eq!(app.control_panel_options().position, None);
    config.close();
}

#[test]
fn the_tray_menus_mic_input_does_nothing_without_a_core() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut app, config) = app_with(Platform::noop("0.8.0-cpui-test", false), dir.path());
    let before = app.snapshot();
    assert_eq!(app.apply_command(AppCommand::ToggleMicInput), CommandEffect::None);
    assert_eq!(app.snapshot(), before);
    config.close();
}

/// A tray icon that is there.
struct ShownTray;

impl astarot_platform::TrayService for ShownTray {
    fn is_available(&self) -> bool {
        true
    }
    fn set_state(&self, _state: astarot_platform::TrayState) {}
    fn set_tooltip(&self, _tooltip: &str) {}
    fn set_visible(&self, _visible: bool) {}
}

#[test]
fn where_no_host_hides_the_window_it_closes_to_the_tray_and_the_tray_opens_it_again() {
    use cpui::{App, Options, Window};

    let dir = tempfile::tempdir().expect("tempdir");
    // A tray, and no window host that can hide the window: Linux.
    let mut platform = Platform::noop("0.8.0-cpui-test", false);
    platform.tray = Arc::new(ShownTray);
    let (app, config) = app_with(platform, dir.path());
    let mut app = app.with_main_window_options(Options::new("ASTAROT"));

    assert!(!app.closed_to_tray());
    assert!(app.close_requested(Window::MAIN), "the window closes");
    assert!(app.closed_to_tray(), "and the app stays, in the tray");

    // The tray's Open, a second launch and the settings item all open it again.
    assert_eq!(app.apply_command(AppCommand::ShowMainWindow), CommandEffect::ReopenMainWindow);
    // Until the window is seen open, the app still counts as closed to the tray: a window
    // that could not be made leaves the tray able to ask again, and the app running.
    assert!(app.closed_to_tray());
    assert_eq!(app.apply_command(AppCommand::OpenSettings), CommandEffect::ReopenMainWindow, "asked again");
    // The window is there.
    app.main_window_is_open();
    assert!(!app.closed_to_tray());
    assert_eq!(app.apply_command(AppCommand::OpenSettings), CommandEffect::FocusMainWindow, "open now: raised");

    // Closed to the tray again, Quit ends the app.
    assert!(app.close_requested(Window::MAIN));
    assert!(app.closed_to_tray());
    assert_eq!(app.apply_command(AppCommand::Quit), CommandEffect::Quit);
    config.close();
}

#[test]
fn without_what_the_window_opens_with_closing_ends_the_app_even_with_a_tray() {
    use cpui::{App, Window};

    let dir = tempfile::tempdir().expect("tempdir");
    let mut platform = Platform::noop("0.8.0-cpui-test", false);
    platform.tray = Arc::new(ShownTray);
    let (mut app, config) = app_with(platform, dir.path());
    assert!(app.close_requested(Window::MAIN));
    assert!(!app.closed_to_tray(), "nothing could open it again, so the app ends");
    config.close();
}
