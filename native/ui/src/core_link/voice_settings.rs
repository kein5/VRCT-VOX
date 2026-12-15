//! Partial updates of voice settings. Only the route controls may change routing.
use astarot_core::protocol::input::{FromRequest, VoiceSettingsChange};
use serde_json::{Value, json};

use super::{CoreError, CoreLink, RequestSlot};
use crate::setting_rows::Writes;

const ENDPOINT: &str = "/set/data/voice_settings";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routing {
    External,
    Managed,
}

impl Routing {
    pub fn parse(choice: &str) -> Option<Self> {
        match choice {
            "external" => Some(Self::External),
            "managed" => Some(Self::Managed),
            _ => None,
        }
    }

    fn patch(self) -> Value {
        let routing = match self {
            Self::External => "external",
            Self::Managed => "managed",
        };
        json!({ "routing": routing })
    }

    /// Keep the row's pending state and the core's refusal together.
    pub fn write(self, link: &CoreLink, writes: &mut Writes, row: &'static str) -> bool {
        writes.send(link, row, ENDPOINT, Some(&self.patch()))
    }
}

pub(crate) struct TtsPatch(Value);

impl TtsPatch {
    pub fn new(fields: Value) -> Option<Self> {
        if fields.get("routing").is_some() {
            return None;
        }
        // Check field names and types without filling in defaults for omitted fields.
        Option::<VoiceSettingsChange>::from_request(&fields)?;
        Some(Self(fields))
    }
}

#[derive(Default)]
pub(crate) struct TtsWrite(RequestSlot);

impl TtsWrite {
    pub fn is_pending(&self) -> bool {
        self.0.is_pending()
    }

    pub fn send(&mut self, link: &CoreLink, patch: TtsPatch) {
        self.0.send(link, ENDPOINT, Some(&patch.0));
    }

    pub fn poll(&mut self, link: &CoreLink) -> Option<Result<(), CoreError>> {
        Some(self.0.poll(link)?.outcome.map(|_| ()))
    }

    pub const ENDPOINT: &'static str = ENDPOINT;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_choices_and_tts_edits_cannot_overwrite_each_other() {
        for (choice, route) in [("managed", Routing::Managed), ("external", Routing::External)] {
            assert_eq!(Routing::parse(choice), Some(route));
            assert_eq!(route.patch(), json!({ "routing": choice }));
            assert!(TtsPatch::new(route.patch()).is_none());
        }
        assert_eq!(Routing::parse("device"), None);
        let edit = json!({ "mode": "translated", "output_device": "" });
        assert_eq!(TtsPatch::new(edit.clone()).unwrap().0, edit);
        assert!(TtsPatch::new(json!({ "mode": true })).is_none());
        assert!(TtsPatch::new(json!({ "unknown": "" })).is_none());
    }
}
