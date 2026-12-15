use super::*;
use crate::hotkey::{DesktopShortcuts, ShortcutStatus};
use crate::hotkey_portal::PortalHotkeys;
use crate::{HotkeyBinding, HotkeyId, HotkeyService};
use std::sync::mpsc::{self, Receiver};

const KEYS: Feature = Feature::GlobalShortcuts;
const STOP: &str = "talk_ai_stop";
const INTERRUPT: &str = "talk_ai_interrupt";

fn batch(key: &str) -> Vec<(HotkeyBinding, String)> {
    [(STOP, key), (INTERRUPT, "Ctrl+Shift+=")]
        .into_iter()
        .map(|(id, accelerator)| {
            (
                HotkeyBinding {
                    id: HotkeyId(id.into()),
                    accelerator: accelerator.into(),
                },
                id.into(),
            )
        })
        .collect()
}

struct Client {
    keys: PortalHotkeys,
    changes: Receiver<()>,
    presses: Receiver<String>,
}

impl Client {
    fn new(desktop: &Desktop) -> Self {
        let address = desktop.address.clone();
        let (notify, changes) = mpsc::channel();
        let (press, presses) = mpsc::channel();
        let keys = PortalHotkeys::spawn(
            Arc::new(move |id| {
                let _ = press.send(id.0.clone());
            }),
            Arc::new(move || {
                let _ = notify.send(());
            }),
            move |check| {
                Portal::connect(
                    KEYS,
                    deadline(),
                    check,
                    Builder::address(address.as_str()).build(),
                )
            },
            Duration::ZERO,
        )
        .unwrap();
        Self {
            keys,
            changes,
            presses,
        }
    }
    fn wait(&self, expected: ShortcutStatus) {
        let until = deadline();
        while self.keys.status() != expected {
            self.changes
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| panic!("got {:?}, expected {expected:?}", self.keys.status()));
        }
    }
    fn assigned(&self, id: &str, text: &str) {
        self.wait(ShortcutStatus::Active {
            configurable: true,
            assigned: HashMap::from([(id.into(), text.into())]).into(),
        });
    }
}

fn entries<'a>(items: &[(&'a str, &'a str)]) -> Vec<(&'a str, HashMap<&'static str, Variant<'a>>)> {
    items
        .iter()
        .map(|&(id, text)| {
            (
                id,
                HashMap::from([("trigger_description", Variant::from(text))]),
            )
        })
        .collect()
}

impl Desktop {
    fn respond_keys(&self, msg: &Message, options: Results, code: u32, items: &[(&str, &str)]) {
        let sender = msg
            .header()
            .sender()
            .unwrap()
            .trim_start_matches(':')
            .replace('.', "_");
        let token = <&str>::try_from(&options["handle_token"]).unwrap();
        let path =
            OwnedObjectPath::try_from(format!("{DESKTOP}/request/{sender}/{token}")).unwrap();
        run(self.service.reply(&msg.header(), &path));
        let results = HashMap::from([("shortcuts", Variant::from(entries(items)))]);
        run(self.service.emit_signal(
            None::<&str>,
            path.as_str(),
            REQUEST,
            "Response",
            &(code, results),
        ));
    }

    fn bind_keys(&mut self, trigger: &str, code: u32, items: &[(&str, &str)]) -> OwnedObjectPath {
        let register = self.call("Register", "org.freedesktop.host.portal.Registry");
        run(self.service.reply(&register.header(), &()));
        let version = self.call("Get", "org.freedesktop.DBus.Properties");
        run(self.service.reply(&version.header(), &Variant::from(2u32)));
        let (msg, handles) = self.create(KEYS);
        run(self.service.reply(&msg.header(), &handles.request));
        self.respond(&handles, 0);
        let list = self.call("ListShortcuts", KEYS.interface());
        let (path, opts): (OwnedObjectPath, Results) = list.body().deserialize().unwrap();
        assert_eq!(path, handles.session);
        self.respond_keys(
            &list,
            opts,
            0,
            &[(INTERRUPT, "Old key"), ("legacy", "Alt+F1")],
        );
        let bind = self.call("BindShortcuts", KEYS.interface());
        let (session, bindings, _, opts): (
            OwnedObjectPath,
            Vec<(String, Results)>,
            String,
            Results,
        ) = bind.body().deserialize().unwrap();
        assert_eq!(session, path);
        assert_eq!(bindings.len(), 2);
        for ((id, properties), (action, preferred)) in bindings
            .iter()
            .zip([(INTERRUPT, "CTRL+SHIFT+equal"), (STOP, trigger)])
        {
            assert_eq!(id, action);
            assert_eq!(
                <&str>::try_from(&properties["preferred_trigger"]).unwrap(),
                preferred
            );
            assert_eq!(
                <&str>::try_from(&properties["description"]).unwrap(),
                action
            );
        }
        self.key(&session, STOP, "Activated");
        self.respond_keys(&bind, opts, code, items);
        session
    }

    fn key(&self, path: &OwnedObjectPath, id: &str, member: &str) {
        run(self.service.emit_signal(
            None::<&str>,
            DESKTOP,
            KEYS.interface(),
            member,
            &(path, id, 1u64, Results::new()),
        ));
    }
    fn changed(&self, path: &OwnedObjectPath, items: &[(&str, &str)]) {
        run(self.service.emit_signal(
            None::<&str>,
            DESKTOP,
            KEYS.interface(),
            "ShortcutsChanged",
            &(path, entries(items)),
        ));
    }
}

#[test]
fn only_current_grants_fire_once_per_press_and_edits_replace_the_whole_session() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let old = desktop.bind_keys(
        "CTRL+s",
        0,
        &[(STOP, "Meta+S"), ("legacy", "Alt+F1"), (INTERRUPT, "")],
    );
    client.assigned(STOP, "Meta+S");
    assert!(
        client.presses.try_recv().is_err(),
        "a press before BindShortcuts completed"
    );
    desktop.key(&old, INTERRUPT, "Activated");
    desktop.key(&old, "legacy", "Activated");
    desktop.key(&old, STOP, "Activated");
    desktop.key(&old, STOP, "Activated");
    desktop.key(&old, STOP, "Deactivated");
    desktop.changed(&old, &[(INTERRUPT, "Alt+I")]);
    client.assigned(INTERRUPT, "Alt+I");
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [STOP]);
    client.keys.pause();
    client.keys.configure();
    let configure = desktop.call("ConfigureShortcuts", KEYS.interface());
    run(desktop.service.reply(&configure.header(), &()));
    desktop.key(&old, INTERRUPT, "Activated");
    desktop.key(&old, INTERRUPT, "Deactivated");
    desktop.changed(&old, &[(INTERRUPT, "Ctrl+I")]);
    client.assigned(INTERRUPT, "Ctrl+I");
    client.keys.replace(batch("Ctrl+S"));
    desktop.key(&old, INTERRUPT, "Activated");
    desktop.changed(&old, &[(STOP, "Alt+S")]);
    client.assigned(STOP, "Alt+S");
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [INTERRUPT]);
    client.keys.replace(batch("Alt+PageUp"));
    desktop.close(SESSION, &old);
    let new = desktop.bind_keys("ALT+Prior", 0, &[(STOP, "Alt+PgUp")]);
    client.assigned(STOP, "Alt+PgUp");
    desktop.key(&old, STOP, "Activated");
    desktop.changed(&old, &[(INTERRUPT, "Old key")]);
    desktop.key(&new, STOP, "Activated");
    desktop.changed(&new, &[]);
    client.wait(ShortcutStatus::Active {
        configurable: true,
        assigned: HashMap::new().into(),
    });
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [STOP]);
    client.keys.unregister_all();
    desktop.close(SESSION, &new);
    client.wait(ShortcutStatus::Empty);
}

#[test]
fn cancellation_waits_for_retry_and_a_new_login_needs_a_fresh_grant() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let denied = desktop.bind_keys("CTRL+s", 1, &[]);
    desktop.close(SESSION, &denied);
    client.wait(ShortcutStatus::Cancelled);
    client.keys.pause();
    let mut translated = batch("Ctrl+S");
    translated[0].1 = "End conversation".into();
    client.keys.replace(translated);
    assert_eq!(client.keys.status(), ShortcutStatus::Cancelled);
    client.keys.replace(batch("Ctrl+S"));
    client.keys.retry();
    let active = desktop.bind_keys("CTRL+s", 0, &[(INTERRUPT, "Meta+I")]);
    client.assigned(INTERRUPT, "Meta+I");
    drop(client);
    desktop.close(SESSION, &active);
    let next = Client::new(&desktop);
    next.keys.replace(batch("Ctrl+S"));
    let fresh = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S")]);
    next.assigned(STOP, "Ctrl+S");
    assert_ne!(fresh, active);
    drop(next);
    desktop.close(SESSION, &fresh);
}

#[test]
fn a_replacement_owner_gets_a_new_session_and_repeated_loss_stops_retrying() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let old = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S")]);
    client.assigned(STOP, "Ctrl+S");
    let replacement = run(Builder::address(desktop.address.as_str()).build());
    let calls = MessageStream::from(&replacement);
    run(replacement.request_name(DESTINATION));
    desktop.close(SESSION, &old);
    assert_eq!(client.keys.status(), ShortcutStatus::Pending);
    desktop.service = replacement;
    desktop.calls = calls;
    let new = desktop.bind_keys("CTRL+s", 0, &[(INTERRUPT, "Ctrl+I")]);
    client.assigned(INTERRUPT, "Ctrl+I");
    run(desktop
        .service
        .emit_signal(None::<&str>, new.as_str(), SESSION, "Closed", &()));
    client.wait(ShortcutStatus::Unavailable);
}

#[test]
fn a_change_during_a_dialog_withdraws_the_request_before_the_next_session() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let register = desktop.call("Register", "org.freedesktop.host.portal.Registry");
    run(desktop.service.reply(&register.header(), &()));
    let version = desktop.call("Get", "org.freedesktop.DBus.Properties");
    run(desktop
        .service
        .reply(&version.header(), &Variant::from(1u32)));
    let (msg, handles) = desktop.create(KEYS);
    run(desktop.service.reply(&msg.header(), &handles.request));
    client.keys.replace(batch("Super+Enter"));
    desktop.close(REQUEST, &handles.request);
    desktop.close(SESSION, &handles.session);
    desktop.respond(&handles, 0);
    let new = desktop.bind_keys("LOGO+Return", 0, &[(STOP, "Meta+Enter")]);
    client.assigned(STOP, "Meta+Enter");
    drop(client);
    desktop.close(SESSION, &new);
}

#[test]
fn registration_failure_is_distinct_from_a_cancelled_permission_dialog() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let register = desktop.call("Register", "org.freedesktop.host.portal.Registry");
    run(desktop.service.reply_error(
        &register.header(),
        "org.freedesktop.DBus.Error.UnknownMethod",
        &(),
    ));
    client.wait(ShortcutStatus::RegistrationFailed);
}
