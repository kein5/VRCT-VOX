//! One Talk AI session per core run. Screens can come and go between any two lines.
//! Consume notifications as they arrive, before the bounded push history can lose them.
//! No status transition starts a microphone, shares a screen or grants consent.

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
    pub manual_turns: bool,
    pub error: Option<String>,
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
            phase,
            mode: Some(mode),
            session_id: Some(value["session_id"].as_u64()?),
            provider_id: string("provider_id"),
            provider_name: string("provider_name"),
            proxy_state: string("proxy_state"),
            sending_audio: value["sending_audio"] == true,
            sending_screen: value["sending_screen"] == true,
            screen_source: string("screen_source"),
            share_output: value["share_output"] == true,
            manual_turns: value["manual_turns"] == true,
            error: string("error"),
        })
    }

    fn active(&self) -> bool {
        matches!(self.phase, Phase::Connecting | Phase::Ready)
    }
}

/// Only the confirmation flow supplies a new consent. For proxy conversations the
/// indicator must already be visible and virtual microphone output acknowledged.
pub enum Consent<'a> {
    Audio {
        provider: &'a str,
        destination: &'a str,
    },
    Proxy {
        backend: &'a str,
        destination: &'a str,
        virtual_mic_ack: bool,
        indicator_visible: bool,
    },
}

enum Command<'a> {
    Start(Consent<'a>),
    Refresh,
    Stop,
}

#[derive(Default)]
pub(super) struct Session {
    view: Snapshot,
    pending: Option<RequestId>,
    // A ready or closed notification can beat the reply that identifies the session.
    early: Option<Snapshot>,
}

impl Session {
    fn notify(&mut self, next: Snapshot) {
        if self.view.mode != next.mode {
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

    fn update(&mut self, next: Snapshot) {
        if self.view.phase == Phase::Stopping && !next.active() {
            self.view = Snapshot::default();
        } else if self.view.active() && !(self.view.phase == Phase::Ready && next.phase == Phase::Connecting) {
            self.view = next;
        }
    }

    pub(super) fn answer(&mut self, id: RequestId, outcome: &Result<Value, CoreError>) -> bool {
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
                let Some(mut started) = Snapshot::read(value).filter(|s| s.mode == self.view.mode) else {
                    // Keep stop available if the core accepted a start we could not decode.
                    self.view.phase = Phase::Connecting;
                    self.view.error = Some("talk_request_failed".into());
                    return true;
                };
                if let Some(next) = early.filter(|s| s.session_id == started.session_id && started.active()) {
                    started = next;
                }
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
    }

    pub(super) fn reset_talk(&mut self) {
        if let Some(id) = self.talk.pending {
            self.pending.remove(&id);
        }
        self.talk = Session::default();
    }

    fn prepare_talk(&mut self, command: Command<'_>) -> Option<(RequestId, &'static str, Value)> {
        if self.exit_code.is_some() || !self.slices.status.ready {
            return None;
        }
        let view = &mut self.talk.view;
        let (endpoint, data) = match command {
            Command::Start(consent) if matches!(view.phase, Phase::Idle | Phase::Failed) => {
                let (mode, provider, endpoint, data) = match consent {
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
                        indicator_visible: true,
                    } => (
                        Mode::Proxy,
                        backend,
                        "/set/enable/talk_ai_proxy",
                        json!({"backend": backend, "destination": destination,
                            "consent": {"proxy": true}, "virtual_mic_ack": true, "indicator_visible": true}),
                    ),
                    _ => return None,
                };
                *view = Snapshot {
                    phase: Phase::Starting,
                    provider_id: Some(provider.to_owned()),
                    mode: Some(mode),
                    ..Default::default()
                };
                (endpoint, data)
            }
            Command::Refresh if view.active() && self.talk.pending.is_none() => {
                ("/get/data/talk_ai_status", Value::Null)
            }
            Command::Stop
                if view.active()
                    || view.phase == Phase::Starting
                    || (view.phase == Phase::Stopping && view.error.is_some() && self.talk.pending.is_none()) =>
            {
                view.phase = Phase::Stopping;
                view.error = None;

                let endpoint = match view.mode? {
                    Mode::Direct => "/set/disable/talk_ai",
                    Mode::Proxy => "/set/disable/talk_ai_proxy",
                };
                (endpoint, Value::Null)
            }
            _ => return None,
        };
        let id = self.allocate_id();
        if let Some(old) = self.talk.pending.replace(id) {
            self.pending.remove(&old);
        }
        self.pending.insert(id, endpoint.to_owned());
        Some((id, endpoint, data))
    }
}

impl CoreLink {
    pub fn talk_ai(&self) -> Snapshot {
        self.shared.lock().talk.view.clone()
    }

    /// Returns true when queued. Read the outcome from `talk_ai` on any window.
    pub fn start_talk_ai(&self, consent: Consent<'_>) -> bool {
        self.talk_command(Command::Start(consent))
    }

    pub fn stop_talk_ai(&self) -> bool {
        self.talk_command(Command::Stop)
    }

    pub fn refresh_talk_ai(&self) -> bool {
        self.talk_command(Command::Refresh)
    }

    fn talk_command(&self, command: Command<'_>) -> bool {
        // Keep enqueue order across windows. Each enable/disable pair shares one
        // dispatch lock in the core. Neither endpoint answers synchronously.
        let order = self.talk_commands.lock().unwrap();
        let Some((id, endpoint, data)) = self.shared.lock().prepare_talk(command) else {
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

        fn send(&self, command: Command<'_>) -> Option<(RequestId, &'static str, Value)> {
            self.0.lock().prepare_talk(command)
        }

        fn start(&self) -> RequestId {
            let (id, endpoint, data) = self.send(direct()).unwrap();
            assert_eq!(endpoint, "/set/enable/talk_ai");
            assert_eq!(
                data,
                json!({"provider":"openai", "destination":"test", "consent":{"audio":true}})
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

    fn direct() -> Command<'static> {
        Command::Start(Consent::Audio {
            provider: "openai",
            destination: "test",
        })
    }

    fn status(id: u64, phase: &str) -> Value {
        json!({"mode":"direct", "session_id":id, "phase":phase})
    }

    #[test]
    fn ready_before_start_reply_is_matched_by_mode_and_id_and_never_sends_media() {
        let run = Run::ready();
        assert_eq!(run.view(), Snapshot::default());
        let start = run.start();
        assert!(run.send(direct()).is_none());
        run.push(status(4, "ready"));
        run.push(status(3, "failed"));
        run.push(json!({"mode":"proxy","session_id":4,"phase":"failed"}));
        assert_eq!(run.view().phase, Phase::Starting);
        assert_eq!(run.view().provider_id.as_deref(), Some("openai"));
        run.reply(start, status(4, "connecting"));
        assert_eq!(run.view().phase, Phase::Ready);
        assert!(!run.view().sending_audio && !run.view().sending_screen);
        assert!(run.send(direct()).is_none());
        let state = run.0.lock();
        assert!(state.pending.is_empty() && state.done.is_empty());
        assert_eq!(state.next_request, 2);
    }

    #[test]
    fn stopping_before_the_start_reply_blocks_late_ready_and_double_presses() {
        let run = Run::ready();
        let start = run.start();
        let (stop, endpoint, _) = run.send(Command::Stop).unwrap();
        assert_eq!(endpoint, "/set/disable/talk_ai");
        assert!(run.send(Command::Stop).is_none());
        assert!(run.send(direct()).is_none());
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
            json!({"mode":"direct","session_id":1,"phase":"ready","sending_audio":true,
            "sending_screen":true,"screen_source":"monitor","manual_turns":true,"share_output":true}),
        );
        run.reply(read, status(1, "ready"));
        let view = run.view();
        assert!(view.sending_audio && view.sending_screen && view.manual_turns && view.share_output);
        assert_eq!(view.screen_source.as_deref(), Some("monitor"));
        run.push(json!({"mode":"direct","session_id":1,"phase":"failed","error":"lost"}));
        run.push(status(1, "ready"));
        assert_eq!(run.view().phase, Phase::Failed);
        assert_eq!(run.view().error.as_deref(), Some("lost"));
        assert!(!run.view().sending_audio);
        run.start();
    }

    #[test]
    fn a_refused_start_can_be_retried_and_a_refused_stop_does_not_restore_ready() {
        let run = Run::ready();
        run.receive(Some(run.start()), 409, json!({"error_code":"talk_key_required"}));
        assert_eq!(run.view().error.as_deref(), Some("talk_key_required"));
        run.reply(run.start(), status(1, "ready"));
        let stop = run.send(Command::Stop).unwrap().0;
        run.receive(Some(stop), 500, Value::Null);
        run.push(status(1, "ready"));
        assert_eq!(run.view().phase, Phase::Stopping);
        assert!(run.send(Command::Stop).is_some());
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
        assert!(run.send(direct()).is_none());
        let restarted = Run::ready();
        restarted.push(status(1, "ready"));
        assert_eq!(restarted.view(), Snapshot::default());
        assert_eq!(restarted.0.lock().next_request, 1);
    }

    #[test]
    fn proxy_requires_both_confirmations_and_waits_for_worker_exit_in_either_order() {
        for closed_first in [false, true] {
            let run = Run::ready();
            let proxy = |virtual_mic_ack, indicator_visible| {
                Command::Start(Consent::Proxy {
                    backend: "test",
                    destination: "test",
                    virtual_mic_ack,
                    indicator_visible,
                })
            };
            assert!(run.send(proxy(false, true)).is_none());
            assert!(run.send(proxy(true, false)).is_none());
            let (_, endpoint, data) = run.send(proxy(true, true)).unwrap();
            assert_eq!(endpoint, "/set/enable/talk_ai_proxy");
            assert_eq!(data["consent"]["proxy"], true);
            assert!(run.send(direct()).is_none());
            let (stop, endpoint, _) = run.send(Command::Stop).unwrap();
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
