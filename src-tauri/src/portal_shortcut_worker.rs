//! Portal lifecycle policy, independent of Tauri and D-Bus. The adapter owns
//! Request/Session cleanup; this worker owns admission, deadlines and retries.
#[cfg(test)]
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
#[cfg(test)]
use std::task::Poll;
pub use astarot_platform::wait::wait_until;
use std::time::{Duration, Instant};

use crate::code::Code;

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Operation {
    generation: u64,
    latest: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
    pub deadline: Instant,
    timeout: Duration,
}

impl Operation {
    /// A newer bind was submitted after this one.
    fn superseded(&self) -> bool {
        self.latest.load(Ordering::Acquire) != self.generation
    }

    /// The same generation with a fresh deadline and cancel flag: a newer bind still cancels it.
    fn renewed(&self) -> Self {
        Self {
            generation: self.generation, latest: self.latest.clone(), cancelled: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + self.timeout, timeout: self.timeout,
        }
    }

    pub fn check(&self) -> Result<(), Code> {
        if Instant::now() >= self.deadline {
            Err(Code::PortalTimeout)
        } else if self.cancelled.load(Ordering::Acquire) || self.latest.load(Ordering::Acquire) != self.generation {
            Err(Code::PortalCancelled)
        } else {
            Ok(())
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub fn wait<F: Future>(&self, future: F) -> Result<F::Output, Code> {
        wait_until(self.deadline, || self.check(), future)
    }
}

impl From<astarot_platform::wait::Timeout> for Code {
    fn from(_: astarot_platform::wait::Timeout) -> Self { Code::PortalTimeout }
}

pub struct Job<B, A> {
    pub binding: B,
    pub operation: Operation,
    reply: mpsc::Sender<Result<A, Code>>,
}

/// Cancels on caller timeout or when the invoking task is dropped.
pub struct Ticket<A> {
    pub operation: Operation,
    result: mpsc::Receiver<Result<A, Code>>,
}
impl<A> Ticket<A> {
    pub fn receive(&self) -> Result<A, Code> {
        self.result.recv_timeout(self.operation.deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| Code::PortalTimeout)?
    }
}
impl<A> Drop for Ticket<A> {
    fn drop(&mut self) { self.operation.cancel(); }
}

pub struct Mailbox<B, A> {
    latest: Arc<AtomicU64>,
    pending: Mutex<Option<Job<B, A>>>,
    ready: Condvar,
}
impl<B, A> Default for Mailbox<B, A> {
    fn default() -> Self {
        Self { latest: Arc::new(AtomicU64::new(0)), pending: Mutex::new(None), ready: Condvar::new() }
    }
}
impl<B, A> Mailbox<B, A> {
    pub fn submit(&self, binding: B, timeout: Duration) -> Ticket<A> {
        let (reply, result) = mpsc::channel();
        let mut pending = self.pending.lock().unwrap();
        let operation = Operation {
            generation: self.latest.fetch_add(1, Ordering::AcqRel) + 1,
            latest: self.latest.clone(), cancelled: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + timeout, timeout,
        };
        if let Some(old) = pending.replace(Job { binding, operation: operation.clone(), reply }) {
            let _ = old.reply.send(Err(Code::PortalCancelled));
        }
        self.ready.notify_one();
        Ticket { operation, result }
    }

    pub fn next(&self) -> Job<B, A> {
        let mut pending = self.pending.lock().unwrap();
        loop {
            if let Some(job) = pending.take() { return job; }
            pending = self.ready.wait(pending).unwrap();
        }
    }
}

pub trait Backend {
    type Binding: Clone + Eq;
    type Assigned: Clone;
    fn alive(&self) -> bool;
    fn bind(&mut self, binding: &Self::Binding, operation: &Operation) -> Result<Self::Assigned, Code>;
    /// Close the current request/session and retire the connection/listener.
    fn close(&mut self);
}

/// What became of the keys in force before a bind that failed (Issue #423).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Restore {
    /// Nothing to do: no key was in force, or a newer bind took over and decides what is bound.
    NotNeeded,
    /// They are in force again.
    Restored,
    /// They could not be bound again either (the code): no key works until the next bind.
    Failed(Code),
}

/// What a processed bind came to. Its caller has had the bind's own result already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Processed {
    Bound,
    Failed(Restore),
}

pub struct Worker<P: Backend> {
    portal: Option<P>,
    bound: Option<(P::Binding, P::Assigned)>,
    retry: Option<(Instant, Code)>,
    backoff: Duration,
}
impl<P: Backend> Default for Worker<P> {
    fn default() -> Self {
        Self { portal: None, bound: None, retry: None, backoff: RETRY_MIN }
    }
}
impl<P: Backend> Worker<P> {
    fn invalidate(&mut self) {
        self.bound = None;
        if let Some(mut portal) = self.portal.take() { portal.close(); }
    }

    pub fn process(&mut self, job: Job<P::Binding, P::Assigned>, open: impl Fn(&Operation) -> Result<P, Code>) -> Processed {
        let previous = self.bound.clone();
        let result = self.attempt(&job.binding, &job.operation, &open);
        let failed = result.is_err();
        let _ = job.reply.send(result);
        if failed {
            Processed::Failed(self.restore(previous, &job.operation, &open))
        } else {
            Processed::Bound
        }
    }

    fn attempt(&mut self, binding: &P::Binding, operation: &Operation, open: &impl Fn(&Operation) -> Result<P, Code>) -> Result<P::Assigned, Code> {
        let result = self.bind(binding, operation, open);
        // Admission can change even after the adapter returns success.
        match operation.check() {
            Ok(()) => result,
            Err(code) => { self.invalidate(); Err(code) }
        }
    }

    /// The adapter closes the session in force before it makes the new one, so a bind that is
    /// cancelled in the desktop's dialog, times out or fails leaves no key at all, the unchanged
    /// ones included (Issue #423). Bind what was in force before again. A newer bind replaces
    /// both, so a superseded one restores nothing, and that newer bind cancels a restore too.
    /// A failed attempt leaves nothing bound, so the keys before are always bound anew.
    ///
    /// The restore asks nothing again: a desktop shows its dialog only for actions it has not
    /// seen, and these are the ones the last successful bind had (KDE Plasma 6.8 and GNOME 51,
    /// Issue #561). Binding in a new session before the old one closes is not an option: KDE turns
    /// an action's keys off when either of two sessions that hold it closes.
    ///
    /// Answers whether the keys in force before are again, so that the user can be told when
    /// they are not (Issue #561): then no key works until the next bind.
    fn restore(&mut self, previous: Option<(P::Binding, P::Assigned)>, failed: &Operation, open: &impl Fn(&Operation) -> Result<P, Code>) -> Restore {
        let Some((binding, _)) = previous else { return Restore::NotNeeded };
        if failed.superseded() {
            return Restore::NotNeeded;
        }
        let renewed = failed.renewed();
        match self.attempt(&binding, &renewed, open) {
            Ok(_) => Restore::Restored,
            Err(_) if renewed.superseded() => Restore::NotNeeded,
            Err(code) => Restore::Failed(code),
        }
    }

    fn bind(&mut self, binding: &P::Binding, operation: &Operation, open: &impl Fn(&Operation) -> Result<P, Code>) -> Result<P::Assigned, Code> {
        operation.check()?;
        if self.portal.as_ref().is_some_and(|portal| !portal.alive()) { self.invalidate(); }
        if self.portal.is_none() {
            if let Some((until, code)) = &self.retry {
                if Instant::now() < *until { return Err(*code); }
            }
            match open(operation) {
                Ok(portal) => {
                    self.portal = Some(portal);
                    self.retry = None;
                    self.backoff = RETRY_MIN;
                }
                Err(code) => {
                    // A later deliberate bind may reconnect; never retry on a timer.
                    if operation.check().is_ok() {
                        self.retry = Some((Instant::now() + self.backoff, code));
                        self.backoff = (self.backoff * 2).min(RETRY_MAX);
                    }
                    return Err(code);
                }
            }
        }
        operation.check()?;
        if let Some((previous, assigned)) = &self.bound {
            if previous == binding { return Ok(assigned.clone()); }
        }
        self.bound = None;
        let result = self.portal.as_mut().unwrap().bind(binding, operation);
        operation.check()?;
        match result {
            Ok(assigned) if self.portal.as_ref().unwrap().alive() => {
                self.bound = Some((binding.clone(), assigned.clone()));
                Ok(assigned)
            }
            result => {
                self.invalidate();
                result.and(Err(Code::PortalUnavailable))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::poll_fn;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct FakeState {
        opens: AtomicUsize,
        binds: AtomicUsize,
        applied: AtomicUsize,
        closed_requests: AtomicUsize,
        closed_sessions: AtomicUsize,
        alive: AtomicBool,
        /// A binding the desktop refuses, as when its dialog is cancelled (0: none).
        refused: std::sync::atomic::AtomicU32,
        /// The desktop refuses every binding.
        refuses_all: AtomicBool,
    }
    #[derive(Clone, Copy)]
    enum Response { Ready, Pending, Cancel, Expire, Supersede }
    struct FakePortal {
        state: Arc<FakeState>,
        response: Response,
        request: bool,
        session: bool,
    }
    impl FakePortal {
        fn open(state: &Arc<FakeState>, response: Response) -> Self {
            state.opens.fetch_add(1, Ordering::Relaxed);
            state.alive.store(true, Ordering::Release);
            Self { state: state.clone(), response, request: false, session: false }
        }
    }
    impl Backend for FakePortal {
        type Binding = u32;
        type Assigned = u32;
        fn alive(&self) -> bool { self.state.alive.load(Ordering::Acquire) }
        fn bind(&mut self, binding: &u32, operation: &Operation) -> Result<u32, Code> {
            self.state.binds.fetch_add(1, Ordering::Relaxed);
            self.request = true;
            self.session = true;
            match self.response {
                Response::Ready => operation.wait(std::future::ready(()))?,
                Response::Pending => operation.wait(std::future::pending::<()>())?,
                Response::Cancel => operation.wait(poll_fn(|_| {
                    operation.cancel();
                    Poll::Ready(())
                }))?,
                Response::Expire => operation.wait(poll_fn(|_| {
                    std::thread::sleep(operation.deadline.saturating_duration_since(Instant::now()));
                    Poll::Ready(())
                }))?,
                Response::Supersede => operation.wait(poll_fn(|_| {
                    operation.latest.fetch_add(1, Ordering::AcqRel);
                    Poll::Ready(())
                }))?,
            }
            // Mirrors the adapter's mutation boundary after the portal response.
            operation.check()?;
            if self.state.refused.load(Ordering::Relaxed) == *binding || self.state.refuses_all.load(Ordering::Relaxed) {
                // The adapter closed the old session first and closes the refused request itself.
                self.request = false;
                return Err(Code::PortalCancelled);
            }
            self.request = false;
            self.state.applied.fetch_add(1, Ordering::Relaxed);
            Ok(*binding)
        }
        fn close(&mut self) {
            if self.request { self.state.closed_requests.fetch_add(1, Ordering::Relaxed); }
            if self.session { self.state.closed_sessions.fetch_add(1, Ordering::Relaxed); }
            self.request = false;
            self.session = false;
        }
    }

    fn abandoned(response: Response, expected: Code) {
        let jobs = Mailbox::default();
        let ticket = jobs.submit(1, Duration::from_millis(20));
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let job = jobs.next();
        worker.process(job, |_| Ok(FakePortal::open(&state, response)));
        // Inspect the delivered result directly: the caller deadline has elapsed.
        assert_eq!(ticket.result.try_recv().unwrap(), Err(expected));
        assert_eq!(state.closed_requests.load(Ordering::Relaxed), 1);
        assert_eq!(state.closed_sessions.load(Ordering::Relaxed), 1);
        assert_eq!(state.applied.load(Ordering::Relaxed), 0);
        assert!(worker.bound.is_none());
        assert!(worker.portal.is_none());
    }

    #[test]
    fn deadline_closes_unanswered_request_and_session() { abandoned(Response::Pending, Code::PortalTimeout); }
    #[test]
    fn caller_cancellation_closes_request_and_session() { abandoned(Response::Cancel, Code::PortalCancelled); }
    #[test]
    fn response_arriving_at_deadline_cannot_apply_binding() { abandoned(Response::Expire, Code::PortalTimeout); }
    #[test]
    fn superseded_response_cannot_apply_binding() { abandoned(Response::Supersede, Code::PortalCancelled); }

    #[test]
    fn mailbox_keeps_only_newest_pending_job_and_cancels_active_generation() {
        let jobs = Mailbox::<u32, u32>::default();
        let active = jobs.submit(1, Duration::from_secs(1));
        let job = jobs.next();
        let second = jobs.submit(2, Duration::from_secs(1));
        let third = jobs.submit(3, Duration::from_secs(1));
        assert_eq!(second.receive(), Err(Code::PortalCancelled));
        assert_eq!(job.operation.check(), Err(Code::PortalCancelled));
        assert_eq!(jobs.next().binding, 3);
        assert!(jobs.pending.lock().unwrap().is_none());
        drop((active, third));
    }

    #[test]
    fn expired_pending_job_does_not_open_portal() {
        let jobs = Mailbox::<u32, u32>::default();
        let ticket = jobs.submit(1, Duration::ZERO);
        let mut worker = Worker::<FakePortal>::default();
        worker.process(jobs.next(), |_| panic!("expired generation must not open"));
        assert_eq!(ticket.result.try_recv().unwrap(), Err(Code::PortalTimeout));
    }

    /// A job dropped without an answer (its worker thread ended) is not waited for until its
    /// deadline: the caller hears at once.
    #[test]
    fn a_job_dropped_unanswered_ends_its_callers_wait_at_once() {
        let jobs = Mailbox::<u32, u32>::default();
        let ticket = jobs.submit(1, Duration::from_secs(60));
        drop(jobs.next());
        assert_eq!(ticket.receive(), Err(Code::PortalTimeout));
        assert!(Instant::now() < ticket.operation.deadline);
    }

    /// The worker asks for its next job, here as good as always before there is one, and waits
    /// for it; it gets the job submitted after it asked. Should the job come first, it takes it
    /// at once, which the test accepts too: nothing here waits for a set time.
    #[test]
    fn the_worker_waits_for_a_job_submitted_after_it_asked() {
        let jobs = Arc::new(Mailbox::<u32, u32>::default());
        let (asking, asked) = mpsc::channel();
        let worker = {
            let jobs = Arc::clone(&jobs);
            std::thread::spawn(move || {
                asking.send(()).unwrap();
                jobs.next().binding
            })
        };
        asked.recv().unwrap();
        let _ticket = jobs.submit(7, Duration::from_secs(60));
        assert_eq!(worker.join().unwrap(), 7);
    }

    /// A connection that failed after its bind was given up does not hold back the next bind:
    /// only the failure of a bind that is still wanted starts the wait before connecting again.
    #[test]
    fn a_failed_connection_for_an_abandoned_bind_does_not_hold_back_the_next() {
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let abandoned = jobs.submit(1, Duration::from_secs(60));
        let processed = worker.process(jobs.next(), |operation| {
            operation.cancel();
            Err::<FakePortal, _>(Code::PortalUnavailable)
        });
        assert_eq!(processed, Processed::Failed(Restore::NotNeeded));
        assert_eq!(abandoned.receive(), Err(Code::PortalCancelled));
        assert!(worker.retry.is_none());
        assert_eq!(worker.backoff, RETRY_MIN);
        let next = jobs.submit(2, Duration::from_secs(60));
        assert_eq!(worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready))), Processed::Bound);
        assert_eq!(next.receive(), Ok(2));
        assert_eq!(state.opens.load(Ordering::Relaxed), 1);
    }

    /// A newer bind that comes while the keys in force before are bound again decides what is
    /// bound: the restore it overtook reports nothing, so the main window is not told that no key
    /// works.
    #[test]
    fn a_restore_overtaken_by_a_newer_bind_reports_nothing() {
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let first = jobs.submit(1, Duration::from_secs(60));
        worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready)));
        assert_eq!(first.receive(), Ok(1));
        // The change is refused, and the newer bind arrives while the first set is bound again.
        state.refused.store(2, Ordering::Relaxed);
        let changed = jobs.submit(2, Duration::from_secs(60));
        let processed = worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Supersede)));
        assert_eq!(processed, Processed::Failed(Restore::NotNeeded));
        assert_eq!(changed.receive(), Err(Code::PortalCancelled));
        assert!(worker.bound.is_none());
    }

    /// A connection lost while the desktop bound the keys keeps nothing: the bind fails, and the
    /// next one connects again.
    #[test]
    fn a_connection_lost_during_the_bind_keeps_nothing() {
        struct LostPortal;
        impl Backend for LostPortal {
            type Binding = u32;
            type Assigned = u32;
            fn alive(&self) -> bool { false }
            fn bind(&mut self, binding: &u32, _: &Operation) -> Result<u32, Code> { Ok(*binding) }
            fn close(&mut self) {}
        }
        let jobs = Mailbox::default();
        let mut worker = Worker::default();
        let ticket = jobs.submit(1, Duration::from_secs(60));
        assert_eq!(worker.process(jobs.next(), |_| Ok(LostPortal)), Processed::Failed(Restore::NotNeeded));
        assert_eq!(ticket.receive(), Err(Code::PortalUnavailable));
        assert!(worker.bound.is_none());
        assert!(worker.portal.is_none());
    }

    #[test]
    fn dropping_caller_cancels_its_operation() {
        let jobs = Mailbox::<u32, u32>::default();
        let ticket = jobs.submit(1, Duration::from_secs(1));
        let job = jobs.next();
        drop(ticket);
        assert_eq!(job.operation.check(), Err(Code::PortalCancelled));
    }

    #[test]
    fn failed_open_resets_and_deliberate_retry_reconnects_after_bounded_backoff() {
        let jobs = Mailbox::<u32, u32>::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let mut waits = Vec::new();
        for _ in 0..6 {
            let ticket = jobs.submit(1, Duration::from_secs(1));
            waits.push(worker.backoff);
            worker.process(jobs.next(), |_| {
                state.opens.fetch_add(1, Ordering::Relaxed);
                Err::<FakePortal, _>(Code::PortalUnavailable)
            });
            assert_eq!(ticket.receive(), Err(Code::PortalUnavailable));
            assert!(worker.portal.is_none());
            assert!(worker.backoff <= RETRY_MAX);
            let quick_retry = jobs.submit(1, Duration::from_secs(1));
            worker.process(jobs.next(), |_| panic!("cooldown must not reopen"));
            assert_eq!(quick_retry.receive(), Err(Code::PortalUnavailable));
            // Move the clock boundary without a real retry timer or long sleep.
            worker.retry.as_mut().unwrap().0 = Instant::now();
        }
        assert_eq!(state.opens.load(Ordering::Relaxed), 6);
        // The wait each failure sets before the next connection: 0.25 s, then twice the last, up to 2 s.
        let ms = Duration::from_millis;
        assert_eq!(waits, [ms(250), ms(500), ms(1000), ms(2000), ms(2000), ms(2000)]);
        let retry = jobs.submit(1, Duration::from_secs(1));
        worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready)));
        assert_eq!(retry.receive(), Ok(1));
        assert_eq!(state.opens.load(Ordering::Relaxed), 7);
        assert!(worker.retry.is_none());
        assert_eq!(worker.backoff, RETRY_MIN);
    }

    #[test]
    fn closed_session_or_lost_connection_invalidates_cached_binding() {
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        for (index, expected_binds) in [1, 1, 2].into_iter().enumerate() {
            let ticket = jobs.submit(42, Duration::from_secs(1));
            worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready)));
            assert_eq!(ticket.receive(), Ok(42));
            assert_eq!(state.binds.load(Ordering::Relaxed), expected_binds);
            if index == 1 { state.alive.store(false, Ordering::Release); }
        }
        assert_eq!(state.opens.load(Ordering::Relaxed), 2);
        assert_eq!(state.closed_sessions.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_refused_bind_binds_the_previous_shortcuts_again() {
        // Issue #423: a change cancelled in the desktop's dialog must not take every key away.
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let open = |_: &Operation| Ok(FakePortal::open(&state, Response::Ready));
        let first = jobs.submit(1, Duration::from_secs(1));
        worker.process(jobs.next(), open);
        assert_eq!(first.receive(), Ok(1));
        state.refused.store(2, Ordering::Relaxed);
        let changed = jobs.submit(2, Duration::from_secs(1));
        assert_eq!(worker.process(jobs.next(), open), Processed::Failed(Restore::Restored));
        assert_eq!(changed.receive(), Err(Code::PortalCancelled), "the caller still learns it failed");
        assert_eq!(state.binds.load(Ordering::Relaxed), 3, "the first set is bound again");
        assert_eq!(worker.bound.as_ref().map(|(binding, _)| *binding), Some(1));
        assert!(worker.portal.is_some());
        // The same set asked for again is in force: nothing is bound twice.
        let again = jobs.submit(1, Duration::from_secs(1));
        worker.process(jobs.next(), open);
        assert_eq!(again.receive(), Ok(1));
        assert_eq!(state.binds.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_timed_out_bind_binds_the_previous_shortcuts_again() {
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let first = jobs.submit(1, Duration::from_millis(200));
        worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready)));
        assert_eq!(first.receive(), Ok(1));
        // The bind of the new set never answers; the deadline ends it and closes the portal.
        worker.portal.as_mut().unwrap().response = Response::Pending;
        let changed = jobs.submit(2, Duration::from_millis(200));
        assert_eq!(worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready))), Processed::Failed(Restore::Restored));
        assert_eq!(changed.receive(), Err(Code::PortalTimeout));
        assert_eq!(state.opens.load(Ordering::Relaxed), 2, "a new connection binds the first set");
        assert_eq!(worker.bound.as_ref().map(|(binding, _)| *binding), Some(1));
    }

    #[test]
    fn a_superseded_bind_restores_nothing() {
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let first = jobs.submit(1, Duration::from_secs(1));
        worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready)));
        assert_eq!(first.receive(), Ok(1));
        worker.portal.as_mut().unwrap().response = Response::Supersede;
        let changed = jobs.submit(2, Duration::from_secs(1));
        assert_eq!(worker.process(jobs.next(), |_| Ok(FakePortal::open(&state, Response::Ready))), Processed::Failed(Restore::NotNeeded));
        assert_eq!(changed.receive(), Err(Code::PortalCancelled));
        // The newer bind does the work: the first set is not bound again in between.
        assert_eq!(state.binds.load(Ordering::Relaxed), 2);
        assert!(worker.bound.is_none());
    }

    #[test]
    fn a_bind_whose_previous_shortcuts_cannot_be_bound_again_says_so() {
        // Issue #561: the change is refused and the desktop refuses the first set too, so no key
        // works until the next bind; the main window is told.
        let jobs = Mailbox::default();
        let state = Arc::new(FakeState::default());
        let mut worker = Worker::default();
        let open = |_: &Operation| Ok(FakePortal::open(&state, Response::Ready));
        let first = jobs.submit(1, Duration::from_secs(1));
        assert_eq!(worker.process(jobs.next(), open), Processed::Bound);
        assert_eq!(first.receive(), Ok(1));
        state.refuses_all.store(true, Ordering::Relaxed);
        let changed = jobs.submit(2, Duration::from_secs(1));
        assert_eq!(worker.process(jobs.next(), open), Processed::Failed(Restore::Failed(Code::PortalCancelled)));
        assert_eq!(changed.receive(), Err(Code::PortalCancelled));
        assert_eq!(state.binds.load(Ordering::Relaxed), 3, "the first set was not tried again");
        assert!(worker.bound.is_none());

        // A first bind that fails has nothing to restore.
        let jobs = Mailbox::default();
        let mut worker = Worker::default();
        let refused = jobs.submit(3, Duration::from_secs(1));
        assert_eq!(worker.process(jobs.next(), open), Processed::Failed(Restore::NotNeeded));
        assert_eq!(refused.receive(), Err(Code::PortalCancelled));
    }

    #[test]
    fn worker_rejects_success_returned_by_adapter_after_cancellation() {
        struct LatePortal;
        impl Backend for LatePortal {
            type Binding = u32;
            type Assigned = u32;
            fn alive(&self) -> bool { true }
            fn bind(&mut self, binding: &u32, operation: &Operation) -> Result<u32, Code> {
                operation.cancel();
                Ok(*binding)
            }
            fn close(&mut self) {}
        }
        let jobs = Mailbox::default();
        let ticket = jobs.submit(1, Duration::from_secs(1));
        let mut worker = Worker::default();
        worker.process(jobs.next(), |_| Ok(LatePortal));
        assert_eq!(ticket.receive(), Err(Code::PortalCancelled));
        assert!(worker.bound.is_none());
    }
}
