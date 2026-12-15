//! Global hotkeys: keys that work while another program, such as VRChat, has the keyboard.
//!
//! The keys come from the settings (`HOTKEYS`: each action's key names, or `null`). Only the
//! actions the app can carry out are bound ([`bind_saved_hotkeys`]): a key bound for nothing
//! would be taken from every other program for no effect. A press leaves the action's name in
//! `Platform::commands`, and the UI thread carries it out.
//!
//! Windows here, through `RegisterHotKey`; an X11 session through key grabs
//! (`astarot_platform::hotkey_x11`). Wayland uses the desktop shortcut portal.

use std::sync::Arc;

use astarot_platform::{HotkeyHandler, HotkeyService, NoopHotkeys};

/// Capture the target on the hotkey thread. The UI can drain its inbox after
/// this conversation has ended and the next one has already started.
pub fn command_for(id: &astarot_platform::HotkeyId, link: &astarot_ui::core_link::CoreLink) -> astarot_platform::AppCommand {
    command_for_target(id, link.talk_target())
}

fn command_for_target(id: &astarot_platform::HotkeyId, target: astarot_platform::TalkTarget) -> astarot_platform::AppCommand {
    use astarot_platform::{AppCommand, TalkAction};
    match TalkAction::from_hotkey(&id.0) {
        Some(action) => AppCommand::Talk(action, target),
        None => AppCommand::Hotkey(id.clone()),
    }
}

/// Start the OS backend and queue each press with its conversation target.
pub fn install_hotkeys(
    commands: Arc<astarot_platform::AppCommands>,
    link: std::sync::Weak<astarot_ui::core_link::CoreLink>,
) -> Arc<dyn HotkeyService> {
    #[cfg(target_os = "linux")]
    {
        use astarot_platform::hotkey_x11::{HotkeySession, this_hotkey_session};
        if this_hotkey_session() == HotkeySession::WaylandPortal {
            let shortcuts = commands.clone();
            return match astarot_platform::hotkey_portal::PortalHotkeys::start(
                Arc::new(move |id, target| commands.send(command_for_target(id, target))),
                Arc::new(move || link.upgrade().map(|link| link.talk_target()).unwrap_or_default()),
                Arc::new(move || shortcuts.wake()),
            ) {
                Some(service) => Arc::new(service),
                None => Arc::new(NoopHotkeys),
            };
        }
    }
    let handler: HotkeyHandler = Arc::new(move |id| {
        if let Some(link) = link.upgrade() {
            commands.send(command_for(id, &link));
        }
    });
    #[cfg(windows)]
    {
        match win32::Win32Hotkeys::start(handler) {
            Some(hotkeys) => Arc::new(hotkeys),
            None => Arc::new(NoopHotkeys),
        }
    }
    #[cfg(target_os = "linux")]
    {
        match astarot_platform::hotkey_x11::X11Hotkeys::start(handler) {
            Some(hotkeys) => Arc::new(hotkeys),
            None => Arc::new(NoopHotkeys),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = handler;
        Arc::new(NoopHotkeys)
    }
}

/// Binds the saved keys of the actions in `served`, using one batch on Wayland. The
/// Hotkeys page binds them again with it when it is left.
pub use astarot_ui::hotkeys_page::bind_saved_hotkeys;

#[cfg(windows)]
pub mod win32 {
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::JoinHandle;

    use astarot_platform::{
        Chord, ChordKey, HotkeyBinding, HotkeyError, HotkeyHandler, HotkeyId, HotkeyRequest as Request, HotkeyThread,
    };
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_USER,
    };

    /// `RegisterHotKey` answers this when another program, or this one, already has the chord.
    const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
    /// Posted to the backend's thread: read the requests that wait.
    const WM_REQUESTS: u32 = WM_APP + 1;
    /// Posted to the backend's thread: end.
    const WM_END: u32 = WM_APP + 2;
    /// How often the thread is asked to end, and how long apart, when its queue takes no message.
    const END_ATTEMPTS: u32 = 10;
    const END_RETRY_EVERY: std::time::Duration = std::time::Duration::from_millis(20);

    /// The modifiers and the virtual key Windows registers for `chord`. Symbols are the keys of
    /// a US layout, as the settings record them.
    pub fn windows_key(chord: Chord) -> (u32, u32) {
        let mut modifiers = MOD_NOREPEAT;
        if chord.ctrl {
            modifiers |= MOD_CONTROL;
        }
        if chord.alt {
            modifiers |= MOD_ALT;
        }
        if chord.shift {
            modifiers |= MOD_SHIFT;
        }
        if chord.logo {
            modifiers |= MOD_WIN;
        }
        let key = match chord.key {
            ChordKey::Char(character) => match character {
                'A'..='Z' | '0'..='9' => character as u32,
                ';' => 0xBA,
                '=' => 0xBB,
                ',' => 0xBC,
                '-' => 0xBD,
                '.' => 0xBE,
                '/' => 0xBF,
                '`' => 0xC0,
                '[' => 0xDB,
                '\\' => 0xDC,
                ']' => 0xDD,
                // The one symbol left: `Chord` holds no other character.
                _ => 0xDE,
            },
            ChordKey::Function(number) => 0x6F + u32::from(number),
            ChordKey::Space => 0x20,
            ChordKey::Enter => 0x0D,
            ChordKey::Tab => 0x09,
            ChordKey::Escape => 0x1B,
            ChordKey::Backspace => 0x08,
            ChordKey::Delete => 0x2E,
            ChordKey::Insert => 0x2D,
            ChordKey::Home => 0x24,
            ChordKey::End => 0x23,
            ChordKey::PageUp => 0x21,
            ChordKey::PageDown => 0x22,
            ChordKey::Pause => 0x13,
            ChordKey::ArrowLeft => 0x25,
            ChordKey::ArrowUp => 0x26,
            ChordKey::ArrowRight => 0x27,
            ChordKey::ArrowDown => 0x28,
        };
        (modifiers, key)
    }

    /// The Windows hotkeys. `RegisterHotKey` ties a hotkey to the thread that registered it,
    /// which then has to read its messages: a thread of its own does both, so a press is heard
    /// while the UI thread is busy or the window is hidden.
    pub struct Win32Hotkeys {
        /// Each request with its mark: set when the thread could not be told of it, so that
        /// the thread leaves it out when a later notice makes it read the requests. The mark
        /// is held locked until the notice is known to have gone or not, so the thread cannot
        /// carry a request out in between.
        requests: Mutex<Sender<(Request, Arc<Mutex<bool>>)>>,
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Win32Hotkeys {
        /// Starts the backend's thread. `None` when the thread could not be started.
        pub fn start(handler: HotkeyHandler) -> Option<Self> {
            let (requests, waiting) = channel();
            let (ready, started) = sync_channel(1);
            let thread = std::thread::Builder::new()
                .name("astarot-hotkeys".to_owned())
                .spawn(move || run(waiting, handler, ready))
                .ok()?;
            let thread_id = started.recv().ok()?;
            Some(Self { requests: Mutex::new(requests), thread_id, thread: Some(thread) })
        }

        /// The backend's thread. For tests, which play Windows reporting a press.
        #[doc(hidden)]
        pub fn thread_id(&self) -> u32 {
            self.thread_id
        }
    }

    impl HotkeyThread for Win32Hotkeys {
        /// The thread is told of the request with a message: it reads its messages, not the
        /// requests, while it waits.
        fn ask<T>(&self, request: impl FnOnce(SyncSender<T>) -> Request) -> Option<T> {
            let (reply, answer) = sync_channel(1);
            let withdrawn = Arc::new(Mutex::new(false));
            {
                // Locked before the request can be seen. An earlier notice may have the thread
                // reading the requests right now: it waits here until this one's notice is
                // known to have gone or not.
                let mut mark = withdrawn.lock().unwrap_or_else(PoisonError::into_inner);
                self.requests
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .send((request(reply), Arc::clone(&withdrawn)))
                    .ok()?;
                // SAFETY: posting a message to a thread of this process, by its id.
                if unsafe { PostThreadMessageW(self.thread_id, WM_REQUESTS, 0, 0) } == 0 {
                    // The caller is told it failed: the request must not be carried out later.
                    *mark = true;
                    return None;
                }
            }
            answer.recv().ok()
        }
    }

    impl Drop for Win32Hotkeys {
        fn drop(&mut self) {
            // The thread only ends on WM_END, and a full message queue refuses a post. It is
            // asked again for a short while, as the thread empties its queue; a thread that
            // could not be told is left behind instead of waited for, so that quitting never
            // hangs on it. Windows drops its hotkeys with the process.
            let mut told = false;
            for attempt in 0..END_ATTEMPTS {
                if attempt > 0 {
                    std::thread::sleep(END_RETRY_EVERY);
                }
                // SAFETY: as in `ask`. The thread unregisters its hotkeys as it ends.
                if unsafe { PostThreadMessageW(self.thread_id, WM_END, 0, 0) } != 0 {
                    told = true;
                    break;
                }
            }
            if let Some(thread) = self.thread.take()
                && told
            {
                let _ = thread.join();
            }
        }
    }

    /// The hotkeys the thread holds: Windows' number for each, its id and its chord.
    #[derive(Default)]
    struct Held {
        next: i32,
        by_number: HashMap<i32, (HotkeyId, Chord)>,
    }

    impl Held {
        fn register(&mut self, binding: HotkeyBinding) -> Result<(), HotkeyError> {
            let chord = Chord::parse(&binding.accelerator)?;
            if self.by_number.values().any(|(id, held)| *id == binding.id || *held == chord) {
                return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
            }
            let (modifiers, key) = windows_key(chord);
            self.next += 1;
            // SAFETY: a null window ties the hotkey to this thread, whose loop reads WM_HOTKEY.
            if unsafe { RegisterHotKey(std::ptr::null_mut(), self.next, modifiers, key) } == 0 {
                // SAFETY: read at once after the failed call, on the same thread.
                return Err(match unsafe { GetLastError() } {
                    ERROR_HOTKEY_ALREADY_REGISTERED => HotkeyError::AlreadyRegistered(binding.accelerator),
                    code => HotkeyError::BackendFailure(format!("RegisterHotKey failed (OS error {code})")),
                });
            }
            self.by_number.insert(self.next, (binding.id, chord));
            Ok(())
        }

        fn unregister(&mut self, id: &HotkeyId) -> Result<(), HotkeyError> {
            let number = self.by_number.iter().find(|(_, (held, _))| held == id).map(|(number, _)| *number);
            let Some(number) = number else {
                return Err(HotkeyError::BackendFailure(format!("no hotkey is registered for {}", id.0)));
            };
            self.by_number.remove(&number);
            // SAFETY: a number this thread registered.
            unsafe { UnregisterHotKey(std::ptr::null_mut(), number) };
            Ok(())
        }

        fn unregister_all(&mut self) {
            for number in std::mem::take(&mut self.by_number).into_keys() {
                // SAFETY: as in `unregister`.
                unsafe { UnregisterHotKey(std::ptr::null_mut(), number) };
            }
        }
    }

    fn run(requests: Receiver<(Request, Arc<Mutex<bool>>)>, handler: HotkeyHandler, ready: SyncSender<u32>) {
        let mut held = Held::default();
        // SAFETY: plain message calls on this thread. The first makes the thread's message
        // queue, so that a message posted right after `ready` is not lost.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            PeekMessageW(&mut message, std::ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
            let _ = ready.send(GetCurrentThreadId());
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                match message.message {
                    WM_HOTKEY => {
                        if let Some((id, _)) = held.by_number.get(&(message.wParam as i32)) {
                            handler(id);
                        }
                    }
                    WM_REQUESTS => {
                        for (request, withdrawn) in requests.try_iter() {
                            if *withdrawn.lock().unwrap_or_else(PoisonError::into_inner) {
                                continue;
                            }
                            match request {
                                Request::Register(binding, reply) => {
                                    let _ = reply.send(held.register(binding));
                                }
                                Request::Unregister(id, reply) => {
                                    let _ = reply.send(held.unregister(&id));
                                }
                                Request::UnregisterAll(reply) => {
                                    held.unregister_all();
                                    let _ = reply.send(());
                                }
                            }
                        }
                    }
                    WM_END => break,
                    _ => {}
                }
            }
        }
        held.unregister_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use astarot_platform::{HotkeyBinding, HotkeyError, HotkeyId};
    use serde_json::json;

    use super::*;

    /// A backend that records what it is asked and refuses one chord.
    #[derive(Default)]
    struct Recording {
        calls: Mutex<Vec<String>>,
    }

    impl HotkeyService for Recording {
        fn is_supported(&self) -> bool {
            true
        }
        fn register(&self, binding: HotkeyBinding) -> Result<(), HotkeyError> {
            self.calls.lock().unwrap().push(format!("register {} {}", binding.id.0, binding.accelerator));
            if binding.accelerator == "Ctrl+T" {
                return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
            }
            Ok(())
        }
        fn unregister(&self, id: &HotkeyId) -> Result<(), HotkeyError> {
            self.calls.lock().unwrap().push(format!("unregister {}", id.0));
            Ok(())
        }
        fn unregister_all(&self) {
            self.calls.lock().unwrap().push("unregister_all".to_owned());
        }
    }

    #[test]
    fn only_the_served_actions_with_a_saved_key_are_bound_after_the_old_keys_go() {
        let saved = json!({
            "open_quick_chat": ["Ctrl", "Q"],
            "toggle_vrct_visibility": ["Ctrl", "Shift", "V"],
            "toggle_translation": ["Ctrl", "T"],
            "toggle_tts": null,
        });
        let service = Recording::default();
        let failed =
            bind_saved_hotkeys(&service, &saved, &["toggle_vrct_visibility", "toggle_translation", "toggle_tts", "gone"]);
        assert_eq!(
            *service.calls.lock().unwrap(),
            ["unregister_all", "register toggle_vrct_visibility Ctrl+Shift+V", "register toggle_translation Ctrl+T"],
            "Quick Chat's key is saved but nothing serves it here, so it is left to other programs"
        );
        assert_eq!(failed, [("toggle_translation".to_owned(), HotkeyError::AlreadyRegistered("Ctrl+T".into()))]);
    }

    #[test]
    fn keys_saved_in_older_forms_are_bound_as_the_chord_they_meant() {
        let saved = json!({
            "toggle_vrct_visibility": ["Ctrl", " "],
            "toggle_translation": ["Shift", "Ctrl", "+"],
            "toggle_tts": ["Ctrl", "Shift"],
        });
        let service = Recording::default();
        let failed = bind_saved_hotkeys(&service, &saved, &["toggle_vrct_visibility", "toggle_translation", "toggle_tts"]);
        assert_eq!(
            *service.calls.lock().unwrap(),
            ["unregister_all", "register toggle_vrct_visibility Ctrl+Space", "register toggle_translation Ctrl+Shift+="]
        );
        // Modifiers alone are no chord: told as such, and never handed to the system.
        assert!(matches!(failed.as_slice(), [(action, HotkeyError::InvalidAccelerator(_))] if action == "toggle_tts"));
    }

    #[test]
    fn keys_with_a_part_that_is_not_a_name_are_refused_and_the_others_still_bound() {
        let saved = json!({ "toggle_translation": ["Ctrl", "T", 7], "toggle_tts": ["Ctrl", "Y"] });
        let service = Recording::default();
        let failed = bind_saved_hotkeys(&service, &saved, &["toggle_translation", "toggle_tts"]);
        assert_eq!(*service.calls.lock().unwrap(), ["unregister_all", "register toggle_tts Ctrl+Y"]);
        assert_eq!(failed, [("toggle_translation".to_owned(), HotkeyError::InvalidAccelerator("not key names".into()))]);
    }

    #[test]
    fn settings_that_are_not_a_table_of_keys_bind_nothing() {
        let service = Recording::default();
        assert!(bind_saved_hotkeys(&service, &json!(null), &["toggle_tts"]).is_empty());
        assert!(bind_saved_hotkeys(&service, &json!({"toggle_tts": "Ctrl+T"}), &["toggle_tts"]).is_empty());
        assert_eq!(*service.calls.lock().unwrap(), ["unregister_all", "unregister_all"]);
    }

    #[cfg(windows)]
    #[test]
    fn chords_become_the_keys_windows_registers() {
        use astarot_platform::Chord;
        use win32::windows_key;
        const NOREPEAT: u32 = 0x4000;
        assert_eq!(windows_key(Chord::parse("Ctrl+Q").unwrap()), (NOREPEAT | 0x2, 0x51));
        assert_eq!(windows_key(Chord::parse("Ctrl+Shift+Alt+Super+1").unwrap()), (NOREPEAT | 0xF, 0x31));
        assert_eq!(windows_key(Chord::parse("Alt+F1").unwrap()), (NOREPEAT | 0x1, 0x70));
        assert_eq!(windows_key(Chord::parse("Alt+F24").unwrap()), (NOREPEAT | 0x1, 0x87));
        assert_eq!(windows_key(Chord::parse("Ctrl+Shift+?").unwrap()), (NOREPEAT | 0x6, 0xBF));
        assert_eq!(windows_key(Chord::parse("Ctrl+'").unwrap()), (NOREPEAT | 0x2, 0xDE));
        assert_eq!(windows_key(Chord::parse("Ctrl+ArrowDown").unwrap()), (NOREPEAT | 0x2, 0x28));
        assert_eq!(windows_key(Chord::parse("Ctrl+Space").unwrap()), (NOREPEAT | 0x2, 0x20));
        assert_eq!(windows_key(Chord::parse("Alt+Pause").unwrap()), (NOREPEAT | 0x1, 0x13));
    }
}
