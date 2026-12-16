//! One conversation with a service, on a thread of its own: the session loop that OpenAI Realtime
//! ([`crate::openai`]) and Gemini Live ([`crate::gemini`]) share.
//!
//! The thread owns the WebSocket: it sends what the app hands over and reads the service's
//! messages between sends, each read waiting at most 20 ms. The service's `TalkProvider` reads
//! each message as the conversation's events and writes what the conversation asks for
//! ([`crate::conversation`]) as the service's messages. What the app needs to hear goes to the
//! app's callback, on this thread. The app's audio and pictures wait in a bounded queue and are
//! dropped when it is full or before the session is ready; what the app says about playback and
//! turns is never dropped, and counts before the service's next message: how far an answer played
//! decides where the user's speech cuts it.
//!
//! A read or a flush that finds the socket not ready (`TimedOut`, `WouldBlock`) is not a failure:
//! nothing came, or what was written waits in the WebSocket's buffer and goes with the next flush.
//!
//! Only the [`Talk`] holds the right to stop its conversation. Stopping or dropping it ends the
//! thread within about 20 ms, also while it connects. From the stop on, nothing more goes to the
//! service (ADR-018): the loop looks at the stop before each message it writes, the conversation
//! asks for nothing once it was stopped, and the socket shares the stop's cancel, so that the
//! transport refuses every write after it, a close frame included: the connection is dropped.

use crate::connection::OpenError;
use crate::conversation::{Conversation, Effect, Event, Input, ProviderCommand, ProviderEvent, TurnTaking};
use astarot_net_transport::Cancel;
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

/// How long one read waits before the thread sends what came meanwhile.
pub(crate) const POLL: Duration = Duration::from_millis(20);
/// Audio and pictures waiting to be sent: 64 parts of 20 ms are 1.3 s.
const MEDIA_QUEUE: usize = 64;
/// Audio and pictures handed to the conversation between two reads.
const MEDIA_PER_ROUND: usize = 8;
/// What the app said about playback and turns, taken at a time.
const CONTROL_PER_ROUND: usize = 64;

/// A service's protocol: what its messages say as the conversation's [`ProviderEvent`]s, and how
/// the conversation's [`ProviderCommand`]s go to it. It holds what the session needs of the
/// service (the settings, and the IDs the service does not give).
pub(crate) trait TalkProvider: Send {
    /// Who ends the turns in the session.
    fn turn_taking(&self) -> TurnTaking;

    /// What the service is taken to have said once the connection is open, before any message
    /// from it: a service that waits for the settings first says
    /// [`ProviderEvent::SessionOpened`] here.
    fn opened(&mut self) -> Vec<ProviderEvent>;

    /// What one message from the service says. A message that cannot be read says nothing, and
    /// the conversation goes on. `Err` when the service is ending the session.
    fn read(&mut self, text: &str) -> Result<Vec<ProviderEvent>, Failure>;

    /// The messages that carry a command, in the order they go: none where the service has no
    /// such thing.
    fn write(&mut self, command: ProviderCommand) -> Vec<Value>;
}

/// Why a conversation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Open(OpenError),
    /// The settings were not taken in time.
    SessionTimeout,
    /// The service refused the settings, or closed the connection before it took them.
    SessionRefused,
    /// The service ended the conversation (for one, at its longest time).
    ServerClosed,
    /// The connection broke.
    ConnectionLost,
}

impl Failure {
    pub fn code(self) -> &'static str {
        match self {
            Failure::Open(error) => error.code(),
            Failure::SessionTimeout => "talk_session_timeout",
            Failure::SessionRefused => "talk_session_refused",
            Failure::ServerClosed => "talk_server_closed",
            Failure::ConnectionLost => "talk_connection_lost",
        }
    }
}

/// How a conversation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The app stopped it.
    Stopped,
    Failed(Failure),
}

/// What the app hears, on the conversation's thread. [`Update::Closed`] comes once, last.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Event(Event),
    Closed(Closed),
}

pub type OnUpdate = Box<dyn FnMut(Update) + Send>;

pub(crate) enum Media {
    Audio(Vec<u8>),
    Image(Vec<u8>),
}

/// Only the latest selected image waits. The producer checks consent again on the socket thread.
pub struct SelectedImage {
    pub jpeg: Vec<u8>,
    pub current: Box<dyn FnOnce() -> bool + Send>,
    pub sent: Box<dyn FnOnce() + Send>,
}
type PendingImage = Arc<Mutex<Option<SelectedImage>>>;

pub(crate) enum Control {
    Image(PendingImage),
    Played { item_id: String, ms: u64 },
    Interrupt(Box<dyn FnOnce() + Send>),
    EndTurn,
}

/// The right to stop a conversation.
struct Stop(Cancel);

impl Stop {
    fn stop(&self) {
        self.0.cancel();
    }
}

/// A conversation with a service. [`crate::openai::start`] and [`crate::gemini::start`] open one.
pub struct Talk {
    latest: PendingImage,
    media: SyncSender<Media>,
    control: Sender<Control>,
    stop: Stop,
    worker: Option<JoinHandle<()>>,
}

impl Talk {
    pub(crate) fn spawn(run: impl FnOnce(Receiver<Media>, Receiver<Control>, Cancel) + Send + 'static) -> Talk {
        let (media, media_inbox) = mpsc::sync_channel(MEDIA_QUEUE);
        let (control, control_inbox) = mpsc::channel();
        let cancel = Cancel::new();
        let stop = Stop(cancel.clone());
        // A thread that cannot be made leaves a conversation that takes nothing and never opens.
        let worker = std::thread::Builder::new()
            .name("talk-ai".into())
            .spawn(move || run(media_inbox, control_inbox, cancel))
            .ok();
        Talk { latest: Default::default(), media, control, stop, worker }
    }

    /// The user's audio: 16-bit PCM, mono, little-endian, 24 kHz. `false` when it was dropped (a
    /// full queue, or the conversation ended).
    pub fn send_audio(&self, pcm: Vec<u8>) -> bool {
        !self.stop.0.is_cancelled() && self.media.try_send(Media::Audio(pcm)).is_ok()
    }

    /// A picture of what the user sees, as JPEG. It joins the conversation without asking for an
    /// answer. `false` when it was dropped.
    pub fn send_image(&self, jpeg: Vec<u8>) -> bool {
        self.media.try_send(Media::Image(jpeg)).is_ok()
    }

    pub fn select_image(&self, image: SelectedImage) -> bool {
        if self.stop.0.is_cancelled() { return false; }
        let mut slot = self.latest.lock().unwrap();
        if slot.replace(image).is_none() && self.control.send(Control::Image(self.latest.clone())).is_err() {
            slot.take();
            return false;
        }
        true
    }

    /// How far the app played an item's audio, from its start.
    pub fn played(&self, item_id: &str, ms: u64) {
        let _ = self.control.send(Control::Played { item_id: item_id.to_string(), ms });
    }

    /// Stops the answer: [`Event::StopPlayback`] follows when some of it was not heard yet.
    pub fn interrupt(&self) {
        self.interrupt_then(|| {});
    }

    /// Run the callback on the conversation thread once all events preceding the
    /// interruption have been handled, even if there was nothing left to cancel.
    pub fn interrupt_then(&self, done: impl FnOnce() + Send + 'static) {
        let _ = self.control.send(Control::Interrupt(Box::new(done)));
    }

    /// The user's turn ends: the service answers what it heard, when the app ends the turns
    /// ([`TurnTaking::App`]).
    pub fn end_turn(&self) {
        let _ = self.control.send(Control::EndTurn);
    }

    /// Revokes the connection and any queued media immediately, without joining the worker.
    pub fn cancel(&self) {
        self.stop.stop();
    }

    /// Ends the conversation and waits up to `timeout` for its thread. `true` when it ended.
    pub fn stop(mut self, timeout: Duration) -> bool {
        self.stop.stop();
        let Some(worker) = self.worker.take() else { return true };
        let deadline = Instant::now() + timeout;
        while !worker.is_finished() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        worker.join().is_ok()
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// Opens the connection with `open` and runs the conversation with the service `provider` speaks
/// for, on a thread of its own. `wait` bounds how long the settings may take. `on_update` hears
/// [`Event::Ready`] once the settings were taken, and [`Update::Closed`] when it ends.
pub(crate) fn start<S: Read + Write>(
    provider: Box<dyn TalkProvider>,
    wait: Duration,
    open: impl FnOnce(&Cancel) -> Result<WebSocket<S>, OpenError> + Send + 'static,
    mut on_update: OnUpdate,
) -> Talk {
    Talk::spawn(move |media, control, cancel| {
        let closed = match open(&cancel) {
            Ok(socket) => Session::new(socket, provider, wait).serve(&media, &control, &cancel, &mut on_update),
            Err(_) if cancel.is_cancelled() => Closed::Stopped,
            Err(error) => Closed::Failed(Failure::Open(error)),
        };
        on_update(Update::Closed(closed));
    })
}

/// A socket that was not ready: nothing came, or what was written waits in the buffer.
fn not_ready(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock))
}

struct Session<S> {
    socket: WebSocket<S>,
    provider: Box<dyn TalkProvider>,
    conversation: Conversation,
    wait: Duration,
    opened: Instant,
}

impl<S: Read + Write> Session<S> {
    fn new(socket: WebSocket<S>, provider: Box<dyn TalkProvider>, wait: Duration) -> Session<S> {
        let conversation = Conversation::new(provider.turn_taking());
        Session { socket, provider, conversation, wait, opened: Instant::now() }
    }

    fn serve(mut self, media: &Receiver<Media>, control: &Receiver<Control>, cancel: &Cancel, on_update: &mut OnUpdate) -> Closed {
        let result = self.exchange(media, control, cancel, on_update);
        self.conversation.step(Input::Stop);
        match result {
            Ok(()) => Closed::Stopped,
            Err(_) if cancel.is_cancelled() => Closed::Stopped,
            Err(failure) => Closed::Failed(failure),
        }
    }

    /// Whether the app stopped the conversation. From the first time it is seen, the
    /// conversation asks for nothing more.
    fn stopped(&mut self, cancel: &Cancel) -> bool {
        if cancel.is_cancelled() {
            self.conversation.step(Input::Stop);
            return true;
        }
        false
    }

    /// Sends and reads until the app stops (`Ok`) or the conversation fails.
    fn exchange(&mut self, media: &Receiver<Media>, control: &Receiver<Control>, cancel: &Cancel, on_update: &mut OnUpdate) -> Result<(), Failure> {
        let opened = self.provider.opened();
        self.hear(opened, cancel, on_update)?;
        loop {
            if self.stopped(cancel) {
                return Ok(());
            }
            self.take_control(control, media, cancel, on_update)?;
            self.take_media(media, cancel, on_update, MEDIA_PER_ROUND)?;
            match self.socket.read() {
                Ok(Message::Text(text)) => self.on_message(text.as_str(), control, media, cancel, on_update)?,
                Ok(Message::Binary(bytes)) => {
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        self.on_message(text, control, media, cancel, on_update)?;
                    }
                }
                Ok(Message::Close(_)) => return Err(self.closed_by_service()),
                Ok(_) => {}
                Err(error) if not_ready(&error) => {}
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => return Err(self.closed_by_service()),
                Err(_) => return Err(Failure::ConnectionLost),
            }
            if !self.conversation.ready() && self.opened.elapsed() >= self.wait {
                return Err(Failure::SessionTimeout);
            }
            // Pongs to the service's pings, and what a write left in the buffer, go out with the
            // next write; when nothing was sent, they go now, or with a later flush.
            match self.socket.flush() {
                Ok(()) => {}
                Err(error) if not_ready(&error) => {}
                Err(_) => return Err(Failure::ConnectionLost),
            }
        }
    }

    /// The service closed the connection: before the settings were taken, it refused them.
    fn closed_by_service(&self) -> Failure {
        if self.conversation.ready() { Failure::ServerClosed } else { Failure::SessionRefused }
    }

    fn on_message(&mut self, text: &str, control: &Receiver<Control>, media: &Receiver<Media>, cancel: &Cancel, on_update: &mut OnUpdate) -> Result<(), Failure> {
        let events = self.provider.read(text)?;
        if events.is_empty() {
            return Ok(());
        }
        // What the app said before the message came counts first.
        self.take_control(control, media, cancel, on_update)?;
        self.hear(events, cancel, on_update)
    }

    /// Hands the conversation what the service said. An error before the settings were taken is
    /// their refusal.
    fn hear(&mut self, events: Vec<ProviderEvent>, cancel: &Cancel, on_update: &mut OnUpdate) -> Result<(), Failure> {
        for event in events {
            if self.stopped(cancel) {
                return Ok(());
            }
            let refused = !self.conversation.ready() && matches!(event, ProviderEvent::Error { .. });
            let effects = self.conversation.step(Input::Provider(event));
            self.apply(effects, cancel, on_update)?;
            if refused {
                return Err(Failure::SessionRefused);
            }
        }
        Ok(())
    }

    /// Hands the conversation up to `limit` of the app's audio and pictures; it drops them before
    /// the settings were taken.
    fn take_media(&mut self, media: &Receiver<Media>, cancel: &Cancel, on_update: &mut OnUpdate, limit: usize) -> Result<(), Failure> {
        for _ in 0..limit {
            if self.stopped(cancel) {
                break;
            }
            let Ok(item) = media.try_recv() else { break };
            let input = match item {
                Media::Audio(pcm) => Input::Audio(pcm),
                Media::Image(jpeg) => Input::Image(jpeg),
            };
            let effects = self.conversation.step(input);
            self.apply(effects, cancel, on_update)?;
        }
        Ok(())
    }

    /// Carries out what the app said about playback and turns.
    fn take_control(&mut self, control: &Receiver<Control>, media: &Receiver<Media>, cancel: &Cancel, on_update: &mut OnUpdate) -> Result<(), Failure> {
        for command in control.try_iter().take(CONTROL_PER_ROUND) {
            if self.stopped(cancel) {
                break;
            }
            let input = match command {
                Control::Image(slot) => {
                    let image = slot.lock().unwrap().take();
                    if let Some(image) = image.filter(|_| self.conversation.ready()) {
                        let messages = self.provider.write(ProviderCommand::SendImage(image.jpeg));
                        if !self.stopped(cancel) && (image.current)() {
                            for message in messages {
                                if self.stopped(cancel) { return Ok(()); }
                                self.send(&message)?;
                            }
                            (image.sent)();
                        }
                    }
                    continue;
                }
                Control::Played { item_id, ms } => Input::Played { item_id, ms },
                Control::Interrupt(done) => {
                    let effects = self.conversation.step(Input::Interrupt);
                    self.apply(effects, cancel, on_update)?;
                    done();
                    continue;
                }
                Control::EndTurn => {
                    // Forward the audio already queued when the app ended this turn.
                    self.take_media(media, cancel, on_update, MEDIA_QUEUE)?;
                    Input::EndTurn
                }
            };
            let effects = self.conversation.step(input);
            self.apply(effects, cancel, on_update)?;
        }
        Ok(())
    }

    fn apply(&mut self, effects: Vec<Effect>, cancel: &Cancel, on_update: &mut OnUpdate) -> Result<(), Failure> {
        for effect in effects {
            match effect {
                Effect::Send(command) => {
                    for message in self.provider.write(command) {
                        if self.stopped(cancel) {
                            return Ok(());
                        }
                        self.send(&message)?;
                    }
                }
                Effect::Tell(event) => on_update(Update::Event(event)),
            }
        }
        Ok(())
    }

    fn send(&mut self, message: &Value) -> Result<(), Failure> {
        self.socket.send(Message::text(message.to_string())).map_err(|_| Failure::ConnectionLost)
    }
}

#[cfg(test)]
mod tests;
