//! A session-only branch. A saved plan, import or provider event cannot supply consent.
//! The two sinks accept only PCM from the current answer, never input or transcripts.
use crate::errors::UiErrorCode;
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::controller) struct Conversation {
    pub game: bool,
    pub stream: Option<String>,
    share_output: bool,
    pub epoch: u64,
}

/// The same device classification is used in the picker and at admission.
pub fn stream_device(id: &str) -> bool {
    id.len() <= 1024
        && !id.chars().any(char::is_control)
        && (id == astarot_audio_routing::graph::TTS_SINK || astarot_audio_routing::naming::is_virtual_cable(id))
}

impl Conversation {
    pub(in crate::controller) fn resolve(data: &Value, epoch: u64) -> Result<Option<Self>, UiErrorCode> {
        let Some(value) = data["consent"].get("answers") else {
            return Ok(None);
        };
        let plan: Self = serde_json::from_value(value.clone()).map_err(|_| UiErrorCode::TalkOutputInvalid)?;
        if plan.epoch != epoch || plan.share_output != plan.stream.is_some() {
            return Err(UiErrorCode::TalkOutputConsentRequired);
        }
        if (!plan.game && plan.stream.is_none()) || plan.stream.as_deref().is_some_and(|id| !stream_device(id)) {
            return Err(UiErrorCode::TalkOutputInvalid);
        }
        Ok(Some(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_recognized_stream_devices_are_admitted_even_with_consent() {
        for device in ["", "Speakers", "astarot.managed.mix", "astarot.managed.vc", "astarot.managed.tts\n"] {
            let request = json!({"consent":{"answers":{"epoch":1, "game":true, "stream":device, "share_output":true}}});
            assert!(matches!(Conversation::resolve(&request, 1), Err(UiErrorCode::TalkOutputInvalid)));
        }
        assert!(stream_device("astarot.managed.tts"));
        assert!(stream_device(&astarot_audio_routing::naming::output_identity(
            "Windows WASAPI", "CABLE Input (VB-Audio Virtual Cable)"
        )));
    }
}
