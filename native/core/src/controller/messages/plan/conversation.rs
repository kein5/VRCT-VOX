//! A session-only branch. A saved plan, import or provider event cannot supply consent.
//! Each selected purpose has a device. Only the device determines who hears it.
use crate::errors::UiErrorCode;
use astarot_audio_routing::{graph, naming};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::controller) struct Conversation {
    // None disables a purpose. An empty device selects the guarded system output.
    pub game: Option<String>,
    pub stream: Option<String>,
    #[serde(default)]
    confirmed: Vec<String>,
    pub epoch: u64,
}

/// Use the same classification in the picker, the session and the playback worker.
pub fn shared_device(id: &str) -> bool {
    graph::is_virtual_name(id) || naming::is_virtual_cable(id)
}

pub fn selectable(id: &str) -> bool {
    id.len() <= 1024 && !id.chars().any(char::is_control) && (!graph::is_own_name(id) || id == graph::TTS_SINK)
}

impl Conversation {
    pub(in crate::controller) fn devices(&self) -> impl Iterator<Item = &str> {
        self.game.iter().chain(&self.stream).map(String::as_str)
    }

    pub(in crate::controller) fn shared(&self) -> bool {
        self.devices().any(shared_device)
    }

    pub(in crate::controller) fn resolve(data: &Value, epoch: u64) -> Result<Option<Self>, UiErrorCode> {
        let Some(value) = data["consent"].get("answers") else {
            return Ok(None);
        };
        let plan: Self = serde_json::from_value(value.clone()).map_err(|_| UiErrorCode::TalkOutputInvalid)?;
        if plan.devices().next().is_none() || !plan.devices().all(selectable) {
            return Err(UiErrorCode::TalkOutputInvalid);
        }
        // Bind consent to each shared device. A local choice never authorizes a redirect.
        if plan.epoch != epoch
            || plan
                .devices()
                .filter(|id| shared_device(id))
                .ne(plan.confirmed.iter().map(String::as_str))
        {
            return Err(UiErrorCode::TalkOutputConsentRequired);
        }
        Ok(Some(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn consent_follows_the_device_even_when_the_purposes_are_reversed() {
        let cable = naming::output_identity("Windows WASAPI", "CABLE Input (VB-Audio Virtual Cable)");
        for (game, stream) in [(&*cable, "Speakers"), ("Speakers", &*cable)] {
            let mut request = json!({"consent":{"answers":{"epoch":1, "game":game, "stream":stream}}});
            for confirmed in [json!([]), json!(["astarot.managed.tts"]), json!(["Speakers"])] {
                request["consent"]["answers"]["confirmed"] = confirmed;
                assert!(matches!(
                    Conversation::resolve(&request, 1),
                    Err(UiErrorCode::TalkOutputConsentRequired)
                ));
            }
            request["consent"]["answers"]["confirmed"] = json!([cable]);
            assert!(Conversation::resolve(&request, 1).unwrap().unwrap().shared());
        }
        assert!(
            Conversation::resolve(&json!({"consent":{"answers":{"epoch":1,"game":"","stream":"Speakers"}}}), 1)
                .unwrap()
                .is_some_and(|p| !p.shared())
        );
        for device in ["astarot.managed.mix", "astarot.managed.vc", "astarot.managed.tts\n"] {
            assert!(!selectable(device));
        }
    }
}
