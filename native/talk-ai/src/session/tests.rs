//! The shared loop with each service's adapter, over a stand-in for the service on this PC:
//! cutting into an answer, the service's barge-in, a flush that would block, a refusal while the
//! session opens, and that nothing goes after the stop.
//!
//! The app's side of the socket can be told to refuse writes for a while (`WouldBlock`) or to hold
//! its reads, so that the point the loop is at when that happens is the same every time. Its cancel
//! is not the stop's, so that what keeps anything from going after the stop is the loop itself,
//! not the transport.

use super::*;
use crate::conversation::Status;
use crate::gemini::{Gemini, Settings};
use crate::openai::{OpenAi, SessionSettings, Turns};
use astarot_net_transport::{Socket, Stream};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::json;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tungstenite::Bytes;

/// What the app's side of the socket does instead of reading and writing.
#[derive(Default)]
struct Faults {
    /// Writes to refuse with `WouldBlock` before the next one goes.
    refuse_writes: usize,
    /// The next write fails as if the connection broke.
    break_write: bool,
    /// The next read fails as if the connection broke.
    break_read: bool,
    /// Reads wait while this holds.
    hold_reads: bool,
    /// A read waits on the hold.
    holding: bool,
}

struct Faulty {
    stream: Stream,
    faults: Arc<Mutex<Faults>>,
}

impl Read for Faulty {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut faults = self.faults.lock().unwrap();
            faults.holding = faults.hold_reads;
            if !faults.hold_reads {
                break;
            }
            drop(faults);
            std::thread::sleep(Duration::from_millis(1));
        }
        if std::mem::take(&mut self.faults.lock().unwrap().break_read) {
            return Err(ErrorKind::ConnectionReset.into());
        }
        self.stream.read(buf)
    }
}

impl Write for Faulty {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        {
            let mut faults = self.faults.lock().unwrap();
            if faults.refuse_writes > 0 {
                faults.refuse_writes -= 1;
                return Err(ErrorKind::WouldBlock.into());
            }
            if std::mem::take(&mut faults.break_write) {
                return Err(ErrorKind::BrokenPipe.into());
            }
        }
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn eventually(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < deadline, "{what} did not happen within 10 s");
        std::thread::sleep(Duration::from_millis(2));
    }
}

enum Say {
    Message(Message),
    Close,
}

/// The service: it accepts one connection, keeps what the app sends, counts the app's pongs and
/// says what the test tells it to.
struct Service {
    address: String,
    received: Arc<Mutex<Vec<Value>>>,
    pongs: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
    say: Sender<Say>,
}

impl Service {
    fn start() -> Service {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (received, pongs, closed) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (say, said) = mpsc::channel::<Say>();
        let (r, p, c) = (received.clone(), pongs.clone(), closed.clone());
        std::thread::spawn(move || {
            let Ok((tcp, _)) = listener.accept() else { return };
            let Ok(mut socket) = tungstenite::accept(Socket::new(tcp, Cancel::new())) else { return };
            // Reads wait with poll, never with a socket timeout that could cut one short.
            socket.get_mut().set_read_wait(Some(Duration::from_millis(5)));
            loop {
                while let Ok(step) = said.try_recv() {
                    match step {
                        Say::Message(message) => {
                            let _ = socket.send(message);
                        }
                        Say::Close => {
                            let _ = socket.close(None);
                            let _ = socket.flush();
                            return;
                        }
                    }
                }
                match socket.read() {
                    Ok(Message::Text(text)) => r.lock().unwrap().push(serde_json::from_str(text.as_str()).unwrap()),
                    Ok(Message::Pong(_)) => {
                        p.fetch_add(1, Ordering::SeqCst);
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(error) if not_ready(&error) => {}
                    Err(_) => break,
                }
            }
            c.store(true, Ordering::SeqCst);
        });
        Service { address, received, pongs, closed, say }
    }

    fn say(&self, message: Value) {
        self.say.send(Say::Message(Message::text(message.to_string()))).unwrap();
    }

    fn ping(&self) {
        self.say.send(Say::Message(Message::Ping(Bytes::from_static(b"hi")))).unwrap();
    }

    fn close(&self) {
        self.say.send(Say::Close).unwrap();
    }

    fn received(&self) -> Vec<Value> {
        self.received.lock().unwrap().clone()
    }

    /// The first message the app sent that `matches`.
    fn sent(&self, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
        let mut found = None;
        eventually(what, || {
            found = self.received.lock().unwrap().iter().find(|m| matches(m)).cloned();
            found.is_some()
        });
        found.unwrap()
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    OpenAi,
    Gemini,
}

const BOTH: [Kind; 2] = [Kind::OpenAi, Kind::Gemini];

impl Kind {
    fn provider(self) -> Box<dyn TalkProvider> {
        match self {
            Kind::OpenAi => Box::new(OpenAi::new(SessionSettings { instructions: "Be brief.".into(), voice: None, turns: Turns::server_vad() }, 1, None)),
            Kind::Gemini => Box::new(Gemini::new(Settings { model: "test-model".into(), instructions: String::new(), voice: None })),
        }
    }

    /// Whether a message is the session's settings.
    fn is_settings(self, message: &Value) -> bool {
        match self {
            Kind::OpenAi => message["type"] == "session.update",
            Kind::Gemini => message.get("setup").is_some(),
        }
    }

    /// Whether a message carries the user's audio.
    fn is_audio(self, message: &Value) -> bool {
        match self {
            Kind::OpenAi => message["type"] == "input_audio_buffer.append",
            Kind::Gemini => message["realtimeInput"].get("audio").is_some(),
        }
    }

    /// The service's side of opening: it is there, the settings come, and it takes them.
    fn open(self, service: &Service) {
        if let Kind::OpenAi = self {
            service.say(json!({ "type": "session.created", "session": {} }));
        }
        service.sent("the settings", |m| self.is_settings(m));
        match self {
            Kind::OpenAi => service.say(json!({ "type": "session.updated", "session": {} })),
            Kind::Gemini => service.say(json!({ "setupComplete": {} })),
        }
    }

    /// `ms` milliseconds of the answer `n`'s audio, with the IDs the app hears it by. For OpenAI
    /// the answer is `resp_<n>` with the item `item_<n>`; Gemini gives no IDs, and its turns are
    /// counted from 0.
    fn answer(self, service: &Service, n: u64, ms: usize) -> String {
        let pcm = STANDARD.encode(vec![1_u8; ms * 48]);
        match self {
            Kind::OpenAi => {
                service.say(json!({ "type": "response.output_audio.delta", "response_id": format!("resp_{n}"), "item_id": format!("item_{n}"), "delta": pcm }));
                format!("item_{n}")
            }
            Kind::Gemini => {
                service.say(json!({ "serverContent": { "modelTurn": { "parts": [{ "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": pcm } }] } } }));
                format!("gemini_{n}")
            }
        }
    }
}

struct App {
    talk: Option<Talk>,
    updates: Arc<Mutex<Vec<Update>>>,
    faults: Arc<Mutex<Faults>>,
}

/// Opens the app's side of the connection to the service, through a socket with `faults`.
fn opener(service: &Service, faults: Arc<Mutex<Faults>>) -> impl FnOnce(&Cancel) -> Result<WebSocket<Faulty>, OpenError> + Send + 'static {
    let address = service.address.clone();
    move |_: &Cancel| {
        let tcp = TcpStream::connect(&address).map_err(|_| OpenError::Unreachable)?;
        let _ = tcp.set_nodelay(true);
        let mut socket = Socket::new(tcp, Cancel::new());
        socket.set_read_wait(Some(Duration::from_secs(5)));
        let faulty = Faulty { stream: Stream::Plain(socket), faults };
        let (mut socket, _) = tungstenite::client(format!("ws://{address}/"), faulty).map_err(|_| OpenError::Refused)?;
        socket.get_mut().stream.socket_mut().set_read_wait(Some(POLL));
        Ok(socket)
    }
}

impl App {
    fn connect(kind: Kind, service: &Service) -> App {
        let faults = Arc::new(Mutex::new(Faults::default()));
        let updates = Arc::new(Mutex::new(Vec::new()));
        let heard = updates.clone();
        let talk = start(kind.provider(), Duration::from_secs(5), opener(service, faults.clone()), Box::new(move |update| heard.lock().unwrap().push(update)));
        App { talk: Some(talk), updates, faults }
    }

    /// A conversation whose settings were taken.
    fn ready(kind: Kind) -> (Service, App) {
        let service = Service::start();
        let app = App::connect(kind, &service);
        kind.open(&service);
        app.heard("ready", |u| *u == Update::Event(Event::Ready));
        (service, app)
    }

    fn talk(&self) -> &Talk {
        self.talk.as_ref().unwrap()
    }

    fn heard(&self, what: &str, ok: impl Fn(&Update) -> bool) -> Update {
        let mut found = None;
        eventually(what, || {
            found = self.updates.lock().unwrap().iter().find(|u| ok(u)).cloned();
            found.is_some()
        });
        found.unwrap()
    }

    fn closed(&self) -> Closed {
        match self.heard("the conversation ends", |u| matches!(u, Update::Closed(_))) {
            Update::Closed(closed) => closed,
            _ => unreachable!(),
        }
    }

    fn is_open(&self) -> bool {
        !self.updates.lock().unwrap().iter().any(|u| matches!(u, Update::Closed(_)))
    }

    /// The items whose audio the app heard, with how many milliseconds of each part.
    fn audio(&self) -> Vec<(String, usize)> {
        let updates = self.updates.lock().unwrap();
        updates.iter().filter_map(|u| if let Update::Event(Event::Audio { item_id, pcm }) = u { Some((item_id.clone(), pcm.len() / 48)) } else { None }).collect()
    }

    fn heard_audio_of(&self, item: &str) {
        self.heard(&format!("audio of {item}"), |u| matches!(u, Update::Event(Event::Audio { item_id, .. }) if item_id == item));
    }
}

fn pcm(ms: usize) -> Vec<u8> {
    vec![0; ms * 48]
}

#[test]
// CT-17 (docs/spec/contracts.md): discard audio waiting at the transport.
fn nothing_goes_to_either_service_after_the_stop() {
    for kind in BOTH {
        let (service, mut app) = App::ready(kind);
        let item = kind.answer(&service, 0, 500);
        app.heard_audio_of(&item);
        app.talk().send_audio(pcm(20));
        service.sent("the user's audio", |m| kind.is_audio(m));
        let before = service.received();
        // While the loop waits in its read, the app hands over audio, a picture, how far the answer
        // played, a stop of the answer and the end of a turn, and then stops the conversation.
        app.faults.lock().unwrap().hold_reads = true;
        eventually("the loop waits in its read", || app.faults.lock().unwrap().holding);
        let talk = app.talk.take().unwrap();
        assert!(talk.send_audio(pcm(20)));
        assert!(talk.send_image(vec![0xff, 0xd8]));
        talk.played(&item, 100);
        talk.interrupt();
        talk.end_turn();
        talk.cancel();
        assert!(!talk.send_audio(pcm(20)));
        app.faults.lock().unwrap().hold_reads = false;
        assert!(talk.stop(Duration::from_secs(5)), "{kind:?}");
        assert_eq!(app.closed(), Closed::Stopped, "{kind:?}");
        // Anything sent after the stop would have come before the connection's end.
        eventually("the service sees the connection end", || service.closed.load(Ordering::SeqCst));
        assert_eq!(service.received(), before, "{kind:?}: nothing after the stop");
    }
}

#[test]
fn a_flush_that_would_block_is_tried_again_with_either_service() {
    for kind in BOTH {
        let (service, app) = App::ready(kind);
        // The pong to the service's ping cannot go at first.
        app.faults.lock().unwrap().refuse_writes = 3;
        service.ping();
        eventually("the pong reaches the service", || service.pongs.load(Ordering::SeqCst) == 1);
        assert_eq!(app.faults.lock().unwrap().refuse_writes, 0, "{kind:?}: the writes were refused first");
        assert!(app.is_open(), "{kind:?}: {:?}", app.updates.lock().unwrap());
        // The conversation goes on.
        app.talk().send_audio(pcm(20));
        service.sent("the user's audio", |m| kind.is_audio(m));
        assert!(app.is_open(), "{kind:?}");
    }
}

#[test]
fn the_app_cutting_into_an_openai_answer_cancels_it_cuts_it_and_drops_its_rest() {
    let (service, app) = App::ready(Kind::OpenAi);
    service.say(json!({ "type": "response.created", "response": { "id": "resp_1" } }));
    let item = Kind::OpenAi.answer(&service, 1, 500);
    app.heard_audio_of(&item);
    app.talk().played(&item, 120);
    let (done, wait) = std::sync::mpsc::channel();
    app.talk().interrupt_then(move || done.send(()).unwrap());
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    app.heard("playback stops", |u| *u == Update::Event(Event::StopPlayback));
    service.sent("the cancel", |m| m["type"] == "response.cancel");
    let cut = service.sent("the cut", |m| m["type"] == "conversation.item.truncate");
    assert_eq!(cut, json!({ "type": "conversation.item.truncate", "item_id": "item_1", "content_index": 0, "audio_end_ms": 120 }));
    // The rest of the stopped answer is dropped; the next answer plays.
    Kind::OpenAi.answer(&service, 1, 100);
    service.say(json!({ "type": "response.created", "response": { "id": "resp_2" } }));
    let next = Kind::OpenAi.answer(&service, 2, 100);
    app.heard_audio_of(&next);
    assert_eq!(app.audio(), vec![(item, 500), (next, 100)]);
}

#[test]
fn the_app_cutting_into_a_gemini_answer_drops_its_rest_and_sends_nothing() {
    let (service, app) = App::ready(Kind::Gemini);
    let item = Kind::Gemini.answer(&service, 0, 500);
    app.heard_audio_of(&item);
    app.talk().played(&item, 120);
    let (done, wait) = std::sync::mpsc::channel();
    app.talk().interrupt_then(move || done.send(()).unwrap());
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    app.heard("playback stops", |u| *u == Update::Event(Event::StopPlayback));
    // The service goes on making the answer: its rest is dropped until its turn ends.
    Kind::Gemini.answer(&service, 0, 100);
    service.say(json!({ "serverContent": { "turnComplete": true } }));
    app.heard("the cut answer's end", |u| *u == Update::Event(Event::AnswerDone { status: Status::Cancelled }));
    let next = Kind::Gemini.answer(&service, 1, 100);
    app.heard_audio_of(&next);
    assert_eq!(app.audio(), vec![(item, 500), (next, 100)]);
    // Gemini Live has nothing to stop or cut an answer with: only the settings went.
    assert_eq!(service.received().len(), 1);
}

#[test]
fn speech_during_an_openai_answer_cuts_it_where_it_was_heard_without_cancelling() {
    let (service, app) = App::ready(Kind::OpenAi);
    service.say(json!({ "type": "response.created", "response": { "id": "resp_1" } }));
    let item = Kind::OpenAi.answer(&service, 1, 500);
    app.heard_audio_of(&item);
    app.talk().played(&item, 240);
    service.say(json!({ "type": "input_audio_buffer.speech_started", "audio_start_ms": 1000, "item_id": "item_9" }));
    app.heard("the user speaks", |u| *u == Update::Event(Event::UserSpeaking));
    app.heard("playback stops", |u| *u == Update::Event(Event::StopPlayback));
    let cut = service.sent("the cut", |m| m["type"] == "conversation.item.truncate");
    assert_eq!(cut["audio_end_ms"], 240);
    // The service cancelled the answer itself (server VAD); its late audio is dropped.
    Kind::OpenAi.answer(&service, 1, 100);
    let next = Kind::OpenAi.answer(&service, 2, 100);
    app.heard_audio_of(&next);
    assert_eq!(app.audio(), vec![(item, 500), (next, 100)]);
    assert!(!service.received().iter().any(|m| m["type"] == "response.cancel"));
}

#[test]
fn after_gemini_cuts_an_answer_the_next_one_plays_even_without_the_cut_one_s_end() {
    let (service, app) = App::ready(Kind::Gemini);
    let item = Kind::Gemini.answer(&service, 0, 500);
    app.heard_audio_of(&item);
    app.talk().played(&item, 240);
    service.say(json!({ "serverContent": { "interrupted": true } }));
    app.heard("playback stops", |u| *u == Update::Event(Event::StopPlayback));
    // No `turnComplete` for the cut answer: the next answer still plays.
    let next = Kind::Gemini.answer(&service, 1, 100);
    app.heard_audio_of(&next);
    assert_eq!(app.audio(), vec![(item, 500), (next, 100)]);
    assert_eq!(service.received().len(), 1, "the service cut the answer itself: nothing is sent");
}

#[test]
fn either_service_closing_or_refusing_before_it_took_the_settings_refuses_the_session() {
    for kind in BOTH {
        let service = Service::start();
        let app = App::connect(kind, &service);
        if let Kind::OpenAi = kind {
            service.say(json!({ "type": "session.created", "session": {} }));
        }
        service.sent("the settings", |m| kind.is_settings(m));
        service.close();
        assert_eq!(app.closed(), Closed::Failed(Failure::SessionRefused), "{kind:?}");
        assert!(!app.updates.lock().unwrap().contains(&Update::Event(Event::Ready)));

        let service = Service::start();
        let app = App::connect(kind, &service);
        if let Kind::OpenAi = kind {
            service.say(json!({ "type": "session.created", "session": {} }));
        }
        service.sent("the settings", |m| kind.is_settings(m));
        service.say(match kind {
            Kind::OpenAi => json!({ "type": "error", "error": { "code": "invalid_value" } }),
            Kind::Gemini => json!({ "error": { "code": 400 } }),
        });
        assert_eq!(app.closed(), Closed::Failed(Failure::SessionRefused), "{kind:?}");
    }
}

#[test]
fn either_service_ending_a_ready_session_is_told() {
    for kind in BOTH {
        let (service, app) = App::ready(kind);
        service.close();
        assert_eq!(app.closed(), Closed::Failed(Failure::ServerClosed), "{kind:?}");
    }
    // Gemini says it is going away before it closes.
    let (service, app) = App::ready(Kind::Gemini);
    service.say(json!({ "goAway": { "timeLeft": "1s" } }));
    assert_eq!(app.closed(), Closed::Failed(Failure::ServerClosed));
}

#[test]
fn a_read_or_a_flush_that_breaks_ends_the_conversation_as_a_lost_connection() {
    for kind in BOTH {
        let (_service, app) = App::ready(kind);
        app.faults.lock().unwrap().break_read = true;
        assert_eq!(app.closed(), Closed::Failed(Failure::ConnectionLost), "{kind:?}: the read");

        let (service, app) = App::ready(kind);
        app.faults.lock().unwrap().break_write = true;
        // The pong to the service's ping is the only thing to write.
        service.ping();
        assert_eq!(app.closed(), Closed::Failed(Failure::ConnectionLost), "{kind:?}: the flush");
        assert_eq!(service.pongs.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn cancelling_or_dropping_the_talk_ends_the_conversation() {
    for kind in BOTH {
        let (_service, app) = App::ready(kind);
        app.talk().cancel();
        assert_eq!(app.closed(), Closed::Stopped, "{kind:?}: cancelled");

        let (_service, mut app) = App::ready(kind);
        drop(app.talk.take());
        assert_eq!(app.closed(), Closed::Stopped, "{kind:?}: dropped");
    }
}

#[test]
fn stopping_waits_for_the_thread_but_not_past_its_time() {
    // Once the stop says the thread ended, its last word came.
    let (_service, mut app) = App::ready(Kind::OpenAi);
    assert!(app.talk.take().unwrap().stop(Duration::from_secs(5)));
    assert!(!app.is_open(), "the end was told before the stop returned");

    // A thread held in the app's callback is not waited for past the time given.
    let service = Service::start();
    let (entered, in_callback) = mpsc::channel();
    let (release, held) = mpsc::channel::<()>();
    let on_update = Box::new(move |update: Update| {
        if update == Update::Event(Event::Ready) {
            entered.send(()).unwrap();
            let _ = held.recv();
        }
    });
    let talk = start(Kind::OpenAi.provider(), Duration::from_secs(5), opener(&service, Arc::default()), on_update);
    Kind::OpenAi.open(&service);
    in_callback.recv_timeout(Duration::from_secs(10)).unwrap();
    let started = Instant::now();
    assert!(!talk.stop(Duration::from_millis(50)));
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    release.send(()).unwrap();
}

#[test]
fn selected_images_replace_only_images_and_recheck_permission_before_writing() {
    let (service, app) = App::ready(Kind::Gemini);
    app.faults.lock().unwrap().hold_reads = true;
    eventually("hold the socket", || app.faults.lock().unwrap().holding);
    let writes = Arc::new(AtomicUsize::new(0));
    let image = |n, allowed| {
        let writes = writes.clone();
        SelectedImage {
            jpeg: vec![n],
            current: Box::new(move || allowed),
            sent: Box::new(move || { writes.fetch_add(1, Ordering::SeqCst); }),
        }
    };
    for n in 0..100 {
        assert!(app.talk().select_image(image(n, true)));
    }
    assert!(app.talk().send_audio(pcm(20)));
    app.faults.lock().unwrap().hold_reads = false;
    service.sent("audio was not displaced", |m| Kind::Gemini.is_audio(m));
    let video = service.sent("latest image", |m| m["realtimeInput"]["video"].is_object());
    assert_eq!(video["realtimeInput"]["video"]["data"], STANDARD.encode([99]));
    assert_eq!(writes.load(Ordering::SeqCst), 1);
    assert!(app.talk().select_image(image(101, false)));
    let (tx, rx) = mpsc::channel();
    app.talk().interrupt_then(move || { tx.send(()).unwrap(); });
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 1);
}
