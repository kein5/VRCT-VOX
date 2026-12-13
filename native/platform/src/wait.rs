//! Run asynchronous work on a dedicated worker with a deadline and cancellation.
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

const CANCEL_POLL: Duration = Duration::from_millis(25);

#[derive(Debug)]
pub struct Timeout;

struct ThreadWake(std::thread::Thread);
impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Drive zbus's runtime-independent futures on the dedicated worker. Never
/// block in a D-Bus iterator: cancellation is checked even without a signal.
pub fn wait_until<F: Future, E: From<Timeout>>(
    deadline: Instant,
    check: impl Fn() -> Result<(), E>,
    future: F,
) -> Result<F::Output, E> {
    let waker = Waker::from(Arc::new(ThreadWake(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        check()?;
        if Instant::now() >= deadline {
            return Err(Timeout.into());
        }
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            check()?;
            if Instant::now() >= deadline {
                return Err(Timeout.into());
            }
            return Ok(value);
        }
        std::thread::park_timeout(
            CANCEL_POLL.min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}
