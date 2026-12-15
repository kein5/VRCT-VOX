//! One project stop owns a delivery epoch and all the replies required for that epoch.
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use super::{
    CoreLink, RequestSlot, Shared,
    talk_ai::{Phase, Snapshot},
};

pub struct ProjectStop {
    origin: Weak<Shared>,
    epoch: u64,
    pending: Vec<RequestSlot>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StopProgress {
    Waiting,
    Failed,
    Confirmed(u64),
}

impl CoreLink {
    /// Some of these stops answer inside send. Do not hold the realtime state lock.
    pub(crate) fn stop_project_outputs(&self) -> ProjectStop {
        let epoch = self.backend().core().revoke_delivery();
        let mut pending = Vec::new();
        let mut stop = |endpoint| {
            let mut slot = RequestSlot::new();
            slot.send(self, endpoint, None);
            pending.push(slot);
        };
        // A live session owns its stop and any late start replies, including consent.
        if !self.stop_talk_ai() {
            stop("/set/disable/talk_ai");
        }
        stop("/set/disable/transcription_receive");
        stop("/set/disable/ocr_capture");
        stop("/run/stop_direct_voice");
        stop("/run/disable_tts");
        stop("/set/disable/translation");
        ProjectStop {
            origin: Arc::downgrade(&self.shared),
            epoch,
            pending,
        }
    }
}

impl ProjectStop {
    pub(crate) const TIMEOUT: Duration = Duration::from_secs(10);

    pub(crate) fn poll(
        &mut self,
        link: &CoreLink,
        deadline: Instant,
        talk: &Snapshot,
    ) -> StopProgress {
        let stopping = talk.phase == Phase::Stopping;
        if (stopping && talk.error.is_some())
            || !self.current(
                &link.shared,
                link.backend().core().delivery_epoch(),
                Instant::now(),
                deadline,
            )
        {
            return StopProgress::Failed;
        }
        match self.replies(&link.shared) {
            StopProgress::Confirmed(_) if stopping => StopProgress::Waiting,
            progress => progress,
        }
    }

    fn current(&self, shared: &Arc<Shared>, epoch: u64, now: Instant, deadline: Instant) -> bool {
        std::ptr::eq(self.origin.as_ptr(), Arc::as_ptr(shared))
            && self.epoch == epoch
            && now < deadline
    }

    fn replies(&mut self, shared: &Arc<Shared>) -> StopProgress {
        let mut failed = false;
        self.pending
            .retain_mut(|slot| match slot.poll_shared(shared) {
                Some(reply) => {
                    failed |= reply.outcome.is_err();
                    false
                }
                None => true,
            });
        if failed {
            StopProgress::Failed
        } else if self.pending.is_empty() {
            StopProgress::Confirmed(self.epoch)
        } else {
            StopProgress::Waiting
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{
        Changed, Slices,
        tests::{change, line},
    };
    use serde_json::json;

    fn stop(shared: &Arc<Shared>) -> ProjectStop {
        ProjectStop {
            origin: Arc::downgrade(shared),
            epoch: 7,
            pending: Vec::new(),
        }
    }

    #[test]
    fn only_the_original_link_and_epoch_before_ten_seconds_can_confirm() {
        let shared = Arc::new(Shared::new(0));
        let stop = stop(&shared);
        let start = Instant::now();
        let deadline = start + ProjectStop::TIMEOUT;
        assert!(stop.current(&shared, 7, start + Duration::from_millis(9999), deadline));
        assert!(!stop.current(&shared, 7, start + Duration::from_secs(10), deadline));
        assert!(!stop.current(&shared, 8, start, deadline));
        assert!(!stop.current(&Arc::new(Shared::new(0)), 7, start, deadline));
    }

    #[test]
    fn an_immediate_reply_does_not_cover_a_pending_or_refused_stop() {
        let shared = Arc::new(Shared::new(0));
        let mut stop = stop(&shared);
        let ids = ["/run/disable_tts", "/set/disable/translation"].map(|path| {
            let (id, _) = shared.begin(path);
            stop.pending.push(RequestSlot {
                latest: Some((Arc::downgrade(&shared), id)),
                ..RequestSlot::new()
            });
            (path, id)
        });
        for (index, (path, id)) in ids.into_iter().enumerate() {
            let status = if index == 0 { 200 } else { 409 };
            let answer = line(status, path, json!({}), Some(id.wire()));
            shared.observe(&change(
                index as u64 + 1,
                Changed::NOTHING,
                &Slices::default(),
                Some(answer),
            ));
            let expected = if index == 0 {
                StopProgress::Waiting
            } else {
                StopProgress::Failed
            };
            assert_eq!(stop.replies(&shared), expected);
        }
    }
}
