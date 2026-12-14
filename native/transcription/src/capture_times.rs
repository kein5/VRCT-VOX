//! Device callbacks can stop during silence without closing the capture. Frame
//! positions advance only when audio arrives, whereas the capture clock keeps going.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct CaptureTimes {
    blocks: VecDeque<(u64, Instant)>,
    pub frames: u64,
    /// The earliest frame still needed by an outstanding recognition request.
    pub retain_from: Option<u64>,
}

impl CaptureTimes {
    pub fn push(&mut self, count: u64, first: Instant, history_frames: u64) {
        if count == 0 {
            return;
        }
        self.blocks.push_back((self.frames, first));
        self.frames += count;
        let oldest = self.frames.saturating_sub(history_frames).min(self.retain_from.unwrap_or(u64::MAX));
        while self.blocks.get(1).is_some_and(|(at, _)| *at <= oldest) {
            self.blocks.pop_front();
        }
    }

    pub fn interval(&self, start: u64, end: u64, rate: u32) -> Option<(Instant, Instant)> {
        if start >= end || end > self.frames {
            return None;
        }
        // At a discontinuity the start belongs to the next block and the
        // exclusive end belongs to the previous block.
        let at = |index: u64, boundary: u64| {
            let i = self.blocks.partition_point(|(frame, _)| *frame <= index);
            let (base, first) = self.blocks[i.checked_sub(1)?];
            first.checked_add(Duration::from_secs_f64((boundary - base) as f64 / f64::from(rate)))
        };
        let from = at(start, start)?;
        let to = at(end - 1, end)?;
        (from < to).then_some((from, to))
    }

    pub fn from_end(&self, speech: (u64, u64), rate: u32) -> Option<(Instant, Instant)> {
        self.interval(self.frames.checked_sub(speech.0)?, self.frames.checked_sub(speech.1)?, rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_after_a_playback_gap_does_not_move_the_earlier_phrase() {
        let mut times = CaptureTimes::default();
        let t = Instant::now();
        times.push(8000, t, 960000);
        let resumed = t + Duration::from_millis(10500);
        times.push(16000, resumed, 960000);
        assert_eq!(times.from_end((24000, 16000), 16000), Some((t, t + Duration::from_millis(500))));
        assert_eq!(times.from_end((16000, 0), 16000), Some((resumed, resumed + Duration::from_secs(1))));
        assert_eq!(times.from_end((24000, 0), 16000), Some((t, resumed + Duration::from_secs(1))));
    }
}
