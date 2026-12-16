//! Gemini Live's native audio and JPEG WebSocket protocol, as an adapter on the shared session
//! loop ([`crate::session`]). The public entry point sends the credential only to the Gemini
//! Developer API. The service hears where the user stops speaking and stops an answer the user
//! cuts into (barge-in) by itself.
//!
//! Gemini Live gives its answers no IDs. The adapter numbers them: a turn of the model is one
//! answer, and ends with `turnComplete`, after an interruption too. What comes after the service
//! cut an answer (`interrupted`) is the next answer, whether or not the cut one's `turnComplete`
//! came first, so the conversation can drop the late audio of the cut answer by its ID without
//! ever dropping the next one's.
//!
//! The service has no way to stop an answer or to cut what was heard of it: an answer the app stops
//! is dropped as it comes, until its turn ends, and is told as cancelled.

use crate::connection::{self, Key, Network};
use crate::conversation::{ProviderCommand, ProviderEvent, Status, TurnTaking};
use crate::session::{self, Failure, OnUpdate, POLL, Talk, TalkProvider};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::time::Duration;

/// The Gemini Developer API's Live endpoint: the destination a user consents to.
pub const URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

/// The model and optional persona settings for a Gemini Live session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub model: String,
    pub instructions: String,
    pub voice: Option<String>,
}

/// Opens a Gemini Live session with automatic voice activity detection. Stopping an answer drops
/// the rest of it until the end of its turn. Gemini keeps no items to cut and hears the turns
/// itself, so how far an answer played only tells when it was all heard, and ending a turn by
/// hand has no effect.
pub fn start(key: Key, settings: Settings, on_update: OnUpdate) -> Talk {
    start_at(URL.into(), Network::SystemProxy, Duration::from_secs(10), key, settings, on_update)
}

/// [`start`] at another address and network: the app passes [`URL`] and the system's proxy, and its
/// tests a loopback service.
pub fn start_to(url: String, network: Network, key: Key, settings: Settings, on_update: OnUpdate) -> Talk {
    start_at(url, network, Duration::from_secs(10), key, settings, on_update)
}

fn start_at(url: String, network: Network, wait: Duration, key: Key, settings: Settings, on_update: OnUpdate) -> Talk {
    session::start(Box::new(Gemini::new(settings)), wait, move |cancel| connection::open_gemini(&url, key, network, wait, POLL, cancel), on_update)
}

/// Private input to the review controller. Never forward these values to avatar or status events.
pub enum Observation<'a> {
    Audio(u64),
    Text(u64, &'a str),
    Generated(u64),
    Complete(u64),
    Discard,
    Usage(u64, &'a Value),
    GoAway,
}
pub type Observer = Box<dyn FnMut(Observation<'_>) + Send>;

pub fn start_observed(url: String, network: Network, key: Key, settings: Settings, observer: Observer, on_update: OnUpdate) -> Talk {
    let wait = Duration::from_secs(10);
    let mut provider = Gemini::new(settings);
    provider.observer = Some(observer);
    session::start(Box::new(provider), wait, move |cancel| connection::open_gemini(&url, key, network, wait, POLL, cancel), on_update)
}

pub(crate) struct Gemini {
    observer: Option<Observer>,
    settings: Settings,
    /// The number of the answer being made, or to be made next.
    turn: u64,
    /// The app stopped the answer being made: its end is told as cancelled.
    cancelled: bool,
    /// The answer the service cut, whose `turnComplete` may still come.
    cut: Option<u64>,
}

/// The ID the conversation knows an answer by, for its response and its item alike.
fn answer_id(turn: u64) -> String {
    format!("gemini_{turn}")
}

impl Gemini {
    pub(crate) fn new(settings: Settings) -> Gemini {
        Gemini { observer: None, settings, turn: 0, cancelled: false, cut: None }
    }

    fn observe(&mut self, event: Observation<'_>) {
        if let Some(observer) = &mut self.observer {
            observer(event);
        }
    }

    /// The end of a turn: the cut answer's, when its end did not come yet, or the one being made.
    fn turn_complete(&mut self) -> ProviderEvent {
        if let Some(cut) = self.cut.take() {
            return ProviderEvent::ResponseDone { response_id: answer_id(cut), status: Status::Cancelled };
        }
        let status = if self.cancelled { Status::Cancelled } else { Status::Completed };
        let done = ProviderEvent::ResponseDone { response_id: answer_id(self.turn), status };
        self.turn += 1;
        self.cancelled = false;
        done
    }
}

impl TalkProvider for Gemini {
    fn turn_taking(&self) -> TurnTaking {
        TurnTaking::Service
    }

    /// The service waits for the settings (`setup`) before it says anything.
    fn opened(&mut self) -> Vec<ProviderEvent> {
        vec![ProviderEvent::SessionOpened]
    }

    fn read(&mut self, text: &str) -> Result<Vec<ProviderEvent>, Failure> {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            self.observe(Observation::Discard);
            return Ok(Vec::new());
        };
        if let Some(usage) = message.get("usageMetadata") { self.observe(Observation::Usage(self.turn, usage)); }
        if message.get("goAway").is_some() {
            self.observe(Observation::GoAway);
            return Err(Failure::ServerClosed);
        }
        let mut events = Vec::new();
        if message.get("error").is_some() {
            self.observe(Observation::Discard);
            events.push(ProviderEvent::Error { code: None });
        }
        if message.get("setupComplete").is_some() {
            events.push(ProviderEvent::SessionReady);
        }
        let Some(content) = message.get("serverContent") else { return Ok(events) };
        if content["interrupted"].as_bool() == Some(true) {
            // The service dropped the rest of the answer: what comes next is another one. The audio
            // of a message that tells the cut belongs to the cut answer, and is left.
            self.observe(Observation::Discard);
            events.push(ProviderEvent::Interrupted);
            self.cut = Some(self.turn);
            self.turn += 1;
            self.cancelled = false;
        } else if let Some(parts) = content["modelTurn"]["parts"].as_array() {
            for pcm in parts.iter().filter_map(|part| decode_audio(&part["inlineData"])) {
                // The next answer began: the cut one's end is not waited for any more.
                self.cut = None;
                self.observe(Observation::Audio(self.turn));
                events.push(ProviderEvent::AudioDelta { response_id: answer_id(self.turn), item_id: answer_id(self.turn), pcm });
            }
        }
        if let Some(part) = content.get("outputTranscription") {
            if self.cut.is_some() || self.cancelled || part["text"].as_str().is_none() {
                self.observe(Observation::Discard);
            } else {
                self.observe(Observation::Text(self.turn, part["text"].as_str().unwrap_or_default()));
            }
        }
        if content["generationComplete"] == true && self.cut.is_none() && !self.cancelled {
            self.observe(Observation::Generated(self.turn));
        }
        if content["turnComplete"].as_bool() == Some(true) {
            if self.cut.is_none() && !self.cancelled && content["interactionStatus"] != "IN_PROGRESS" && content.get("turnCompleteReason").is_none_or(|r| r == "TURN_COMPLETE" || r == "NORMAL") {
                self.observe(Observation::Complete(self.turn));
            } else { self.observe(Observation::Discard); }
            events.push(self.turn_complete());
        }
        Ok(events)
    }

    fn write(&mut self, command: ProviderCommand) -> Vec<Value> {
        match command {
            ProviderCommand::UpdateSession => vec![setup(&self.settings)],
            ProviderCommand::SendAudio(pcm) => {
                vec![json!({ "realtimeInput": { "audio": { "mimeType": "audio/pcm;rate=24000", "data": STANDARD.encode(pcm) } } })]
            }
            ProviderCommand::SendImage(jpeg) => {
                vec![json!({ "realtimeInput": { "video": { "mimeType": "image/jpeg", "data": STANDARD.encode(jpeg) } } })]
            }
            // Nothing stops an answer on the service's side: the rest of it is dropped as it comes.
            ProviderCommand::CancelResponse { response_id } => {
                if response_id == answer_id(self.turn) {
                    self.observe(Observation::Discard);
                    self.cancelled = true;
                }
                Vec::new()
            }
            // The service keeps no items to cut, and hears the turns itself.
            ProviderCommand::Truncate { .. } | ProviderCommand::EndTurn => Vec::new(),
        }
    }
}

fn setup(settings: &Settings) -> Value {
    let model = if settings.model.starts_with("models/") { settings.model.clone() } else { format!("models/{}", settings.model) };
    let mut setup = json!({
        "model": model,
        "outputAudioTranscription": {},
        "contextWindowCompression": {"slidingWindow": {}},
        "generationConfig": { "responseModalities": ["AUDIO"] }
    });
    if !settings.instructions.is_empty() {
        setup["systemInstruction"] = json!({ "parts": [{ "text": settings.instructions }] });
    }
    if let Some(voice) = &settings.voice {
        setup["generationConfig"]["speechConfig"] = json!({
            "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice } }
        });
    }
    json!({ "setup": setup })
}

fn decode_audio(blob: &Value) -> Option<Vec<u8>> {
    let mut mime = blob["mimeType"].as_str()?.split(';').map(str::trim);
    if mime.next()? != "audio/pcm" || !mime.any(|parameter| parameter == "rate=24000") {
        return None;
    }
    let pcm = STANDARD.decode(blob["data"].as_str()?).ok()?;
    (!pcm.is_empty() && pcm.len().is_multiple_of(2)).then_some(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::Event;
    use crate::session::{Closed, Update};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use tungstenite::Message;
    use tungstenite::handshake::server::{Request, Response};

    fn settings() -> Settings {
        Settings { model: "test-model".into(), instructions: String::new(), voice: None }
    }

    /// `ms` milliseconds of audio as a `serverContent` message.
    fn audio(ms: usize) -> String {
        let pcm = vec![1_u8; ms * 48];
        json!({ "serverContent": { "modelTurn": { "parts": [{ "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": STANDARD.encode(pcm) } }] } } }).to_string()
    }

    fn delta(turn: u64, ms: usize) -> ProviderEvent {
        ProviderEvent::AudioDelta { response_id: answer_id(turn), item_id: answer_id(turn), pcm: vec![1; ms * 48] }
    }

    fn done(turn: u64, status: Status) -> ProviderEvent {
        ProviderEvent::ResponseDone { response_id: answer_id(turn), status }
    }

    const TURN_COMPLETE: &str = r#"{"serverContent":{"turnComplete":true}}"#;
    const INTERRUPTED: &str = r#"{"serverContent":{"interrupted":true}}"#;

    #[test]
    fn the_settings_go_first_and_the_service_s_answer_makes_the_session_ready() {
        let mut gemini = Gemini::new(Settings { model: "gemini-live".into(), instructions: "Be brief.".into(), voice: Some("Puck".into()) });
        assert_eq!(gemini.turn_taking(), TurnTaking::Service);
        assert_eq!(gemini.opened(), vec![ProviderEvent::SessionOpened]);
        let setup = gemini.write(ProviderCommand::UpdateSession);
        assert_eq!(setup[0]["setup"]["model"], "models/gemini-live");
        assert_eq!(setup[0]["setup"]["systemInstruction"]["parts"][0]["text"], "Be brief.");
        assert_eq!(setup[0]["setup"]["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"], "Puck");
        assert_eq!(gemini.read(r#"{"setupComplete":{}}"#), Ok(vec![ProviderEvent::SessionReady]));
        assert_eq!(gemini.read(r#"{"error":{"code":400,"message":"quoted input"}}"#), Ok(vec![ProviderEvent::Error { code: None }]));
        assert_eq!(gemini.read(r#"{"goAway":{"timeLeft":"10s"}}"#), Err(Failure::ServerClosed));
        assert_eq!(gemini.read("not json"), Ok(Vec::new()));
    }

    #[test]
    fn audio_and_pictures_go_as_realtime_input_and_nothing_else_is_sent() {
        let mut gemini = Gemini::new(settings());
        assert_eq!(gemini.write(ProviderCommand::SendAudio(vec![1, 2])), vec![json!({ "realtimeInput": { "audio": { "mimeType": "audio/pcm;rate=24000", "data": "AQI=" } } })]);
        assert_eq!(gemini.write(ProviderCommand::SendImage(vec![3, 4])), vec![json!({ "realtimeInput": { "video": { "mimeType": "image/jpeg", "data": "AwQ=" } } })]);
        assert!(gemini.write(ProviderCommand::CancelResponse { response_id: answer_id(0) }).is_empty());
        assert!(gemini.write(ProviderCommand::Truncate { item_id: answer_id(0), played_ms: 10 }).is_empty());
        assert!(gemini.write(ProviderCommand::EndTurn).is_empty());
    }

    #[test]
    fn each_turn_is_an_answer_of_its_own() {
        let mut gemini = Gemini::new(settings());
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(0, 20)]));
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(0, 20)]));
        assert_eq!(gemini.read(TURN_COMPLETE), Ok(vec![done(0, Status::Completed)]));
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(1, 20)]));
        // Audio in another format is left.
        let other = json!({ "serverContent": { "modelTurn": { "parts": [{ "inlineData": { "mimeType": "audio/pcm;rate=16000", "data": "AQI=" } }] } } });
        assert_eq!(gemini.read(&other.to_string()), Ok(Vec::new()));
    }

    #[test]
    fn what_comes_after_a_cut_is_the_next_answer_with_or_without_the_cut_one_s_end() {
        let mut gemini = Gemini::new(settings());
        gemini.read(&audio(20)).unwrap();
        // The documented order: the cut, then its turn's end.
        assert_eq!(gemini.read(INTERRUPTED), Ok(vec![ProviderEvent::Interrupted]));
        assert_eq!(gemini.read(TURN_COMPLETE), Ok(vec![done(0, Status::Cancelled)]));
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(1, 20)]));
        assert_eq!(gemini.read(TURN_COMPLETE), Ok(vec![done(1, Status::Completed)]));
        // A cut whose end never comes leaves no answer after it silent.
        assert_eq!(gemini.read(INTERRUPTED), Ok(vec![ProviderEvent::Interrupted]));
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(3, 20)]));
        assert_eq!(gemini.read(TURN_COMPLETE), Ok(vec![done(3, Status::Completed)]));
        // Both in one message, and audio in the message that tells the cut is the cut answer's.
        gemini.read(&audio(20)).unwrap();
        let cut = json!({ "serverContent": { "interrupted": true, "turnComplete": true, "modelTurn": { "parts": [{ "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": "AQI=" } }] } } });
        assert_eq!(gemini.read(&cut.to_string()), Ok(vec![ProviderEvent::Interrupted, done(4, Status::Cancelled)]));
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(5, 20)]));
    }

    #[test]
    fn an_answer_the_app_stopped_ends_as_cancelled() {
        let mut gemini = Gemini::new(settings());
        gemini.read(&audio(20)).unwrap();
        // A stop of another answer changes nothing.
        gemini.write(ProviderCommand::CancelResponse { response_id: answer_id(7) });
        gemini.write(ProviderCommand::CancelResponse { response_id: answer_id(0) });
        assert_eq!(gemini.read(&audio(20)), Ok(vec![delta(0, 20)]), "the service goes on making it");
        assert_eq!(gemini.read(TURN_COMPLETE), Ok(vec![done(0, Status::Cancelled)]));
        gemini.read(&audio(20)).unwrap();
        assert_eq!(gemini.read(TURN_COMPLETE), Ok(vec![done(1, Status::Completed)]));
    }

    #[test]
    // The handshake check's refusal type is tungstenite's.
    #[allow(clippy::result_large_err)]
    fn exchanges_media_after_setup_and_stops_playback_on_barge_in() {
        let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("ws://{}", listen.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let stream = listen.accept().unwrap().0;
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let check = |request: &Request, response: Response| {
                assert_eq!(request.headers()["x-goog-api-key"], "test-key");
                assert!(request.headers().get("authorization").is_none());
                assert!(request.uri().query().is_none());
                Ok(response)
            };
            let mut socket = tungstenite::accept_hdr(stream, check).unwrap();
            let read = |socket: &mut tungstenite::WebSocket<_>| {
                let message = socket.read().unwrap();
                serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap()
            };
            let setup = read(&mut socket);
            assert_eq!(setup["setup"]["model"], "models/test-model");
            assert_eq!(setup["setup"]["generationConfig"]["responseModalities"], json!(["AUDIO"]));
            socket.send(Message::binary(br#"{"setupComplete":{}}"#.to_vec())).unwrap();
            assert_eq!(read(&mut socket)["realtimeInput"]["audio"], json!({"mimeType":"audio/pcm;rate=24000","data":"AQI="}));
            assert_eq!(read(&mut socket)["realtimeInput"]["video"], json!({"mimeType":"image/jpeg","data":"AwQ="}));
            socket.send(Message::text(audio(100))).unwrap();
            socket.send(Message::text(r#"{"serverContent":{"interrupted":true,"turnComplete":true}}"#)).unwrap();
            assert!(matches!(
                socket.read(),
                Ok(Message::Close(_)) | Err(tungstenite::Error::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake))
            ));
        });
        let (tx, rx) = mpsc::channel();
        let wait = Duration::from_secs(3);
        let talk = start_at(url, Network::LoopbackOnly, wait, Key::new("test-key"), settings(), Box::new(move |update| tx.send(update).unwrap()));
        assert_eq!(rx.recv_timeout(wait).unwrap(), Update::Event(Event::Ready));
        assert!(talk.send_audio(vec![1, 2]));
        assert!(talk.send_image(vec![3, 4]));
        assert_eq!(rx.recv_timeout(wait).unwrap(), Update::Event(Event::Audio { item_id: "gemini_0".into(), pcm: vec![1; 100 * 48] }));
        assert_eq!(rx.recv_timeout(wait).unwrap(), Update::Event(Event::StopPlayback));
        assert_eq!(rx.recv_timeout(wait).unwrap(), Update::Event(Event::AnswerDone { status: Status::Cancelled }));
        assert!(talk.stop(wait));
        assert_eq!(rx.recv_timeout(wait).unwrap(), Update::Closed(Closed::Stopped));
        server.join().unwrap();
    }
}
