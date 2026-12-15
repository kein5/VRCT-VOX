use super::*;
use crate::hotkey::{DesktopShortcuts, ShortcutStatus};
use crate::hotkey_portal::PortalHotkeys;
use crate::{HotkeyBinding, HotkeyId, HotkeyService, TalkTarget};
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
            Arc::new(move |id, _| {
                let _ = press.send(id.0.clone());
            }),
            Arc::new(TalkTarget::default),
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
        self.bind_registered(trigger, code, items, STOP)
    }

    fn bind_registered(
        &mut self,
        trigger: &str,
        code: u32,
        items: &[(&str, &str)],
        stop_label: &str,
    ) -> OwnedObjectPath {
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
                if action == STOP { stop_label } else { action }
            );
        }
        self.key(&session, STOP, "Activated");
        self.respond_keys(&bind, opts, code, items);
        session
    }

    fn checkpoint(&mut self) {
        let msg = self.call("Get", "org.freedesktop.DBus.Properties");
        run(self.service.reply(&msg.header(), &Variant::from(2u32)));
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
    // The worker publishes Active before it drains the signal queue. A later
    // update on that same stream proves it passed the pre-bind activation.
    desktop.changed(&old, &[(STOP, "Super+S")]);
    client.assigned(STOP, "Super+S");
    assert!(
        client.presses.try_recv().is_err(),
        "a press before BindShortcuts completed"
    );
    desktop.key(&old, INTERRUPT, "Activated");
    desktop.key(&old, "legacy", "Activated");
    desktop.key(&old, STOP, "Activated");
    desktop.key(&old, STOP, "Activated");
    desktop.key(&old, STOP, "Deactivated");
    desktop.changed(&old, &[(STOP, ""), (INTERRUPT, "Alt+I")]);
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
    desktop.checkpoint();
    desktop.key(&old, INTERRUPT, "Activated");
    desktop.changed(&old, &[(INTERRUPT, ""), (STOP, "Alt+S")]);
    client.assigned(STOP, "Alt+S");
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [INTERRUPT]);
    client.keys.replace(batch("Alt+PageUp"));
    desktop.close(SESSION, &old);
    let new = desktop.bind_keys("ALT+Prior", 0, &[(STOP, "Alt+PgUp")]);
    client.assigned(STOP, "Alt+PgUp");
    desktop.key(&old, STOP, "Activated");
    desktop.changed(&old, &[(INTERRUPT, "Old key")]);
    desktop.key(&new, STOP, "Activated");
    desktop.changed(&new, &[(STOP, "")]);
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
    let mut translated = batch("Ctrl+S");
    translated[0].1 = "End conversation".into();
    client.keys.replace(translated);
    let replacement = run(Builder::address(desktop.address.as_str()).build());
    let calls = MessageStream::from(&replacement);
    run(replacement.request_name(DESTINATION));
    desktop.close(SESSION, &old);
    assert_eq!(client.keys.status(), ShortcutStatus::Pending);
    desktop.service = replacement;
    desktop.calls = calls;
    let register = desktop.call("Register", "org.freedesktop.host.portal.Registry");
    run(desktop.service.reply(&register.header(), &()));
    let new = desktop.bind_registered("CTRL+s", 0, &[(INTERRUPT, "Ctrl+I")], "End conversation");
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
        "org.freedesktop.DBus.Error.AccessDenied",
        &(),
    ));
    client.wait(ShortcutStatus::RegistrationFailed);
}

#[test]
fn legacy_portal_binds_without_registry_and_accepts_only_current_grants() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let register = desktop.call("Register", "org.freedesktop.host.portal.Registry");
    run(desktop.service.reply_error(
        &register.header(),
        "org.freedesktop.DBus.Error.UnknownInterface",
        &(),
    ));
    let path = desktop.bind_registered("CTRL+s", 0, &[(STOP, "Ctrl+S")], STOP);
    client.assigned(STOP, "Ctrl+S");
    desktop.key(&path, INTERRUPT, "Activated");
    desktop.key(&path, STOP, "Activated");
    desktop.changed(&path, &[(STOP, "Meta+S")]);
    client.assigned(STOP, "Meta+S");
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [STOP]);
    drop(client);
    desktop.close(SESSION, &path);
}

#[test]
fn changes_leave_other_grants_and_held_keys_alone() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let path = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S"), (INTERRUPT, "Alt+I")]);
    desktop.changed(&path, &[(INTERRUPT, "Ctrl+I"), ("legacy", "Alt+F1")]);
    client.wait(ShortcutStatus::Active {
        configurable: true,
        assigned: HashMap::from([
            (STOP.into(), "Ctrl+S".into()),
            (INTERRUPT.into(), "Ctrl+I".into()),
        ])
        .into(),
    });
    desktop.key(&path, STOP, "Activated");
    desktop.key(&path, INTERRUPT, "Activated");
    desktop.changed(&path, &[]);
    desktop.changed(&path, &[(INTERRUPT, "")]);
    client.assigned(STOP, "Ctrl+S");
    desktop.key(&path, STOP, "Activated");
    desktop.key(&path, STOP, "Deactivated");
    desktop.key(&path, STOP, "Activated");
    desktop.key(&path, INTERRUPT, "Activated");
    desktop.changed(&path, &[(INTERRUPT, "Meta+I"), (STOP, "")]);
    client.assigned(INTERRUPT, "Meta+I");
    desktop.key(&path, INTERRUPT, "Activated");
    desktop.changed(&path, &[(INTERRUPT, "Super+I")]);
    client.assigned(INTERRUPT, "Super+I");
    assert_eq!(
        client.presses.try_iter().collect::<Vec<_>>(),
        [STOP, INTERRUPT, STOP, INTERRUPT]
    );
    drop(client);
    desktop.close(SESSION, &path);
}

#[test]
fn editing_suppresses_presses_but_releases_and_new_presses_do_not_wait_for_configure() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let path = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S")]);
    client.assigned(STOP, "Ctrl+S");
    client.keys.pause();
    client.keys.configure();
    let configure = desktop.call("ConfigureShortcuts", KEYS.interface());
    desktop.key(&path, STOP, "Activated");
    desktop.key(&path, STOP, "Deactivated");
    desktop.changed(&path, &[(STOP, "Meta+S")]);
    client.assigned(STOP, "Meta+S");
    client.keys.replace(batch("Ctrl+S"));
    desktop.checkpoint();
    desktop.key(&path, STOP, "Activated");
    desktop.changed(&path, &[(STOP, "Super+S")]);
    client.assigned(STOP, "Super+S");
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [STOP]);
    run(desktop.service.reply(&configure.header(), &()));
    drop(client);
    desktop.close(SESSION, &path);
}

#[test]
fn configure_retries_transient_errors_but_disables_an_unsupported_method() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let path = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S")]);
    client.assigned(STOP, "Ctrl+S");
    client.keys.pause();
    client.keys.configure();
    let first = desktop.call("ConfigureShortcuts", KEYS.interface());
    client.keys.configure();
    // Confirm the worker polled again before the first request failed.
    desktop.changed(&path, &[(STOP, "Meta+S")]);
    client.assigned(STOP, "Meta+S");
    run(desktop
        .service
        .reply_error(&first.header(), "org.freedesktop.DBus.Error.NoReply", &()));
    let second = desktop.call("ConfigureShortcuts", KEYS.interface());
    run(desktop.service.reply_error(
        &second.header(),
        "org.freedesktop.DBus.Error.UnknownMethod",
        &(),
    ));
    client.wait(ShortcutStatus::Active {
        configurable: false,
        assigned: HashMap::from([(STOP.into(), "Meta+S".into())]).into(),
    });
    drop(client);
    desktop.close(SESSION, &path);
}

#[test]
fn late_activation_after_editing_is_ignored_without_configure() {
    let mut desktop = Desktop::new();
    let client = Client::new(&desktop);
    client.keys.replace(batch("Ctrl+S"));
    let path = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S")]);
    client.assigned(STOP, "Ctrl+S");
    client.keys.pause();
    desktop.key(&path, STOP, "Activated");
    desktop.key(&path, STOP, "Deactivated");
    client.keys.replace(batch("Ctrl+S"));
    let sync = desktop.call("Get", "org.freedesktop.DBus.Properties");
    desktop.key(&path, STOP, "Activated");
    run(desktop.service.reply(&sync.header(), &Variant::from(2u32)));
    desktop.changed(&path, &[(STOP, "Meta+S")]);
    client.assigned(STOP, "Meta+S");
    assert!(client.presses.try_recv().is_err());
    desktop.key(&path, STOP, "Deactivated");
    desktop.key(&path, STOP, "Activated");
    desktop.changed(&path, &[(STOP, "Super+S")]);
    client.assigned(STOP, "Super+S");
    assert_eq!(client.presses.try_iter().collect::<Vec<_>>(), [STOP]);
    drop(client);
    desktop.close(SESSION, &path);
}

#[test]
fn queued_stop_cannot_target_the_next_conversation() {
    let mut desktop = Desktop::new();
    let address = desktop.address.clone();
    let first = TalkTarget::allocate().unwrap();
    let current = Arc::new(Mutex::new(first));
    let target = current.clone();
    let (woke, updates) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let (press, presses) = mpsc::channel();
    let keys = PortalHotkeys::spawn(
        Arc::new(move |id, generation| {
            let _ = press.send((id.0.clone(), generation));
        }),
        Arc::new(move || *target.lock().unwrap()),
        Arc::new(move || {
            let _ = woke.send(());
            // Hold the worker after publishing each update so that a press
            // can be received on the bus but still be waiting in its queue.
            let _ = blocked
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10));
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
    keys.replace(batch("Ctrl+S"));
    let path = desktop.bind_keys("CTRL+s", 0, &[(STOP, "Ctrl+S")]);
    updates.recv_timeout(Duration::from_secs(10)).unwrap();
    // The worker is blocked with A's stop in its queue when B starts.
    desktop.key(&path, STOP, "Activated");
    desktop.key(&path, STOP, "Deactivated");
    let second = TalkTarget::allocate().unwrap();
    *current.lock().unwrap() = second;
    resume.send(()).unwrap();
    desktop.checkpoint();
    desktop.changed(&path, &[(STOP, "Meta+S")]);
    updates.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(presses.try_recv().is_err());
    resume.send(()).unwrap();
    desktop.key(&path, STOP, "Activated");
    desktop.changed(&path, &[(STOP, "Super+S")]);
    updates.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        presses.try_iter().collect::<Vec<_>>(),
        [(STOP.into(), second)]
    );
    drop(keys);
    resume.send(()).unwrap();
    desktop.close(SESSION, &path);
}
