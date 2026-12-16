//! Compare with the last image written to the socket, never a queued image.
use super::super::review::Review;
use super::*;
use astarot_talk_ai::session::SelectedImage;

#[derive(Default)]
struct History {
    last: Option<(Instant, Vec<u8>)>,
    changes: u8,
    frame: u64,
}

fn gray(frame: &BgrImage) -> Vec<u8> {
    let small = frame.resize(160, (160 * frame.height / frame.width).max(1), Interpolation::Area);
    small
        .data
        .chunks_exact(3)
        .map(|p| ((29 * u16::from(p[0]) + 150 * u16::from(p[1]) + 77 * u16::from(p[2])) >> 8) as u8)
        .collect()
}

fn changed(a: &[u8], b: &[u8]) -> bool {
    a.len() != b.len() || a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 24).count() * 100 >= a.len() * 15
}

impl History {
    fn due(&self, interval: Duration) -> bool {
        self.last.as_ref().is_none_or(|(sent, _)| sent.elapsed() >= interval)
    }

    fn select(&mut self, speaking: bool, silent: bool, pixels: &[u8]) -> Result<(), &'static str> {
        if speaking {
            self.changes = 0;
            return Ok(());
        }
        if !silent {
            return Err("silent_disabled");
        }
        let Some((_, last)) = &self.last else {
            return Err("before_speech");
        };
        if !changed(last, pixels) {
            self.changes = 0;
            return Err("unchanged");
        }
        self.changes = self.changes.saturating_add(1);
        if self.changes < 2 {
            return Err("first_change");
        }
        if !self.due(Duration::from_secs(3)) {
            return Err("silent_interval");
        }
        Ok(())
    }
}

pub(super) struct Selection {
    review: Arc<Mutex<Review>>,
    history: Arc<Mutex<History>>,
    silent: bool,
    interval: Duration,
}

impl Selection {
    pub(super) fn new(review: Arc<Mutex<Review>>, silent: bool, interval: Duration) -> Self {
        Self {
            review,
            history: Default::default(),
            silent,
            interval,
        }
    }

    pub(super) fn begin(&self) {
        self.review.lock().unwrap().begin();
    }

    pub(super) fn capture(&self, frame: Option<BgrImage>, talk: &Talk) -> Result<Option<bool>, &'static str> {
        let captured = Instant::now();
        let mut h = self.history.lock().unwrap();
        h.frame += 1;
        let id = h.frame;
        let mut review = self.review.lock().unwrap();
        review.measure("capture", json!(id));
        let Some(frame) = frame.filter(|f| !f.is_empty()) else {
            h.changes = 0;
            review.mark("empty");
            return Ok(Some(false));
        };
        if !review.active() {
            review.silence();
            h.changes = 0;
            review.mark("inactive");
            return Ok(Some(false));
        }
        if !h.due(self.interval) {
            review.mark("interval");
            return Ok(None);
        }
        let speaking = review.speaking();
        let generation = review.generation();
        drop(review);
        drop(h);
        let pixels = gray(&frame);
        let mut h = self.history.lock().unwrap();
        let review = self.review.lock().unwrap();
        if let Err(reason) = h.select(speaking, self.silent, &pixels) {
            review.mark(reason);
            return Ok(None);
        }
        review.measure(if speaking { "speech_selected" } else { "change_selected" }, json!(id));
        drop(review);
        drop(h);
        let bytes = jpeg(frame, 768)?;
        let size = bytes.len();
        let interval = if speaking {
            self.interval
        } else {
            self.interval.max(Duration::from_secs(3))
        };
        let (history, review) = (self.history.clone(), self.review.clone());
        let (sent_history, sent_review) = (history.clone(), review.clone());
        let queued = talk.select_image(SelectedImage {
            jpeg: bytes,
            current: Box::new(move || {
                let h = history.lock().unwrap();
                let r = review.lock().unwrap();
                let ok = h.frame == id
                    && generation == r.generation()
                    && h.due(interval)
                    && r.active()
                    && (!speaking || r.speaking());
                if !ok {
                    r.mark("image_discard");
                }
                ok
            }),
            sent: Box::new(move || {
                let mut h = sent_history.lock().unwrap();
                h.last = Some((Instant::now(), pixels));
                h.changes = 0;
                sent_review.lock().unwrap().measure(
                    "image_sent",
                    json!({"frame":id,"age_us":captured.elapsed().as_micros(),"bytes":size}),
                );
            }),
        });
        if !queued {
            self.review.lock().unwrap().mark("image_discard");
        }
        Ok(Some(queued))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thresholds_and_silent_consent() {
        let mut h = History::default();
        let mut a = [0; 100];
        assert!(h.select(false, true, &a).is_err());
        assert!(h.select(true, false, &a).is_ok());
        h.last = Some((Instant::now(), a.to_vec()));
        a[..15].fill(24);
        assert!(!changed(&[0; 100], &a));
        a[..14].fill(25);
        assert!(!changed(&[0; 100], &a));
        a[14] = 25;
        assert!(changed(&[0; 100], &a));
        assert!(h.select(false, false, &a).is_err());
        assert_eq!(h.select(false, true, &a), Err("first_change"));
        assert_eq!(h.select(false, true, &a), Err("silent_interval"));
        h.last.as_mut().unwrap().0 -= Duration::from_secs(3);
        assert!(h.select(false, true, &[0; 100]).is_err());
        assert!(h.select(false, true, &a).is_err());
        assert!(h.select(false, true, &a).is_ok());
    }
}
