//! Built-in routes for a final. Partials have no route past the caption view.
//! Resolve from the admission snapshot, without opening devices or reading settings
//! again. The executors still check revocation and live output switches at each sink.

use super::{Setting, Snapshot, Source, Spec, CHAT, MIC, OCR, REALTIME_MIC, REALTIME_SPEAKER, SPEAKER};

#[derive(Clone, Copy, Debug)]
pub(super) enum Input {
    Recorder,
    Listening,
    RealtimeMic,
    RealtimeSpeaker,
    ChatReading,
    Typed,
}

impl Input {
    pub(super) fn recognized(source: Source) -> Self {
        match source {
            Source::Mic => Self::Recorder,
            Source::Speaker => Self::Listening,
            Source::Ocr => Self::ChatReading,
        }
    }

    pub(super) fn spec(self) -> Spec {
        match self {
            Self::Recorder => MIC,
            Self::Listening => SPEAKER,
            Self::RealtimeMic => REALTIME_MIC,
            Self::RealtimeSpeaker => REALTIME_SPEAKER,
            Self::ChatReading => OCR,
            Self::Typed => CHAT,
        }
    }

    pub(super) fn from_spec(spec: &Spec) -> Option<Self> {
        match (spec.kind, spec.realtime) {
            ("mic", false) => Some(Self::Recorder),
            ("speaker", false) => Some(Self::Listening),
            ("mic", true) => Some(Self::RealtimeMic),
            ("speaker", true) => Some(Self::RealtimeSpeaker),
            ("ocr", false) => Some(Self::ChatReading),
            ("chat", false) => Some(Self::Typed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Chatbox {
    Off,
    Original,
    WithTranslation,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub confirm: bool,
    pub history_source: &'static str,
    pub translate: bool,
    pub speech: bool,
    pub chatbox: Option<(Setting<bool>, Chatbox)>,
}

impl Plan {
    pub(super) fn resolve(spec: &Spec, snapshot: &Snapshot) -> Option<Self> {
        let input = Input::from_spec(spec)?;
        let chatbox = spec.chatbox.map(|gate| (gate, Chatbox::resolve(spec, snapshot)));
        Some(Self {
            confirm: matches!(input, Input::Recorder) && spec.push.is_some(),
            history_source: input.spec().kind,
            translate: snapshot.translation_enabled,
            speech: matches!(input, Input::Typed | Input::Recorder | Input::RealtimeMic),
            chatbox,
        })
    }
}

impl Chatbox {
    pub(super) fn resolve(spec: &Spec, snapshot: &Snapshot) -> Self {
        let route = spec.chatbox_route();
        if !snapshot.route_on(route) {
            Self::Off
        } else if snapshot.route_translates(route) {
            Self::WithTranslation
        } else {
            Self::Original
        }
    }
}
