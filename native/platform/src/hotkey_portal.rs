//! Wayland global keys. Only the worker owns portal sessions. A new batch
//! invalidates the old one immediately, even during a permission dialog.
use crate::hotkey::{DesktopShortcuts, ShortcutStatus};
use crate::portal::{DESKTOP, Error, Event, Feature, Portal, Signals, unsupported_method};
use crate::wait::wait_until;
use crate::{
    AppWaker, Chord, HotkeyBinding, HotkeyError, HotkeyId, HotkeyService, TalkAction, TalkTarget,
};
use std::collections::{HashMap, HashSet};
use std::future::{Future, poll_fn};
use std::sync::{Arc, Mutex, mpsc};
use std::task::Poll;
use std::time::{Duration, Instant};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

const INTERFACE: &str = Feature::GlobalShortcuts.interface();
type Handler = Arc<dyn Fn(&HotkeyId, TalkTarget) + Send + Sync>;
type Target = Arc<dyn Fn() -> TalkTarget + Send + Sync>;
type Batch = Vec<(HotkeyBinding, String)>;
type Properties = HashMap<String, OwnedVariant>;
type Shortcuts = Vec<(String, Properties)>;

struct Bound {
    session: OwnedObjectPath,
    configurable: bool,
    assigned: Arc<HashMap<String, String>>,
    bound_at: zbus::message::Sequence,
}

#[derive(Default)]
struct State {
    revision: u64,
    batch: Batch,
    paused: bool,
    edit_epoch: u64,
    configure: bool,
    status: ShortcutStatus,
}

pub struct PortalHotkeys {
    state: Arc<Mutex<State>>,
    jobs: mpsc::Sender<u64>,
}

impl PortalHotkeys {
    pub fn start(handler: Handler, target: Target, wake: AppWaker) -> Option<Self> {
        Self::spawn(
            handler,
            target,
            wake,
            |check| Portal::open(Feature::GlobalShortcuts, deadline, check),
            Duration::from_secs(3),
        )
    }

    pub(crate) fn spawn(
        handler: Handler,
        target: Target,
        wake: AppWaker,
        open: impl Fn(&dyn Fn() -> Result<(), Error>) -> Result<(Portal, Signals), Error>
        + Send
        + 'static,
        delay: Duration,
    ) -> Option<Self> {
        let (jobs, receiver) = mpsc::channel();
        let state = Arc::<Mutex<State>>::default();
        let worker = state.clone();
        std::thread::Builder::new()
            .name("astarot-shortcuts".into())
            .spawn(move || {
                for revision in receiver {
                    let job = Job {
                        state: &worker,
                        revision,
                        handler: &handler,
                        target: &target,
                        wake: &wake,
                    };
                    let mut last_loss = None;
                    loop {
                        let batch = {
                            let state = worker.lock().unwrap();
                            if state.revision != revision || state.batch.is_empty() {
                                break;
                            }
                            state.batch.clone()
                        };
                        let check = || job.check();
                        let result = open(&check)
                            .and_then(|(bus, signals)| job.session(bus, signals, &batch));
                        if job.check().is_err() {
                            break;
                        }
                        // Only recover a lost session. Never repeat a denied or cancelled request.
                        match result {
                            Ok(()) | Err(Error::Unavailable)
                                if last_loss.is_none_or(|at: Instant| {
                                    at.elapsed() >= Duration::from_secs(60)
                                }) =>
                            {
                                last_loss = Some(Instant::now());
                                job.publish(ShortcutStatus::Pending);
                                let _ = wait_until(
                                    Instant::now() + delay,
                                    check,
                                    std::future::pending::<()>(),
                                );
                                if job.check().is_err() {
                                    break;
                                }
                            }
                            Err(Error::Registration(_) | Error::Desktop(_)) => {
                                job.publish(ShortcutStatus::RegistrationFailed);
                                break;
                            }
                            Err(Error::Cancelled) => {
                                job.publish(ShortcutStatus::Cancelled);
                                break;
                            }
                            _ => {
                                job.publish(ShortcutStatus::Unavailable);
                                break;
                            }
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { state, jobs })
    }

    fn submit(&self, state: &mut State) {
        state.revision += 1;
        state.configure = false;
        state.status = if state.batch.is_empty() {
            ShortcutStatus::Empty
        } else {
            ShortcutStatus::Pending
        };
        if self.jobs.send(state.revision).is_err() {
            state.status = ShortcutStatus::Unavailable;
        }
    }
}

impl Drop for PortalHotkeys {
    fn drop(&mut self) {
        self.state.lock().unwrap().revision += 1;
    }
}

impl HotkeyService for PortalHotkeys {
    fn desktop(&self) -> Option<&dyn DesktopShortcuts> {
        Some(self)
    }
    fn is_supported(&self) -> bool {
        true
    }
    fn register(&self, _: HotkeyBinding) -> Result<(), HotkeyError> {
        Err(HotkeyError::Unsupported)
    }
    fn unregister(&self, _: &HotkeyId) -> Result<(), HotkeyError> {
        Err(HotkeyError::Unsupported)
    }
    fn unregister_all(&self) {
        self.replace(Vec::new());
    }
}

impl DesktopShortcuts for PortalHotkeys {
    fn replace(&self, bindings: Batch) {
        let mut state = self.state.lock().unwrap();
        if state.paused {
            state.edit_epoch += 1;
            state.paused = false;
        }
        // A language change updates the next dialog's labels, but does not
        // warrant another permission prompt (especially after cancellation).
        let changed = state
            .batch
            .iter()
            .map(|(key, _)| key)
            .ne(bindings.iter().map(|(key, _)| key));
        state.batch = bindings;
        if changed {
            self.submit(&mut state);
        }
    }
    fn pause(&self) {
        self.state.lock().unwrap().paused = true;
    }
    fn status(&self) -> ShortcutStatus {
        self.state.lock().unwrap().status.clone()
    }
    fn retry(&self) {
        self.submit(&mut self.state.lock().unwrap());
    }
    fn configure(&self) {
        self.state.lock().unwrap().configure = true;
    }
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(180)
}

// Portal timestamps have no specified clock origin. A reply from the same
// owner orders signals already in transit without comparing unrelated clocks.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Context {
    edit_epoch: u64,
    target: TalkTarget,
}

struct Job<'a> {
    state: &'a Mutex<State>,
    revision: u64,
    handler: &'a Handler,
    target: &'a Target,
    wake: &'a AppWaker,
}

impl Job<'_> {
    fn check(&self) -> Result<(), Error> {
        if self.state.lock().unwrap().revision == self.revision {
            Ok(())
        } else {
            Err(Error::Cancelled)
        }
    }

    fn publish(&self, status: ShortcutStatus) {
        let mut state = self.state.lock().unwrap();
        if state.revision == self.revision {
            if !matches!(
                status,
                ShortcutStatus::Active {
                    configurable: true,
                    ..
                }
            ) {
                state.configure = false;
            }
            state.status = status;
            drop(state);
            (self.wake)();
        }
    }

    fn bind(&self, bus: &mut Portal, batch: &Batch) -> Result<Bound, Error> {
        let until = deadline();
        let check = || self.check();
        let version = wait_until(
            until,
            check,
            bus.connection().call_method(
                Some(bus.destination()),
                DESKTOP,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(INTERFACE, "version"),
            ),
        )?
        .map_err(|_| Error::Request)?
        .body()
        .deserialize::<OwnedVariant>()
        .ok()
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v >= 1)
        .ok_or(Error::Request)?;
        let session = bus.create_session(until, &check)?;
        let token = bus.token();
        let options = HashMap::from([("handle_token", Variant::from(token.as_str()))]);
        let previous = bus.request(until, &check, "ListShortcuts", &token, &(&session, options))?;
        // Prefer previously granted actions when the desktop resolves conflicts.
        // A previous grant alone never authorizes a press in this session.
        let previous = descriptions(shortcuts(previous)?, batch);
        let mut requested = Vec::new();
        for (binding, label) in batch {
            let chord = Chord::parse(&binding.accelerator).map_err(|_| Error::Request)?;
            requested.push((
                binding.id.0.as_str(),
                HashMap::from([
                    ("description", Variant::from(label.as_str())),
                    ("preferred_trigger", Variant::from(trigger(chord))),
                ]),
            ));
        }
        requested.sort_by_key(|(id, _)| !previous.contains_key(*id));
        let token = bus.token();
        let options = HashMap::from([("handle_token", Variant::from(token.as_str()))]);
        let (results, bound_at) = bus.request_with_position(
            until,
            &check,
            "BindShortcuts",
            &token,
            &(&session, requested, "", options),
        )?;
        Ok(Bound {
            session,
            configurable: version >= 2,
            assigned: Arc::new(descriptions(shortcuts(results)?, batch)),
            bound_at,
        })
    }

    fn session(&self, mut bus: Portal, mut signals: Signals, batch: &Batch) -> Result<(), Error> {
        let has_talk = batch
            .iter()
            .any(|(key, _)| TalkAction::from_hotkey(&key.id.0).is_some());
        let context = || {
            let edit_epoch = self.state.lock().unwrap().edit_epoch;
            let target = if has_talk {
                (self.target)()
            } else {
                TalkTarget::default()
            };
            Context { edit_epoch, target }
        };
        let mut active = context();
        let Bound {
            session,
            mut configurable,
            mut assigned,
            bound_at,
        } = self.bind(&mut bus, batch)?;
        bus.identify_backends();
        let mut resumed_at = bound_at;
        let mut target_at = bound_at;
        let mut checkpoint = None;
        let synchronize = || async {
            bus.connection()
                .call_method(
                    Some(bus.destination()),
                    DESKTOP,
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &(INTERFACE, "version"),
                )
                .await
        };
        let check = || self.check();
        let mut held = HashSet::new();
        self.publish(ShortcutStatus::Active {
            configurable,
            assigned: assigned.clone(),
        });
        // Keep polling the signal stream during ConfigureShortcuts. Blocking
        // here would replay keys pressed in the editor after the page closed.
        let configure = || async {
            bus.connection()
                .call_method(
                    Some(bus.destination()),
                    DESKTOP,
                    Some(INTERFACE),
                    "ConfigureShortcuts",
                    &(&session, "", HashMap::<&str, Variant>::new()),
                )
                .await
        };
        let mut pending = None;
        loop {
            let event = {
                wait_until(
                    Instant::now() + Duration::from_secs(86400),
                    check,
                    poll_fn(|cx| {
                        if configurable
                            && pending.is_none()
                            && std::mem::take(&mut self.state.lock().unwrap().configure)
                        {
                            pending = Some((
                                Instant::now() + Duration::from_secs(5),
                                Box::pin(configure()),
                            ));
                        }
                        if let Some((until, call)) = pending.as_mut() {
                            let reply = call.as_mut().poll(cx);
                            if reply.is_ready() || Instant::now() >= *until {
                                pending = None;
                                if let Poll::Ready(Err(e)) = reply
                                    && unsupported_method(&e)
                                {
                                    return Poll::Ready(None);
                                }
                            }
                        }
                        // Keep draining signals while waiting. A new conversation
                        // needs a boundary only for its own controls.
                        let now = context();
                        if now != active && checkpoint.is_none() {
                            checkpoint = Some((
                                now,
                                Instant::now() + Duration::from_secs(5),
                                Box::pin(synchronize()),
                            ));
                        }
                        // If both are ready, compare their receive positions.
                        let event = std::pin::pin!(signals.next_event()).poll(cx);
                        if let Some((snapshot, until, call)) = checkpoint.as_mut() {
                            match call.as_mut().poll(cx) {
                                Poll::Ready(Ok(reply)) => {
                                    if active.edit_epoch != snapshot.edit_epoch {
                                        resumed_at = reply.recv_position();
                                    }
                                    if active.target != snapshot.target {
                                        target_at = reply.recv_position();
                                    }
                                    active = *snapshot;
                                    checkpoint = None;
                                }
                                Poll::Pending if Instant::now() < *until => {}
                                _ => return Poll::Ready(Some(Event::Lost)),
                            }
                        }
                        event.map(Some)
                    }),
                )
            };
            let message = match event {
                Err(Error::Timeout) => continue,
                Err(e) => return Err(e),
                Ok(None) => {
                    configurable = false;
                    self.publish(ShortcutStatus::Active {
                        configurable,
                        assigned: assigned.clone(),
                    });
                    continue;
                }
                Ok(Some(Event::Lost | Event::Closed)) => {
                    self.publish(ShortcutStatus::Pending);
                    return Ok(());
                }
                Ok(Some(Event::Signal(message))) => message,
            };
            let header = message.header();
            if message.recv_position() <= bound_at
                || header.interface().map(|n| n.as_str()) != Some(INTERFACE)
                || header.path().map(|p| p.as_str()) != Some(DESKTOP)
            {
                continue;
            }
            match header.member().map(|n| n.as_str()) {
                Some("ShortcutsChanged") => {
                    let Ok((path, keys)) =
                        message.body().deserialize::<(OwnedObjectPath, Shortcuts)>()
                    else {
                        continue;
                    };
                    if path != session {
                        continue;
                    }
                    apply_changes(Arc::make_mut(&mut assigned), keys, batch);
                    held.retain(|id| assigned.contains_key(id));
                    self.publish(ShortcutStatus::Active {
                        configurable,
                        assigned: assigned.clone(),
                    });
                }
                Some(member @ ("Activated" | "Deactivated")) => {
                    let Ok((path, id, _, _)) =
                        message
                            .body()
                            .deserialize::<(OwnedObjectPath, String, u64, Properties)>()
                    else {
                        continue;
                    };
                    if path != session || !assigned.contains_key(&id) {
                        continue;
                    }
                    if member == "Deactivated" {
                        held.remove(&id);
                    } else if held.insert(id.clone()) {
                        let state = self.state.lock().unwrap();
                        if state.revision != self.revision
                            || state.paused
                            || state.edit_epoch != active.edit_epoch
                            || message.recv_position() <= resumed_at
                        {
                            continue;
                        }
                        drop(state);
                        if TalkAction::from_hotkey(&id).is_some()
                            && (message.recv_position() <= target_at
                                || active.target != (self.target)())
                        {
                            continue;
                        }
                        (self.handler)(&HotkeyId(id), active.target);
                    }
                }
                _ => {}
            }
        }
    }
}

fn shortcuts(mut results: Properties) -> Result<Shortcuts, Error> {
    results
        .remove("shortcuts")
        .and_then(|v| Shortcuts::try_from(v).ok())
        .ok_or(Error::Request)
}

fn descriptions(entries: Shortcuts, batch: &Batch) -> HashMap<String, String> {
    let mut assigned = HashMap::new();
    apply_changes(&mut assigned, entries, batch);
    assigned
}

/// ShortcutsChanged only describes changed IDs. An entry without a
/// usable trigger clears that ID. Omitted IDs keep their grants.
fn apply_changes(assigned: &mut HashMap<String, String>, entries: Shortcuts, batch: &Batch) {
    for (id, mut props) in entries {
        if !batch.iter().any(|(binding, _)| binding.id.0 == id) {
            continue;
        }
        match props
            .remove("trigger_description")
            .and_then(|value| String::try_from(value).ok())
            .filter(|text| !text.trim().is_empty())
        {
            Some(text) => {
                assigned.insert(id, text);
            }
            None => {
                assigned.remove(&id);
            }
        }
    }
}

const SYMBOL_KEYS: [(char, &str); 11] = [
    ('`', "grave"),
    ('-', "minus"),
    ('=', "equal"),
    ('[', "bracketleft"),
    (']', "bracketright"),
    ('\\', "backslash"),
    (';', "semicolon"),
    ('\'', "apostrophe"),
    (',', "comma"),
    ('.', "period"),
    ('/', "slash"),
];

fn trigger(chord: Chord) -> String {
    let accelerator = chord.accelerator();
    accelerator
        .split('+')
        .map(|name| {
            match name {
                "Ctrl" => "CTRL",
                "Shift" => "SHIFT",
                "Alt" => "ALT",
                "Super" => "LOGO",
                "Space" => "space",
                "Enter" => "Return",
                "PageUp" => "Prior",
                "PageDown" => "Next",
                "Backspace" => "BackSpace",
                key if key.len() == 1 => {
                    return SYMBOL_KEYS
                        .iter()
                        .find(|(c, _)| key.starts_with(*c))
                        .map_or_else(|| key.to_ascii_lowercase(), |(_, sym)| sym.to_string());
                }
                key => key.strip_prefix("Arrow").unwrap_or(key),
            }
            .to_owned()
        })
        .collect::<Vec<_>>()
        .join("+")
}
