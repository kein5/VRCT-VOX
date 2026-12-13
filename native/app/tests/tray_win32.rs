//! The Windows tray icon against a real hidden window: the test plays the shell.
#![cfg(windows)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astarot_app::tray::win32::{NIN_KEYSELECT, NIN_SELECT, WM_TRAY_ICON, Win32Tray};
use astarot_app::tray::{default_labels, install_tray};
use astarot_platform::{TrayAction, TrayHandler, TrayService, TrayVoice};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, PostMessageW, WM_MOUSEMOVE};

fn recording() -> (TrayHandler, mpsc::Receiver<TrayAction>) {
    let (sender, received) = mpsc::channel();
    let sender = Mutex::new(sender);
    let handler: TrayHandler = Arc::new(move |action| {
        let _ = sender.lock().unwrap().send(action);
    });
    (handler, received)
}

fn tray_window(tooltip: &str, handler: TrayHandler) -> (Arc<dyn TrayService>, HWND) {
    let tray = install_tray(tooltip, default_labels(), handler).expect("the tray's thread and window");
    // The same service, seen as the Windows one, for its window.
    let window = {
        let pointer = Arc::as_ptr(&tray) as *const Win32Tray;
        // SAFETY: on Windows `install_tray` returns a `Win32Tray` behind the trait object.
        unsafe { (*pointer).window() }
    };
    (tray, window as HWND)
}

fn post_icon_event(window: HWND, event: u32) {
    // SAFETY: posting to a live window of this process. Version 4 of the shell's protocol puts
    // the event in the low word of `lParam`.
    assert_ne!(unsafe { PostMessageW(window, WM_TRAY_ICON, 0, event as isize) }, 0);
}

#[test]
fn activating_the_icon_asks_for_the_main_window_on_the_trays_own_thread() {
    let (handler, received) = recording();
    let (tray, window) = tray_window("ASTAROT", handler);

    post_icon_event(window, NIN_SELECT);
    assert_eq!(received.recv_timeout(Duration::from_secs(5)), Ok(TrayAction::OpenMainWindow));
    post_icon_event(window, NIN_KEYSELECT);
    assert_eq!(received.recv_timeout(Duration::from_secs(5)), Ok(TrayAction::OpenMainWindow));

    // The pointer moving over the icon asks for nothing.
    post_icon_event(window, WM_MOUSEMOVE);
    assert!(received.recv_timeout(Duration::from_millis(200)).is_err());
    drop(tray);
}

#[test]
fn the_icon_follows_the_state_and_goes_with_the_service() {
    let (handler, _received) = recording();
    let (tray, window) = tray_window("ASTAROT", handler);
    // Whether the shell took the icon depends on the session (a build machine may run no
    // taskbar); what is asked of the service must hold either way.
    let shown_at_first = tray.is_available();

    tray.set_tooltip("ASTAROT (2 on)");
    tray.set_voice(Some(TrayVoice { talk: None, can_stop_speech: true, can_toggle_mute: true, muted: true, mic_input: None }));
    tray.set_visible(false);
    // The tray's thread takes the change in on its next message.
    std::thread::sleep(Duration::from_millis(300));
    assert!(!tray.is_available(), "an icon taken out of the tray keeps no window hidden behind it");

    tray.set_visible(true);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(tray.is_available(), shown_at_first, "shown again where the shell takes icons");

    drop(tray);
    // SAFETY: asking whether a handle still names a window has no precondition.
    assert_eq!(unsafe { IsWindow(window) }, 0, "the hidden window is gone with the service");
}
