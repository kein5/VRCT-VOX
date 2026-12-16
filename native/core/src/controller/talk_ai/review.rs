//! Session-only grants and private drafts. Only CPUI calls this API, in process.
//! No candidate or edit passes through the request logger, the avatar or a snapshot.
use super::*;
use gemini::Observation;
use std::sync::Weak;
use std::time::Instant;

const REQUEST: Duration = Duration::from_secs(30);
const TTL: Duration = Duration::from_secs(60);
const HANGOVER: Duration = Duration::from_millis(300);

#[derive(Clone, PartialEq, Eq)]
pub struct OscTarget {
    pub ip: String,
    pub port: u16,
    pub sound: bool,
    revision: u64,
    session: u64,
    version: String,
    node: &'static str,
    purpose: &'static str,
    protocol: &'static str,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub target: OscTarget,
    id: u64,
    revision: u64,
    expires: Instant,
    epoch: u64,
    losses: u64,
}

pub enum ReviewView {
    Consent(OscTarget),
    Ready,
    Muted,
    Waiting,
    Draft(Candidate),
    Failed,
}

struct Request {
    until: Instant,
    epoch: u64,
    losses: u64,
    spoke: bool,
    answer: Option<u64>,
    audio: bool,
    finished: bool,
    text: String,
}

pub(super) struct Review {
    core: Weak<Core>,
    session: u64,
    start: Option<Instant>,
    last_voice: Option<Instant>,
    busy: bool,
    grant: Option<OscTarget>,
    request: Option<Request>,
    candidate: Option<Candidate>,
    failed: bool,
    serial: u64,
    generation: u64,
    closed: bool,
    peak_prompt: u64,
    counts: std::cell::RefCell<std::collections::BTreeMap<&'static str, u64>>,
}

fn valid(text: &str) -> bool {
    let body = text.trim().trim_end_matches(['。', '？', '！', '?', '!', '.']);
    !body.is_empty()
        && !body.contains(['。', '？', '！', '?', '!'])
        && !body.contains(". ")
        && text.encode_utf16().count() <= 144
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

impl Review {
    pub(super) fn new(core: &Arc<Core>, session: u64) -> Self {
        Self {
            core: Arc::downgrade(core),
            session,
            start: None,
            last_voice: None,
            busy: false,
            grant: None,
            request: None,
            candidate: None,
            failed: false,
            serial: 0,
            generation: 0,
            closed: false,
            peak_prompt: 0,
            counts: Default::default(),
        }
    }

    pub(super) fn begin(&mut self) {
        if self.closed {
            return;
        }
        self.start = Some(Instant::now());
        self.mark("sharing");
    }

    pub(super) fn stop(&mut self) {
        self.discard();
        self.closed = true;
        let mut totals = self.counts.borrow().clone();
        let selected = totals.get("speech_selected").copied().unwrap_or_default()
            + totals.get("change_selected").copied().unwrap_or_default();
        totals.insert(
            "images_discarded",
            selected.saturating_sub(totals.get("image_sent").copied().unwrap_or_default()),
        );
        if let Some(start) = self.start {
            totals.insert("one_fps_reference", start.elapsed().as_millis().div_ceil(1000) as u64);
        }
        self.measure("stop", json!(totals));
        self.start = None;
        self.grant = None;
    }

    pub(super) fn mark(&self, kind: &'static str) {
        self.measure(kind, Value::Null);
    }

    pub(super) fn measure(&self, kind: &'static str, counts: Value) {
        self.measure_at(Instant::now(), kind, counts);
    }

    fn measure_at(&self, when: Instant, kind: &'static str, counts: Value) {
        if let (Some(start), Some(core)) = (self.start, self.core.upgrade()) {
            *self.counts.borrow_mut().entry(kind).or_default() += 1;
            core.log().step(
                "talk-review",
                Some(&json!({"session":self.session, "us":when.saturating_duration_since(start).as_micros(), "event":kind, "counts":counts})),
            );
        }
    }

    pub(super) fn discard(&mut self) {
        let requested = self.request.take().is_some();
        if self.candidate.take().is_some() || requested {
            self.mark("discard");
        }
        self.generation += 1;
    }

    pub(super) fn silence(&mut self) {
        self.last_voice = None;
        self.discard();
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn speaking(&self) -> bool {
        self.last_voice.is_some_and(|t| t.elapsed() < HANGOVER)
    }

    pub(super) fn active(&self) -> bool {
        self.start.is_some() && self.core.upgrade().is_some_and(|c| c.reply_enabled())
    }

    // Reuse the existing 20 ms mono blocks. A short release keeps gaps between syllables.
    pub(super) fn samples(&mut self, pcm: &[i16], sent: bool) {
        if self.start.is_none() {
            return;
        }
        if !sent || !self.active() {
            self.silence();
            return;
        }
        if pcm.iter().map(|&s| i64::from(s).pow(2)).sum::<i64>() > 500 * 500 * pcm.len() as i64 {
            if self.last_voice.is_none()
                && let Some(r) = &mut self.request
            {
                if r.spoke {
                    self.discard();
                } else {
                    r.spoke = true;
                }
            }
            self.last_voice = Some(Instant::now());
        } else if !self.speaking() && let Some(last) = self.last_voice.take() {
            // Exclude the release delay from measured response latency.
            self.measure_at(last, "speech_end", Value::Null);
        }
    }

    pub(super) fn observe(&mut self, event: Observation<'_>) {
        match event {
            Observation::Usage(turn, usage) => {
                if self.start.is_some() {
                    let mut counts = usage_counts(turn, usage);
                    self.peak_prompt = self
                        .peak_prompt
                        .max(usage["promptTokenCount"].as_u64().unwrap_or_default());
                    counts["peak_prompt"] = self.peak_prompt.into();
                    self.measure("usage", counts);
                }
            }
            Observation::GoAway => self.mark("go_away"),
            Observation::Discard => {
                self.busy = false;
                self.discard();
            }
            Observation::Audio(turn) => {
                self.busy = true;
                if let Some(r) = &mut self.request {
                    if !r.spoke || r.finished || *r.answer.get_or_insert(turn) != turn {
                        self.discard();
                    } else {
                        r.audio = true;
                    }
                }
            }
            Observation::Text(turn, text) => {
                self.busy = true;
                if let Some(r) = &mut self.request {
                    // Generation ends the audio. Transcript fragments still belong to this
                    // answer until turn completion consumes the request.
                    if !r.spoke
                        || *r.answer.get_or_insert(turn) != turn
                        || r.text.len() + text.len() > 1024
                    {
                        self.discard();
                    } else {
                        r.text.push_str(text);
                    }
                }
            }
            Observation::Generated(turn) => {
                if let Some(r) = &mut self.request {
                    if !r.audio || r.answer != Some(turn) || r.finished {
                        self.discard();
                    } else {
                        r.finished = true;
                    }
                }
            }
            Observation::Complete(turn) => {
                self.busy = false;
                let Some(r) = self.request.take() else { return };
                if r.answer != Some(turn)
                    || !r.finished
                    || !valid(&r.text)
                    || Instant::now() >= r.until
                    || !self.active()
                {
                    self.mark("discard");
                    return;
                }
                let Some(target) = self.grant.clone() else { return };
                self.serial += 1;
                self.candidate = Some(Candidate {
                    text: r.text,
                    target,
                    id: self.serial,
                    revision: 1,
                    expires: Instant::now() + TTL,
                    epoch: r.epoch,
                    losses: r.losses,
                });
                self.measure("draft", json!(turn));
            }
        }
    }

    fn view(&mut self, core: &Core, target: OscTarget) -> Option<ReviewView> {
        self.start?;
        self.refresh(core, &target);
        if core.shutdown_requested() || !core.config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled() {
            return None;
        }
        Some(if self.failed {
            ReviewView::Failed
        } else if core.reply_muted() {
            ReviewView::Muted
        } else if self.grant.is_none() {
            ReviewView::Consent(target)
        } else if let Some(c) = &self.candidate {
            ReviewView::Draft(c.clone())
        } else if self.request.is_some() || self.busy || self.last_voice.is_some() {
            ReviewView::Waiting
        } else {
            ReviewView::Ready
        })
    }

    fn refresh(&mut self, core: &Core, target: &OscTarget) {
        if self.grant.as_ref() != Some(target) {
            if self.grant.take().is_some() {
                self.discard();
            }
        }
        let stale = |epoch, losses, until| {
            !core.reply_enabled()
                || core.delivery_epoch() != epoch
                || core.transcription().mute_sync_losses() != losses
                || Instant::now() >= until
        };
        if self.request.as_ref().is_some_and(|r| stale(r.epoch, r.losses, r.until))
            || self
                .candidate
                .as_ref()
                .is_some_and(|c| stale(c.epoch, c.losses, c.expires))
        {
            self.discard();
        }
    }
}

// Never record arbitrary keys, strings, or nested values from the service.
fn usage_counts(turn: u64, usage: &Value) -> Value {
    let mut result = json!({"turn":turn});
    for key in [
        "promptTokenCount",
        "responseTokenCount",
        "thoughtsTokenCount",
        "totalTokenCount",
        "cachedContentTokenCount",
    ] {
        result[key] = usage[key].as_u64().into();
    }
    for key in ["promptTokensDetails", "responseTokensDetails"] {
        for part in usage[key].as_array().into_iter().flatten() {
            if let Some(kind @ ("TEXT" | "IMAGE" | "VIDEO" | "AUDIO")) = part["modality"].as_str() {
                result[key][kind] = part["tokenCount"].as_u64().into();
            }
        }
    }
    // Reference capacity for the measurement plan. Keep raw counts for other models.
    result["fraction_of_131072"] = usage["promptTokenCount"].as_u64().map(|n| n as f64 / 131072.).into();
    result
}

impl Core {
    fn reply_muted(&self) -> bool {
        self.mic_held_back() || self.voice().is_some_and(|v| v.muted())
    }

    fn reply_enabled(&self) -> bool {
        !self.shutdown_requested()
            && !self.reply_muted()
            && self.config().read(keys::EXPERIMENTAL_FEATURES).talk_ai_enabled()
    }

    fn reply_target(&self, session: u64) -> Option<OscTarget> {
        let revision = self.adapters()?.osc_revision.load(Ordering::SeqCst);
        let config = self.config();
        let ip = config.read(keys::OSC_IP_ADDRESS);
        if !ip.parse::<std::net::IpAddr>().ok()?.is_loopback() {
            return None;
        }
        Some(OscTarget {
            session,
            ip,
            revision,
            port: config.read_json(keys::OSC_PORT).as_u64()?.try_into().ok()?,
            sound: config.read(keys::NOTIFICATION_VRC_SFX),
            version: config.environment().version.clone(),
            node: "talk.reply",
            purpose: "/chatbox/input",
            protocol: "osc-v1",
        })
    }

    fn review_for(&self, id: u64) -> Option<Arc<Mutex<Review>>> {
        let session = self.talk_ai.lock().unwrap();
        let state = session.state.as_ref()?.lock().unwrap();
        (state.id == id && state.phase == "ready" && state.screen.is_some()).then(|| state.review.clone())
    }

    pub(in crate::controller) fn cancel_reply(&self) {
        if let Some(state) = &self.talk_ai.lock().unwrap().state {
            state.lock().unwrap().review.lock().unwrap().silence();
        }
    }

    pub fn reply_view(&self, id: u64) -> Option<ReviewView> {
        let review = self.review_for(id)?;
        let mut r = review.lock().unwrap();
        r.view(self, self.reply_target(id)?)
    }

    pub fn allow_replies(&self, target: &OscTarget) {
        if let Some(review) = self.review_for(target.session) {
            let mut r = review.lock().unwrap();
            if r.active() && !r.failed && self.reply_target(target.session).as_ref() == Some(target) {
                r.grant = Some(target.clone());
            }
        }
    }

    pub fn request_reply(&self, id: u64) -> bool {
        let Some(review) = self.review_for(id) else {
            return false;
        };
        let mut r = review.lock().unwrap();
        let Some(target) = self.reply_target(id) else {
            return false;
        };
        if !matches!(r.view(self, target), Some(ReviewView::Ready)) {
            return false;
        }
        r.request = Some(Request {
            until: Instant::now() + REQUEST,
            epoch: self.delivery_epoch(),
            losses: self.transcription().mute_sync_losses(),
            spoke: false,
            answer: None,
            audio: false,
            finished: false,
            text: String::new(),
        });
        true
    }

    /// None rejects the draft. Editing never sends and invalidates every older review.
    pub fn revise_reply(&self, draft: &Candidate, edit: Option<String>) -> bool {
        let Some(review) = self.review_for(draft.target.session) else {
            return false;
        };
        let mut r = review.lock().unwrap();
        if r.candidate.as_ref() != Some(draft) {
            return false;
        }
        if let Some(text) = edit {
            if !valid(&text) {
                return false;
            }
            r.candidate = Some(Candidate {
                text,
                revision: draft.revision + 1,
                ..draft.clone()
            });
        } else {
            r.discard();
        }
        true
    }

    /// Consumed before waiting for OSC. Success means a UDP write only.
    pub fn approve_reply(&self, draft: &Candidate) -> bool {
        let id = draft.target.session;
        let Some(review) = self.review_for(id) else {
            return false;
        };
        let generation = {
            let mut r = review.lock().unwrap();
            let Some(target) = self.reply_target(id) else {
                return false;
            };
            r.refresh(self, &target);
            if r.failed || r.candidate.as_ref() != Some(draft) || r.grant.as_ref() != Some(&draft.target) {
                return false;
            }
            r.candidate.take();
            r.mark("approval");
            r.generation
        };
        let sent = self.reviewed_chatbox(&draft.text, draft.target.sound, || {
            let r = review.lock().unwrap();
            r.generation == generation
                && r.active()
                && !r.failed
                && Instant::now() < draft.expires
                && self.delivery_epoch() == draft.epoch
                && self.transcription().mute_sync_losses() == draft.losses
                && self.reply_target(id).as_ref() == Some(&draft.target)
        });
        let mut r = review.lock().unwrap();
        if matches!(sent, Ok(true)) {
            r.mark("udp");
            true
        } else {
            r.failed |= sent.is_err();
            r.mark("withheld");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_requested_answer_can_survive() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::tests::core(dir.path());
        core.config()
            .write_json(keys::EXPERIMENTAL_FEATURES, json!({"talk_ai_conversation":true}))
            .unwrap();
        let mut r = Review::new(&core, 1);
        r.begin();
        let target = OscTarget {
            ip: "127.0.0.1".into(),
            port: 9000,
            sound: false,
            revision: 0,
            session: 1,
            version: String::new(),
            node: "talk.reply",
            purpose: "/chatbox/input",
            protocol: "osc-v1",
        };
        r.grant = Some(target.clone());
        for case in [
            "unrequested",
            "interrupt",
            "missing",
            "ambiguous",
            "late-other",
            "late-only",
            "incomplete",
            "expired",
            "ok",
        ] {
            if case != "unrequested" {
                r.request = Some(Request {
                    until: Instant::now() + REQUEST,
                    epoch: core.delivery_epoch(),
                    losses: core.transcription().mute_sync_losses(),
                    spoke: true,
                    answer: None,
                    audio: false,
                    finished: false,
                    text: String::new(),
                });
            }
            r.observe(Observation::Audio(3));
            if !matches!(case, "missing" | "late-only") {
                r.observe(Observation::Text(3, "draft"));
            }
            if case == "ambiguous" {
                r.observe(Observation::Text(4, "other"));
            }
            if case == "interrupt" {
                r.observe(Observation::Discard);
            }
            if case != "incomplete" {
                r.observe(Observation::Generated(3));
            }
            if case == "late-other" {
                r.observe(Observation::Text(4, "other"));
            } else if case == "late-only" {
                r.observe(Observation::Text(3, "late"));
                assert!(r.candidate.is_none());
            }
            r.observe(Observation::Complete(3));
            if case == "expired" {
                r.candidate.as_mut().unwrap().expires = Instant::now();
                r.refresh(&core, &target);
            }
            let expected = match case {
                "ok" => Some("draft"),
                "late-only" => Some("late"),
                _ => None,
            };
            assert_eq!(
                r.candidate.as_ref().map(|c| c.text.as_str()),
                expected,
                "{case}"
            );
            if case == "late-only" {
                r.candidate.take();
            }
        }
        r.stop();
        assert!(r.candidate.is_none());
    }

    #[test]
    fn measurements_keep_only_numeric_usage_and_known_modalities() {
        let usage = usage_counts(
            2,
            &json!({"promptTokenCount":65536,"responseTokenCount":"private",
            "promptTokensDetails":[{"modality":"AUDIO","tokenCount":42},{"modality":"private","tokenCount":1}],"text":"private"}),
        );
        assert_eq!(usage["fraction_of_131072"], 0.5);
        assert_eq!(usage["promptTokensDetails"]["AUDIO"], 42);
        assert!(!usage.to_string().contains("private"));
        assert!(!valid("one。two。"));
        assert!(!valid("one\ntwo"));
        assert!(!valid(&"a".repeat(145)));
    }
}
