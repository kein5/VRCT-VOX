//! A fake desktop on a private bus. No session environment, desktop file,
//! capture device or keyboard is touched.
use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use zbus::{Message, connection::Builder};

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn run<T>(task: impl Future<Output = zbus::Result<T>>) -> T {
    wait_until(deadline(), || Ok::<_, Error>(()), task)
        .expect("fake portal stalled")
        .unwrap()
}

struct Bus(Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Desktop {
    _bus: Bus,
    address: String,
    service: Connection,
    calls: MessageStream,
}

struct Handles {
    request: OwnedObjectPath,
    session: OwnedObjectPath,
}

impl Desktop {
    fn new() -> Self {
        let mut bus = Bus(Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap());
        let address = BufReader::new(bus.0.stdout.take().unwrap())
            .lines()
            .next()
            .unwrap()
            .unwrap();
        let service = run(Builder::address(address.as_str()).name(DESTINATION).build());
        let calls = MessageStream::from(&service);
        Self {
            _bus: bus,
            address,
            service,
            calls,
        }
    }

    fn call(&mut self, member: &str, interface: &str) -> Message {
        let msg = run(async {
            loop {
                let msg = next(&mut self.calls).await.expect("bus disconnected")?;
                if msg.header().message_type() == zbus::message::Type::MethodCall {
                    return Ok(msg);
                }
            }
        });
        assert_eq!(msg.header().member().unwrap().as_str(), member);
        assert_eq!(msg.header().interface().unwrap().as_str(), interface);
        msg
    }

    fn open(&mut self, feature: Feature) -> (Portal, Signals) {
        self.register(feature, true).unwrap()
    }

    fn register(&mut self, feature: Feature, accept: bool) -> Result<(Portal, Signals), Error> {
        thread::scope(|scope| {
            let address = self.address.clone();
            let client = scope.spawn(move || {
                Portal::connect(
                    feature,
                    deadline(),
                    &|| Ok(()),
                    Builder::address(address.as_str()).build(),
                )
            });
            let register = self.call("Register", "org.freedesktop.host.portal.Registry");
            let (id, _): (String, Results) = register.body().deserialize().unwrap();
            assert_eq!(id, APP_ID);
            if accept {
                run(self.service.reply(&register.header(), &()));
            } else {
                run(self.service.reply_error(
                    &register.header(),
                    "org.freedesktop.DBus.Error.UnknownMethod",
                    &(),
                ));
            }
            client.join().unwrap()
        })
    }

    fn create(&mut self, feature: Feature) -> (Message, Handles) {
        let msg = self.call("CreateSession", feature.interface());
        let options: Results = msg.body().deserialize().unwrap();
        let sender = msg
            .header()
            .sender()
            .unwrap()
            .trim_start_matches(':')
            .replace('.', "_");
        let path = |kind: &str, key: &str| {
            let token = <&str>::try_from(&options[key]).unwrap();
            OwnedObjectPath::try_from(format!("{DESKTOP}/{kind}/{sender}/{token}")).unwrap()
        };
        (
            msg,
            Handles {
                request: path("request", "handle_token"),
                session: path("session", "session_handle_token"),
            },
        )
    }

    fn respond(&self, handles: &Handles, code: u32) {
        let results = HashMap::from([("session_handle", Variant::from(handles.session.as_str()))]);
        run(self.service.emit_signal(
            None::<&str>,
            handles.request.as_str(),
            REQUEST,
            "Response",
            &(code, results),
        ));
    }

    fn close(&mut self, interface: &str, path: &OwnedObjectPath) {
        let call = self.call("Close", interface);
        assert_eq!(call.header().path().unwrap().as_str(), path.as_str());
        run(self.service.reply(&call.header(), &()));
    }
}

#[test]
fn reversed_responses_and_early_signal_stay_with_their_sessions() {
    let mut desktop = Desktop::new();
    let (mut screen, mut screen_events) = desktop.open(Feature::ScreenCast);
    let (mut keys, key_events) = desktop.open(Feature::GlobalShortcuts);
    let (a, b) = thread::scope(|scope| {
        let first = scope.spawn(|| screen.create_session(deadline(), &|| Ok(())));
        let (call, a) = desktop.create(Feature::ScreenCast);
        run(desktop.service.reply(&call.header(), &a.request));
        let second = scope.spawn(|| keys.create_session(deadline(), &|| Ok(())));
        let (call, b) = desktop.create(Feature::GlobalShortcuts);
        assert_ne!(a.session, b.session);
        desktop.respond(&b, 0);
        run(desktop.service.reply(&call.header(), &b.request));
        assert_eq!(second.join().unwrap(), Ok(b.session.clone()));
        desktop.respond(&a, 0);
        assert_eq!(first.join().unwrap(), Ok(a.session.clone()));
        (a, b)
    });
    thread::scope(|scope| {
        // A close for another session must not end screen sharing.
        for path in [&b.session, &a.session] {
            run(desktop
                .service
                .emit_signal(None::<&str>, path.as_str(), SESSION, "Closed", &()));
        }
        assert!(matches!(
            wait_until(
                deadline(),
                || Ok::<_, Error>(()),
                screen_events.next_event()
            ),
            Ok(Event::Closed)
        ));
        assert!(!screen_events.is_current(&a.session));
        drop(screen);
        assert!(key_events.is_current(&b.session));
        scope.spawn(move || drop(keys));
        desktop.close(SESSION, &b.session);
    });
}

#[derive(Clone, Copy)]
enum Interruption {
    Timeout,
    Cancel,
    Replace,
}

fn interrupt(why: Interruption, expected: Error) {
    let mut desktop = Desktop::new();
    let (mut client, _events) = desktop.open(Feature::ScreenCast);
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let task = scope.spawn(|| {
            let until = match why {
                Interruption::Timeout => Instant::now() + Duration::from_secs(1),
                _ => deadline(),
            };
            client.create_session(until, &|| {
                if stop.load(Ordering::Acquire) {
                    Err(Error::Cancelled)
                } else {
                    Ok(())
                }
            })
        });
        let (call, handles) = desktop.create(Feature::ScreenCast);
        run(desktop.service.reply(&call.header(), &handles.request));
        let _new_owner = match why {
            Interruption::Timeout => None,
            Interruption::Cancel => {
                stop.store(true, Ordering::Release);
                None
            }
            Interruption::Replace => {
                let new = run(Builder::address(desktop.address.as_str()).build());
                run(new.request_name(DESTINATION));
                desktop.respond(&handles, 0);
                Some(new)
            }
        };
        desktop.close(REQUEST, &handles.request);
        desktop.close(SESSION, &handles.session);
        assert_eq!(task.join().unwrap(), Err(expected));
    });
    assert!(client.state.lock().unwrap().path.is_none());
}

#[test]
fn no_response_times_out_and_closes_the_dialog_then_the_session() {
    interrupt(Interruption::Timeout, Error::Timeout);
}

#[test]
fn cancellation_wakes_a_silent_request() {
    interrupt(Interruption::Cancel, Error::Cancelled);
}

#[test]
fn replacement_invalidates_even_a_late_success_from_the_old_owner() {
    interrupt(Interruption::Replace, Error::Unavailable);
}

#[test]
fn only_screen_cast_can_continue_without_the_registry() {
    let mut desktop = Desktop::new();
    assert!(
        !desktop
            .register(Feature::ScreenCast, false)
            .unwrap()
            .0
            .registered()
    );
    assert!(matches!(
        desktop.register(Feature::GlobalShortcuts, false),
        Err(Error::Registration(_))
    ));
}

#[test]
fn desktop_cancellation_closes_only_the_predicted_session() {
    let mut desktop = Desktop::new();
    let (mut client, _events) = desktop.open(Feature::GlobalShortcuts);
    thread::scope(|scope| {
        let task = scope.spawn(|| client.create_session(deadline(), &|| Ok(())));
        let (call, handles) = desktop.create(Feature::GlobalShortcuts);
        run(desktop.service.reply(&call.header(), &handles.request));
        desktop.respond(&handles, 1);
        desktop.close(SESSION, &handles.session);
        assert_eq!(task.join().unwrap(), Err(Error::Cancelled));
    });
}

#[test]
fn listener_notices_owner_replacement_without_an_outstanding_request() {
    let mut desktop = Desktop::new();
    let (_client, mut events) = desktop.open(Feature::ScreenCast);
    let new = run(Builder::address(desktop.address.as_str()).build());
    run(new.request_name(DESTINATION));
    assert!(matches!(
        wait_until(deadline(), || Ok::<_, Error>(()), events.next_event()),
        Ok(Event::Lost)
    ));
}
