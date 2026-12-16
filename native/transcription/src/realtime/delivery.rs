//! Captions and finals of a session ([`realtime_delivery.py`]): every update is shown as it
//! comes; a final is processed (translation, chatbox, logs) on a second thread, at most four
//! waiting, and its caption row is settled once with an outcome. A final not processed within
//! 2 seconds of its receipt, or one whose session or admission ended, is not delivered.
//!
//! [`realtime_delivery.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_delivery.py

use super::code::Code;
use super::events::Update;
use super::session::Session;
use crate::diagnostics::{Event, Stage};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const FINAL_WINDOW: Duration = Duration::from_secs(2);
const FINALS: usize = 4;

/// Publishes a caption payload; false when it was not shown.
pub type Publish = Arc<dyn Fn(Value) -> bool + Send + Sync>;
/// Processes a final while `current` holds, running its outputs through [`Output`];
/// `Ok(None)` when it was filtered, `Ok(Some)` the pipeline's result, `Err` a failure.
pub type Process = Arc<dyn Fn(&Update, Current, Output) -> Result<Option<Value>, ()> + Send + Sync>;
/// Runs an output of a final (`output_progress`): `action` runs only while the final may still
/// be delivered, and gives true when what it sent went out. One that went out makes the final
/// delivered, whatever comes after it (it can expire or be revoked later); while one runs, the
/// final is not settled from outside. False when it did not run or sent nothing.
pub type Output = Arc<dyn Fn(&mut dyn FnMut() -> bool) -> bool + Send + Sync>;
/// Whether a final may still be delivered (its session, its admission and its 2 seconds).
pub type Current = Arc<dyn Fn() -> bool + Send + Sync>;

/// What an update was admitted with (`admit`): where it is shown, how a final is processed,
/// and whether the admission still holds.
#[derive(Clone)]
pub struct Admission {
    pub publish: Publish,
    pub process: Process,
    pub admitted: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The final is too quiet to be speech (#1516): it is shown, and settled as not delivered
    /// with the reason "quiet" without being processed.
    pub quiet: bool,
    /// The final waits for the user to send it (#1622): it is shown, and settled as not delivered
    /// with the reason "held" without being processed. The screen puts it in the message box.
    pub held: bool,
}

/// A process-wide monotonic clock in nanoseconds, for `expires_ns`.
pub fn monotonic_ns(at: Instant) -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let start = *START.get_or_init(|| Instant::now() - Duration::from_secs(1));
    at.saturating_duration_since(start).as_nanos() as u64
}

type Item = (String, String);

fn item_key(update: &Update) -> Item {
    (update.namespace.clone(), update.item_id.clone())
}

struct Pending {
    update: Update,
    deadline: Instant,
    admission: Admission,
    shown: bool,
    /// An output is running ([`Output`]).
    output_pending: bool,
    /// An output went out: the final is delivered.
    committed: bool,
}

struct Inner {
    session: Session,
    admit: Arc<dyn Fn(&Update) -> Admission + Send + Sync>,
    on_error: Arc<dyn Fn(Code) + Send + Sync>,
    on_stopped: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    stop: AtomicBool,
    finals: Mutex<VecDeque<Item>>,
    queued: Condvar,
    pending: Mutex<HashMap<Item, Pending>>,
    terminal: Mutex<VecDeque<Item>>,
    threads: Mutex<Threads>,
    finished: Condvar,
}

/// The threads [`Delivery::start`] started, and how many of them have finished: a close waits
/// for those only. A delivery stopped before it started has none (RR-05, #1999).
#[derive(Default)]
struct Threads {
    started: usize,
    done: usize,
}

#[derive(Clone)]
pub struct Delivery {
    hidden_held: Option<Arc<dyn Fn(&Update) + Send + Sync>>,
    inner: Arc<Inner>,
}

fn payload(update: &Update) -> Value {
    let received = update.received.unwrap_or_else(Instant::now);
    json!({
        "source": update.source,
        "namespace": update.namespace,
        "item_id": update.item_id,
        "revision": update.revision,
        "state": update.state,
        "text": update.text,
        "translations": [],
        "expires_ns": monotonic_ns(received) + 2_000_000_000,
        "speakers": update.speakers,
    })
}

impl Delivery {
    pub fn new(
        session: Session,
        admit: Arc<dyn Fn(&Update) -> Admission + Send + Sync>,
        on_error: Arc<dyn Fn(Code) + Send + Sync>,
        on_stopped: Box<dyn FnOnce() + Send>,
    ) -> Delivery {
        Delivery {
            hidden_held: None,
            inner: Arc::new(Inner {
                session,
                admit,
                on_error,
                on_stopped: Mutex::new(Some(on_stopped)),
                stop: AtomicBool::new(false),
                finals: Mutex::new(VecDeque::new()),
                queued: Condvar::new(),
                pending: Mutex::new(HashMap::new()),
                terminal: Mutex::new(VecDeque::new()),
                threads: Mutex::new(Threads::default()),
                finished: Condvar::new(),
            }),
        }
    }

    /// A held final with no caption row still needs a destination for confirmation.
    /// Only the settled reason can distinguish it from expired or revoked speech.
    pub fn with_hidden_held(mut self, notify: impl Fn(&Update) + Send + Sync + 'static) -> Self {
        self.hidden_held = Some(Arc::new(notify));
        self
    }

    /// Starts the thread that reads the session's updates and the one that processes its
    /// finals. A delivery is used once, as its session is: it does not start again, nor once it
    /// was stopped, so that a stop that came first leaves nothing running (RR-05, #1999).
    pub fn start(&self) -> Result<(), Code> {
        // Counted under the lock a close reads them under: a close either sees the threads, or
        // its stop came first and nothing starts.
        let mut threads = self.inner.threads.lock().unwrap_or_else(|e| e.into_inner());
        if threads.started > 0 || self.stopping() {
            return Err(Code::RealtimeSessionSingleUse);
        }
        let reader = self.clone();
        std::thread::Builder::new()
            .name("realtime-captions".into())
            .spawn(move || reader.read())
            .map_err(|_| Code::RealtimeStartFailed)?;
        threads.started += 1;
        let translator = self.clone();
        std::thread::Builder::new()
            .name("realtime-finals".into())
            .spawn(move || translator.translate())
            .map_err(|_| Code::RealtimeStartFailed)?;
        threads.started += 1;
        Ok(())
    }

    pub fn request_stop(&self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.queued.notify_all();
        self.inner.session.request_stop();
    }

    /// Stops and waits up to `timeout` for the threads it started; true at once when it started
    /// none.
    pub fn close(&self, timeout: Duration) -> bool {
        self.request_stop();
        let deadline = Instant::now() + timeout;
        let mut threads = self.inner.threads.lock().unwrap_or_else(|e| e.into_inner());
        while threads.done < threads.started {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            threads = self.inner.finished.wait_timeout(threads, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    fn stopping(&self) -> bool {
        self.inner.stop.load(Ordering::SeqCst)
    }

    fn current(&self, update: &Update) -> bool {
        !self.stopping() && self.inner.session.is_current(&update.namespace)
    }

    fn reason(&self, update: &Update, deadline: Instant, admission: &Admission) -> Option<&'static str> {
        if !self.current(update) || !(admission.admitted)() {
            return Some("revoked");
        }
        if Instant::now() >= deadline {
            return Some("expired");
        }
        None
    }

    fn report(&self, code: Code, terminal: bool) {
        if terminal {
            self.request_stop();
        }
        (self.inner.on_error)(code);
    }

    /// `_settle`: the outcome of a final, told once on its caption row.
    fn settle(&self, update: &Update, outcome: &'static str, reason: Option<&str>, result: Option<Value>) {
        let pending = {
            let mut pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            let key = item_key(update);
            match pending.get(&key) {
                None => return,
                // An output under way decides first; the worker settles after it.
                Some(item) if item.output_pending && !item.committed => return,
                Some(_) => pending.remove(&key).expect("looked up above"),
            }
        };
        let chatbox_off = outcome == "delivered" && reason == Some("vrchat_off");
        let (mut outcome, mut reason, mut result) = (outcome, reason.map(str::to_string), result);
        if let Some(invalid) = self.reason(update, pending.deadline, &pending.admission) {
            outcome = "not_delivered";
            reason = Some(invalid.to_string());
            result = None;
        }
        let mut shown = pending.shown;
        if let Some(result) = result {
            let mut translated = payload(update);
            translated["state"] = json!("translated");
            translated["revision"] = json!(update.revision + 1);
            translated["original"] = result["original"].clone();
            translated["translations"] = result["translations"].clone();
            shown = (pending.admission.publish)(translated) || shown;
        }
        if let Some(invalid) = self.reason(update, pending.deadline, &pending.admission)
            && outcome == "delivered"
        {
            outcome = "not_delivered";
            reason = Some(invalid.to_string());
        }
        if chatbox_off && outcome == "delivered" {
            reason = Some("vrchat_off".into());
        }
        if pending.committed {
            // What went out cannot be undone by a later expiry, revocation or failure.
            outcome = "delivered";
            reason = chatbox_off.then(|| "vrchat_off".to_string());
        }
        if !shown && reason.as_deref() == Some("held")
            && let Some(notify) = &self.hidden_held
        {
            notify(update);
        }
        if shown {
            (pending.admission.publish)(json!({
                "source": update.source,
                "namespace": update.namespace,
                "item_id": update.item_id,
                "revision": update.revision + 2,
                "state": "outcome",
                "outcome": outcome,
                "reason": reason,
            }));
        }
    }

    /// `_output`: runs `action` while the final may still be delivered, and keeps whether it
    /// went out.
    fn output(&self, item: &Item, action: &mut dyn FnMut() -> bool) -> bool {
        let found = {
            let pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.get(item).map(|p| (p.update.clone(), p.deadline, p.admission.clone()))
        };
        let Some((update, deadline, admission)) = found else { return false };
        if self.reason(&update, deadline, &admission).is_some() {
            return false;
        }
        match self.inner.pending.lock().unwrap_or_else(|e| e.into_inner()).get_mut(item) {
            Some(pending) => pending.output_pending = true,
            None => return false,
        }
        /// Ends the reservation however the output ends.
        struct Running<'a>(&'a Delivery, &'a Item, bool);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                if let Some(pending) = self.0.inner.pending.lock().unwrap_or_else(|e| e.into_inner()).get_mut(self.1) {
                    pending.committed |= self.2;
                    pending.output_pending = false;
                }
            }
        }
        let mut running = Running(self, item, false);
        if self.reason(&update, deadline, &admission).is_some() {
            return false;
        }
        running.2 = action();
        running.2
    }

    fn settle_invalid(&self) {
        let items: Vec<Update> =
            self.inner.pending.lock().unwrap_or_else(|e| e.into_inner()).values().map(|p| p.update.clone()).collect();
        for update in items {
            let reason = {
                let pending = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
                let Some(item) = pending.get(&item_key(&update)) else { continue };
                let (deadline, admission) = (item.deadline, item.admission.clone());
                drop(pending);
                self.reason(&update, deadline, &admission)
            };
            if let Some(reason) = reason {
                self.settle(&update, "not_delivered", Some(reason), None);
            }
        }
    }

    fn finish(&self) {
        self.inner.threads.lock().unwrap_or_else(|e| e.into_inner()).done += 1;
        self.inner.finished.notify_all();
    }

    fn read(&self) {
        while !self.stopping() {
            self.settle_invalid();
            let Some(update) = self.inner.session.pop_update(Duration::from_millis(50)) else {
                if matches!(self.inner.session.state(), "failed" | "closed" | "stopping") {
                    self.request_stop();
                }
                continue;
            };
            if !self.current(&update) || self.inner.terminal.lock().unwrap_or_else(|e| e.into_inner()).contains(&item_key(&update)) {
                continue;
            }
            let received = update.received.unwrap_or_else(Instant::now);
            let deadline = received + FINAL_WINDOW;
            let expired = Instant::now() >= deadline;
            let empty_final = update.is_final && update.text.trim().is_empty();
            let mut shown_payload = payload(&update);
            if expired || empty_final {
                shown_payload["state"] = json!("discarded");
                shown_payload["text"] = json!("");
            }
            if update.is_final || update.state == "discarded" || expired {
                let mut terminal = self.inner.terminal.lock().unwrap_or_else(|e| e.into_inner());
                terminal.push_back(item_key(&update));
                if terminal.len() > 256 {
                    terminal.pop_front();
                }
            }
            let admission = (self.inner.admit)(&update);
            let shown = (admission.publish)(shown_payload);
            if update.is_final && !expired && !empty_final {
                self.inner.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(
                    item_key(&update),
                    Pending {
                        update: update.clone(),
                        deadline,
                        admission: admission.clone(),
                        shown,
                        output_pending: false,
                        committed: false,
                    },
                );
                if let Some(reason) = self.reason(&update, deadline, &admission) {
                    self.settle(&update, "not_delivered", Some(reason), None);
                    continue;
                }
                if self.inner.session.uses_caption_child() {
                    self.settle(&update, "not_delivered", Some("captions_only"), None);
                    continue;
                }
                if admission.quiet {
                    self.settle(&update, "not_delivered", Some("quiet"), None);
                    continue;
                }
                if admission.held {
                    self.settle(&update, "not_delivered", Some("held"), None);
                    continue;
                }
                let mut finals = self.inner.finals.lock().unwrap_or_else(|e| e.into_inner());
                if finals.len() >= FINALS {
                    drop(finals);
                    self.settle(&update, "failed", Some("queue_full"), None);
                    self.report(Code::RealtimeFinalQueueFull, true);
                    continue;
                }
                finals.push_back(item_key(&update));
                drop(finals);
                self.inner.queued.notify_all();
            }
        }
        self.settle_invalid();
        if let Some(stopped) = self.inner.on_stopped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            stopped();
        }
        self.finish();
    }

    fn translate(&self) {
        loop {
            let item = {
                let mut finals = self.inner.finals.lock().unwrap_or_else(|e| e.into_inner());
                while finals.is_empty() && !self.stopping() {
                    finals = self.inner.queued.wait_timeout(finals, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
                }
                if self.stopping() {
                    break;
                }
                finals.pop_front()
            };
            let Some(item) = item else { continue };
            let Some((update, deadline, admission)) = self
                .inner
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&item)
                .map(|p| (p.update.clone(), p.deadline, p.admission.clone()))
            else {
                continue;
            };
            let delivery = self.clone();
            let (guarded, still_admitted) = (update.clone(), admission.admitted.clone());
            let current: Current =
                Arc::new(move || delivery.current(&guarded) && (still_admitted)() && Instant::now() < deadline);
            let received = update.received.unwrap_or_else(Instant::now);
            let queue_ms = received.elapsed().as_secs_f64() * 1000.0;
            if let Some(diagnostics) = self.inner.session.diagnostics() {
                diagnostics.record(
                    update.source,
                    Event::RealtimeDelivery,
                    &[(Stage::RealtimeQueue, queue_ms)],
                    Some(format!("[ASR-queue][{}] realtime wait={queue_ms:.1}ms", update.source)),
                    false,
                );
            }
            if !current() {
                self.settle(&update, "not_delivered", None, None);
                continue;
            }
            self.process(&update, &admission, current);
            if let Some(diagnostics) = self.inner.session.diagnostics() {
                let total_ms = received.elapsed().as_secs_f64() * 1000.0;
                diagnostics.record(
                    update.source,
                    Event::RealtimeProcessed,
                    &[(Stage::RealtimeTotal, total_ms)],
                    Some(format!("[latency][{}] realtime delivery={total_ms:.1}ms queue={queue_ms:.1}ms", update.source)),
                    false,
                );
            }
        }
        if let Some(diagnostics) = self.inner.session.diagnostics() {
            diagnostics.flush(Some(self.inner.session.source().as_str()), "stop");
        }
        self.finish();
    }

    /// Runs the message pipeline on a final and settles its caption with the outcome.
    fn process(&self, update: &Update, admission: &Admission, current: Current) {
        let (delivery, item) = (self.clone(), item_key(update));
        let output: Output = Arc::new(move |action: &mut dyn FnMut() -> bool| delivery.output(&item, action));
        match (admission.process)(update, current.clone(), output) {
            Ok(None) => self.settle(update, "not_delivered", Some("filtered"), None),
            Ok(Some(result)) => {
                let outcome = match result["delivery_outcome"].as_str() {
                    Some("failed") => "failed",
                    Some("not_delivered") => "not_delivered",
                    _ => "delivered",
                };
                let reason = result["delivery_reason"].as_str().map(str::to_string);
                let result = (outcome != "failed").then_some(result);
                self.settle(update, outcome, reason.as_deref(), result);
            }
            Err(()) => {
                self.settle(update, "failed", Some("processing_failed"), None);
                if current() {
                    self.report(Code::RealtimeFinalFailed, false);
                }
            }
        }
    }
}
