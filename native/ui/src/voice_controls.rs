//! Stop speech and Mute: the two controls that silence ASTAROT at once, apart from every switch.
//!
//! They are the shipping app's top bar controls (`StopActions.tsx`, `useVoiceControls.ts`), under
//! the same names and with the same rules:
//!
//! - **Stop speech** sends `/run/stop_voice`, which stops the speech being read and clears its
//!   queue. It is offered while there is something to stop, and it answers its press: "stopping"
//!   until the core answers, "stopped" for a moment, then idle. A press not answered in time goes
//!   back to idle.
//! - **Mute** sends `/run/mute_voice`, and `/run/resume_voice` while muted. It mutes ASTAROT's
//!   audio output, not the recognition: Mic input keeps recognizing. Muting never waits. Unmuting
//!   waits until the route has confirmed the mute, as the core allows it only then.
//!
//! Neither depends on a feature switch: turning Text to speech off does not unmute, and muting
//! turns no switch off. The state is the core's (`/get/data/voice_status`, `/get/data/voice_route`),
//! read once a second while something asks for it, as the shipping app reads it.
//!
//! [`VoiceState`] is the rules alone, without a core. [`VoiceControls`] carries them to a
//! [`CoreLink`].

use std::time::{Duration, Instant};

use astarot_i18n::keys::{main_page, voice, voice_ui};
use astarot_i18n::{Key, tr};
use astarot_platform::TrayVoice;
use serde_json::Value;

use crate::core_link::{CoreLink, RequestSlot, endpoint};

/// How often the voice's state is read, as the shipping app reads it.
pub const POLL_EVERY: Duration = Duration::from_millis(1000);
/// How long a press of Stop speech waits for its answer.
pub const STOP_ANSWER_WAIT: Duration = Duration::from_millis(4000);
/// How long "stopped" stays once the core has stopped.
pub const STOPPED_FOR: Duration = Duration::from_millis(1500);

const STOP: &str = "stop_voice";
const MUTE: &str = "mute_voice";
const RESUME: &str = "resume_voice";

/// How a press of Stop speech is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StopPhase {
    #[default]
    Idle,
    /// The core was asked and has not answered. No other press is taken.
    Stopping,
    /// The core has stopped the speech. Stays for [`STOPPED_FOR`].
    Stopped,
}

/// The state of the route's mute control, as the core names it (`phase` of
/// `/get/data/voice_route`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutePhase {
    Muted,
    Open,
    Confirming,
    Faulted,
    Unavailable,
    Closed,
}

impl RoutePhase {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "muted" => Self::Muted,
            "open" => Self::Open,
            "confirming" => Self::Confirming,
            "faulted" => Self::Faulted,
            "unavailable" => Self::Unavailable,
            "closed" => Self::Closed,
            _ => return None,
        })
    }
}

/// Which of the two controls a refusal is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceAction {
    Stop,
    Mute,
}

/// A press the core refused: what was pressed, and the core's code for why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRefusal {
    pub action: VoiceAction,
    pub code: String,
}

impl VoiceRefusal {
    /// The refusal in the UI language, as the shipping app's notice says it: the words of the
    /// code where it has some, otherwise the code and the place to check.
    pub fn words(&self) -> String {
        let known = [format!("voice_ui.errors.{}", self.code), format!("voice.input_errors.{}", self.code)]
            .iter()
            .find_map(|name| Key::find(name))
            .filter(|key| key.variables().is_empty());
        if let Some(key) = known {
            return key.to_string();
        }
        let page = match self.action {
            VoiceAction::Stop => main_page::TTS,
            VoiceAction::Mute => voice_ui::MUTE_ROW,
        };
        let check = tr!(voice_ui::CHECK_SETTINGS, page = page.to_string());
        format!("{} · {check}", self.code)
    }
}

/// What the stop and the mute show and take, by the shipping app's rules. Holds no link to a
/// core: the caller says what was read and what was answered.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VoiceState {
    /// Whether speech is being read now, and how many wait to be read.
    active: bool,
    queued: u64,
    /// Whether a voice is being auditioned, which the stop also ends.
    auditioning: bool,
    /// Whether the virtual microphone's test tone plays, which the stop also ends.
    checking: bool,
    /// The mute the route was last asked for; none until the core has reported one.
    requested_muted: Option<bool>,
    route_phase: Option<RoutePhase>,
    managed: bool,
    covers_direct: bool,
    /// The newest route report taken, so an older one that arrives late changes nothing.
    observation: Option<u128>,
    stop: StopPhase,
    /// When the stop entered its phase.
    stop_since: Option<Instant>,
    /// How many stops the core has answered: tells one stop from the next.
    stops: u64,
    refusal: Option<VoiceRefusal>,
}

impl VoiceState {
    /// Takes an answer of `/get/data/voice_status`, also as `/run/stop_voice` gives it.
    pub fn apply_status(&mut self, status: &Value) {
        self.active = status.get("active").and_then(Value::as_bool) == Some(true);
        // The core reports a count; anything else counts as an empty queue.
        self.queued = status.get("queued").and_then(Value::as_u64).unwrap_or(0);
    }

    /// Takes an answer of `/get/data/voice_audition_state`: an audition that plays is something
    /// to stop. The core says `state: "playing"` while one runs and `"idle"` otherwise.
    pub fn apply_audition(&mut self, audition: &Value) {
        self.auditioning = audition.get("state").and_then(Value::as_str) == Some("playing");
    }

    /// Says whether the virtual microphone's test tone plays, which the screen that runs it
    /// knows.
    pub fn set_checking(&mut self, checking: bool) {
        self.checking = checking;
    }

    /// Takes an answer of `/get/data/voice_route`, also as the mute and the resume give it. One
    /// older than the newest taken is left out.
    pub fn apply_route(&mut self, route: &Value) {
        let observation = route.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse::<u128>().ok());
        if let (Some(seen), Some(new)) = (self.observation, observation)
            && new < seen
        {
            return;
        }
        if observation.is_some() {
            self.observation = observation;
        }
        self.requested_muted = route.get("requested_muted").and_then(Value::as_bool);
        self.route_phase = route.get("phase").and_then(Value::as_str).and_then(RoutePhase::parse);
        self.managed = route.get("managed").and_then(Value::as_bool) == Some(true);
        self.covers_direct = route.get("covers_direct").and_then(Value::as_bool) == Some(true);
    }

    /// The core is gone or starts again: nothing waits for an answer, and nothing is known.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether there is something to stop, or a press is being answered.
    pub fn stop_offered(&self) -> bool {
        self.active || self.queued > 0 || self.auditioning || self.checking || self.stop != StopPhase::Idle
    }

    pub fn stop_phase(&self) -> StopPhase {
        self.stop
    }

    /// How many messages wait to be read.
    pub fn queued(&self) -> u64 {
        self.queued
    }

    /// Whether a press of Stop speech would be sent now.
    pub fn can_stop(&self) -> bool {
        self.stop_offered() && self.stop == StopPhase::Idle
    }

    /// Whether the core has reported the mute. Only then is Mute a toggle with a state.
    pub fn mute_known(&self) -> bool {
        self.requested_muted.is_some()
    }

    pub fn muted(&self) -> bool {
        self.requested_muted == Some(true)
    }

    /// Whether unmuting has to wait: the route has not confirmed the mute yet.
    pub fn resume_blocked(&self) -> bool {
        self.muted() && self.route_phase != Some(RoutePhase::Muted)
    }

    /// What Mute silences on this route, in the shipping app's words.
    pub fn mute_scope(&self) -> Key {
        if self.managed {
            voice::MUTE_SCOPE_MANAGED
        } else if self.covers_direct {
            voice::MUTE_SCOPE_DEVICE
        } else {
            voice::MUTE_SCOPE_EXTERNAL
        }
    }

    /// A press of Stop speech. True when it is to be sent: only while there is something to
    /// stop and no earlier press waits for its answer.
    pub fn press_stop(&mut self, now: Instant) -> bool {
        self.press_stop_with(now, false)
    }

    /// A press of Stop speech by whoever cannot see the control. With `unseen` the press is sent
    /// although nothing is known to play: the state may be older than the speech, and a stop
    /// that finds nothing to stop does no harm.
    pub fn press_stop_with(&mut self, now: Instant, unseen: bool) -> bool {
        // A press that waits for its answer takes no other. One that was answered is over: its
        // "stopped" is only being said, and speech that began since can be stopped unseen.
        let waiting = self.stop == StopPhase::Stopping;
        let being_said = self.stop == StopPhase::Stopped && !unseen;
        if waiting || being_said || !(unseen || self.stop_offered()) {
            return false;
        }
        self.stop = StopPhase::Stopping;
        self.stop_since = Some(now);
        self.refusal = None;
        true
    }

    /// The core answered the stop with the voice's status.
    pub fn stop_answered(&mut self, status: &Value, now: Instant) {
        self.apply_status(status);
        // The stop ended these too.
        self.auditioning = false;
        self.checking = false;
        if self.stop == StopPhase::Stopping {
            self.stop = StopPhase::Stopped;
            self.stop_since = Some(now);
            self.stops += 1;
        }
    }

    /// How many stops the core has answered. Whoever says "stopped" once for each stop tells
    /// by it a stop it has said from the one after, also when it saw nothing in between.
    pub fn stops(&self) -> u64 {
        self.stops
    }

    /// The stop was refused or could not be sent: idle at once, and the refusal is kept to be
    /// said.
    pub fn stop_refused(&mut self, code: Option<&str>) {
        if self.stop == StopPhase::Stopping {
            self.stop = StopPhase::Idle;
            self.stop_since = None;
        }
        self.refuse(VoiceAction::Stop, code);
    }

    /// A press of Mute. What to send: the mute, the resume, or nothing while unmuting has to
    /// wait.
    pub fn press_mute_toggle(&mut self) -> Option<&'static str> {
        if self.resume_blocked() {
            return None;
        }
        self.refusal = None;
        Some(if self.muted() { RESUME } else { MUTE })
    }

    /// The core refused the mute or the resume.
    pub fn mute_refused(&mut self, code: Option<&str>) {
        self.refuse(VoiceAction::Mute, code);
    }

    fn refuse(&mut self, action: VoiceAction, code: Option<&str>) {
        let code = code.filter(|code| !code.is_empty()).unwrap_or("voice_request_failed").to_owned();
        self.refusal = Some(VoiceRefusal { action, code });
    }

    /// The refusal of the last press, until the next press of either control.
    pub fn refusal(&self) -> Option<&VoiceRefusal> {
        self.refusal.as_ref()
    }

    pub fn dismiss_refusal(&mut self) {
        self.refusal = None;
    }

    /// Lets time pass: "stopped" ends after [`STOPPED_FOR`], and a press not answered within
    /// [`STOP_ANSWER_WAIT`] goes back to idle. True when the phase changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(since) = self.stop_since else {
            return false;
        };
        let limit = match self.stop {
            StopPhase::Idle => return false,
            StopPhase::Stopping => STOP_ANSWER_WAIT,
            StopPhase::Stopped => STOPPED_FOR,
        };
        if now.saturating_duration_since(since) < limit {
            return false;
        }
        self.stop = StopPhase::Idle;
        self.stop_since = None;
        true
    }

    /// How long until [`Self::tick`] next changes the phase, for a frame to be drawn then.
    pub fn next_tick(&self, now: Instant) -> Option<Duration> {
        let since = self.stop_since?;
        let limit = match self.stop {
            StopPhase::Idle => return None,
            StopPhase::Stopping => STOP_ANSWER_WAIT,
            StopPhase::Stopped => STOPPED_FOR,
        };
        Some((since + limit).saturating_duration_since(now))
    }

    /// The words on Stop speech now: what a press is doing, or its name with the queue's count.
    pub fn stop_words(&self) -> String {
        match self.stop {
            StopPhase::Stopping => voice_ui::TOPBAR_STOPPING.to_string(),
            StopPhase::Stopped => voice_ui::TOPBAR_STOPPED.to_string(),
            StopPhase::Idle => self.stop_name(),
        }
    }

    /// The name of Stop speech, with the queue's count while messages wait.
    pub fn stop_name(&self) -> String {
        if self.queued > 0 {
            tr!(voice_ui::TOPBAR_STOP_COUNT, count = self.queued).to_string()
        } else {
            voice_ui::TOPBAR_STOP.to_string()
        }
    }

    /// What a press of Stop speech stops, or when it can be pressed.
    pub fn stop_scope(&self) -> Key {
        if self.stop_offered() { voice::STOP } else { voice_ui::TOPBAR_STOP_IDLE }
    }

    /// What the tray menu's two voice items can do now.
    pub fn tray_voice(&self, ready: bool) -> TrayVoice {
        TrayVoice {
            talk: None,
            can_stop_speech: ready && self.can_stop(),
            can_toggle_mute: ready && !self.resume_blocked(),
            muted: self.muted(),
            // Mic input is the feature switches', which tell it apart.
            mic_input: None,
        }
    }
}

/// The stop and the mute over a [`CoreLink`]: reads the voice's state once a second while asked
/// to, sends the presses and takes their answers.
#[derive(Default)]
pub struct VoiceControls {
    state: VoiceState,
    status: RequestSlot,
    audition: RequestSlot,
    route: RequestSlot,
    stop: RequestSlot,
    mute: RequestSlot,
    /// When the state was last asked for.
    asked: Option<Instant>,
    /// Whether the core was ready when last looked at: its coming and going resets the state.
    was_ready: bool,
}

impl VoiceControls {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &VoiceState {
        &self.state
    }

    pub fn dismiss_refusal(&mut self) {
        self.state.dismiss_refusal();
    }

    /// Once a frame, or once a turn of the app with no window: takes the answers that came,
    /// lets the stop's phases pass, and reads the state again when it is a second old. Sends
    /// nothing before the core is ready. True when what the controls show changed.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> bool {
        let before = self.state.clone();
        let ready = self.see_readiness(link);
        if let Some(reply) = self.status.poll(link)
            && let Ok(status) = reply.outcome
        {
            self.state.apply_status(&status);
        }
        if let Some(reply) = self.audition.poll(link)
            && let Ok(audition) = reply.outcome
        {
            self.state.apply_audition(&audition);
        }
        if let Some(reply) = self.route.poll(link)
            && let Ok(route) = reply.outcome
        {
            self.state.apply_route(&route);
        }
        self.take_stop_answer(link, now);
        self.take_mute_answer(link);
        self.state.tick(now);
        if ready && self.asked.is_none_or(|asked| now.saturating_duration_since(asked) >= POLL_EVERY) {
            self.asked = Some(now);
            if !self.status.is_pending() {
                self.status.send(link, &endpoint::get_data("voice_status"), None);
            }
            if !self.audition.is_pending() {
                self.audition.send(link, &endpoint::get_data("voice_audition_state"), None);
            }
            if !self.route.is_pending() {
                self.route.send(link, &endpoint::get_data("voice_route"), None);
            }
        }
        self.state != before
    }

    /// Looks whether the core is ready. Its coming and its going both start the controls over:
    /// nothing asked before waits for an answer any more, and nothing is known of the voice.
    fn see_readiness(&mut self, link: &CoreLink) -> bool {
        let ready = link.is_ready();
        if ready != self.was_ready {
            self.was_ready = ready;
            self.status.cancel();
            self.audition.cancel();
            self.route.cancel();
            self.stop.cancel();
            self.mute.cancel();
            self.asked = None;
            self.state.reset();
        }
        ready
    }

    /// How long until [`Self::poll`] has something to do by itself, for a frame to be drawn then.
    pub fn next_poll(&self, now: Instant) -> Duration {
        let read = self.asked.map_or(Duration::ZERO, |asked| (asked + POLL_EVERY).saturating_duration_since(now));
        self.state.next_tick(now).map_or(read, |tick| tick.min(read))
    }

    /// Stop speech was pressed on a screen that shows it: sent only while the screen offers it,
    /// that is while there is something to stop. True when it was sent.
    pub fn press_stop(&mut self, link: &CoreLink, now: Instant) -> bool {
        self.send_stop(link, now, false)
    }

    /// Stop speech was pressed where its state is not seen: in the tray menu or by its hotkey.
    /// Sent whatever the last read says, unless an earlier press still waits for its answer:
    /// speech may have begun since the read, and a stop that finds nothing to stop does no
    /// harm. True when it was sent.
    pub fn press_stop_unseen(&mut self, link: &CoreLink, now: Instant) -> bool {
        self.send_stop(link, now, true)
    }

    fn send_stop(&mut self, link: &CoreLink, now: Instant, unseen: bool) -> bool {
        if !self.see_readiness(link) || !self.state.press_stop_with(now, unseen) {
            return false;
        }
        self.stop.send(link, &endpoint::run(STOP), None);
        // The core answers a stop inside the call that sends it.
        self.take_stop_answer(link, now);
        true
    }

    /// Mute was pressed: mutes, or unmutes while muted. True when a request was sent.
    pub fn toggle_mute(&mut self, link: &CoreLink) -> bool {
        if !self.see_readiness(link) {
            return false;
        }
        let Some(request) = self.state.press_mute_toggle() else {
            return false;
        };
        self.mute.send(link, &endpoint::run(request), None);
        self.take_mute_answer(link);
        true
    }

    fn take_stop_answer(&mut self, link: &CoreLink, now: Instant) {
        if let Some(reply) = self.stop.poll(link) {
            match reply.outcome {
                Ok(status) => {
                    self.state.stop_answered(&status, now);
                    // A read that set out before the stop would bring back the queue as it was:
                    // it is given up, and the status is read again at once.
                    self.status.cancel();
                    self.audition.cancel();
                    self.asked = None;
                }
                Err(error) => self.state.stop_refused(error.error_code()),
            }
        }
    }

    fn take_mute_answer(&mut self, link: &CoreLink) {
        if let Some(reply) = self.mute.poll(link) {
            match reply.outcome {
                Ok(route) => self.state.apply_route(&route),
                Err(error) => self.state.mute_refused(error.error_code()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn speaking() -> VoiceState {
        let mut state = VoiceState::default();
        state.apply_status(&json!({ "active": true, "queued": 2 }));
        state
    }

    #[test]
    fn stop_is_offered_only_while_there_is_something_to_stop() {
        let mut state = VoiceState::default();
        assert!(!state.stop_offered());
        assert!(!state.press_stop(Instant::now()), "nothing to stop: the press is not sent");
        assert_eq!(state.stop_scope(), voice_ui::TOPBAR_STOP_IDLE);

        state.apply_status(&json!({ "active": false, "queued": 1 }));
        assert!(state.can_stop(), "a message waiting to be read is something to stop");
        state.apply_status(&json!({ "active": true, "queued": "many" }));
        assert!(state.can_stop());
        assert_eq!(state.queued(), 0, "a count that is not a number is an empty queue");
        assert_eq!(state.stop_scope(), voice::STOP);
        state.apply_status(&json!({}));
        assert!(!state.stop_offered());
    }

    #[test]
    fn a_stop_from_where_the_state_is_not_seen_is_sent_whatever_the_state_says() {
        let mut state = VoiceState::default();
        let now = Instant::now();
        assert!(state.press_stop_with(now, true), "nothing is known to play, and the press is still sent");
        assert_eq!(state.stop_phase(), StopPhase::Stopping);
        assert!(!state.press_stop_with(now, true), "a press that waits for its answer takes no other");
        // Answered: speech that begins while "stopped" is still said can be stopped unseen.
        state.stop_answered(&json!({ "active": false, "queued": 0 }), now);
        assert_eq!(state.stop_phase(), StopPhase::Stopped);
        assert!(!state.press_stop(now), "the panel's own button waits until it has said so");
        assert!(state.press_stop_with(now, true));
        assert_eq!(state.stop_phase(), StopPhase::Stopping);
    }

    #[test]
    fn an_audition_or_the_test_tone_alone_is_something_to_stop() {
        let mut state = VoiceState::default();
        // The core's own words for it (`Audition::status`).
        state.apply_audition(&json!({ "state": "playing", "run": 3, "kind": "tts" }));
        assert!(state.can_stop(), "nothing is queued, and the audition plays");
        state.apply_audition(&json!({ "state": "idle", "run": 3 }));
        assert!(!state.stop_offered());
        state.apply_audition(&json!({}));
        state.set_checking(true);
        assert!(state.can_stop(), "the virtual microphone's test tone plays");
        let now = Instant::now();
        assert!(state.press_stop(now));
        state.stop_answered(&json!({ "active": false, "queued": 0 }), now);
        assert!(state.tick(now + STOPPED_FOR));
        assert!(!state.stop_offered(), "the stop ended the tone as well");
    }

    #[test]
    fn a_press_of_stop_is_answered_and_takes_no_second_press_meanwhile() {
        let mut state = speaking();
        let start = Instant::now();
        assert!(state.press_stop(start));
        assert_eq!(state.stop_phase(), StopPhase::Stopping);
        assert!(!state.press_stop(start), "a second press while stopping is not sent");

        state.stop_answered(&json!({ "active": false, "queued": 0 }), start + Duration::from_millis(30));
        assert_eq!(state.stop_phase(), StopPhase::Stopped);
        assert!(state.stop_offered(), "the answer keeps its place while it is said");
        assert!(!state.can_stop());

        assert!(!state.tick(start + Duration::from_millis(1000)));
        assert_eq!(state.next_tick(start + Duration::from_millis(1030)), Some(Duration::from_millis(500)));
        assert!(state.tick(start + Duration::from_millis(30) + STOPPED_FOR));
        assert_eq!(state.stop_phase(), StopPhase::Idle);
        assert!(!state.stop_offered());
        assert_eq!(state.next_tick(start + Duration::from_secs(9)), None);
    }

    #[test]
    fn a_stop_not_answered_in_time_or_refused_goes_back_to_idle() {
        let mut state = speaking();
        let start = Instant::now();
        assert!(state.press_stop(start));
        assert!(!state.tick(start + STOP_ANSWER_WAIT - Duration::from_millis(1)));
        assert!(state.tick(start + STOP_ANSWER_WAIT));
        assert_eq!(state.stop_phase(), StopPhase::Idle);
        assert!(state.can_stop(), "the speech still plays, so the stop can be pressed again");

        assert!(state.press_stop(start));
        state.stop_refused(Some("backend_unavailable"));
        assert_eq!(state.stop_phase(), StopPhase::Idle);
        assert_eq!(
            state.refusal(),
            Some(&VoiceRefusal { action: VoiceAction::Stop, code: "backend_unavailable".into() })
        );
        // The next press of either control takes the refusal away.
        assert!(state.press_stop(start));
        assert_eq!(state.refusal(), None);
    }

    #[test]
    fn mute_is_a_toggle_only_once_the_core_has_reported_it() {
        let mut state = VoiceState::default();
        assert!(!state.mute_known());
        assert!(!state.muted());
        assert_eq!(state.press_mute_toggle(), Some(MUTE), "before a report it is a plain mute");

        state.apply_route(&json!({ "observation_id": "4", "requested_muted": false, "phase": "open" }));
        assert!(state.mute_known());
        assert_eq!(state.press_mute_toggle(), Some(MUTE));
    }

    #[test]
    fn unmuting_waits_until_the_route_has_confirmed_the_mute() {
        let mut state = VoiceState::default();
        state.apply_route(&json!({ "observation_id": "7", "requested_muted": true, "phase": "confirming" }));
        assert!(state.muted());
        assert!(state.resume_blocked());
        assert_eq!(state.press_mute_toggle(), None);
        assert!(!state.tray_voice(true).can_toggle_mute);
        assert!(state.tray_voice(true).muted);

        state.apply_route(&json!({ "observation_id": "8", "requested_muted": true, "phase": "muted" }));
        assert!(!state.resume_blocked());
        assert_eq!(state.press_mute_toggle(), Some(RESUME));

        // A route that failed stays muted and cannot be resumed.
        state.apply_route(&json!({ "observation_id": "9", "requested_muted": true, "phase": "faulted" }));
        assert!(state.resume_blocked());
    }

    #[test]
    fn an_older_route_report_does_not_undo_a_newer_one() {
        let mut state = VoiceState::default();
        state.apply_route(&json!({ "observation_id": "12", "requested_muted": true, "phase": "muted" }));
        state.apply_route(&json!({ "observation_id": "11", "requested_muted": false, "phase": "open" }));
        assert!(state.muted(), "the report numbered 11 came late");
        state.apply_route(&json!({ "observation_id": "13", "requested_muted": false, "phase": "open" }));
        assert!(!state.muted());
    }

    #[test]
    fn muting_changes_nothing_about_the_stop_and_the_stop_nothing_about_the_mute() {
        let mut state = speaking();
        state.apply_route(&json!({ "observation_id": "1", "requested_muted": true, "phase": "muted" }));
        assert!(state.can_stop(), "muted speech can still be stopped");
        assert!(state.press_stop(Instant::now()));
        state.stop_answered(&json!({ "active": false, "queued": 0 }), Instant::now());
        assert!(state.muted(), "stopping does not unmute");
        assert_eq!(state.press_mute_toggle(), Some(RESUME));
    }

    #[test]
    fn the_scope_of_mute_follows_the_route() {
        let mut state = VoiceState::default();
        assert_eq!(state.mute_scope(), voice::MUTE_SCOPE_EXTERNAL);
        state.apply_route(&json!({ "observation_id": "1", "covers_direct": true }));
        assert_eq!(state.mute_scope(), voice::MUTE_SCOPE_DEVICE);
        state.apply_route(&json!({ "observation_id": "2", "managed": true, "covers_direct": true }));
        assert_eq!(state.mute_scope(), voice::MUTE_SCOPE_MANAGED);
    }

    #[test]
    fn the_tray_offers_only_what_a_press_would_do() {
        let state = VoiceState::default();
        assert_eq!(
            state.tray_voice(false),
            TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: false, muted: false, mic_input: None },
            "nothing is offered before the core is ready"
        );
        assert_eq!(
            state.tray_voice(true),
            TrayVoice { talk: None, can_stop_speech: false, can_toggle_mute: true, muted: false, mic_input: None }
        );
        assert!(speaking().tray_voice(true).can_stop_speech);
    }

    #[test]
    fn a_refusal_is_said_in_its_own_words_or_with_the_place_to_check() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let known = VoiceRefusal { action: VoiceAction::Stop, code: "voice_request_unconfirmed".into() };
            assert_eq!(known.words(), voice_ui::errors::VOICE_REQUEST_UNCONFIRMED.to_string(), "{language}");

            let unknown = VoiceRefusal { action: VoiceAction::Mute, code: "made_up_code".into() };
            let words = unknown.words();
            assert!(words.starts_with("made_up_code"), "{language}: {words}");
            assert!(words.contains(&voice_ui::MUTE_ROW.to_string()), "{language}: {words}");
        }
    }

    #[test]
    fn the_stop_names_the_queue_and_what_a_press_is_doing() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut state = speaking();
        assert_eq!(state.stop_words(), "Stop speech (2)");
        let now = Instant::now();
        state.press_stop(now);
        assert_eq!(state.stop_words(), "Stopping…");
        assert_eq!(state.stop_name(), "Stop speech (2)", "the name stays for assistive technology");
        state.stop_answered(&json!({ "active": false }), now);
        assert_eq!(state.stop_words(), "Stopped");
        assert_eq!(state.stop_name(), "Stop speech");
    }
}
