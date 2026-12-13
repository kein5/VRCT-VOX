//! The tray icon on Linux: a StatusNotifierItem on the session bus, with its menu.
//!
//! The desktops that show tray icons today (KDE Plasma, GNOME with the AppIndicator extension,
//! Xfce, and the others through a StatusNotifierWatcher) take the icon from D-Bus: the app
//! serves an object of `org.kde.StatusNotifierItem` and tells the watcher its name. The menu is
//! a second object, `com.canonical.dbusmenu`, which the desktop draws itself. No GTK and no
//! libappindicator are loaded.
//!
//! The icon is named, not sent: `astarot`, the icon the packages install for the desktop entry.
//!
//! Whether an icon shows is asked, not assumed
//! ([`TrayService::is_available`](crate::TrayService::is_available)): a watcher must be on the bus, it must have taken the item, and a host must be drawing icons. Without all
//! three the app has no tray, and closing its window ends it.
//!
//! What the menu and the item answer ([`menu_properties`], [`action_for_menu_id`]) is plain data
//! and is built and tested on every system; the bus is Linux only.

use std::collections::HashMap;

use crate::tray::{TrayAction, TrayMenuEntry};

/// The name of the app's icon in the icon theme: the desktop entry's `Icon`.
pub const ICON_NAME: &str = "astarot";
/// Where the item and its menu are served.
pub const ITEM_PATH: &str = "/StatusNotifierItem";
pub const MENU_PATH: &str = "/MenuBar";

/// A property of a menu line, as dbusmenu names and types them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuProperty {
    Text(String),
    Flag(bool),
    Number(i32),
}

/// The dbusmenu properties of one line of the tray menu.
pub fn menu_properties(entry: &TrayMenuEntry) -> HashMap<&'static str, MenuProperty> {
    let mut properties = HashMap::new();
    match entry {
        TrayMenuEntry::Separator => {
            properties.insert("type", MenuProperty::Text("separator".to_owned()));
        }
        TrayMenuEntry::Item { label, enabled, checked, action } => {
            properties.insert("label", MenuProperty::Text(label.clone()));
            properties.insert("enabled", MenuProperty::Flag(*enabled));
            // Only the mute line is a check box: the others never carry a mark.
            if *action == TrayAction::ToggleMute {
                properties.insert("toggle-type", MenuProperty::Text("checkmark".to_owned()));
                properties.insert("toggle-state", MenuProperty::Number(i32::from(*checked)));
            }
        }
    }
    properties
}

/// The dbusmenu id of an action's line. An id belongs to its action for good, whatever lines
/// the menu holds: a desktop that still shows an older menu then picks the line the user saw,
/// never the one that took its place. 0 is the menu itself.
pub fn menu_id(action: TrayAction) -> i32 {
    match action {
        // A desktop may keep the previous conversation's menu open.
        TrayAction::StopTalk(generation) => generation.menu_id(),
        TrayAction::StopSpeech => 1,
        TrayAction::ToggleMute => 2,
        TrayAction::OpenMainWindow => 3,
        TrayAction::OpenSettings => 4,
        TrayAction::Quit => 5,
        TrayAction::OpenControlPanel => 6,
        TrayAction::ToggleMicInput => 7,
    }
}

/// The ids of the separators start here, numbered in the order they come.
pub const FIRST_SEPARATOR_ID: i32 = 100;

/// The dbusmenu id of every line of `menu`, top to bottom.
pub fn menu_ids(menu: &[TrayMenuEntry]) -> Vec<i32> {
    let mut separators = 0;
    menu.iter()
        .map(|entry| match entry {
            TrayMenuEntry::Item { action, .. } => menu_id(*action),
            TrayMenuEntry::Separator => {
                separators += 1;
                FIRST_SEPARATOR_ID + separators - 1
            }
        })
        .collect()
}

/// The action the id `id` picks in `menu` as it is now: the action the id belongs to, when
/// the menu holds its line and the line is not greyed out. Anything else picks nothing.
pub fn action_for_menu_id(menu: &[TrayMenuEntry], id: i32) -> Option<TrayAction> {
    menu.iter().find_map(|entry| match entry {
        TrayMenuEntry::Item { action, enabled: true, .. } if menu_id(*action) == id => Some(*action),
        _ => None,
    })
}

#[cfg(target_os = "linux")]
pub use bus::SniTray;

#[cfg(target_os = "linux")]
mod bus {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use zbus::{OwnedVariant as OwnedValue, Structure, Variant as Value};

    use super::{ICON_NAME, ITEM_PATH, MENU_PATH, MenuProperty, action_for_menu_id, menu_ids, menu_properties};
    use crate::tray::{TrayAction, TrayHandler, TrayLabels, TrayMenuEntry, TrayService, TrayState, TrayVoice, tray_menu};

    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    const WATCHER_PATH: &str = "/StatusNotifierWatcher";
    /// How often the tray's thread looks whether the watcher is still the one it registered with.
    const LOOK_EVERY: Duration = Duration::from_secs(3);
    /// How finely the thread sleeps, so that dropping the tray does not wait a whole look.
    const TICK: Duration = Duration::from_millis(100);
    /// How long a call to the bus may wait for its answer.
    const CALL_WAITS: Duration = Duration::from_secs(5);

    struct State {
        labels: TrayLabels,
        voice: Option<TrayVoice>,
        tooltip: String,
        visible: bool,
        /// Counts the changes of the menu: a host asks again when it has an older number.
        revision: u32,
        /// The revision the host last fetched.
        fetched: u32,
        /// What changed and the host has not been told yet: the tray's thread sends the signals.
        status_changed: bool,
        title_changed: bool,
        layout_changed: bool,
    }

    struct Shared {
        state: Mutex<State>,
        /// Whether a watcher has the item and a host draws icons.
        shown: AtomicBool,
        handler: TrayHandler,
    }

    impl Shared {
        fn state(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn menu(&self) -> Vec<TrayMenuEntry> {
            let state = self.state();
            tray_menu(&state.labels, state.voice)
        }

        /// The menu and its revision, taken together, and noted as fetched: a change of the
        /// menu cannot come between the two.
        fn fetch_menu(&self) -> (Vec<TrayMenuEntry>, u32) {
            let mut state = self.state();
            state.fetched = state.revision;
            (tray_menu(&state.labels, state.voice), state.revision)
        }
    }

    /// The tray icon on Linux.
    pub struct SniTray {
        shared: Arc<Shared>,
        ending: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl SniTray {
        /// Starts the tray's thread, which serves the item on the session bus and registers it
        /// with the watcher, now and whenever a watcher comes (again). `None` when the thread
        /// could not be started. Whether an icon shows is told by `is_available`, a moment
        /// later at the earliest.
        pub fn install(tooltip: &str, labels: TrayLabels, handler: TrayHandler) -> Option<Self> {
            let shared = Arc::new(Shared {
                state: Mutex::new(State {
                    labels,
                    voice: None,
                    tooltip: tooltip.to_owned(),
                    visible: true,
                    revision: 1,
                    fetched: 0,
                    status_changed: false,
                    title_changed: false,
                    layout_changed: false,
                }),
                shown: AtomicBool::new(false),
                handler,
            });
            let ending = Arc::new(AtomicBool::new(false));
            let (for_thread, stop) = (Arc::clone(&shared), Arc::clone(&ending));
            let thread = std::thread::Builder::new()
                .name("astarot-tray".to_owned())
                .spawn(move || run(for_thread, stop))
                .ok()?;
            Some(Self { shared, ending, thread: Some(thread) })
        }
    }

    impl TrayService for SniTray {
        fn is_available(&self) -> bool {
            self.shared.shown.load(Ordering::SeqCst) && self.shared.state().visible
        }

        fn set_state(&self, _state: TrayState) {}

        fn set_tooltip(&self, tooltip: &str) {
            let mut state = self.shared.state();
            if state.tooltip != tooltip {
                state.tooltip = tooltip.to_owned();
                state.title_changed = true;
            }
        }

        fn set_visible(&self, visible: bool) {
            // A passive item is one the host hides.
            let mut state = self.shared.state();
            if state.visible != visible {
                state.visible = visible;
                state.status_changed = true;
            }
        }

        fn set_labels(&self, labels: TrayLabels) {
            let mut state = self.shared.state();
            if state.labels != labels {
                state.labels = labels;
                state.revision = state.revision.wrapping_add(1);
                state.layout_changed = true;
            }
        }

        fn set_voice(&self, voice: Option<TrayVoice>) {
            let mut state = self.shared.state();
            if state.voice != voice {
                state.voice = voice;
                state.revision = state.revision.wrapping_add(1);
                state.layout_changed = true;
            }
        }
    }

    impl Drop for SniTray {
        fn drop(&mut self) {
            self.ending.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// `org.kde.StatusNotifierItem`.
    struct Item {
        shared: Arc<Shared>,
    }

    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl Item {
        #[zbus(property)]
        fn category(&self) -> &str {
            "ApplicationStatus"
        }

        #[zbus(property)]
        fn id(&self) -> &str {
            ICON_NAME
        }

        #[zbus(property)]
        fn title(&self) -> String {
            self.shared.state().tooltip.clone()
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            if self.shared.state().visible { "Active" } else { "Passive" }
        }

        #[zbus(property)]
        fn window_id(&self) -> u32 {
            0
        }

        #[zbus(property)]
        fn icon_name(&self) -> &str {
            ICON_NAME
        }

        /// No picture is sent: the icon is the theme's.
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            Vec::new()
        }

        /// Icon name, icon pictures, title, text.
        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
            (String::new(), Vec::new(), self.shared.state().tooltip.clone(), String::new())
        }

        /// A press of the icon shows the main window; the menu is on the other button.
        #[zbus(property)]
        fn item_is_menu(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn menu(&self) -> zbus::OwnedObjectPath {
            zbus::ObjectPath::from_static_str_unchecked(MENU_PATH).into()
        }

        fn activate(&self, _x: i32, _y: i32) {
            (self.shared.handler)(TrayAction::OpenMainWindow);
        }

        fn secondary_activate(&self, _x: i32, _y: i32) {}

        /// The host draws the menu from the dbusmenu object.
        fn context_menu(&self, _x: i32, _y: i32) {}

        fn scroll(&self, _delta: i32, _orientation: &str) {}
    }

    /// `com.canonical.dbusmenu`.
    struct Menu {
        shared: Arc<Shared>,
    }

    fn owned(value: Value<'_>) -> OwnedValue {
        // The values here are text, numbers and lists of them: none holds a file descriptor,
        // the one thing that cannot be owned.
        value.try_into_owned().unwrap_or_else(|_| OwnedValue::from(0i32))
    }

    fn properties_of(entry: &TrayMenuEntry) -> HashMap<String, OwnedValue> {
        menu_properties(entry)
            .into_iter()
            .map(|(name, property)| {
                let value = match property {
                    MenuProperty::Text(text) => owned(Value::from(text)),
                    MenuProperty::Flag(flag) => OwnedValue::from(flag),
                    MenuProperty::Number(number) => OwnedValue::from(number),
                };
                (name.to_owned(), value)
            })
            .collect()
    }

    type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl Menu {
        #[zbus(property)]
        fn version(&self) -> u32 {
            3
        }

        #[zbus(property)]
        fn text_direction(&self) -> &str {
            "ltr"
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            "normal"
        }

        #[zbus(property)]
        fn icon_theme_path(&self) -> Vec<String> {
            Vec::new()
        }

        /// The menu below `parent_id`: the whole menu for 0, and a line without children else.
        fn get_layout(&self, parent_id: i32, _recursion_depth: i32, _property_names: Vec<String>) -> (u32, Layout) {
            let (menu, revision) = self.shared.fetch_menu();
            let ids = menu_ids(&menu);
            if parent_id != 0 {
                let properties = ids
                    .iter()
                    .position(|id| *id == parent_id)
                    .and_then(|index| menu.get(index))
                    .map(properties_of)
                    .unwrap_or_default();
                return (revision, (parent_id, properties, Vec::new()));
            }
            let children = menu
                .iter()
                .zip(&ids)
                .map(|(entry, id)| {
                    let line: Layout = (*id, properties_of(entry), Vec::new());
                    owned(Value::from(Structure::from(line)))
                })
                .collect();
            let mut root = HashMap::new();
            root.insert("children-display".to_owned(), owned(Value::from("submenu")));
            (revision, (0, root, children))
        }

        fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, HashMap<String, OwnedValue>)> {
            let menu = self.shared.menu();
            menu.iter()
                .zip(menu_ids(&menu))
                .map(|(entry, id)| (id, properties_of(entry)))
                .filter(|(id, _)| ids.is_empty() || ids.contains(id))
                .collect()
        }

        fn get_property(&self, id: i32, name: &str) -> OwnedValue {
            let menu = self.shared.menu();
            menu_ids(&menu)
                .iter()
                .position(|line| *line == id)
                .and_then(|index| menu.get(index))
                .and_then(|entry| properties_of(entry).remove(name))
                .unwrap_or_else(|| OwnedValue::from(0i32))
        }

        /// A line was picked (`clicked`). Other events (hovered, opened, closed) ask for nothing.
        fn event(&self, id: i32, event_id: &str, _data: Value<'_>, _timestamp: u32) {
            if event_id != "clicked" {
                return;
            }
            if let Some(action) = action_for_menu_id(&self.shared.menu(), id) {
                (self.shared.handler)(action);
            }
        }

        /// Several events at once. Answers the ids that are not lines of the menu.
        fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
            let menu = self.shared.menu();
            let ids = menu_ids(&menu);
            let mut unknown = Vec::new();
            for (id, event_id, _, _) in events {
                let known = ids.contains(&id);
                if !known {
                    unknown.push(id);
                } else if event_id == "clicked"
                    && let Some(action) = action_for_menu_id(&menu, id)
                {
                    (self.shared.handler)(action);
                }
            }
            unknown
        }

        /// Whether the menu changed since the host last fetched it, so that it fetches again.
        fn about_to_show(&self, _id: i32) -> bool {
            let state = self.shared.state();
            state.fetched != state.revision
        }

        /// The ids to fetch again, and the ids that are not lines of the menu.
        fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
            let changed = {
                let state = self.shared.state();
                state.fetched != state.revision
            };
            (if changed { ids } else { Vec::new() }, Vec::new())
        }
    }

    /// The owner of the watcher's name on the bus now, if a watcher runs.
    async fn watcher_owner(connection: &zbus::Connection) -> Option<String> {
        let reply = connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetNameOwner",
                &(WATCHER),
            )
            .await
            .ok()?;
        reply.body().deserialize::<String>().ok()
    }

    /// Tells the watcher about the item. Answers whether it took it.
    async fn register(connection: &zbus::Connection) -> bool {
        let Some(name) = connection.unique_name().map(|name| name.to_string()) else {
            return false;
        };
        connection
            .call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &(name.as_str()))
            .await
            .is_ok()
    }

    /// Whether a host draws icons now. Without one the watcher keeps the item and nothing
    /// shows it; a host can also go while the watcher stays.
    async fn host_registered(connection: &zbus::Connection) -> bool {
        let host = connection
            .call_method(
                Some(WATCHER),
                WATCHER_PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(WATCHER, "IsStatusNotifierHostRegistered"),
            )
            .await
            .ok()
            .and_then(|reply| reply.body().deserialize::<OwnedValue>().ok())
            .and_then(|value| bool::try_from(value).ok());
        host.unwrap_or(false)
    }

    /// Tells the host what changed since it was last told: it reads a property again only
    /// when the item says so.
    fn tell_changes(connection: &zbus::Connection, shared: &Shared) {
        let (status, title, layout) = {
            let mut state = shared.state();
            let status = std::mem::take(&mut state.status_changed).then(|| if state.visible { "Active" } else { "Passive" });
            let title = std::mem::take(&mut state.title_changed);
            let layout = std::mem::take(&mut state.layout_changed).then_some(state.revision);
            (status, title, layout)
        };
        const ITEM: &str = "org.kde.StatusNotifierItem";
        zbus::block_on(async {
            if let Some(status) = status {
                let _ = connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, "NewStatus", &(status)).await;
            }
            if title {
                let _ = connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, "NewTitle", &()).await;
                let _ = connection.emit_signal(None::<&str>, ITEM_PATH, ITEM, "NewToolTip", &()).await;
            }
            if let Some(revision) = layout {
                let _ = connection
                    .emit_signal(None::<&str>, MENU_PATH, "com.canonical.dbusmenu", "LayoutUpdated", &(revision, 0i32))
                    .await;
            }
        });
    }

    fn run(shared: Arc<Shared>, ending: Arc<AtomicBool>) {
        let connection = zbus::block_on(async {
            zbus::connection::Builder::session()
                // A watcher that holds its connection and does not answer must not hold up the
                // tray's thread, which the end of the app waits for.
                .method_timeout(CALL_WAITS)
                .serve_at(ITEM_PATH, Item { shared: Arc::clone(&shared) })
                .serve_at(MENU_PATH, Menu { shared: Arc::clone(&shared) })
                .build()
                .await
        });
        let Ok(connection) = connection else {
            // No session bus: no tray. `shown` stays false.
            return;
        };
        // The watcher the item is registered with. A watcher that comes later, or again after
        // the desktop's panel restarted, is a new owner of the name: the item is told to it.
        let mut registered_with: Option<String> = None;
        let mut since_look = LOOK_EVERY;
        while !ending.load(Ordering::SeqCst) {
            if since_look >= LOOK_EVERY {
                since_look = Duration::ZERO;
                let owner = zbus::block_on(watcher_owner(&connection));
                if owner != registered_with {
                    // A registration that failed is tried again at the next look.
                    let registered = owner.is_some() && zbus::block_on(register(&connection));
                    registered_with = if registered { owner } else { None };
                }
                // Asked at every look: the host can go, and come, while the watcher stays.
                let shown = registered_with.is_some() && zbus::block_on(host_registered(&connection));
                let was_shown = shared.shown.swap(shown, Ordering::SeqCst);
                if was_shown && !shown {
                    // The icon is gone: nothing in the tray brings a closed window back, so it
                    // is asked for now.
                    (shared.handler)(TrayAction::OpenMainWindow);
                }
            }
            tell_changes(&connection, &shared);
            std::thread::sleep(TICK);
            since_look += TICK;
        }
        shared.shown.store(false, Ordering::SeqCst);
        // Dropping the connection takes the item off the bus, and the watcher drops it.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::{TrayLabels, TrayVoice, tray_menu};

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

    #[test]
    fn a_menu_line_has_the_properties_a_desktop_draws_it_from() {
        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: true, mic_input: None };
        let menu = tray_menu(&labels(), Some(voice));

        let stop = menu_properties(&menu[0]);
        assert_eq!(stop.get("label"), Some(&MenuProperty::Text("Stop speech".into())));
        assert_eq!(stop.get("enabled"), Some(&MenuProperty::Flag(false)));
        assert!(!stop.contains_key("toggle-type"), "only the mute line is a check box");

        let mute = menu_properties(&menu[1]);
        assert_eq!(mute.get("toggle-type"), Some(&MenuProperty::Text("checkmark".into())));
        assert_eq!(mute.get("toggle-state"), Some(&MenuProperty::Number(1)));
        assert_eq!(mute.get("enabled"), Some(&MenuProperty::Flag(true)));

        let separator = menu_properties(&menu[2]);
        assert_eq!(separator.get("type"), Some(&MenuProperty::Text("separator".into())));
        assert_eq!(separator.len(), 1);
    }

    #[test]
    fn a_stale_conversation_menu_cannot_end_its_replacement() {
        let menu = |id, proxy| tray_menu(&labels(), Some(TrayVoice { talk: Some((id, proxy)), ..Default::default() }));
        let target = crate::TalkTarget::allocate().unwrap();
        let first = menu(target, false);
        let old = menu_ids(&first)[0];
        assert_eq!(action_for_menu_id(&first, old), Some(TrayAction::StopTalk(target)));
        for proxy in [false, true] {
            let next = menu(crate::TalkTarget::allocate().unwrap(), proxy);
            assert_eq!(action_for_menu_id(&next, old), None);
            let expected = if proxy { "End proxy conversation" } else { "End Talk AI" };
            assert!(matches!(&next[0], TrayMenuEntry::Item { label, .. } if label == expected));
        }
    }

    #[test]
    fn a_menu_id_picks_its_own_action_and_never_the_menu_a_separator_or_a_greyed_line() {
        let voice = TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: false, mic_input: None };
        let menu = tray_menu(&labels(), Some(voice));
        assert_eq!(menu_ids(&menu), [1, 2, 100, 3, 4, 7, 101, 6, 102, 5]);
        assert_eq!(action_for_menu_id(&menu, 7), None, "mic input is greyed out until the core says whether it is on");
        assert_eq!(action_for_menu_id(&menu, 0), None, "0 is the menu itself");
        assert_eq!(action_for_menu_id(&menu, -1), None);
        assert_eq!(action_for_menu_id(&menu, 1), None, "stop speech is greyed out");
        assert_eq!(action_for_menu_id(&menu, 2), Some(TrayAction::ToggleMute));
        assert_eq!(action_for_menu_id(&menu, 100), None, "a separator");
        assert_eq!(action_for_menu_id(&menu, 3), Some(TrayAction::OpenMainWindow));
        assert_eq!(action_for_menu_id(&menu, 5), Some(TrayAction::Quit));
        assert_eq!(action_for_menu_id(&menu, 6), Some(TrayAction::OpenControlPanel));
        assert_eq!(action_for_menu_id(&menu, 8), None, "no such line");
    }

    #[test]
    fn an_id_keeps_its_action_when_the_menu_changes_under_a_desktop_that_shows_the_old_one() {
        let with_voice = tray_menu(&labels(), Some(TrayVoice { talk: None, can_stop_speech: true, can_toggle_mute: true, muted: false, mic_input: None }));
        let plain = tray_menu(&labels(), None);
        assert_eq!(menu_ids(&plain), [3, 4, 7, 100, 6, 101, 5]);
        // The line the user saw as "Open ASTAROT" is the same id in both menus, and never Quit.
        let open = menu_id(TrayAction::OpenMainWindow);
        assert_eq!(action_for_menu_id(&with_voice, open), Some(TrayAction::OpenMainWindow));
        assert_eq!(action_for_menu_id(&plain, open), Some(TrayAction::OpenMainWindow));
        // A line the menu no longer holds picks nothing.
        assert_eq!(action_for_menu_id(&plain, menu_id(TrayAction::ToggleMute)), None);
        // Every action has an id of its own.
        let ids: std::collections::HashSet<i32> = [
            TrayAction::OpenMainWindow,
            TrayAction::OpenSettings,
            TrayAction::OpenControlPanel,
            TrayAction::StopSpeech,
            TrayAction::ToggleMute,
            TrayAction::ToggleMicInput,
            TrayAction::Quit,
        ]
        .into_iter()
        .map(menu_id)
        .collect();
        assert_eq!(ids.len(), 7);
    }

    #[test]
    fn the_icon_is_the_desktop_entrys() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/appimage/astarot.desktop");
        let entry = std::fs::read_to_string(path).expect("the desktop entry");
        assert!(entry.lines().any(|line| line == format!("Icon={ICON_NAME}")));
    }
}
