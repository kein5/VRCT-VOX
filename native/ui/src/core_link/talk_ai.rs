//! One Talk AI session per core run. UI pages may close and reopen. Stopping screen sharing ends the session.
//! Consume notifications as they arrive, before the bounded push history can lose them.
//! No status transition starts a microphone, shares a screen or grants consent.

use astarot_platform::{TalkAction, TalkTarget};
use serde_json::{Value, json};

use super::{CoreError, CoreLink, RequestId, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Direct,
    Proxy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    Connecting,
    Ready,
    Stopping,
    Failed,
}

/// The indicator and controls read the same snapshot, even with settings closed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Local identity from the start request, before the core assigns a session id.
    pub generation: TalkTarget,
    pub phase: Phase,
    pub mode: Option<Mode>,
    pub session_id: Option<u64>,
    pub provider_id: Option<String>,
    pub provider_name: Option<String>,
    pub proxy_state: Option<String>,
    pub sending_audio: bool,
    pub sending_screen: bool,
    pub screen_source: Option<String>,
    pub share_output: bool,
    pub game_shared: bool,
    pub stream_shared: bool,
    pub manual_turns: bool,
    pub error: Option<String>,
    /// Refusal of the latest control, independent of session status and stop errors.
    pub control_error: Option<String>,
}

impl Snapshot {
    fn read(value: &Value) -> Option<Self> {
        let phase = match value["phase"].as_str()? {
            "idle" => Phase::Idle,
            "connecting" => Phase::Connecting,
            "ready" => Phase::Ready,
            "failed" => Phase::Failed,
            _ => return None,
        };
        let mode = match value["mode"].as_str()? {
            "direct" => Mode::Direct,
            "proxy" => Mode::Proxy,
            _ => return None,
        };
        let string = |key: &str| value[key].as_str().map(str::to_owned);
        Some(Self {
            generation: TalkTarget::default(),
            phase,
            mode: Some(mode),
            session_id: Some(value["session_id"].as_u64()?),
            provider_id: string("provider_id"),
            provider_name: string("provider_name"),
            proxy_state: string("proxy_state"),
            sending_audio: value["sending_audio"] == true,
            sending_screen: value["sending_screen"] == true,
            screen_source: string("screen_source"),
            game_shared: value["game_shared"] == true,
            stream_shared: value["stream_shared"] == true,
            share_output: value["share_output"] == true,
            manual_turns: value["manual_turns"] == true,
            error: string("error"),
            control_error: None,
        })
    }

    pub fn allows(&self, action: TalkAction) -> bool {
        if action == TalkAction::Stop {
            return self.mode.is_some() && (self.active() || self.phase == Phase::Starting
                || (self.phase == Phase::Stopping && self.error.is_some()));
        }
        if self.phase != Phase::Ready || self.session_id.is_none() {
            return false;
        }
        match (self.mode, action) {
            (Some(Mode::Direct), TalkAction::Interrupt) => true,
            (Some(Mode::Direct), TalkAction::EndTurn) => self.manual_turns && self.sending_audio,
            (Some(Mode::Proxy), TalkAction::Interrupt) => matches!(self.proxy_state.as_deref(), Some("thinking" | "answering")),
            (Some(Mode::Proxy), TalkAction::Resume) => matches!(self.proxy_state.as_deref(), Some("yielded" | "rate_limited")),
            _ => false,
        }
    }

    pub(crate) fn can_share(&self) -> bool {
        self.mode == Some(Mode::Direct) && self.phase == Phase::Ready && self.session_id.is_some()
            && self.screen_source.is_none() && !self.sending_screen && !self.share_output && !self.game_shared && !self.stream_shared
    }

    fn active(&self) -> bool {
        matches!(self.phase, Phase::Connecting | Phase::Ready)
    }
}

/// Only the confirmation flow supplies a new consent. For proxy conversations the
/// user acknowledges virtual microphone output. Only Command::Band proves visibility.
pub enum Consent<'a> {
    Planned {
        provider: &'a str,
        destination: &'a str,
        game: Option<&'a str>,
        stream: Option<&'a str>,
        confirmed: Vec<&'a str>,
        epoch: u64,
    },
    Audio {
        provider: &'a str,
        destination: &'a str,
    },
    Proxy {
        backend: &'a str,
        destination: &'a str,
        virtual_mic_ack: bool,
    },
}

enum Command {
    Band(TalkTarget, Phase),
    ScreenBand(TalkTarget, String),
    Refresh,
    Control(TalkAction, TalkTarget),
}

#[derive(Default)]
pub(super) struct Session {
    view: Snapshot,
    // No IPC until the main window has drawn this generation's band.
    consent: Option<(&'static str, Value)>,
    screen_consent: Option<String>,
    review: Option<Value>,
    screen_reply: Option<RequestId>,
    audio_started: bool,
    audio_reply: Option<RequestId>,
    start_failed: bool,
    pending: Option<RequestId>,
    control: Option<RequestId>,
    // A ready or closed notification can beat the reply that identifies the session.
    early: Option<Snapshot>,
}

impl Session {
    fn confirm_screen(&mut self, generation: TalkTarget, destination: &str, source: &str) -> bool {
        if self.view.generation != generation || !self.view.can_share()
            || !matches!(source, "window" | "vr" | "monitor") || destination.is_empty() {
            return false;
        }
        self.view.screen_source = Some(source.to_owned());
        self.screen_consent = Some(destination.to_owned());
        true
    }

    fn notify(&mut self, next: Snapshot) {
        if self.consent.is_some() || self.view.mode != next.mode
            || (self.view.mode == Some(Mode::Direct) && next.provider_id != self.view.provider_id)
        {
            return;
        }
        if self.view.phase == Phase::Starting || (self.view.phase == Phase::Stopping && self.pending.is_some()) {
            // The core counts ids upwards, separately for direct and proxy sessions.
            if self.early.as_ref().is_none_or(|old| {
                next.session_id > old.session_id || (next.session_id == old.session_id && old.active())
            }) {
                self.early = Some(next);
            }
        } else if next.session_id == self.view.session_id {
            self.update(next);
        }
    }

    fn update(&mut self, mut next: Snapshot) {
        // Sharing never ends independently. A microphone event or earlier poll
        // can still carry a snapshot taken before the screen request.
        if next.active() && next.screen_source.is_none() {
            next.screen_source.clone_from(&self.view.screen_source);
        }
        if self.view.phase == Phase::Stopping && !next.active() {
            self.view = Snapshot::default();
        } else if self.view.active() && !(self.view.phase == Phase::Ready && next.phase == Phase::Connecting) {
            let control_error = self.view.control_error.take();
            self.view = Snapshot { generation: self.view.generation, control_error, ..next };
        }
    }

    pub(super) fn answer(&mut self, id: RequestId, outcome: &Result<Value, CoreError>) -> bool {
        if self.screen_reply == Some(id) {
            self.screen_reply = None;
            match outcome {
                Ok(value) => {
                    if let Some(next) = Snapshot::read(value).filter(|s| s.session_id == self.view.session_id
                        && s.mode == self.view.mode && s.provider_id == self.view.provider_id
                        && (!s.active() || s.screen_source == self.view.screen_source)) {
                        if !next.active() {
                            self.update(next);
                        }
                    } else {
                        self.start_failed = true;
                    }
                }
                Err(error) => {
                    self.view.screen_source = None;
                    self.view.control_error = Some(error.error_code().unwrap_or("talk_request_failed").to_owned());
                }
            }
            return true;
        }
        if self.audio_reply == Some(id) {
            self.audio_reply = None;
            if self.view.phase == Phase::Stopping {
                return true;
            }
            // The first microphone block can beat this reply. Never overwrite a
            // newer sending notification with the initial snapshot.
            let next = outcome.as_ref().ok().and_then(Snapshot::read).filter(|s| {
                s.session_id == self.view.session_id && s.mode == self.view.mode && s.provider_id == self.view.provider_id
            });
            match next {
                Some(next) if next.phase == Phase::Ready => {
                    self.audio_started = true;
                    if next.sending_audio || !self.view.sending_audio {
                        self.update(next);
                    }
                }
                Some(next) if !next.active() => self.update(next),
                _ => self.start_failed = true,
            }
            return true;
        }
        if self.control == Some(id) {
            self.control = None;
            self.view.control_error = outcome.as_ref().err()
                .map(|error| error.error_code().unwrap_or("talk_request_failed").to_owned());
            return true;
        }
        if self.pending != Some(id) {
            return false;
        }
        self.pending = None;
        let early = self.early.take();
        let value = match outcome {
            Ok(value) => value,
            Err(error) => {
                let code = error.error_code().unwrap_or("talk_request_failed").to_owned();
                if self.view.phase == Phase::Starting {
                    self.view = Snapshot {
                        mode: self.view.mode,
                        phase: Phase::Failed,
                        ..Default::default()
                    };
                }
                self.view.error = Some(code);
                return true;
            }
        };
        match self.view.phase {
            Phase::Starting => {
                let Some(mut started) = Snapshot::read(value).filter(|s| {
                    s.mode == self.view.mode && (s.mode != Some(Mode::Direct) || s.provider_id == self.view.provider_id)
                }) else {
                    // The core might be connected. End it on the next update.
                    self.start_failed = true;
                    self.view.phase = Phase::Connecting;
                    self.view.error = Some("talk_request_failed".into());
                    return true;
                };
                if let Some(next) = early.filter(|s| s.session_id == started.session_id && started.active()) {
                    started = next;
                }
                started.generation = self.view.generation;
                self.view = started;
            }
            Phase::Stopping => {
                // The proxy worker may still be ending. Wait for its final notification.
                if let Some(next) = Snapshot::read(value).filter(Snapshot::active) {
                    self.view.session_id = next.session_id;
                    if let Some(last) = early.filter(|s| s.session_id == next.session_id) {
                        self.update(last);
                    }
                } else {
                    self.view = Snapshot::default();
                }
            }
            Phase::Connecting | Phase::Ready => {
                if value["phase"] == "idle" && value["session_id"].is_null() {
                    self.view = Snapshot::default();
                } else if let Some(next) = Snapshot::read(value) {
                    self.notify(next);
                }
            }
            _ => {}
        }
        true
    }
}

impl State {
    pub(super) fn talk_notification(&mut self, value: &Value) {
        // An outstanding read may have sampled the session before this notification.
        let Some(next) = Snapshot::read(value) else { return };
        if self.talk.view.active()
            && self.talk.view.mode == next.mode
            && self.talk.view.session_id == next.session_id
            && let Some(id) = self.talk.pending.take()
        {
            self.pending.remove(&id);
        }
        self.talk.notify(next);
        self.clear_inactive_control();
    }

    pub(super) fn clear_inactive_control(&mut self) {
        if !self.talk.view.active() {
            self.talk.screen_consent = None;
            self.talk.review = None;
            if let Some(id) = self.talk.screen_reply.take() {
                self.pending.remove(&id);
            }
            if let Some(id) = self.talk.audio_reply.take() {
                self.pending.remove(&id);
            }
            self.talk.view.control_error = None;
            if let Some(id) = self.talk.control.take() {
                self.pending.remove(&id);
            }
        }
    }

    pub(super) fn reset_talk(&mut self) {
        if let Some(id) = self.talk.pending {
            self.pending.remove(&id);
        }
        if let Some(id) = self.talk.control {
            self.pending.remove(&id);
        }
        if let Some(id) = self.talk.screen_reply {
            self.pending.remove(&id);
        }
        if let Some(id) = self.talk.audio_reply {
            self.pending.remove(&id);
        }
        self.partial_speakers.clear();
        self.talk = Session::default();
    }

    // Starting also covers a request already sent to the core. Only a consent
    // still held here can be withdrawn without ending an active conversation.
    fn cancel_unsubmitted_talk(&mut self) -> bool {
        if self.talk.consent.is_none() {
            return false;
        }
        self.reset_talk();
        true
    }

    fn confirm_talk(&mut self, consent: Consent<'_>) -> bool {
        if self.exit_code.is_some() || !self.slices.status.ready
            || !matches!(self.talk.view.phase, Phase::Idle | Phase::Failed) {
            return false;
        }
        let (mode, provider, endpoint, data) = match consent {
            Consent::Planned { provider, destination, game, stream, confirmed, epoch }
                if (game.is_some() || stream.is_some()) && game.into_iter().chain(stream)
                    .filter(|id| astarot_core::controller::messages::plan::conversation::shared_device(id))
                    .eq(confirmed.iter().copied()) => (
                Mode::Direct,
                provider,
                "/set/enable/talk_ai",
                json!({"provider": provider, "destination": destination, "consent": {"audio": true,
                    "answers": {"game": game, "stream": stream, "confirmed": confirmed, "epoch": epoch}}}),
            ),
            Consent::Audio { provider, destination } => (
                Mode::Direct,
                provider,
                "/set/enable/talk_ai",
                json!({"provider": provider, "destination": destination, "consent": {"audio": true}}),
            ),
            Consent::Proxy {
                backend,
                destination,
                virtual_mic_ack: true,
            } => (
                Mode::Proxy,
                backend,
                "/set/enable/talk_ai_proxy",
                json!({"backend": backend, "destination": destination,
                    "consent": {"proxy": true}, "virtual_mic_ack": true}),
            ),
            _ => return false,
        };
        let Some(generation) = TalkTarget::allocate() else { return false };
        self.reset_talk();
        self.talk.consent = Some((endpoint, data));
        self.talk.view = Snapshot {
            generation,
            phase: Phase::Starting,
            provider_id: Some(provider.to_owned()),
            mode: Some(mode),
            ..Default::default()
        };
        true
    }

    fn prepare_talk(&mut self, command: Command) -> Option<(RequestId, &'static str, Value)> {
        if self.exit_code.is_some() || !self.slices.status.ready {
            return None;
        }
        let view = &mut self.talk.view;
        let (endpoint, data) = match command {
            Command::Band(generation, phase) if generation == view.generation && phase == view.phase => {
                match phase {
                    Phase::Starting => {
                        let (endpoint, mut data) = self.talk.consent.take()?;
                        data["indicator_visible"] = true.into();
                        (endpoint, data)
                    }
                    Phase::Ready if view.mode == Some(Mode::Direct) && !self.talk.audio_started
                        && self.talk.audio_reply.is_none() && !self.talk.start_failed => {
                        let endpoint = "/set/enable/talk_ai_audio";
                        let data = json!({"session_id": view.session_id?, "indicator_visible": true});
                        let id = self.allocate_id();
                        self.talk.audio_reply = Some(id);
                        self.pending.insert(id, endpoint.to_owned());
                        return Some((id, endpoint, data));
                    }
                    _ => return None,
                }
            }
            Command::ScreenBand(generation, source) if generation == view.generation
                && view.phase == Phase::Ready && view.screen_source.as_ref() == Some(&source) => {
                // A later visible frame retries after the microphone handover. Preserve
                // both consents until the matching audio start has succeeded.
                if !self.talk.audio_started || self.talk.start_failed { return None; }
                let destination = self.talk.screen_consent.take()?;
                let endpoint = "/set/enable/talk_ai_screen";
                let mut data = json!({"session_id": view.session_id?, "destination": destination,
                    "source": source, "consent": {"screen": true}, "indicator_visible": true});
                let id = self.allocate_id();
                if let Some(grant) = self.talk.review.take() { data["review"] = grant; }
                self.talk.screen_reply = Some(id);
                self.pending.insert(id, endpoint.to_owned());
                return Some((id, endpoint, data));
            }
            Command::Refresh if view.active() && self.talk.pending.is_none() => {
                ("/get/data/talk_ai_status", Value::Null)
            }
            Command::Control(action, generation) if generation == view.generation && view.allows(action) => {
                if action != TalkAction::Stop {
                    let endpoint = match (view.mode?, action) {
                        (Mode::Direct, TalkAction::Interrupt) => "/set/data/talk_ai_interrupt",
                        (Mode::Direct, TalkAction::EndTurn) => "/set/data/talk_ai_end_turn",
                        (Mode::Proxy, TalkAction::Interrupt) => "/set/data/talk_ai_proxy_stop_answer",
                        (Mode::Proxy, TalkAction::Resume) => "/set/data/talk_ai_proxy_resume",
                        _ => return None,
                    };
                    // Only the latest press may change the message. A status read can
                    // complete independently, even while the control is in flight.
                    let data = json!({"session_id": view.session_id?});
                    let id = self.allocate_id();
                    if let Some(old) = self.talk.control.replace(id) {
                        self.pending.remove(&old);
                    }
                    self.pending.insert(id, endpoint.to_owned());
                    return Some((id, endpoint, data));
                }
                view.phase = Phase::Stopping;
                view.error = None;

                match view.mode? {
                    Mode::Direct if view.screen_source.is_some() && self.talk.screen_consent.is_none()
                        && self.talk.screen_reply.is_none() && !self.talk.start_failed =>
                        ("/set/disable/talk_ai_screen", json!({"session_id": view.session_id?})),
                    Mode::Direct => ("/set/disable/talk_ai", Value::Null),
                    Mode::Proxy => ("/set/disable/talk_ai_proxy", Value::Null),
                }
            }
            _ => return None,
        };
        self.clear_inactive_control();
        let id = self.allocate_id();
        if let Some(old) = self.talk.pending.replace(id) {
            self.pending.remove(&old);
        }
        self.pending.insert(id, endpoint.to_owned());
        Some((id, endpoint, data))
    }
}

impl CoreLink {
    pub fn talk_target(&self) -> TalkTarget {
        self.shared.lock().talk.view.generation
    }

    pub fn talk_ai(&self) -> Snapshot {
        self.shared.lock().talk.view.clone()
    }

    /// Record one confirmation. Only a subsequent band frame can open the connection.
    pub fn start_talk_ai(&self, consent: Consent<'_>) -> bool {
        let order = self.talk_commands.lock().unwrap();
        let accepted = self.shared.lock().confirm_talk(consent);
        drop(order);
        if accepted {
            self.shared.wake();
        }
        accepted
    }

    pub(crate) fn cancel_unsubmitted_talk(&self) {
        let order = self.talk_commands.lock().unwrap();
        let cancelled = self.shared.lock().cancel_unsubmitted_talk();
        drop(order);
        if cancelled {
            self.shared.wake();
        }
    }

    pub(crate) fn confirm_screen(&self, generation: TalkTarget, destination: &str, source: &str, review: Option<Value>) {
        let mut shared = self.shared.lock();
        if shared.talk.confirm_screen(generation, destination, source) {
            shared.talk.review = review;
            drop(shared);
            self.shared.wake();
        }
    }

    pub(crate) fn screen_band_shown(&self, generation: TalkTarget, source: String) {
        self.talk_command(Command::ScreenBand(generation, source));
    }

    pub(crate) fn talk_band_shown(&self, generation: TalkTarget, phase: Phase) {
        self.talk_command(Command::Band(generation, phase));
    }

    pub(crate) fn talk_start_failed(&self, generation: TalkTarget) -> bool {
        let state = self.shared.lock();
        state.talk.view.generation == generation && state.talk.start_failed
    }

    pub fn stop_talk_ai(&self) -> bool {
        self.control_talk_ai(TalkAction::Stop, self.talk_ai().generation)
    }

    pub fn control_talk_ai(&self, action: TalkAction, generation: TalkTarget) -> bool {
        self.talk_command(Command::Control(action, generation))
    }

    pub fn refresh_talk_ai(&self) -> bool {
        self.talk_command(Command::Refresh)
    }

    fn talk_command(&self, command: Command) -> bool {
        // Keep enqueue order across windows. Each enable/disable pair shares one
        // dispatch lock in the core. Neither endpoint answers synchronously.
        let order = self.talk_commands.lock().unwrap();
        let mut state = self.shared.lock();
        if let Command::Control(TalkAction::Stop, generation) = command
            && generation == state.talk.view.generation && state.cancel_unsubmitted_talk()
        {
            drop(state);
            drop(order);
            self.shared.wake();
            return true;
        }
        let request = state.prepare_talk(command);
        drop(state);
        let Some((id, endpoint, data)) = request else {
            return false;
        };
        self.send_with_id(endpoint, (!data.is_null()).then_some(&data), &id.wire());
        drop(order);
        self.shared.wake();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_link::{
        Shared,
        tests::{change, line},
    };
    use astarot_core::ui_snapshot::{Changed, Slices};

    struct Run(Shared);

    impl Run {
        fn ready() -> Self {
            let run = Self(Shared::new(0));
            let mut slices = Slices::default();
            slices.status.ready = true;
            run.0.observe(&change(1, Changed::STATUS, &slices, None));
            run
        }

        fn view(&self) -> Snapshot {
            self.0.lock().talk.view.clone()
        }

        fn send(&self, command: Command) -> Option<(RequestId, &'static str, Value)> {
            self.0.lock().prepare_talk(command)
        }

        fn confirm(&self, consent: Consent<'_>) -> bool {
            self.0.lock().confirm_talk(consent)
        }

        fn band(&self) -> Option<(RequestId, &'static str, Value)> {
            let view = self.view();
            self.send(Command::Band(view.generation, view.phase))
        }

        fn begin(&self, consent: Consent<'_>) -> Option<(RequestId, &'static str, Value)> {
            self.confirm(consent).then(|| self.band()).flatten()
        }

        fn start(&self) -> RequestId {
            let (id, endpoint, data) = self.begin(direct()).unwrap();
            assert_eq!(endpoint, "/set/enable/talk_ai");
            assert_eq!(
                data,
                json!({"provider":"openai", "destination":"test", "consent":{"audio":true}, "indicator_visible":true})
            );
            id
        }

        fn receive(&self, id: Option<RequestId>, status: u16, result: Value) {
            let state = self.0.lock();
            let endpoint = id
                .and_then(|i| state.pending.get(&i))
                .map(String::as_str)
                .unwrap_or("/run/talk_ai_status");
            let event = line(status, endpoint, result, id.map(|i| i.wire()));
            let update = change(state.generation + 1, Changed::NOTHING, &state.slices, Some(event));
            drop(state);
            self.0.observe(&update);
        }

        fn push(&self, value: Value) {
            self.receive(None, 200, value);
        }

        fn reply(&self, id: RequestId, value: Value) {
            self.receive(Some(id), 200, value);
        }
    }

    fn direct() -> Consent<'static> {
        Consent::Audio {
            provider: "openai",
            destination: "test",
        }
    }

    fn status(id: u64, phase: &str) -> Value {
        json!({"mode":"direct","provider_id":"openai", "session_id":id, "phase":phase})
    }

    #[test]
    // CT-17 (docs/spec/contracts.md): a frame authorizes only its own generation and phase.
    fn a_ready_band_arms_audio_once_for_the_confirmed_service_only() {
        let run = Run::ready();
        let mut previous = TalkTarget::default();
        for (id, provider) in [(1, "openai"), (2, "gemini"), (3, "vllm_omni")] {
            let address = format!("ws://127.0.0.1/{provider}");
            assert!(run.confirm(Consent::Audio { provider, destination: &address }));
            assert!(run.send(Command::Band(previous, Phase::Starting)).is_none());
            let (start, _, data) = run.band().unwrap();
            assert_eq!(data["destination"], address);
            assert_eq!(data["provider"], provider);
            assert!(run.band().is_none());
            let generation = run.view().generation;
            let mut ready = json!({"mode":"direct", "provider_id":provider, "session_id":id, "phase":"ready"});
            run.reply(start, ready.clone());
            assert!(run.send(Command::Band(generation, Phase::Starting)).is_none());
            assert!(run.send(Command::Band(previous, Phase::Ready)).is_none());
            let (audio, endpoint, data) = run.band().unwrap();
            assert_eq!(endpoint, "/set/enable/talk_ai_audio");
            assert_eq!(data, json!({"session_id":id, "indicator_visible":true}));
            assert!(run.band().is_none());
            let before = ready.clone();
            ready["sending_audio"] = true.into();
            run.push(ready.clone());
            run.reply(audio, before);
            assert!(run.view().sending_audio);
            assert_eq!(run.view().provider_id.as_deref(), Some(provider));
            assert!(run.band().is_none());
            let stop = run.send(Command::Control(TalkAction::Stop, generation)).unwrap().0;
            run.reply(stop, json!({"phase":"idle"}));
            run.push(ready);
            assert_eq!(run.view(), Snapshot::default());
            previous = generation;
        }
    }

    #[test]
    fn screen_consent_is_bound_to_one_source_and_generation_even_across_stale_reads() {
        let run = Run::ready();
        let mut previous = TalkTarget::default();
        for (id, source) in [(1, "window"), (2, "vr"), (3, "monitor")] {
            run.reply(run.start(), status(id, "ready"));
            let audio = run.band().unwrap().0;
            run.reply(audio, status(id, "ready"));
            let generation = run.view().generation;
            let shown = |target, source: &str| run.send(Command::ScreenBand(target, source.into()));
            assert!(shown(generation, source).is_none());
            let confirm = |target, source| run.0.lock().talk.confirm_screen(target, "test", source);
            assert!(!confirm(previous, source));
            assert!(!confirm(generation, "other"));
            assert!(confirm(generation, source));
            assert!(!confirm(generation, source));
            run.push(status(id, "ready"));
            assert!(shown(previous, source).is_none());
            assert!(shown(generation, "other").is_none());
            let (request, endpoint, data) = shown(generation, source).unwrap();
            assert_eq!(endpoint, "/set/enable/talk_ai_screen");
            assert_eq!(data, json!({"session_id":id, "destination":"test", "source":source,
                "consent":{"screen":true}, "indicator_visible":true}));
            assert!(shown(generation, source).is_none());
            let (stop, endpoint, _) = run.send(Command::Control(TalkAction::Stop, generation)).unwrap();
            assert_eq!(endpoint, "/set/disable/talk_ai");
            run.reply(stop, json!({"phase":"idle"}));
            run.reply(request, status(id, "ready"));
            assert_eq!(run.view(), Snapshot::default());
            previous = generation;
        }
    }

    #[test]
    fn sharing_waits_for_the_audio_reply_even_after_a_microphone_notification() {
        for success in [true, false] {
            let run = Run::ready();
            let consent = Consent::Audio { provider: "gemini", destination: "test" };
            let start = run.begin(consent).unwrap().0;
            let mut ready = status(1, "ready");
            ready["provider_id"] = "gemini".into();
            run.reply(start, ready.clone());
            let generation = run.view().generation;
            let shown = || run.send(Command::ScreenBand(generation, "window".into()));
            let grant = json!({"model":"example","silent":false});
            {
                let mut state = run.0.lock();
                assert!(state.talk.confirm_screen(generation, "test", "window"));
                state.talk.review = Some(grant.clone());
            }
            assert!(shown().is_none());
            let audio = run.band().unwrap().0;
            let mut sending = ready.clone();
            sending["sending_audio"] = true.into();
            run.push(sending);
            assert!(shown().is_none());
            if success {
                run.reply(audio, ready);
                let (_, endpoint, data) = shown().unwrap();
                assert_eq!(endpoint, "/set/enable/talk_ai_screen");
                assert_eq!(data["destination"], "test");
                assert_eq!(data["review"], grant);
                assert!(run.view().sending_audio);
            } else {
                run.receive(Some(audio), 409, json!({"error_code":"talk_not_ready"}));
            }
            assert!(shown().is_none());
        }
    }

    #[test]
    fn screen_sharing_is_unavailable_with_public_answers_or_proxy_mode() {
        let mut view = Snapshot::read(&status(1, "ready")).unwrap();
        assert!(view.can_share());
        view.game_shared = true;
        assert!(!view.can_share());
        view.game_shared = false;
        view.stream_shared = true;
        assert!(!view.can_share());
        view.stream_shared = false;
        view.mode = Some(Mode::Proxy);
        assert!(!view.can_share());
    }

    #[test]
    fn a_reply_for_another_provider_cannot_authorize_the_microphone() {
        let run = Run::ready();
        let start = run.start();
        let mut other = status(4, "ready");
        other["provider_id"] = "gemini".into();
        run.push(other.clone());
        run.reply(start, other);
        assert!(run.0.lock().talk.start_failed);
        assert!(run.band().is_none());
        assert_eq!(run.view().provider_id.as_deref(), Some("openai"));
    }

    #[test]
    fn refused_audio_is_terminal_and_a_new_confirmation_clears_the_failure() {
        let run = Run::ready();
        run.reply(run.start(), status(1, "ready"));
        let audio = run.band().unwrap().0;
        run.receive(Some(audio), 409, json!({"error_code":"talk_not_ready"}));
        assert!(run.0.lock().talk.start_failed);
        assert!(run.band().is_none());
        let stop = run.send(Command::Control(TalkAction::Stop, run.view().generation)).unwrap().0;
        run.reply(stop, json!({"phase":"idle"}));
        run.start();
        assert!(!run.0.lock().talk.start_failed);
    }

    #[test]
    fn a_late_microphone_reply_cannot_restart_a_stopped_conversation() {
        let run = Run::ready();
        run.reply(run.start(), status(1, "ready"));
        let audio = run.band().unwrap().0;
        let stop = run.send(Command::Control(TalkAction::Stop, run.view().generation)).unwrap().0;
        run.reply(stop, json!({"phase":"idle"}));
        run.reply(run.start(), status(2, "connecting"));
        run.reply(audio, status(1, "ready"));
        assert_eq!(run.view().phase, Phase::Connecting);
        assert!(run.band().is_none());
    }

    #[test]
    fn ready_before_start_reply_is_matched_by_mode_and_id_and_never_sends_media() {
        let run = Run::ready();
        assert_eq!(run.view(), Snapshot::default());
        let start = run.start();
        assert!(run.begin(direct()).is_none());
        run.push(status(4, "ready"));
        run.push(status(3, "failed"));
        run.push(json!({"mode":"proxy","session_id":4,"phase":"failed"}));
        assert_eq!(run.view().phase, Phase::Starting);
        assert_eq!(run.view().provider_id.as_deref(), Some("openai"));
        run.reply(start, status(4, "connecting"));
        assert_eq!(run.view().phase, Phase::Ready);
        assert!(!run.view().sending_audio && !run.view().sending_screen);
        assert!(run.begin(direct()).is_none());
        let state = run.0.lock();
        assert!(state.pending.is_empty() && state.done.is_empty());
        assert_eq!(state.next_request, 2);
    }

    #[test]
    fn stopping_before_the_start_reply_blocks_late_ready_and_double_presses() {
        let run = Run::ready();
        let start = run.start();
        let (stop, endpoint, _) = run.send(Command::Control(TalkAction::Stop, run.view().generation)).unwrap();
        assert_eq!(endpoint, "/set/disable/talk_ai");
        assert!(run.send(Command::Control(TalkAction::Stop, run.view().generation)).is_none());
        assert!(run.begin(direct()).is_none());
        run.push(status(1, "ready"));
        assert_eq!(run.view().phase, Phase::Stopping);
        run.reply(stop, json!({"phase":"idle","session_id":null}));
        let second = run.start();
        run.reply(start, status(1, "ready"));
        run.push(status(1, "ready"));
        run.reply(second, status(2, "connecting"));
        assert_eq!(run.view().phase, Phase::Connecting);
        run.push(status(2, "ready"));
        assert_eq!(run.view().session_id, Some(2));
        assert_eq!(run.view().phase, Phase::Ready);
    }

    #[test]
    fn notification_wins_over_a_stale_read_and_failure_is_terminal() {
        let run = Run::ready();
        run.reply(run.start(), status(1, "connecting"));
        let (read, endpoint, _) = run.send(Command::Refresh).unwrap();
        assert_eq!(endpoint, "/get/data/talk_ai_status");
        assert!(run.send(Command::Refresh).is_none());
        run.push(
            json!({"mode":"direct","provider_id":"openai","session_id":1,"phase":"ready","sending_audio":true,
            "sending_screen":true,"screen_source":"monitor","manual_turns":true,"share_output":true}),
        );
        run.reply(read, status(1, "ready"));
        let view = run.view();
        assert!(view.sending_audio && view.sending_screen && view.manual_turns && view.share_output);
        assert_eq!(view.screen_source.as_deref(), Some("monitor"));
        run.push(json!({"mode":"direct","provider_id":"openai","session_id":1,"phase":"failed","error":"lost"}));
        run.push(status(1, "ready"));
        assert_eq!(run.view().phase, Phase::Failed);
        assert_eq!(run.view().error.as_deref(), Some("lost"));
        assert!(!run.view().sending_audio);
        run.start();
    }

    #[test]
    fn proxy_refusals_and_timeouts_stay_with_the_proxy_controls() {
        let run = Run::ready();
        let start = || run.begin(Consent::Proxy { backend: "local", destination: "test", virtual_mic_ack: true }).unwrap().0;
        run.receive(Some(start()), 409, json!({"error_code":"talk_proxy_feedback"}));
        assert_eq!(run.view().mode, Some(Mode::Proxy));
        assert_eq!(run.view().error.as_deref(), Some("talk_proxy_feedback"));
        run.reply(start(), json!({"mode":"proxy","session_id":2,"phase":"ready"}));
        run.push(json!({"mode":"proxy","session_id":2,"phase":"idle","error":"talk_proxy_unattended"}));
        assert_eq!(run.view().error.as_deref(), Some("talk_proxy_unattended"));
        assert!(!run.view().allows(TalkAction::Resume));
    }

    #[test]
    fn a_refused_start_can_be_retried_and_a_refused_stop_does_not_restore_ready() {
        let run = Run::ready();
        run.receive(Some(run.start()), 409, json!({"error_code":"talk_key_required"}));
        assert_eq!(run.view().error.as_deref(), Some("talk_key_required"));
        run.reply(run.start(), status(1, "ready"));
        let stop = run.send(Command::Control(TalkAction::Stop, run.view().generation)).unwrap().0;
        run.receive(Some(stop), 500, Value::Null);
        run.push(status(1, "ready"));
        assert_eq!(run.view().phase, Phase::Stopping);
        assert!(run.send(Command::Control(TalkAction::Stop, run.view().generation)).is_some());
    }

    #[test]
    fn an_idle_read_clears_the_session_and_a_late_push_cannot_reopen_it() {
        let run = Run::ready();
        run.reply(run.start(), status(1, "ready"));
        let read = run.send(Command::Refresh).unwrap().0;
        run.reply(read, json!({"phase":"idle", "session_id":null, "mode":null}));
        run.push(status(1, "ready"));
        assert_eq!(run.view(), Snapshot::default());
    }

    #[test]
    fn a_disconnect_discards_requests_and_a_new_run_needs_new_consent() {
        let run = Run::ready();
        let start = run.start();
        run.0.ended(1);
        run.reply(start, status(1, "ready"));
        run.push(status(1, "ready"));
        assert_eq!(run.view(), Snapshot::default());
        assert!(run.begin(direct()).is_none());
        let restarted = Run::ready();
        restarted.push(status(1, "ready"));
        assert_eq!(restarted.view(), Snapshot::default());
        assert_eq!(restarted.0.lock().next_request, 1);
    }

    #[test]
    fn controls_follow_the_session_and_do_not_displace_a_status_read() {
        use TalkAction::*;
        let run = Run::ready();
        let start = run.start();
        let old = run.view().generation;
        let press = |action| run.send(Command::Control(action, old));
        assert!(press(Interrupt).is_none());
        run.reply(start, status(17, "ready"));
        assert!(press(Resume).is_none());
        assert!(press(EndTurn).is_none());
        let mut ready = status(17, "ready");
        ready["sending_audio"] = true.into();
        run.push(ready.clone());
        assert!(press(EndTurn).is_none());
        ready["manual_turns"] = true.into();
        run.push(ready);
        let read = run.send(Command::Refresh).unwrap().0;
        for (action, expected) in [(Interrupt, "/set/data/talk_ai_interrupt"), (EndTurn, "/set/data/talk_ai_end_turn")] {
            let (_, endpoint, data) = press(action).unwrap();
            assert_eq!(endpoint, expected);
            assert_eq!(data, json!({"session_id":17}));
        }
        assert_eq!(run.0.lock().talk.pending, Some(read));
        run.push(status(17, "idle"));
        assert!(press(Stop).is_none());
        let next = run.start();
        assert!(press(Stop).is_none());
        run.reply(next, status(18, "ready"));
        assert!(press(Interrupt).is_none());
        assert!(press(Stop).is_none());
        assert_eq!(run.view().phase, Phase::Ready);
    }

    #[test]
    fn control_refusals_survive_status_updates_until_a_newer_press_succeeds() {
        let run = Run::ready();
        run.reply(run.start(), status(3, "ready"));
        let press = || run.send(Command::Control(TalkAction::Interrupt, run.view().generation)).unwrap().0;
        let read = run.send(Command::Refresh).unwrap().0;
        let refused = press();
        run.receive(Some(refused), 409, json!({"error_code":"talk_not_ready"}));
        assert_eq!(run.0.lock().talk.pending, Some(read));
        run.reply(read, status(3, "ready"));
        run.push(status(3, "ready"));
        assert_eq!(run.view().control_error.as_deref(), Some("talk_not_ready"));
        assert_eq!(run.view().error, None);

        let older = press();
        let newer = press();
        run.push(status(3, "ready"));
        run.reply(newer, json!(true));
        run.receive(Some(older), 409, Value::Null);
        assert_eq!(run.view().control_error, None);
        let last = press();
        run.push(status(3, "idle"));
        assert!(run.0.lock().pending.is_empty());
        run.reply(run.start(), status(4, "ready"));
        run.receive(Some(last), 409, Value::Null);
        assert_eq!(run.view().control_error, None);
        assert!(run.0.lock().done.is_empty());
    }

    #[test]
    fn proxy_controls_only_apply_while_answering_or_holding_back() {
        use TalkAction::*;
        let run = Run::ready();
        let start = run.begin(Consent::Proxy {
            backend: "test", destination: "test", virtual_mic_ack: true,
        }).unwrap().0;
        run.reply(start, json!({"mode":"proxy", "session_id":12, "phase":"connecting"}));
        for state in ["listening", "thinking", "answering", "yielded", "rate_limited", "muted", "unknown"] {
            run.push(json!({"mode":"proxy", "session_id":12, "phase":"ready", "proxy_state":state}));
            for (action, allowed, expected) in [
                (Interrupt, matches!(state, "thinking" | "answering"), "/set/data/talk_ai_proxy_stop_answer"),
                (Resume, matches!(state, "yielded" | "rate_limited"), "/set/data/talk_ai_proxy_resume"),
                (EndTurn, false, ""),
            ] {
                let request = run.send(Command::Control(action, run.view().generation));
                assert_eq!(request.is_some(), allowed, "{action:?} in {state}");
                if let Some((_, endpoint, data)) = request {
                    assert_eq!(endpoint, expected);
                    assert_eq!(data, json!({"session_id":12}));
                }
            }
        }
    }

    #[test]
    fn leaving_revokes_only_a_start_that_has_not_crossed_the_band() {
        let run = Run::ready();
        let proxy = || Consent::Proxy { backend: "local", destination: "test", virtual_mic_ack: true };
        assert!(run.confirm(proxy()));
        let old = run.view().generation;
        assert!(run.0.lock().cancel_unsubmitted_talk());
        assert!(run.send(Command::Band(old, Phase::Starting)).is_none());
        assert!(run.confirm(proxy()));
        assert!(run.send(Command::Band(old, Phase::Starting)).is_none());
        let start = run.band().unwrap().0;
        assert!(!run.0.lock().cancel_unsubmitted_talk());
        run.reply(start, json!({"mode":"proxy","session_id":12,"phase":"ready"}));
        assert!(!run.0.lock().cancel_unsubmitted_talk());
        assert_eq!(run.view().phase, Phase::Ready);
    }

    #[test]
    fn direct_session_excludes_proxy_even_before_the_band_is_drawn() {
        let run = Run::ready();
        assert!(run.confirm(direct()));
        assert!(!run.confirm(Consent::Proxy { backend: "local", destination: "test", virtual_mic_ack: true }));
        assert_eq!(run.band().unwrap().1, "/set/enable/talk_ai");
    }

    #[test]
    fn proxy_requires_both_confirmations_and_waits_for_worker_exit_in_either_order() {
        for closed_first in [false, true] {
            let run = Run::ready();
            let proxy = |virtual_mic_ack| Consent::Proxy { backend: "local", destination: "test", virtual_mic_ack };
            assert!(!run.confirm(proxy(false)));
            assert!(run.confirm(proxy(true)));
            assert!(run.send(Command::Band(TalkTarget::default(), Phase::Starting)).is_none());
            let (_, endpoint, data) = run.band().unwrap();
            assert_eq!(data, json!({"backend":"local","destination":"test","consent":{"proxy":true},
                "virtual_mic_ack":true,"indicator_visible":true}));
            assert!(run.band().is_none());
            assert_eq!(endpoint, "/set/enable/talk_ai_proxy");
            assert_eq!(data["consent"]["proxy"], true);
            assert!(run.begin(direct()).is_none());
            let (stop, endpoint, _) = run.send(Command::Control(TalkAction::Stop, run.view().generation)).unwrap();
            assert_eq!(endpoint, "/set/disable/talk_ai_proxy");
            let closed = json!({"session_id":1,"mode":"proxy","phase":"idle"});
            if closed_first {
                run.push(closed.clone());
            }
            run.reply(stop, json!({"session_id":1,"mode":"proxy","phase":"ready"}));
            if !closed_first {
                assert_eq!(run.view().phase, Phase::Stopping);
                run.push(closed);
            }
            assert_eq!(run.view(), Snapshot::default());
        }
    }
}
