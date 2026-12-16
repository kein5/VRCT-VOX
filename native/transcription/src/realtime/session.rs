//! One realtime recognition session ([`realtime_session.py`], [`speechcpp_realtime.py`],
//! [`realtime_audio.py`]): the capture of one endpoint, streamed to a speech.cpp server over its
//! Realtime WebSocket, with the caption updates waiting in a bounded mailbox.
//!
//! One thread owns the connection: it sends the audio as it comes (48 kHz frames converted to
//! 24 kHz blocks of 20 ms) and reads the server's events between sends. Audio older than
//! 250 ms, a mailbox of more than 32 updates, a server that does not finish an utterance in
//! 15 s (120 s for the first one, while a GPU builds its kernels), a capture that fails or a
//! microphone that delivers nothing (5 s after it opened, 2 s after its last audio) end the
//! session with a fixed code ([`Code`]). Why it ended goes to the diagnostic log as a cause of
//! fixed names (#1350). Nothing here logs audio or text.
//!
//! [`realtime_session.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_session.py
//! [`speechcpp_realtime.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/speechcpp_realtime.py
//! [`realtime_audio.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/realtime_audio.py

use super::code::Code;
use super::events::{Events, Update};
use crate::capture::{Capture, CaptureError, CapturePlatform, FrameBuilder, Source, Target};
use crate::pcm::{self, Resampler};
use crate::speechcpp;
use crate::terms::Dictionary;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::net::ToSocketAddrs;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};
use astarot_audio_routing::graph::Endpoint;
use astarot_error_codes::{Area, DiagnosticCause};
use astarot_net_transport::{connect_address, Cancel, Url};

pub const RATE: u32 = 24000;
const MAX_AGE: Duration = Duration::from_millis(250);
const MAX_EVENT: usize = 1024 * 1024;
const MAILBOX: usize = 32;
/// Windows can hold a microphone's open until the user answers its question.
const CAPTURE_OPEN_TIMEOUT: Duration = Duration::from_secs(120);
/// A microphone that delivers nothing this long after it opened, or this long after its last
/// audio, has stopped (`_START_TIMEOUT_S` and `_STALL_NS` of [`capture_windows.py`], and the
/// same limits of the Linux helper). A speaker's loopback is filled with silence instead.
///
/// [`capture_windows.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/transcription/capture_windows.py
const FIRST_AUDIO_TIMEOUT: Duration = Duration::from_secs(5);
const STALL_TIMEOUT: Duration = Duration::from_secs(2);

/// A block of audio quieter than this (the rms of its 20 ms) is sent as silence (#1508): about
/// -56 dBFS, a sixth of the microphone threshold's default (300). The server's speech detection
/// then never opens an utterance on a quiet room, and the model is never given one to write
/// something for, such as its vocabulary hint. Speech is far louder, and the quiet within it
/// stays quiet.
const SILENCE_RMS: u32 = 50;

/// `block` as it is sent: as it is, or as silence when it is quieter than [`SILENCE_RMS`].
fn gated(block: &[i16]) -> std::borrow::Cow<'_, [i16]> {
    if pcm::rms(block) < SILENCE_RMS { std::borrow::Cow::Owned(vec![0; block.len()]) } else { std::borrow::Cow::Borrowed(block) }
}

/// How far back the level a session reports reaches (#1516): the screens read the state every
/// 500 ms while a source runs.
const LEVEL_WINDOW: Duration = Duration::from_millis(500);
/// How much of the audio sent a session keeps the levels of, for the utterances the server
/// places in it (#1516): a minute, longer than the server takes to finish one.
const KEPT_LEVELS: Duration = Duration::from_secs(60);

/// The audio a session sent, as the RMS of each block from where it starts in the session's
/// audio (#1516), so that the blocks of an utterance the server places can be found again.
#[derive(Default)]
struct Sent {
    times: crate::capture_times::CaptureTimes,
    blocks: VecDeque<(u64, u16)>,
}

impl Sent {
    fn retain_pending(&mut self, placed: &VecDeque<(String, f64, Option<f64>)>, pending_since: &HashMap<String, Instant>) {
        // Keep the block containing the earliest pending start until
        // its final or discard. Timeouts bound the outstanding items.
        self.times.retain_from = placed
            .iter()
            .filter(|(item, _, _)| pending_since.contains_key(item))
            .map(|(_, start, _)| (*start * f64::from(RATE) / 1000.0).round() as u64)
            .min();
    }

    fn interval(&self, start: f64, end: f64) -> Option<(Instant, Instant)> {
        if !(start >= 0.0 && end > start) {
            return None;
        }
        let position = |ms: f64| (ms * f64::from(RATE) / 1000.0).round() as u64;
        self.times.interval(position(start), position(end), RATE)
    }

    fn push(&mut self, block: &[i16], heard: Instant) -> u16 {
        let level = u16::try_from(pcm::rms(block)).unwrap_or(u16::MAX);
        self.blocks.push_back((self.times.frames, level));
        // Also cover the time before the server sends a start event.
        self.times.push(block.len() as u64, heard, u64::from(RATE) * Limits::default().first_result.as_secs());
        let kept = u64::from(RATE) * KEPT_LEVELS.as_secs();
        while self.blocks.front().is_some_and(|(start, _)| self.times.frames - start > kept) {
            self.blocks.pop_front();
        }
        level
    }

    /// The levels of the blocks that start from `start_ms` and before `end_ms` of the session's
    /// audio (the server's `audio_start_ms` and `audio_end_ms`).
    fn between(&self, start_ms: f64, end_ms: f64) -> Vec<u16> {
        let at = |ms: f64| (ms.max(0.0) * f64::from(RATE) / 1000.0) as u64;
        let (from, to) = (at(start_ms), at(end_ms));
        self.blocks.iter().filter(|(start, _)| (from..to).contains(start)).map(|(_, level)| *level).collect()
    }
}

/// How long an utterance's sound lasted (#1516): from the start of its first block as loud as
/// `threshold` to the end of its last, in milliseconds, with `levels` in blocks of 20 ms
/// ([`Update::levels`]). Pauses between them count, as the energy listener counts a phrase's
/// sound (`phrase_threshold`).
pub fn sound_ms(levels: &[u16], threshold: u32) -> u32 {
    let loud = |level: &u16| u32::from(*level) >= threshold;
    match (levels.iter().position(loud), levels.iter().rposition(loud)) {
        (Some(first), Some(last)) => ((last - first + 1) * 20) as u32,
        _ => 0,
    }
}

/// The code for a microphone that never started delivering (#1300): an open that did not finish in
/// time (the capture's own code), or one that opened and delivered nothing. The screen tells it as
/// no audio arriving, with Windows' microphone question as a possible cause. It is not a device
/// that went away (`realtime_capture_failed`).
const NEVER_STARTED: Code = Code::AsrCaptureStartTimeout;

/// How long a microphone's open may take before the session says it is waiting (#1300, decided on
/// 2026-11-28). Windows holds the open until its permission question on the desktop is answered,
/// which cannot be seen from inside a VR headset, so the screens say so while it waits.
const CAPTURE_WAIT_HINT: Duration = Duration::from_secs(3);

/// The failure a failed open is told by (#1300). Windows holds a microphone's open until its
/// permission question is answered, and refuses the microphone when the question was left
/// unanswered or another of its questions is open (docs/internals/local-setup-windows.md): the
/// first ends in [`NEVER_STARTED`], the second in `asr_capture_stream_create_failed`, and the screen
/// has words for both. Any other failure stays `realtime_capture_failed`, with the capture's own
/// code as its cause. The two are rows of this table and of the capture's (and the audio
/// route's), with the same wire string: the capture's code is read back against this table.
fn open_failure(error: &CaptureError) -> Failure {
    match Code::from_wire(error.code()) {
        Some(told @ (NEVER_STARTED | Code::AsrCaptureStreamCreateFailed)) => Failure::Failed(told, error.cause().copied()),
        _ => Failure::Failed(Code::RealtimeCaptureFailed, Some(capture_cause(error))),
    }
}

/// Where a session's causes come from in the diagnostic log: the session and the connection to
/// its server, and the capture.
const ORIGIN: &str = "transcription.realtime";
const CAPTURE_ORIGIN: &str = "transcription.realtime.capture";

/// A capture's failure, by its own code ([`CaptureError::name`]): a name of the capture's or the
/// audio route's table, so that nothing a capture says reaches the log but a name of a table.
/// Any OS error number (such as a WASAPI `HRESULT`) carried by the underlying route error is kept.
fn capture_cause(error: &CaptureError) -> DiagnosticCause {
    let cause = DiagnosticCause::new(CAPTURE_ORIGIN, error.name());
    match error.cause().and_then(DiagnosticCause::detail) {
        Some(detail) => cause.with(detail),
        None => cause,
    }
}

/// Writes why a session failed to the diagnostic log (#1350): through the process-wide sink of
/// `astarot-error-codes`, which the core points at its log, as the voice changer does (#1796).
fn log_cause(code: Code, cause: &DiagnosticCause) {
    astarot_error_codes::report_cause(code.as_str(), cause);
}

/// What a session asks of the server (`SessionOptions`), and what the server listed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub base_url: String,
    /// The recognition model, as the server listed it when the start was checked. The session
    /// does not ask for the list again (decision 81 in `docs/internals/core-integration.md`):
    /// a model the server no longer has is refused when the session connects.
    pub model: speechcpp::Model,
    /// A code, or "auto".
    pub language: String,
    /// The merged vocabulary terms.
    pub vocabulary: Vec<String>,
    /// The silence that ends an utterance (`server_vad`'s `silence_duration_ms`); `None` is
    /// [`DEFAULT_SILENCE_MS`].
    pub silence_duration_ms: Option<u32>,
    /// How sure the detection must be that it hears speech, in hundredths (`server_vad`'s
    /// `threshold` is 0 to 1): lower picks up quieter speech, higher lets less noise through
    /// (#392). `None` sends none, so the server's own applies.
    pub vad_threshold_percent: Option<u8>,
    /// Whether that list had a diarization model on a GPU: a speaker's session then asks who
    /// speaks.
    pub diarizes: bool,
    pub limits: Limits,
    /// Where the finals' waits are counted (`utterance_diagnostics`); `None` counts nothing.
    pub diagnostics: Option<crate::diagnostics::Diagnostics>,
}

/// How long a session waits for the server. The app keeps [`Limits::default`], Python's values;
/// tests shorten them (decision 81 in `docs/internals/core-integration.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Connecting to `/v1/realtime`, each read while the session is set up, and the setup as a
    /// whole from before the connection to `session.updated` (2 s).
    pub setup: Duration,
    /// The first utterance's result, while a GPU builds its kernels (120 s).
    pub first_result: Duration,
    /// The result of each utterance after the first (15 s).
    pub pending: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { setup: Duration::from_secs(2), first_result: Duration::from_secs(120), pending: Duration::from_secs(15) }
    }
}

/// The silence that ends an utterance unless the settings choose another (#556). It is shorter
/// than speech.cpp's and OpenAI's 500 ms: the utterance comes about 100 ms sooner, at the cost of
/// a pause inside a sentence ending it more often. A saved choice is kept as it is.
pub const DEFAULT_SILENCE_MS: u32 = 400;
/// The padding speech.cpp keeps before an utterance's speech, and after it within the silence,
/// by default (`prefix_padding_ms`).
const MAX_PADDING_MS: u32 = 300;

/// `server_vad` with the silence that ends an utterance and a padding of at most half of it.
///
/// From 0.11.2, speech.cpp commits an utterance once the silence has lasted, and reads it while the
/// silence goes on, from when the padding kept after the speech has passed; the commit takes
/// that reading (speech.cpp #232 and #233). A shorter padding starts that reading sooner, so
/// it more often ends before the commit (#556). Up to 0.11.1, speech.cpp gave an utterance only
/// once no other could start within twice its padding of its end, 600 ms after the speech with
/// its defaults; half the silence kept that wait within the silence. The silence alone decides
/// where utterances are cut. The threshold is sent only when the settings choose one (#392).
pub fn turn_detection(silence_duration_ms: Option<u32>, threshold_percent: Option<u8>) -> Value {
    let silence = silence_duration_ms.unwrap_or(DEFAULT_SILENCE_MS);
    let mut detection =
        json!({ "type": "server_vad", "silence_duration_ms": silence, "prefix_padding_ms": (silence / 2).min(MAX_PADDING_MS) });
    if let Some(percent) = threshold_percent {
        detection["threshold"] = json!(f64::from(percent) / 100.0);
    }
    detection
}

#[derive(Clone, Debug)]
struct Status {
    state: &'static str,
    error: Option<Code>,
    /// Why the session failed, written to the diagnostic log once the session has ended (#1350).
    cause: Option<DiagnosticCause>,
    namespace: Option<String>,
    boundary: u64,
    /// Since when the capture's open has been running, until it returns.
    opening: Option<Instant>,
}

/// Whether a capture of `source` whose open has run for `opened_for` is reported as waiting
/// (`capture_waiting`): a microphone's, past [`CAPTURE_WAIT_HINT`]. A speaker's loopback asks
/// nothing of the user.
fn capture_waiting(source: Source, opened_for: Option<Duration>) -> bool {
    source == Source::Mic && opened_for.is_some_and(|elapsed| elapsed >= CAPTURE_WAIT_HINT)
}

struct Ingress {
    frames: VecDeque<(Vec<i16>, Instant)>,
    samples: usize,
    reason: Option<&'static str>,
}

/// Mute changes outlive individual connections and sessions.
#[derive(Default)]
pub struct MuteBoundary {
    generation: AtomicU64,
    quiet: AtomicU64,
}

impl MuteBoundary {
    /// Called once for each transition, starting with mute.
    pub fn advance(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn current(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn awaiting_silence(&self, generation: u64) -> bool {
        generation % 2 == 0 && self.quiet.load(Ordering::SeqCst) != generation
    }
}

struct Inner {
    source: Source,
    options: Options,
    endpoint: Endpoint,
    platform: Arc<dyn CapturePlatform>,
    status: Mutex<Status>,
    boundary: Arc<MuteBoundary>,
    replaced: Box<dyn Fn(&str) + Send + Sync>,
    stop: AtomicBool,
    /// Ends the connection and the reads of the setup when the session is stopped, so that a
    /// server that does not answer cannot hold the thread (decision 81).
    cancel: Cancel,
    updates: Mutex<VecDeque<Update>>,
    arrived: Condvar,
    ingress: Mutex<Ingress>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    finished: AtomicBool,
    /// The level of each block sent in the last [`LEVEL_WINDOW`], with when it was sent (#1516).
    recent: Mutex<VecDeque<(Instant, u16)>>,
}

/// The host supplies its own executable with the platform's child environment.
pub type CaptionWorker = fn() -> std::io::Result<std::process::Command>;

/// A single-use session. Clone it to share.
#[derive(Clone)]
pub struct Session {
    caption_worker: Option<CaptionWorker>,
    inner: Arc<Inner>,
    start_guard: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

/// How a session ended (`_failure_code`): stopped, or failed with the code its state reports and
/// the cause the diagnostic log gets with it (#1350). Before, a transport failure kept its reason
/// here and dropped it at the code.
#[derive(Debug, PartialEq)]
enum Failure {
    Failed(Code, Option<DiagnosticCause>),
    Stopped,
}

impl Failure {
    /// The server or the connection to it failed: `realtime_session_failed`, with how.
    const fn session(reason: &'static str) -> Failure {
        Failure::Failed(Code::RealtimeSessionFailed, Some(DiagnosticCause::new(ORIGIN, reason)))
    }

    /// The server did not finish an utterance in time: `realtime_asr_timeout`.
    const fn timeout(reason: &'static str) -> Failure {
        Failure::Failed(Code::RealtimeAsrTimeout, Some(DiagnosticCause::new(ORIGIN, reason)))
    }

    /// The capture failed: `code`, with how.
    const fn capture(code: Code, reason: &'static str) -> Failure {
        Failure::Failed(code, Some(DiagnosticCause::new(CAPTURE_ORIGIN, reason)))
    }
}

static NAMESPACES: AtomicU64 = AtomicU64::new(0);

/// When audio delivered at `now` was heard: `captured_ago` earlier when the capture says so,
/// else as it is delivered.
fn heard_at(now: Instant, captured_ago: Option<Duration>) -> Instant {
    captured_ago.and_then(|ago| now.checked_sub(ago)).unwrap_or(now)
}

fn namespace() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let count = NAMESPACES.fetch_add(1, Ordering::SeqCst);
    format!("{:016x}{:08x}{:08x}", nanos as u64, std::process::id(), count as u32)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(BASE64[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

mod wire;
pub use wire::{CHILD_ARG, caption_address, child};
use wire::Link;
pub(crate) type Socket = WebSocket<astarot_net_transport::Socket>;

/// Opens `/v1/realtime` of a speech.cpp server on this computer, with `model` as the query when
/// one is named (the server's recognition model otherwise). Connecting and each read wait at
/// most `wait`, each read with `poll` (`WSAPoll` on Windows), never with a socket timeout that
/// would leave a Windows socket in no defined state (#884, #1343). A `cancel` gives the
/// connection up, and ends the handshake and each read within 20 ms until it is set aside
/// (`astarot_net_transport::Socket::set_cancel`).
pub(crate) fn open_socket(base_url: &str, model: Option<&str>, wait: Duration, cancel: Option<&Cancel>) -> Option<Socket> {
    let base = base_url.trim_end_matches('/');
    let url = Url::parse(base).ok()?;
    let address = (url.host.trim_start_matches('[').trim_end_matches(']'), url.port).to_socket_addrs().ok()?.next()?;
    let stream = match cancel {
        Some(cancel) => cancel.connect(address, wait).ok()?,
        None => connect_address(&address, wait).ok()?,
    };
    let _ = stream.set_nodelay(true);
    // A backstop: a read starts only once the socket has data, so it never waits for this.
    stream.set_read_timeout(Some(wait)).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
    let mut stream = astarot_net_transport::Socket::new(stream, cancel.cloned().unwrap_or_default());
    stream.set_read_wait(Some(wait));
    let mut target = format!("{}/v1/realtime", base.replacen("http://", "ws://", 1));
    if let Some(model) = model {
        target.push_str(&format!("?model={}", percent(model)));
    }
    let config = WebSocketConfig::default().max_message_size(Some(MAX_EVENT)).max_frame_size(Some(MAX_EVENT));
    tungstenite::client::client_with_config(target, stream, Some(config)).ok().map(|(socket, _)| socket)
}

impl Session {
    pub fn new(source: Source, options: Options, endpoint: Endpoint, platform: Arc<dyn CapturePlatform>) -> Session {
        Self::with_boundary(source, options, endpoint, platform, Arc::default(), |_| {})
    }

    /// Each change invalidates the whole connection, including the server's buffered audio.
    /// Odd values send silence. A new capture also starts with an empty frame builder.
    pub fn with_boundary(source: Source, options: Options, endpoint: Endpoint, platform: Arc<dyn CapturePlatform>, boundary: Arc<MuteBoundary>, replaced: impl Fn(&str) + Send + Sync + 'static) -> Session {
        Session {
            caption_worker: None,
            start_guard: None,
            inner: Arc::new(Inner {
                boundary,
                replaced: Box::new(replaced),
                source,
                options,
                endpoint,
                platform,
                status: Mutex::new(Status { state: "idle", error: None, cause: None, namespace: None, boundary: 0, opening: None }),
                stop: AtomicBool::new(false),
                cancel: Cancel::new(),
                updates: Mutex::new(VecDeque::new()),
                arrived: Condvar::new(),
                ingress: Mutex::new(Ingress { frames: VecDeque::new(), samples: 0, reason: None }),
                thread: Mutex::new(None),
                finished: AtomicBool::new(false),
                recent: Mutex::new(VecDeque::new()),
            }),
        }
    }

    /// Use the app's private PCM child only for the microphone caption plan.
    pub fn with_caption_child(mut self, worker: CaptionWorker) -> Self {
        self.caption_worker = (self.source() == Source::Mic).then_some(worker);
        self
    }

    pub fn uses_caption_child(&self) -> bool {
        self.caption_worker.is_some()
    }

    /// Recheck permission to start before and after opening the first device.
    /// The worker calls this outside its locks. Reconnecting an already running
    /// session after a mute change does not repeat the initial check.
    pub fn with_start_guard(mut self, guard: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.start_guard = Some(Arc::new(guard));
        self
    }

    /// Where its finals are counted.
    pub fn diagnostics(&self) -> Option<&crate::diagnostics::Diagnostics> {
        self.inner.options.diagnostics.as_ref()
    }

    pub fn source(&self) -> Source {
        self.inner.source
    }

    fn status(&self) -> std::sync::MutexGuard<'_, Status> {
        self.inner.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `{source, state, namespace, connection_revision, error_code, capture_waiting, level}`. `level` is the RMS of
    /// the loudest block sent in the last 500 ms while the session runs, else null (#1516).
    pub fn health(&self) -> Value {
        let status = self.status().clone();
        json!({
            "source": self.inner.source.as_str(),
            "state": status.state,
            "namespace": status.namespace,
            "connection_revision": status.boundary,
            "error_code": status.error.map(Code::as_str),
            "capture_waiting": capture_waiting(self.inner.source, status.opening.map(|since| since.elapsed())),
            "level": (status.state == "ready").then(|| self.level()),
        })
    }

    /// The loudest block sent in the last [`LEVEL_WINDOW`] (#1516).
    fn level(&self) -> u16 {
        let recent = self.inner.recent.lock().unwrap_or_else(|e| e.into_inner());
        recent.iter().filter(|(sent, _)| sent.elapsed() <= LEVEL_WINDOW).map(|(_, level)| *level).max().unwrap_or(0)
    }

    fn heard(&self, level: u16) {
        let mut recent = self.inner.recent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        recent.push_back((now, level));
        while recent.front().is_some_and(|(sent, _)| now.duration_since(*sent) > LEVEL_WINDOW) {
            recent.pop_front();
        }
    }

    pub fn state(&self) -> &'static str {
        self.status().state
    }

    pub fn error(&self) -> Option<Code> {
        self.status().error
    }

    pub fn namespace(&self) -> Option<String> {
        self.status().namespace.clone()
    }

    /// Whether updates of `namespace` may still be shown.
    pub fn is_current(&self, namespace: &str) -> bool {
        let status = self.status();
        !self.inner.stop.load(Ordering::SeqCst) && status.state == "ready" && status.namespace.as_deref() == Some(namespace)
            && status.boundary == self.inner.boundary.current() && status.boundary % 2 == 0
    }

    /// Starts the session's thread; it never waits for the server or the device.
    pub fn start(&self) -> Result<(), Code> {
        let mut thread = self.inner.thread.lock().unwrap_or_else(|e| e.into_inner());
        if thread.is_some() || self.inner.stop.load(Ordering::SeqCst) {
            return Err(Code::RealtimeSessionSingleUse);
        }
        self.status().state = "starting";
        let session = self.clone();
        *thread = Some(
            std::thread::Builder::new()
                .name(format!("realtime-{}", self.inner.source.as_str()))
                .spawn(move || session.main())
                .map_err(|_| Code::RealtimeStartFailed)?,
        );
        Ok(())
    }

    /// Invalidates the output now and ends a wait for the server; [`close`](Self::close) waits
    /// for the resources.
    pub fn request_stop(&self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.cancel.cancel();
        self.inner.updates.lock().unwrap_or_else(|e| e.into_inner()).clear();
        {
            let mut status = self.status();
            if !matches!(status.state, "failed" | "closed") {
                let started = self.inner.thread.lock().unwrap_or_else(|e| e.into_inner()).is_some();
                status.state = if started && !self.inner.finished.load(Ordering::SeqCst) { "stopping" } else { "closed" };
            }
        }
        self.close_ingress("stopped");
        self.inner.arrived.notify_all();
    }

    /// Stops and waits up to `timeout` for the session to say that it ended; false when it has not.
    /// The thread may still be writing why the session failed to the diagnostic log when this
    /// returns (`main`): the caller does not wait for the log, and a cause can be lost
    /// when the app exits right after.
    pub fn close(&self, timeout: Duration) -> bool {
        self.request_stop();
        let deadline = Instant::now() + timeout;
        while !self.inner.finished.load(Ordering::SeqCst) {
            if self.inner.thread.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// The next update of the current connection, waiting up to `timeout`.
    pub fn pop_update(&self, timeout: Duration) -> Option<Update> {
        if self.inner.stop.load(Ordering::SeqCst) {
            return None;
        }
        let mut updates = self.inner.updates.lock().unwrap_or_else(|e| e.into_inner());
        if updates.is_empty() {
            updates = self.inner.arrived.wait_timeout(updates, timeout).unwrap_or_else(|e| e.into_inner()).0;
        }
        let update = updates.pop_front()?;
        drop(updates);
        self.is_current(&update.namespace).then_some(update)
    }

    /// Fails with `code`, keeping `cause` for the diagnostic log, which the session's thread writes
    /// when it ends ([`Session::main`]).
    fn fail_with(&self, code: Code, cause: Option<DiagnosticCause>) {
        {
            let mut status = self.status();
            status.error = Some(code);
            status.cause = cause;
            status.state = "failed";
        }
        self.request_stop();
    }

    fn close_ingress(&self, reason: &'static str) {
        let mut ingress = self.inner.ingress.lock().unwrap_or_else(|e| e.into_inner());
        if ingress.reason.is_none() {
            ingress.reason = Some(reason);
        }
        ingress.frames.clear();
        ingress.samples = 0;
    }

    /// A 48 kHz mono frame from the capture (`RealtimeIngress.push`).
    fn push(&self, frame: Vec<i16>, heard: Instant) -> bool {
        let mut ingress = self.inner.ingress.lock().unwrap_or_else(|e| e.into_inner());
        if ingress.reason.is_some() {
            return false;
        }
        if heard.elapsed() > MAX_AGE {
            ingress.reason = Some("invalid_capture");
            return false;
        }
        if ingress.frames.len() >= 20 || ingress.samples + frame.len() > 48000 / 5 {
            ingress.reason = Some("input_overflow");
            ingress.frames.clear();
            return false;
        }
        ingress.samples += frame.len();
        ingress.frames.push_back((frame, heard));
        true
    }

    fn main(&self) {
        let result = self.serve();
        if let Err(Failure::Failed(code, cause)) = result
            && !self.inner.stop.load(Ordering::SeqCst)
        {
            self.fail_with(code, cause);
            crate::report_failure(Area::Realtime, code.as_str());
        }
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.updates.lock().unwrap_or_else(|e| e.into_inner()).clear();
        {
            let mut status = self.status();
            if status.state != "failed" {
                status.state = "closed";
            }
        }
        self.inner.finished.store(true, Ordering::SeqCst);
        self.inner.arrived.notify_all();
        // Why it failed goes to the diagnostic log last, once the session has said it ended: a log
        // that is slow to write holds up neither the failure nor a handoff of the source.
        let failed = {
            let status = self.status();
            status.error.zip(status.cause)
        };
        if let Some((code, cause)) = failed {
            log_cause(code, &cause);
        }
    }

    fn stopped(&self) -> bool {
        self.inner.stop.load(Ordering::SeqCst)
    }

    /// `_preflight` without its list request: the request options and whether to ask who
    /// speaks, from the model the start listed. The start lists the models on its own thread,
    /// where a stop of the source ends it, and checks the model and the language; the session's
    /// thread only waits for the WebSocket (decision 81).
    fn preflight(&self) -> Result<(serde_json::Map<String, Value>, bool), Failure> {
        let options = &self.inner.options;
        if !speechcpp::language_supported(&options.model, &options.language) {
            let code = if options.language == "auto" {
                Code::RealtimeLanguageAutoUnsupported
            } else {
                Code::RealtimeLanguageUnsupported
            };
            return Err(Failure::Failed(code, None));
        }
        let request = speechcpp::request_options(&options.model.options, &options.vocabulary);
        Ok((request, options.diarizes && self.inner.source == Source::Speaker))
    }

    fn settings(&self, options: &serde_json::Map<String, Value>, diarization: bool) -> Value {
        let mut transcription = json!({ "model": self.inner.options.model.id, "language": self.inner.options.language });
        for (key, value) in options {
            transcription[key] = value.clone();
        }
        let mut audio = json!({
            "format": { "type": "audio/pcm", "rate": RATE },
            "transcription": transcription,
            "turn_detection": turn_detection(self.inner.options.silence_duration_ms, self.inner.options.vad_threshold_percent),
            "noise_reduction": null,
        });
        if diarization {
            audio["diarization"] = json!({});
        }
        json!({ "type": "transcription", "audio": { "input": audio } })
    }

    /// `_check_config`: the server took the session as it was asked for.
    fn check_config(&self, event: &Value, options: &serde_json::Map<String, Value>, diarization: bool) -> Result<(), Failure> {
        let audio = &event["session"]["audio"]["input"];
        let diarization_ok = if diarization {
            audio.get("diarization") == Some(&json!({}))
        } else {
            audio.get("diarization").is_none_or(Value::is_null)
        };
        if !(self.base_matches(event, options) && diarization_ok && audio["turn_detection"]["type"] == "server_vad") {
            return Err(Failure::session("configuration_rejected"));
        }
        Ok(())
    }

    fn base_matches(&self, event: &Value, options: &serde_json::Map<String, Value>) -> bool {
        let audio = &event["session"]["audio"]["input"];
        let transcription = &audio["transcription"];
        event["type"] == "session.updated"
            && event["session"]["type"] == "transcription"
            && audio["format"] == json!({ "type": "audio/pcm", "rate": RATE })
            && transcription["model"] == self.inner.options.model.id.as_str()
            && transcription["language"] == self.inner.options.language.as_str()
            && options.iter().all(|(key, value)| transcription.get(key) == Some(value))
            && audio.get("noise_reduction").is_none_or(Value::is_null)
    }

    fn decode(message: Message) -> Result<Option<Value>, Failure> {
        let text = match message {
            Message::Text(text) => text,
            Message::Close(_) => return Err(Failure::session("stream_failed")),
            _ => return Ok(None),
        };
        if text.len() > MAX_EVENT {
            return Err(Failure::session("invalid_event"));
        }
        let value: Value = serde_json::from_str(text.as_str()).map_err(|_| Failure::session("invalid_event"))?;
        if !value.is_object() || !value["type"].is_string() {
            return Err(Failure::session("invalid_event"));
        }
        if value["type"] == "error" {
            return Err(Failure::session("server_error"));
        }
        Ok(Some(value))
    }

    fn receive(socket: &mut Link) -> Result<Option<Value>, Failure> {
        match socket.read() {
            Ok(message) => Self::decode(message),
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(_) => Err(Failure::session("stream_failed")),
        }
    }

    fn connect(&self) -> Result<Link, Failure> {
        let options = &self.inner.options;
        let socket = Link::open(self.caption_worker, &options.base_url, &options.model.id, options.limits.setup, &self.inner.cancel);
        match socket {
            Some(socket) => Ok(socket),
            None if self.stopped() => Err(Failure::Stopped),
            None => Err(Failure::session("connection_failed")),
        }
    }

    /// The next event of the setup. A stop ends the wait within 20 ms.
    fn recv_setup(&self, socket: &mut Link, deadline: Instant) -> Result<Value, Failure> {
        loop {
            if self.stopped() {
                return Err(Failure::Stopped);
            }
            if Instant::now() >= deadline {
                return Err(Failure::session("connection_failed"));
            }
            match Self::receive(socket) {
                Ok(Some(event)) => return Ok(event),
                Ok(None) => {}
                Err(_) if self.stopped() => return Err(Failure::Stopped),
                Err(failure) => return Err(failure),
            }
        }
    }

    fn serve(&self) -> Result<(), Failure> {
        let (options, diarization) = self.preflight()?;
        if self.stopped() {
            return Err(Failure::Stopped);
        }
        loop {
            let boundary = self.inner.boundary.current();
            self.connection(&options, diarization, boundary)?;
            if self.stopped() {
                return Err(Failure::Stopped);
            }
            // The old capture confirmed its stop. Discard its queue before opening another.
            self.inner.updates.lock().unwrap_or_else(|e| e.into_inner()).clear();
            *self.inner.ingress.lock().unwrap_or_else(|e| e.into_inner()) = Ingress { frames: VecDeque::new(), samples: 0, reason: None };
        }
    }

    fn connection(&self, options: &serde_json::Map<String, Value>, diarization: bool, boundary: u64) -> Result<(), Failure> {
        let namespace = namespace();
        let mut events = Events::new(self.inner.source.as_str(), namespace.clone());
        let previous = {
            let mut status = self.status();
            status.boundary = boundary;
            status.namespace.replace(namespace)
        };
        if let Some(old) = previous {
            (self.inner.replaced)(&old);
        }
        let deadline = Instant::now() + self.inner.options.limits.setup;
        let mut socket = self.connect()?;
        let created = self.recv_setup(&mut socket, deadline)?;
        if created["type"] != "session.created" {
            return Err(Failure::session("session_not_created"));
        }
        let update = json!({ "type": "session.update", "session": self.settings(options, diarization) });
        socket.send(Message::text(update.to_string())).map_err(|_| Failure::session("send_failed"))?;
        let answer = self.recv_setup(&mut socket, deadline)?;
        self.check_config(&answer, options, diarization)?;
        if self.stopped() {
            socket.close();
            return Err(Failure::Stopped);
        }
        // From here the stream looks at the stop itself every 10 ms, and closes the socket
        // with a close frame: the session's cancel no longer ends its reads and writes.
        socket.streaming();
        let result = self.stream(&mut socket, &mut events, options, diarization, boundary);
        events.close();
        socket.close();
        result
    }

    fn open_capture(&self) -> Result<Box<dyn Capture>, Failure> {
        let builder = Arc::new(Mutex::new(None::<FrameBuilder>));
        let feeding = self.clone();
        let on_audio = Box::new(move |samples: &[i16], rate: u32, channels: u16, captured_ago: Option<Duration>| {
            // Decision 70 (`RealtimeSession` took the helper's stamp): audio is as old as its
            // capture says, so a delay before it got here counts against the 250 ms.
            let received = heard_at(Instant::now(), captured_ago);
            let mut builder = builder.lock().unwrap_or_else(|e| e.into_inner());
            let frames = builder.get_or_insert_with(|| FrameBuilder::new(rate, usize::from(channels))).feed(samples, received);
            for (frame, heard) in frames {
                if feeding.stopped() || !feeding.push(frame, heard) {
                    return false;
                }
            }
            true
        });
        let failing = self.clone();
        let on_error = Box::new(move |error: &CaptureError| {
            if !failing.stopped() {
                // The capture's thread only keeps the cause: the session's writes it when it ends.
                failing.fail_with(Code::RealtimeCaptureFailed, Some(capture_cause(error)));
                crate::report_failure(Area::Realtime, Code::RealtimeCaptureFailed.as_str());
            }
        });
        self.status().opening = Some(Instant::now());
        let opened = self
            .inner
            .platform
            .open(self.inner.source, &Target::Endpoint(self.inner.endpoint.clone()), CAPTURE_OPEN_TIMEOUT, on_audio, on_error)
            .map_err(|error| open_failure(&error));
        self.status().opening = None;
        opened
    }

    fn stream(
        &self,
        socket: &mut Link,
        events: &mut Events,
        options: &serde_json::Map<String, Value>,
        diarization: bool,
        boundary: u64,
    ) -> Result<(), Failure> {
        // The vocabulary also puts right what the model wrote (#446): partials and finals alike.
        let terms = Dictionary::new(&self.inner.options.vocabulary);
        let allowed = || self.start_guard.as_ref().is_none_or(|check| self.state() != "starting" || check());
        if self.stopped() || !allowed() {
            return Err(Failure::Stopped);
        }
        let mut capture = self.open_capture()?;
        let result = (|| {
            if self.stopped() || !allowed() {
                return Err(Failure::Stopped);
            }
            {
                let mut status = self.status();
                if !matches!(status.state, "starting" | "ready") {
                    return Err(Failure::Stopped);
                }
                status.state = "ready";
            }
            // After unmute discard the tail of an utterance that is still audible.
            // Wait for a quiet block before letting a fresh utterance through.
            let mut awaiting_silence = self.inner.boundary.awaiting_silence(boundary);
            let mut resampler = Resampler::new(48000, RATE);
            let mut pending_since: HashMap<String, Instant> = HashMap::new();
            let mut sent = Sent::default();
            // Where the server placed each utterance in the audio (`audio_start_ms`, then
            // `audio_end_ms`), for its final's levels (#1516). At most 16, the newest kept.
            let mut placed: VecDeque<(String, f64, Option<f64>)> = VecDeque::new();
            let mut first_result_seen = false;
            let opened = Instant::now();
            let mut last_audio: Option<Instant> = None;
            while !self.stopped() {
                if self.inner.boundary.current() != boundary {
                    return Ok(());
                }
                // Audio first: it must not wait behind the server's events.
                let frames: Vec<(Vec<i16>, Instant)> = {
                    let mut ingress = self.inner.ingress.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(reason) = ingress.reason {
                        if reason == "stopped" {
                            return Err(Failure::Stopped);
                        }
                        // `input_overflow` or `invalid_capture`: the ingress says which.
                        return Err(Failure::session(reason));
                    }
                    ingress.samples = 0;
                    ingress.frames.drain(..).collect()
                };
                if let Some((_, heard)) = frames.last() {
                    last_audio = Some(*heard);
                } else if self.inner.source == Source::Mic {
                    // A microphone that stopped delivering went away or changed; one that never
                    // delivered did not start (#1300).
                    match last_audio {
                        Some(heard) if heard.elapsed() >= STALL_TIMEOUT => return Err(Failure::capture(Code::RealtimeCaptureFailed, "audio_stalled")),
                        None if opened.elapsed() >= FIRST_AUDIO_TIMEOUT => return Err(Failure::capture(NEVER_STARTED, "no_first_audio")),
                        _ => {}
                    }
                }
                for (frame, heard) in frames {
                    if heard.elapsed() > MAX_AGE {
                        return Err(Failure::session("stale_capture"));
                    }
                    let converted = pcm::to_i16(&resampler.process(&pcm::to_f32(&frame)));
                    for block in converted.chunks(480) {
                        if self.inner.boundary.current() != boundary {
                            return Ok(());
                        }
                        if awaiting_silence && pcm::rms(block) < SILENCE_RMS {
                            self.inner.boundary.quiet.fetch_max(boundary, Ordering::SeqCst);
                            awaiting_silence = false;
                        }
                        let block = if boundary % 2 == 1 || awaiting_silence {
                            std::borrow::Cow::Owned(vec![0; block.len()])
                        } else {
                            gated(block)
                        };
                        self.heard(sent.push(&block, heard));
                        socket.audio(&pcm::bytes(&block)).map_err(|_| Failure::session("send_failed"))?;
                    }
                }
                let limits = self.inner.options.limits;
                let limit = if first_result_seen { limits.pending } else { limits.first_result };
                if pending_since.values().any(|since| since.elapsed() > limit) {
                    return Err(Failure::timeout("utterance_timeout"));
                }
                let Some(event) = Self::receive(socket)? else { continue };
                if event["type"] == "session.updated" {
                    self.check_config(&event, options, diarization)?;
                }
                if boundary % 2 == 1 {
                    continue;
                }
                let updates = events
                    .accept_with(&event, |event| place(&mut placed, event))
                    .map_err(|_| Failure::session("invalid_event"))?;
                let mut first_result = false;
                for mut update in updates {
                    update.text = terms.corrected(&update.text);
                    // The vocabulary hint read back is not what anyone said (#1508): a partial of
                    // it is not shown, and a final of it ends empty, which the delivery discards.
                    if speechcpp::echoes_vocabulary(&update.text, &self.inner.options.vocabulary) {
                        if !update.is_final {
                            continue;
                        }
                        update.text.clear();
                    }
                    if let Some(at) = placed.iter().position(|(item, _, _)| *item == update.item_id)
                        && (update.is_final || update.state == "discarded")
                    {
                        let (_, start, end) = placed.remove(at).expect("found above");
                        if update.is_final {
                            update.interval = end.and_then(|end| sent.interval(start, end));
                            update.levels = sent.between(start, end.unwrap_or(f64::MAX));
                        }
                    }
                    if update.is_final {
                        first_result |= !first_result_seen;
                        if let Some(diagnostics) = &self.inner.options.diagnostics {
                            final_waited(diagnostics, &update, pending_since.get(&update.item_id));
                        }
                    }
                    update.received = Some(Instant::now());
                    let mut mailbox = self.inner.updates.lock().unwrap_or_else(|e| e.into_inner());
                    if self.stopped() {
                        return Err(Failure::Stopped);
                    }
                    if mailbox.len() >= MAILBOX {
                        return Err(Failure::Failed(Code::RealtimeUpdatesOverflow, None));
                    }
                    mailbox.push_back(update);
                    drop(mailbox);
                    self.inner.arrived.notify_all();
                }
                let now = Instant::now();
                // Items queued behind the first result waited for the same kernels.
                pending_since = events
                    .pending_ids()
                    .into_iter()
                    .map(|item| {
                        let since = if first_result { now } else { *pending_since.get(&item).unwrap_or(&now) };
                        (item, since)
                    })
                    .collect();
                sent.retain_pending(&placed, &pending_since);
                first_result_seen |= first_result;
            }
            Err(Failure::Stopped)
        })();
        // A live Linux callback interprets a closed queue as a capture failure.
        // Stop and join it before retiring the queue on a normal reconnect.
        let released = capture.stop();
        self.close_ingress("stopped");
        if !released && !self.stopped() {
            // The state says the capture did not stop; why the session was ending stays for the log.
            self.fail_with(Code::RealtimeCaptureStopFailed, ending_cause(&result));
        }
        result
    }
}

/// Why a session was ending when its capture did not stop: the failure's cause, or its code when
/// it has none. `None` when the session was not failing.
fn ending_cause(result: &Result<(), Failure>) -> Option<DiagnosticCause> {
    match result {
        Err(Failure::Failed(code, cause)) => Some(cause.unwrap_or(DiagnosticCause::new(ORIGIN, code.as_str()))),
        Ok(()) | Err(Failure::Stopped) => None,
    }
}

/// Keeps where the server placed an utterance (#1516): `speech_started` says where its speech
/// starts in the session's audio, `speech_stopped` where it stops.
fn place(placed: &mut VecDeque<(String, f64, Option<f64>)>, event: &Value) {
    let Some(item) = event["item_id"].as_str() else { return };
    match event["type"].as_str() {
        Some("input_audio_buffer.speech_started") => {
            let Some(start) = event["audio_start_ms"].as_f64() else { return };
            placed.retain(|(placed, _, _)| placed != item);
            placed.push_back((item.to_string(), start, None));
            while placed.len() > 16 {
                placed.pop_front();
            }
        }
        Some("input_audio_buffer.speech_stopped") => {
            if let (Some(end), Some(row)) = (event["audio_end_ms"].as_f64(), placed.iter_mut().find(|(placed, _, _)| placed == item)) {
                row.2 = Some(end);
            }
        }
        _ => {}
    }
}

/// How long a final waited from the start of its utterance (`[ASR-realtime]`); unknown for an
/// item never seen pending.
fn final_waited(diagnostics: &crate::diagnostics::Diagnostics, update: &Update, since: Option<&Instant>) {
    use crate::diagnostics::{Event, Stage};
    let event = if update.text.trim().is_empty() { Event::RealtimeEmptyFinal } else { Event::RealtimeFinal };
    let pending = since.map(|since| since.elapsed().as_secs_f64() * 1000.0);
    let stages: Vec<(Stage, f64)> = pending.map(|ms| (Stage::RealtimePending, ms)).into_iter().collect();
    let shown = pending.map_or_else(|| "unknown".to_string(), |ms| format!("{ms:.1}ms"));
    diagnostics.record(
        update.source,
        event,
        &stages,
        Some(format!("[ASR-realtime][{}] state={} pending={shown}", update.source, update.state)),
        false,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // #1300: an open Windows held for its microphone question, and a microphone it refused, are
    // told by the capture's own codes, which the screen words as such; anything else stays a
    // capture that stopped.
    // #1300 (decided on 2026-11-28): a microphone whose open has run 3 s is reported as waiting,
    // which the screens tell as Windows' permission question perhaps waiting on the desktop. A
    // speaker's loopback, or an open that returned, is not.
    #[test]
    fn a_microphone_whose_open_runs_long_is_reported_as_waiting() {
        assert!(!capture_waiting(Source::Mic, None));
        assert!(!capture_waiting(Source::Mic, Some(Duration::from_millis(2999))));
        assert!(capture_waiting(Source::Mic, Some(Duration::from_secs(3))));
        assert!(!capture_waiting(Source::Speaker, Some(Duration::from_secs(60))));
    }

    #[test]
    fn a_failed_open_is_told_by_the_captures_own_code() {
        use crate::capture::Code as Capture;
        use astarot_audio_routing::{Code as Route, Error as RouteError};
        // Whichever table raised them: this crate's capture, or the audio route's (WASAPI).
        for raised in [CaptureError::Own(Capture::AsrCaptureStartTimeout), CaptureError::Route(Route::AsrCaptureStartTimeout.into())] {
            assert_eq!(open_failure(&raised), Failure::Failed(Code::AsrCaptureStartTimeout, None));
        }
        for raised in [CaptureError::Own(Capture::AsrCaptureStreamCreateFailed), CaptureError::Route(Route::AsrCaptureStreamCreateFailed.into())] {
            assert_eq!(open_failure(&raised), Failure::Failed(Code::AsrCaptureStreamCreateFailed, None));
        }
        // A WASAPI HRESULT cause on stream creation or endpoint lookup is preserved for error.log.
        let access_denied = DiagnosticCause::new("audio_routing.wasapi_capture", "initialize_failed").with(astarot_error_codes::Detail::OsError(-2147024891));
        let caused_create = CaptureError::Route(RouteError::caused(Route::AsrCaptureStreamCreateFailed, access_denied));
        assert_eq!(open_failure(&caused_create), Failure::Failed(Code::AsrCaptureStreamCreateFailed, Some(access_denied)));
        let endpoint_not_found = DiagnosticCause::new("audio_routing.wasapi_capture", "get_device_failed").with(astarot_error_codes::Detail::OsError(-2147023728));
        let caused_missing = CaptureError::Route(RouteError::caused(Route::AsrCaptureEndpointMissing, endpoint_not_found));
        assert_eq!(
            open_failure(&caused_missing),
            Failure::Failed(
                Code::RealtimeCaptureFailed,
                Some(DiagnosticCause::new(CAPTURE_ORIGIN, "asr_capture_endpoint_missing").with(astarot_error_codes::Detail::OsError(-2147023728)))
            )
        );
        // Anything else is a capture that stopped, with the capture's own code as its cause (#1350):
        // a name of the capture's or the audio route's table, never what the capture said.
        for (raised, reason) in [
            (CaptureError::Own(Capture::AsrCaptureEndpointMissing), "asr_capture_endpoint_missing"),
            (CaptureError::Own(Capture::AsrCaptureEndpointInvalid), "asr_capture_endpoint_invalid"),
            (CaptureError::Route(Route::AsrCaptureFailed.into()), "asr_capture_failed"),
            (CaptureError::told(r"C:\Users\taro\mic"), "asr_capture_failed"),
            (CaptureError::Route(RouteError::reported_speech("tts_failed")), "unlisted_code"),
        ] {
            let cause = DiagnosticCause::new(CAPTURE_ORIGIN, reason);
            assert_eq!(open_failure(&raised), Failure::Failed(Code::RealtimeCaptureFailed, Some(cause)), "{raised}");
        }
    }

    // #1350: when the capture does not stop, the state says so, and the log keeps why the session
    // was ending: the failure's cause, or its code when it has none.
    #[test]
    fn a_capture_that_does_not_stop_keeps_why_the_session_was_ending() {
        let server_error = DiagnosticCause::new(ORIGIN, "server_error");
        assert_eq!(
            ending_cause(&Err(Failure::Failed(Code::RealtimeSessionFailed, Some(server_error)))),
            Some(server_error)
        );
        assert_eq!(
            ending_cause(&Err(Failure::Failed(Code::RealtimeUpdatesOverflow, None))),
            Some(DiagnosticCause::new(ORIGIN, "realtime_updates_overflow"))
        );
        assert_eq!(ending_cause(&Err(Failure::Stopped)), None);
        assert_eq!(ending_cause(&Ok(())), None);
    }

    // #1350: a transport failure is told as `realtime_session_failed` or `realtime_asr_timeout`,
    // and how it failed is kept as the cause the diagnostic log gets, not dropped at the code.
    #[test]
    fn a_transport_failure_keeps_how_it_failed_as_its_cause() {
        let failed = |code, reason| Failure::Failed(code, Some(DiagnosticCause::new(ORIGIN, reason)));
        let decoded = |message| Session::decode(message).unwrap_err();
        assert_eq!(
            decoded(Message::text(r#"{"type":"error","error":{"message":"said: hello"}}"#)),
            failed(Code::RealtimeSessionFailed, "server_error")
        );
        assert_eq!(decoded(Message::text("not json")), failed(Code::RealtimeSessionFailed, "invalid_event"));
        assert_eq!(decoded(Message::text(r#"{"type":1}"#)), failed(Code::RealtimeSessionFailed, "invalid_event"));
        assert_eq!(decoded(Message::Close(None)), failed(Code::RealtimeSessionFailed, "stream_failed"));
        assert_eq!(Failure::timeout("utterance_timeout"), failed(Code::RealtimeAsrTimeout, "utterance_timeout"));
        assert_eq!(
            Session::decode(Message::text(r#"{"type":"session.created"}"#)).unwrap(),
            Some(json!({ "type": "session.created" }))
        );
    }

    // #1508: a quiet room goes to the server as silence; speech, and any block as loud as the
    // floor, goes as it was heard.
    #[test]
    fn audio_quieter_than_the_floor_is_sent_as_silence() {
        let hum: Vec<i16> = (0..480).map(|i| if i % 2 == 0 { 49 } else { -49 }).collect();
        assert_eq!(gated(&hum).as_ref(), vec![0i16; 480].as_slice());
        let floor: Vec<i16> = (0..480).map(|i| if i % 2 == 0 { 50 } else { -50 }).collect();
        assert_eq!(gated(&floor).as_ref(), floor.as_slice());
        let speech: Vec<i16> = (0..480).map(|i| if i % 2 == 0 { 3000 } else { -3000 }).collect();
        assert_eq!(gated(&speech).as_ref(), speech.as_slice());
        assert!(gated(&[]).is_empty());
    }

    // #1516: an utterance's sound lasts from its first block as loud as the threshold to its last.
    #[test]
    fn the_sound_of_an_utterance_lasts_from_its_first_loud_block_to_its_last() {
        assert_eq!(sound_ms(&[], 300), 0);
        assert_eq!(sound_ms(&[0, 120, 299, 0], 300), 0);
        assert_eq!(sound_ms(&[0, 300, 0], 300), 20);
        assert_eq!(sound_ms(&[0, 900, 40, 0, 0, 800, 0], 300), 100, "a pause between counts");
        assert_eq!(sound_ms(&[900; 15], 300), 300);
        assert_eq!(sound_ms(&[900; 15], 0), 300, "a threshold of 0 takes every block");
    }

    #[test]
    fn server_times_start_with_the_first_audio_even_when_capture_is_delayed() {
        let mut sent = Sent::default();
        assert_eq!(sent.interval(10.0, 20.0), None);
        let first = Instant::now() - Duration::from_millis(200);
        sent.push(&[1; 480], first);
        sent.push(&[1; 480], first + Duration::from_millis(20));
        assert_eq!(sent.interval(10.0, 40.0), Some((first + Duration::from_millis(10), first + Duration::from_millis(40))));
    }

    #[test]
    fn replaying_a_start_after_the_end_preserves_the_final_interval() {
        use serde_json::json;
        let mut events = Events::new("mic", "ns".into());
        let mut placed = VecDeque::new();
        let start = json!({"event_id":"1", "item_id":"a", "type":"input_audio_buffer.speech_started", "audio_start_ms":120});
        let stop = json!({"event_id":"2", "item_id":"a", "type":"input_audio_buffer.speech_stopped", "audio_end_ms":900});
        let done = json!({"event_id":"3", "item_id":"a", "type":"conversation.item.input_audio_transcription.completed",
                          "transcript":"hello", "stop":"complete"});
        let mut accept = |e: &Value| events.accept_with(e, |event| place(&mut placed, event)).unwrap();
        for event in [&start, &stop, &start] {
            assert!(accept(event).is_empty());
        }
        let updates = accept(&done);
        assert_eq!(updates.len(), 1);
        assert!(updates[0].is_final);
        assert_eq!(placed.pop_front(), Some((updates[0].item_id.clone(), 120.0, Some(900.0))));
    }

    #[test]
    fn a_pending_first_result_keeps_both_boundaries_across_a_gap() {
        let mut sent = Sent::default();
        let t = Instant::now();
        let at = |n: u64| t + Duration::from_millis(n * 20 + if n >= 10 { 500 } else { 0 });
        for n in 0..6000 {
            sent.push(&[1; 480], at(n));
        }
        assert_eq!(sent.interval(0.0, 500.0), Some((t, at(25))));
        let placed = VecDeque::from([("a".to_string(), 0.0, Some(500.0))]);
        sent.retain_pending(&placed, &HashMap::from([("a".to_string(), t)]));
        for n in 6000..6750 {
            sent.push(&[1; 480], at(n));
        }
        assert_eq!(sent.interval(0.0, 500.0), Some((t, at(25))));
        sent.retain_pending(&placed, &HashMap::new());
        sent.push(&[1; 480], at(6750));
        assert_eq!(sent.interval(0.0, 500.0), None);
    }

    #[test]
    fn server_positions_follow_each_capture_gap() {
        let mut sent = Sent::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        for ms in [0, 520, 1540] {
            sent.push(&[1; 480], at(ms));
        }
        assert_eq!(sent.interval(0.0, 20.0), Some((t, at(20))));
        assert_eq!(sent.interval(20.0, 40.0), Some((at(520), at(540))));
        assert_eq!(sent.interval(45.0, 60.0), Some((at(1545), at(1560))));
        assert_eq!(sent.interval(15.0, 50.0), Some((at(15), at(1550))));
    }

    // #1516: the blocks sent are found again where the server placed an utterance, by the time
    // they start at in the session's audio; a minute of them is kept.
    #[test]
    fn the_levels_of_an_utterance_are_the_blocks_sent_where_the_server_placed_it() {
        let mut sent = Sent::default();
        let heard = Instant::now();
        for level in [0i16, 100, 200, 300, 400] {
            let block = vec![level; 480];
            assert_eq!(sent.push(&block, heard), level.unsigned_abs());
        }
        assert_eq!(sent.between(20.0, 60.0), vec![100, 200]);
        assert_eq!(sent.between(0.0, f64::MAX), vec![0, 100, 200, 300, 400]);
        assert_eq!(sent.between(-5.0, 10.0), vec![0]);
        assert!(sent.between(100.0, 200.0).is_empty());
        for _ in 0..3000 {
            sent.push(&[0; 480], heard);
        }
        assert!(sent.between(0.0, 100.0).is_empty(), "older than a minute");
        assert_eq!(sent.blocks.len(), 3000);
    }

    #[test]
    fn the_server_places_an_utterance_with_its_start_and_then_its_end() {
        let mut placed = VecDeque::new();
        place(&mut placed, &json!({ "type": "input_audio_buffer.speech_started", "item_id": "a", "audio_start_ms": 120 }));
        place(&mut placed, &json!({ "type": "input_audio_buffer.speech_started", "item_id": "b" }));
        place(&mut placed, &json!({ "type": "input_audio_buffer.speech_stopped", "item_id": "a", "audio_end_ms": 900.5 }));
        place(&mut placed, &json!({ "type": "input_audio_buffer.speech_stopped", "item_id": "c", "audio_end_ms": 10 }));
        assert_eq!(placed, VecDeque::from([("a".to_string(), 120.0, Some(900.5))]), "an utterance without a start is not placed");
        for i in 0..20 {
            place(&mut placed, &json!({ "type": "input_audio_buffer.speech_started", "item_id": format!("i{i}"), "audio_start_ms": i }));
        }
        assert_eq!(placed.len(), 16);
        assert_eq!(placed.front().map(|row| row.0.as_str()), Some("i4"), "the newest are kept");
    }

    // #1516: the screens read how loud the microphone is while its session runs, and nothing else.
    #[test]
    fn a_running_session_reports_its_loudest_recent_block() {
        let session = session();
        assert_eq!(session.health()["level"], Value::Null, "not while it starts");
        session.status().state = "ready";
        assert_eq!(session.health()["level"], 0);
        session.heard(40);
        session.heard(700);
        session.heard(90);
        assert_eq!(session.health()["level"], 700);
        session.inner.recent.lock().unwrap().iter_mut().for_each(|(sent, _)| *sent -= Duration::from_secs(1));
        assert_eq!(session.health()["level"], 0, "older than half a second");
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    // The ingress between the capture and the connection, after
    // [`src-python/test/test_realtime_ingress_wait.py`].
    //
    // [`src-python/test/test_realtime_ingress_wait.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/test/test_realtime_ingress_wait.py

    struct NoDevice;

    impl CapturePlatform for NoDevice {
        fn open(&self, _: Source, _: &Target, _: Duration, _: crate::capture::OnAudio, _: crate::capture::OnError) -> Result<Box<dyn Capture>, CaptureError> {
            Err(crate::capture::Code::AsrCaptureEndpointMissing.into())
        }
        fn endpoints(&self, _: Source) -> Result<Vec<(Endpoint, String)>, CaptureError> {
            Ok(Vec::new())
        }
        fn default_endpoint(&self, _: Source) -> Result<Endpoint, CaptureError> {
            Err(crate::capture::Code::RealtimeDefaultEndpointMissing.into())
        }
    }

    fn session() -> Session {
        session_at("http://127.0.0.1:9", Limits::default())
    }

    fn refused_for(session: &Session) -> Option<&'static str> {
        session.inner.ingress.lock().unwrap().reason
    }

    #[test]
    fn an_unmute_before_the_first_connection_waits_for_silence_only_once() {
        let mute = MuteBoundary::default();
        assert!(!mute.awaiting_silence(mute.current()));
        mute.advance();
        mute.advance();
        let first = mute.current();
        assert!(mute.awaiting_silence(first));
        mute.quiet.fetch_max(first, Ordering::SeqCst);
        assert!(!mute.awaiting_silence(mute.current()));
        mute.advance();
        mute.advance();
        mute.quiet.fetch_max(first, Ordering::SeqCst);
        assert!(mute.awaiting_silence(mute.current()));
    }

    #[test]
    fn the_ingress_holds_at_most_200_ms_or_20_frames() {
        let ten_ms_frames = session();
        for _ in 0..10 {
            assert!(ten_ms_frames.push(vec![0; 960], Instant::now()));
        }
        assert!(!ten_ms_frames.push(vec![0; 960], Instant::now()), "an 11th frame of 20 ms is past 200 ms");
        assert_eq!(refused_for(&ten_ms_frames), Some("input_overflow"));
        assert!(ten_ms_frames.inner.ingress.lock().unwrap().frames.is_empty(), "an overflow drops what waited");
        assert!(!ten_ms_frames.push(vec![0; 10], Instant::now()), "and refuses everything after");

        let small = session();
        for _ in 0..20 {
            assert!(small.push(vec![0; 10], Instant::now()));
        }
        assert!(!small.push(vec![0; 10], Instant::now()));
        assert_eq!(refused_for(&small), Some("input_overflow"));
    }

    #[test]
    fn audio_is_as_old_as_its_capture_says() {
        // Decision 70: the helper's stamp, not the delivery, says when audio was heard; audio the
        // pipe held back is refused as Python's ingress refused it.
        let now = Instant::now();
        assert_eq!(heard_at(now, None), now);
        assert_eq!(heard_at(now, Some(Duration::from_millis(40))), now - Duration::from_millis(40));
        let held_back = heard_at(now, Some(Duration::from_millis(300)));
        assert!(held_back.elapsed() > MAX_AGE);
    }

    #[test]
    fn the_ingress_refuses_audio_heard_more_than_250_ms_ago() {
        let stale = session();
        let heard = Instant::now().checked_sub(Duration::from_millis(300)).expect("the clock runs");
        assert!(!stale.push(vec![0; 960], heard));
        assert_eq!(refused_for(&stale), Some("invalid_capture"));
    }

    #[test]
    fn a_stopped_session_takes_no_audio_and_cannot_start_again() {
        let stopped = session();
        assert!(stopped.push(vec![0; 960], Instant::now()));
        stopped.request_stop();
        assert!(!stopped.push(vec![0; 960], Instant::now()));
        assert_eq!(refused_for(&stopped), Some("stopped"));
        assert!(stopped.inner.ingress.lock().unwrap().frames.is_empty(), "the stop dropped what waited");
        assert_eq!(stopped.start(), Err(Code::RealtimeSessionSingleUse));
        assert_eq!(stopped.state(), "closed");
    }

    /// Where a stand-in speech.cpp stops answering.
    #[derive(Clone, Copy, PartialEq)]
    enum Silent {
        /// The Realtime WebSocket's handshake.
        Handshake,
        /// The setup, after the handshake (`session.created` never comes).
        Setup,
    }

    /// A speech.cpp stand-in on a loopback port that holds each connection open without a word
    /// from where it falls `silent`. Gives its base URL, how many connections it holds and how
    /// many asked for the model list.
    fn unanswering(silent: Silent) -> (String, Arc<AtomicU64>, Arc<AtomicU64>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let (held, listed) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (holding, listing) = (held.clone(), listed.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (holding, listing) = (holding.clone(), listing.clone());
                std::thread::spawn(move || {
                    let mut head = [0u8; 64];
                    let size = stream.peek(&mut head).unwrap_or(0);
                    if head[..size].starts_with(b"GET /v1/models") {
                        listing.fetch_add(1, Ordering::SeqCst);
                    }
                    holding.fetch_add(1, Ordering::SeqCst);
                    let _kept = match silent {
                        Silent::Handshake => Some(stream),
                        Silent::Setup => tungstenite::accept(stream).ok().map(WebSocket::into_inner),
                    };
                    std::thread::sleep(Duration::from_secs(30));
                });
            }
        });
        (base, held, listed)
    }

    fn session_at(base_url: &str, limits: Limits) -> Session {
        session_in(base_url, limits, "ja")
    }

    /// A session for `language`, with a model that takes Japanese and detects no language.
    fn session_in(base_url: &str, limits: Limits, language: &str) -> Session {
        let model = speechcpp::Model {
            id: "m".into(),
            languages: vec!["ja".into()],
            accepts_language: true,
            detects_language: false,
            options: vec!["language".into()],
        };
        let options = Options {
            base_url: base_url.into(),
            model,
            language: language.into(),
            vocabulary: Vec::new(),
            silence_duration_ms: None,
            vad_threshold_percent: None,
            diarizes: false,
            limits,
            diagnostics: None,
        };
        let endpoint = Endpoint { cookie: 1, serial: 1, name: "mic".into(), media_class: "Audio/Source".into() };
        Session::new(Source::Mic, options, endpoint, Arc::new(NoDevice))
    }

    #[test]
    fn a_stop_ends_a_session_whose_server_does_not_answer_within_100_ms() {
        // Decision 81: the session's thread waited for the WebSocket's setup without looking at
        // the stop, and a start right after a stop then found the previous session busy
        // (`realtime_previous_owner_busy`). A setup of 5 s shows a wait that a stop does not end.
        let limits = Limits { setup: Duration::from_secs(5), ..Limits::default() };
        for silent in [Silent::Handshake, Silent::Setup] {
            let (base, held, listed) = unanswering(silent);
            let session = session_at(&base, limits);
            session.start().unwrap();
            let started = Instant::now();
            while held.load(Ordering::SeqCst) == 0 {
                assert!(started.elapsed() < Duration::from_secs(5), "the server never got the connection");
                std::thread::sleep(Duration::from_millis(5));
            }
            // In the wait, not just before it.
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(session.state(), "starting");
            assert!(session.close(Duration::from_millis(100)), "a stop did not end the wait for the server");
            assert_eq!((session.state(), session.error()), ("closed", None), "a stop is not a failure");
            // The start listed the models; the session only connects.
            assert_eq!(listed.load(Ordering::SeqCst), 0, "the session asked for the model list again");
        }
    }

    /// Waits until `session` has failed, and gives its code.
    fn failed(session: &Session) -> Option<Code> {
        let started = Instant::now();
        while session.state() != "failed" {
            assert!(started.elapsed() < Duration::from_secs(5), "the session did not fail: {}", session.state());
            std::thread::sleep(Duration::from_millis(5));
        }
        session.error()
    }

    #[test]
    fn a_language_the_model_does_not_take_ends_the_session_before_it_connects() {
        // The start checked the language against the model it listed; the session checks it again
        // against the model it was given, and says which of the two refusals it is. Nothing listens
        // on the address: the session never gets as far as connecting.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        drop(listener);
        for (language, code) in [("en", Code::RealtimeLanguageUnsupported), ("auto", Code::RealtimeLanguageAutoUnsupported)] {
            let session = session_in(&base, Limits::default(), language);
            session.start().unwrap();
            assert_eq!(failed(&session), Some(code), "{language}");
            assert_eq!(session.health()["error_code"], code.as_str());
            assert!(session.close(Duration::from_secs(1)));
        }
    }

    /// The diagnostic lines of the process-wide sink the session writes its causes through.
    #[derive(Default)]
    struct Lines(Mutex<Vec<String>>);

    impl astarot_error_codes::CauseSink for Lines {
        fn diagnostic(&self, code: &str, cause: &DiagnosticCause) {
            self.0.lock().unwrap().push(format!("{code}: {cause}"));
        }
    }

    #[test]
    fn a_session_the_server_refuses_fails_and_logs_why() {
        // #1350: the state and the reports get `realtime_session_failed`; the diagnostic log gets
        // why, as fixed names. The server's own words never reach it.
        let lines = Arc::new(Lines::default());
        astarot_error_codes::set_cause_sink(lines.clone());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let Some(stream) = listener.incoming().flatten().next() else { return };
            let mut socket = tungstenite::accept(stream).unwrap();
            let refused = json!({ "type": "error", "error": { "message": "model m said: hello" } });
            let _ = socket.send(Message::text(refused.to_string()));
            std::thread::sleep(Duration::from_secs(5));
        });
        let session = session_at(&base, Limits::default());
        session.start().unwrap();
        assert_eq!(failed(&session), Some(Code::RealtimeSessionFailed));
        assert_eq!(session.health()["error_code"], "realtime_session_failed");
        // The cause is written once the session has said it ended, so it may come a little later.
        assert!(session.close(Duration::from_secs(1)));
        let expected = "realtime_session_failed: transcription.realtime: server_error".to_string();
        let started = Instant::now();
        while !lines.0.lock().unwrap().contains(&expected) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let logged = lines.0.lock().unwrap().clone();
        assert!(logged.contains(&expected), "{logged:?}");
        assert!(!logged.iter().any(|line| line.contains("hello")), "{logged:?}");
    }

    #[test]
    fn the_padding_is_at_most_half_the_silence_so_the_utterance_comes_when_it_has_lasted() {
        let sent = |silence| {
            let value = turn_detection(silence, None);
            (value["silence_duration_ms"].as_u64().unwrap(), value["prefix_padding_ms"].as_u64().unwrap())
        };
        assert_eq!(turn_detection(None, None)["type"], "server_vad");
        // No threshold unless one is chosen (#392): the server's own applies.
        assert!(turn_detection(None, None).get("threshold").is_none());
        assert_eq!(turn_detection(Some(500), Some(30))["threshold"], 0.3);
        assert_eq!(sent(None), (400, 200));
        assert_eq!(sent(Some(500)), (500, 250));
        assert_eq!(sent(Some(300)), (300, 150));
        assert_eq!(sent(Some(100)), (100, 50));
        // Never more than speech.cpp's own 300 ms.
        assert_eq!(sent(Some(1000)), (1000, 300));
    }
}
