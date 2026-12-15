//! Speech playback and output mute. Neither operation changes the input switches.
use super::{CoreError, CoreLink, RequestSlot};
use crate::setting_rows::Writes;
use serde_json::Value;

const STOP: &str = "/run/stop_voice";

impl CoreLink {
    /// The microphone stop path needs no reply. Call outside the realtime state lock.
    pub(crate) fn stop_speech(&self) {
        self.send(STOP, None);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMute {
    Mute,
    Resume,
}

impl OutputMute {
    fn endpoint(self) -> &'static str {
        match self {
            Self::Mute => "/run/mute_voice",
            Self::Resume => "/run/resume_voice",
        }
    }

    pub(crate) fn write(self, link: &CoreLink, writes: &mut Writes, row: &'static str) {
        writes.send(link, row, self.endpoint(), None);
    }
}

#[derive(Default)]
pub(crate) struct SpeechStop(RequestSlot);

impl SpeechStop {
    pub fn send(&mut self, link: &CoreLink) {
        self.0.send(link, STOP, None);
    }

    pub fn poll(&mut self, link: &CoreLink) -> Option<Result<SpeechStatus, CoreError>> {
        Some(self.0.poll(link)?.outcome.map(|value| SpeechStatus::from(&value)))
    }
}

#[derive(Default)]
pub(crate) struct MuteRequest(RequestSlot);

impl MuteRequest {
    pub fn send(&mut self, link: &CoreLink, action: OutputMute) {
        self.0.send(link, action.endpoint(), None);
    }

    pub fn poll(&mut self, link: &CoreLink) -> Option<Result<VoiceRoute, CoreError>> {
        Some(self.0.poll(link)?.outcome.map(|value| VoiceRoute::from(&value)))
    }
}

pub(crate) struct SpeechStatus {
    pub active: bool,
    pub queued: u64,
}

impl From<&Value> for SpeechStatus {
    fn from(status: &Value) -> Self {
        Self {
            active: status.get("active").and_then(Value::as_bool) == Some(true),
            queued: status.get("queued").and_then(Value::as_u64).unwrap_or(0),
        }
    }
}

pub(crate) struct VoiceRoute {
    pub observation: Option<u128>,
    pub requested_muted: Option<bool>,
    pub phase: Option<RoutePhase>,
    pub managed: bool,
    pub covers_direct: bool,
}

impl From<&Value> for VoiceRoute {
    fn from(route: &Value) -> Self {
        Self {
            observation: route.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse().ok()),
            requested_muted: route.get("requested_muted").and_then(Value::as_bool),
            phase: route.get("phase").and_then(Value::as_str).and_then(RoutePhase::parse),
            managed: route.get("managed").and_then(Value::as_bool) == Some(true),
            covers_direct: route.get("covers_direct").and_then(Value::as_bool) == Some(true),
        }
    }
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
