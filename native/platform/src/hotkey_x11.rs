//! Global hotkeys on X11: key grabs on the root window.
//!
//! A grab makes the X server send this client the key press whatever window has the keyboard,
//! which is how a hotkey reaches the app while a game is in front. The chord is grabbed once for
//! each state of Caps Lock and Num Lock, so that a lock that happens to be on does not stop it.
//!
//! Only for an X11 session. On a Wayland session the X server is XWayland, whose grabs are heard
//! only while an X11 window has the keyboard: there this backend says it is not supported, and
//! the desktop's shortcut portal is the way.
//!
//! What a chord is on X11 ([`keysym`], [`modifier_mask`], [`keycodes_for`]) is plain arithmetic
//! and is built and tested on every system; the connection is Linux only.

use crate::hotkey::{Chord, ChordKey};

/// The modifier bits of the core protocol.
pub const SHIFT: u16 = 1;
/// Caps Lock.
pub const LOCK: u16 = 1 << 1;
pub const CONTROL: u16 = 1 << 2;
/// Alt.
pub const MOD1: u16 = 1 << 3;
/// Num Lock, on the usual layout of the modifier map.
pub const MOD2: u16 = 1 << 4;
/// Super, the Windows key.
pub const MOD4: u16 = 1 << 6;
/// The bits that are part of a chord. The locks and the pointer buttons are not.
pub const CHORD_BITS: u16 = SHIFT | CONTROL | MOD1 | MOD4;
/// The lock states a chord is grabbed under.
pub const LOCK_STATES: [u16; 4] = [0, LOCK, MOD2, LOCK | MOD2];

/// The keysym a chord's key has on a US layout: the symbol the key gives without Shift.
pub fn keysym(key: ChordKey) -> u32 {
    match key {
        // Latin letters are their lower-case ASCII code; digits and symbols are their own.
        ChordKey::Char(character) => character.to_ascii_lowercase() as u32,
        ChordKey::Function(number) => 0xFFBE + u32::from(number) - 1,
        ChordKey::Space => 0x20,
        ChordKey::Backspace => 0xFF08,
        ChordKey::Tab => 0xFF09,
        ChordKey::Enter => 0xFF0D,
        ChordKey::Pause => 0xFF13,
        ChordKey::Escape => 0xFF1B,
        ChordKey::Home => 0xFF50,
        ChordKey::ArrowLeft => 0xFF51,
        ChordKey::ArrowUp => 0xFF52,
        ChordKey::ArrowRight => 0xFF53,
        ChordKey::ArrowDown => 0xFF54,
        ChordKey::PageUp => 0xFF55,
        ChordKey::PageDown => 0xFF56,
        ChordKey::End => 0xFF57,
        ChordKey::Insert => 0xFF63,
        ChordKey::Delete => 0xFFFF,
    }
}

/// The modifier bits of a chord.
pub fn modifier_mask(chord: Chord) -> u16 {
    let mut mask = 0;
    if chord.shift {
        mask |= SHIFT;
    }
    if chord.ctrl {
        mask |= CONTROL;
    }
    if chord.alt {
        mask |= MOD1;
    }
    if chord.logo {
        mask |= MOD4;
    }
    mask
}

/// The keycodes of the key that gives `wanted`, in a keyboard mapping as the X server reports
/// it: `per_keycode` keysyms for each keycode from `first_keycode` on. The keys that give it
/// without a modifier come first: a chord names the key itself, not what a level of it types.
/// Where no key gives it so, the keys that give it on another level are taken: on a French
/// layout the digits are typed with Shift, and the settings still record that key as `1`.
pub fn keycodes_for(wanted: u32, first_keycode: u8, per_keycode: u8, keysyms: &[u32]) -> Vec<u8> {
    if per_keycode == 0 {
        return Vec::new();
    }
    let keys = |gives: &dyn Fn(&[u32]) -> bool| -> Vec<u8> {
        keysyms
            .chunks(usize::from(per_keycode))
            .enumerate()
            .filter(|(_, levels)| gives(levels))
            .filter_map(|(index, _)| u8::try_from(usize::from(first_keycode) + index).ok())
            .collect()
    };
    let first_level = keys(&|levels| levels.first() == Some(&wanted));
    if !first_level.is_empty() {
        return first_level;
    }
    keys(&|levels| levels.contains(&wanted))
}

/// How global hotkeys can be had in a Linux session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeySession {
    /// Key grabs on the root window (`X11Hotkeys`).
    X11,
    /// The desktop's shortcut portal (XDG GlobalShortcuts): the desktop binds the keys and
    /// reports the presses.
    WaylandPortal,
    /// No display: nothing to bind keys with.
    Headless,
}

/// The kind of session, from `XDG_SESSION_TYPE` and whether `WAYLAND_DISPLAY` and `DISPLAY`
/// are set.
pub fn hotkey_session(session_type: Option<&str>, wayland_display: bool, display: bool) -> HotkeySession {
    if is_x11_session(session_type, wayland_display, display) {
        HotkeySession::X11
    } else if wayland_display || session_type == Some("wayland") {
        HotkeySession::WaylandPortal
    } else {
        HotkeySession::Headless
    }
}

/// The kind of this process's session.
pub fn this_hotkey_session() -> HotkeySession {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    hotkey_session(std::env::var("XDG_SESSION_TYPE").ok().as_deref(), set("WAYLAND_DISPLAY"), set("DISPLAY"))
}

/// Whether this session is an X11 one, where key grabs reach every window. `session_type` is
/// `XDG_SESSION_TYPE`; `wayland_display` and `display` say whether those variables are set.
pub fn is_x11_session(session_type: Option<&str>, wayland_display: bool, display: bool) -> bool {
    display && !wayland_display && session_type != Some("wayland")
}

#[cfg(target_os = "linux")]
pub use backend::X11Hotkeys;

#[cfg(target_os = "linux")]
mod backend {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use x11rb::connection::Connection;
    use x11rb::errors::ReplyError;
    use x11rb::protocol::xproto::{ConnectionExt, GrabMode, Mapping, ModMask, Window};
    use x11rb::protocol::{ErrorKind, Event};
    use x11rb::rust_connection::RustConnection;

    use super::{CHORD_BITS, LOCK_STATES, is_x11_session, keycodes_for, keysym, modifier_mask};
    use crate::hotkey::{
        Chord, HotkeyBinding, HotkeyError, HotkeyHandler, HotkeyId, HotkeyRequest as Request, HotkeyThread,
    };

    /// How long the backend's thread sleeps between two looks at the X connection and at the
    /// requests that wait.
    const TICK: Duration = Duration::from_millis(25);

    /// The X11 hotkeys. One thread holds the connection: it grabs and ungrabs, and reads the key
    /// presses the server sends.
    pub struct X11Hotkeys {
        requests: Mutex<Sender<Request>>,
        ending: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl X11Hotkeys {
        /// Connects to the X server of an X11 session and starts the backend's thread. `None`
        /// on a Wayland session, without a display, or when the server cannot be reached.
        pub fn start(handler: HotkeyHandler) -> Option<Self> {
            let session = std::env::var("XDG_SESSION_TYPE").ok();
            let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
            let display = std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty());
            if !is_x11_session(session.as_deref(), wayland, display) {
                return None;
            }
            let (connection, screen) = x11rb::connect(None).ok()?;
            let root = connection.setup().roots.get(screen)?.root;
            let (requests, waiting) = channel();
            let ending = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&ending);
            let thread = std::thread::Builder::new()
                .name("astarot-hotkeys-x11".to_owned())
                .spawn(move || run(connection, root, waiting, handler, stop))
                .ok()?;
            Some(Self { requests: Mutex::new(requests), ending, thread: Some(thread) })
        }
    }

    impl HotkeyThread for X11Hotkeys {
        /// The thread looks at the requests that wait every [`TICK`].
        fn ask<T>(&self, request: impl FnOnce(SyncSender<T>) -> Request) -> Option<T> {
            let (reply, answer) = sync_channel(1);
            self.requests.lock().unwrap_or_else(PoisonError::into_inner).send(request(reply)).ok()?;
            answer.recv().ok()
        }
    }

    impl Drop for X11Hotkeys {
        fn drop(&mut self) {
            self.ending.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// One hotkey the thread holds: its chord, and the keycodes grabbed for it.
    struct Held {
        id: HotkeyId,
        chord: Chord,
        keycodes: Vec<u8>,
    }

    struct Grabs {
        connection: RustConnection,
        root: Window,
        held: Vec<Held>,
    }

    impl Grabs {
        /// The keyboard as it is mapped now: its first keycode, the keysyms each keycode has,
        /// and the keysyms themselves.
        fn mapping(&self) -> Result<(u8, u8, Vec<u32>), HotkeyError> {
            let failed = || HotkeyError::BackendFailure("the keyboard mapping could not be read".to_owned());
            let setup = self.connection.setup();
            let (first, last) = (setup.min_keycode, setup.max_keycode);
            let count = last.checked_sub(first).and_then(|span| span.checked_add(1)).ok_or_else(failed)?;
            let mapping = self
                .connection
                .get_keyboard_mapping(first, count)
                .map_err(|_| failed())?
                .reply()
                .map_err(|_| failed())?;
            Ok((first, mapping.keysyms_per_keycode, mapping.keysyms))
        }

        /// The keycodes of the key `chord` names, on the keyboard as it is mapped now.
        fn keycodes(&self, chord: Chord) -> Result<Vec<u8>, HotkeyError> {
            let (first, per_keycode, keysyms) = self.mapping()?;
            Ok(keycodes_for(keysym(chord.key), first, per_keycode, &keysyms))
        }

        fn ungrab(&self, held: &Held) {
            let mask = modifier_mask(held.chord);
            for keycode in &held.keycodes {
                for locks in LOCK_STATES {
                    let _ = self.connection.ungrab_key(*keycode, self.root, ModMask::from(mask | locks));
                }
            }
            let _ = self.connection.flush();
        }

        fn register(&mut self, binding: HotkeyBinding) -> Result<(), HotkeyError> {
            let chord = Chord::parse(&binding.accelerator)?;
            if self.held.iter().any(|held| held.id == binding.id || held.chord == chord) {
                return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
            }
            let keycodes = self.keycodes(chord)?;
            if keycodes.is_empty() {
                // No key of this keyboard gives it: there is nothing to grab.
                return Err(HotkeyError::InvalidAccelerator(binding.accelerator));
            }
            if self.taken(None, chord, &keycodes) {
                // Another chord of this app is on the same key with the same modifiers on this
                // keyboard. Refused before any grab, so giving it up cannot undo the other's.
                return Err(HotkeyError::AlreadyRegistered(binding.accelerator));
            }
            let held = Held { id: binding.id, chord, keycodes };
            self.grab(&held, &binding.accelerator)?;
            self.held.push(held);
            Ok(())
        }

        /// Grabs every keycode of `held` under every lock state. On a refusal, whatever part
        /// was grabbed is given back.
        fn grab(&self, held: &Held, accelerator: &str) -> Result<(), HotkeyError> {
            let mask = modifier_mask(held.chord);
            for keycode in &held.keycodes {
                for locks in LOCK_STATES {
                    let grabbed = self
                        .connection
                        .grab_key(false, self.root, ModMask::from(mask | locks), *keycode, GrabMode::ASYNC, GrabMode::ASYNC)
                        .map_err(|_| HotkeyError::BackendFailure("the X server could not be asked".to_owned()))
                        .and_then(|cookie| {
                            cookie.check().map_err(|error| match error {
                                // Another client holds this key with these modifiers.
                                ReplyError::X11Error(error) if error.error_kind == ErrorKind::Access => {
                                    HotkeyError::AlreadyRegistered(accelerator.to_owned())
                                }
                                _ => HotkeyError::BackendFailure("the X server refused the grab".to_owned()),
                            })
                        });
                    if let Err(error) = grabbed {
                        // Give back whatever part of the chord was grabbed before the refusal.
                        self.ungrab(held);
                        return Err(error);
                    }
                }
            }
            Ok(())
        }

        /// The keyboard's mapping changed: a grab names a keycode, not a key, so each chord is
        /// looked up again and grabbed where its key is now. A chord whose keycodes did not
        /// change keeps its grabs; one that can no longer be grabbed holds no keycode until the
        /// next change.
        fn remap(&mut self) {
            // Where each chord's key is now, all from one reading of the mapping: read chord by
            // chord, a mapping that changes in between would leave two chords on one keycode.
            // When the mapping cannot be read, every chord stays as it is.
            let Ok((first, per_keycode, keysyms)) = self.mapping() else { return };
            let moved: Vec<(usize, Vec<u8>)> = (0..self.held.len())
                .filter_map(|index| {
                    let keycodes = keycodes_for(keysym(self.held[index].chord.key), first, per_keycode, &keysyms);
                    (keycodes != self.held[index].keycodes).then_some((index, keycodes))
                })
                .collect();
            // Every old grab of a moved chord goes first: two keys that swapped places would
            // otherwise have one take back the keycode the other had just grabbed.
            for (index, _) in &moved {
                self.ungrab(&self.held[*index]);
                self.held[*index].keycodes.clear();
            }
            // A chord that would now share a key and its modifiers with one that holds them
            // stays without a key: the X server would let this client grab the pair twice, and
            // a press would go to one chord only. A chord whose key did not move keeps it; among
            // the moved ones, the one held first takes the key.
            for (index, keycodes) in moved {
                if self.taken(Some(index), self.held[index].chord, &keycodes) {
                    continue;
                }
                self.held[index].keycodes = keycodes;
                let accelerator = self.held[index].chord.accelerator();
                if self.grab(&self.held[index], &accelerator).is_err() {
                    self.held[index].keycodes.clear();
                }
            }
        }

        /// Whether a held chord other than `except` has one of `keycodes` with the modifiers of
        /// `chord`.
        fn taken(&self, except: Option<usize>, chord: Chord, keycodes: &[u8]) -> bool {
            let mask = modifier_mask(chord);
            self.held.iter().enumerate().any(|(index, held)| {
                Some(index) != except
                    && modifier_mask(held.chord) == mask
                    && held.keycodes.iter().any(|keycode| keycodes.contains(keycode))
            })
        }

        fn unregister(&mut self, id: &HotkeyId) -> Result<(), HotkeyError> {
            let Some(index) = self.held.iter().position(|held| held.id == *id) else {
                return Err(HotkeyError::BackendFailure(format!("no hotkey is registered for {}", id.0)));
            };
            let held = self.held.swap_remove(index);
            self.ungrab(&held);
            Ok(())
        }

        fn unregister_all(&mut self) {
            for held in std::mem::take(&mut self.held) {
                self.ungrab(&held);
            }
        }

        /// The hotkey a key press belongs to: its keycode, and its modifiers without the locks.
        fn pressed(&self, keycode: u8, state: u16) -> Option<&HotkeyId> {
            let chord_state = state & CHORD_BITS;
            self.held
                .iter()
                .find(|held| held.keycodes.contains(&keycode) && modifier_mask(held.chord) == chord_state)
                .map(|held| &held.id)
        }
    }

    fn run(connection: RustConnection, root: Window, requests: Receiver<Request>, handler: HotkeyHandler, ending: Arc<AtomicBool>) {
        let mut grabs = Grabs { connection, root, held: Vec::new() };
        // When each key was last let go. A key held down repeats as a release and a press with
        // the same time: such a press is the same press still, and one press is one action.
        let mut released_at: HashMap<u8, u32> = HashMap::new();
        while !ending.load(Ordering::SeqCst) {
            for request in requests.try_iter() {
                match request {
                    Request::Register(binding, reply) => {
                        let _ = reply.send(grabs.register(binding));
                    }
                    Request::Unregister(id, reply) => {
                        let _ = reply.send(grabs.unregister(&id));
                    }
                    Request::UnregisterAll(reply) => {
                        grabs.unregister_all();
                        let _ = reply.send(());
                    }
                }
            }
            loop {
                match grabs.connection.poll_for_event() {
                    Ok(Some(Event::KeyPress(event))) => {
                        let repeat = released_at.remove(&event.detail) == Some(event.time);
                        if !repeat && let Some(id) = grabs.pressed(event.detail, u16::from(event.state)) {
                            handler(id);
                        }
                    }
                    Ok(Some(Event::KeyRelease(event))) => {
                        released_at.insert(event.detail, event.time);
                    }
                    // Only a change of the keys: the modifier map and the pointer's buttons do not
                    // move a key to another keycode.
                    Ok(Some(Event::MappingNotify(event))) if event.request == Mapping::KEYBOARD => {
                        grabs.remap();
                        released_at.clear();
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    // The connection is gone: nothing more can be heard.
                    Err(_) => return,
                }
            }
            std::thread::sleep(TICK);
        }
        grabs.unregister_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(accelerator: &str) -> Chord {
        Chord::parse(accelerator).unwrap()
    }

    #[test]
    fn chords_become_the_keysym_and_modifier_bits_x11_grabs() {
        assert_eq!((keysym(chord("Ctrl+Q").key), modifier_mask(chord("Ctrl+Q"))), (0x71, CONTROL));
        let all = chord("Ctrl+Shift+Alt+Super+1");
        assert_eq!((keysym(all.key), modifier_mask(all)), (0x31, SHIFT | CONTROL | MOD1 | MOD4));
        assert_eq!(keysym(chord("Alt+F1").key), 0xFFBE);
        assert_eq!(keysym(chord("Alt+F12").key), 0xFFC9);
        assert_eq!(keysym(chord("Alt+F24").key), 0xFFD5);
        // With Shift, the key is still named by what it gives without Shift.
        assert_eq!(keysym(chord("Ctrl+Shift+?").key), 0x2F);
        for (name, wanted) in [
            ("Space", 0x20),
            ("Enter", 0xFF0D),
            ("Tab", 0xFF09),
            ("Escape", 0xFF1B),
            ("Backspace", 0xFF08),
            ("Delete", 0xFFFF),
            ("Insert", 0xFF63),
            ("Home", 0xFF50),
            ("End", 0xFF57),
            ("PageUp", 0xFF55),
            ("PageDown", 0xFF56),
            ("ArrowLeft", 0xFF51),
            ("ArrowUp", 0xFF52),
            ("ArrowRight", 0xFF53),
            ("ArrowDown", 0xFF54),
        ] {
            assert_eq!(keysym(chord(&format!("Ctrl+{name}")).key), wanted, "{name}");
        }
    }

    #[test]
    fn a_chord_is_grabbed_under_every_lock_state_and_matched_without_them() {
        assert_eq!(LOCK_STATES, [0, LOCK, MOD2, LOCK | MOD2]);
        // Caps Lock, Num Lock and a pointer button held are not part of the chord.
        let pressed_state = CONTROL | LOCK | MOD2 | (1 << 8);
        assert_eq!(pressed_state & CHORD_BITS, modifier_mask(chord("Ctrl+Q")));
        assert_ne!((CONTROL | SHIFT) & CHORD_BITS, modifier_mask(chord("Ctrl+Q")), "Shift held too is another chord");
    }

    #[test]
    fn the_keycodes_of_a_key_are_those_whose_first_keysym_it_is() {
        // Three keysyms for each of four keycodes, from keycode 8 on.
        let mapping = [
            0x71, 0x51, 0, // 8: q Q
            0x31, 0x21, 0, // 9: 1 !
            0x21, 0x31, 0, // 10: a key that gives ! first
            0x71, 0x51, 0, // 11: a second q
        ];
        assert_eq!(keycodes_for(0x71, 8, 3, &mapping), [8, 11]);
        assert_eq!(keycodes_for(0x31, 8, 3, &mapping), [9], "not the key that gives 1 only with Shift");
        assert!(keycodes_for(0xFFBE, 8, 3, &mapping).is_empty());
        // A layout that types the digits with Shift (French): the key is still the key of 1.
        let french = [
            0x26, 0x31, 0, // 10: & 1
            0xE9, 0x32, 0, // 11: é 2
        ];
        assert_eq!(keycodes_for(0x31, 10, 3, &french), [10]);
        assert!(keycodes_for(0x71, 8, 0, &mapping).is_empty(), "a mapping without keysyms names no key");
        // A keycode past 255 does not exist.
        assert!(keycodes_for(0x71, 255, 3, &mapping[..6]).len() <= 1);
    }

    #[test]
    fn a_wayland_session_is_told_apart_as_the_portals_and_no_display_as_none() {
        assert_eq!(hotkey_session(Some("x11"), false, true), HotkeySession::X11);
        assert_eq!(hotkey_session(Some("wayland"), true, true), HotkeySession::WaylandPortal, "XWayland is there too");
        assert_eq!(hotkey_session(Some("wayland"), true, false), HotkeySession::WaylandPortal);
        assert_eq!(hotkey_session(None, true, false), HotkeySession::WaylandPortal);
        assert_eq!(hotkey_session(Some("tty"), false, false), HotkeySession::Headless);
        assert_eq!(hotkey_session(None, false, false), HotkeySession::Headless);
    }

    #[test]
    fn only_an_x11_session_takes_key_grabs() {
        assert!(is_x11_session(Some("x11"), false, true));
        assert!(is_x11_session(None, false, true), "a display and nothing saying Wayland");
        assert!(!is_x11_session(Some("wayland"), true, true), "XWayland: grabs reach X11 windows only");
        assert!(!is_x11_session(Some("x11"), true, true));
        assert!(!is_x11_session(Some("wayland"), false, true));
        assert!(!is_x11_session(Some("x11"), false, false), "no display to connect to");
    }
}
