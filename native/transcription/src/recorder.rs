//! The recorder of one source (`_AudioDeviceSession` of [`model.py`] with
//! `BaseEnergyAndAudioRecorder` and `AudioTranscriber`): one capture of the device feeds the
//! volume meter, the energy listener and, when recognition is on, the phrase builder and the
//! engine.
//!
//! Threads: the capture's own, which only queues; the listener, which cuts phrases and reports
//! the volume; the transcriber, which builds utterances and asks the engine. A slow engine
//! never stalls the capture: phrases wait in a queue of 20, and the oldest is dropped when it
//! is full (`putDroppingOldestOnFull`).
//!
//! Phrases are cut by the energy listener, or by a VAD engine when the settings carry one
//! ([`crate::vad`]); the transcriber then joins them the way that path needs.
//!
//! What is heard belongs to the owner's delivery epoch it was heard in ([`Hold::epoch`]). When
//! the epoch moves, as when VRChat holds the microphone back, what was heard before is dropped
//! wherever it waits: a request admitted after that (`Asking::begin`) does not ask about it, and
//! a request admitted before may still send it, but its transcript carries the older epoch,
//! which the owner no longer delivers (#1999, RR-02).
//!
//! [`model.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/model.py

use astarot_error_codes::{DiagnosticCause, UiErrorCode};
use crate::Transcript;
use crate::capture::{Capture, CaptureError, CapturePlatform, Source, Target};
use crate::diagnostics::{Diagnostics, Event as Diagnosed, Stage};
use crate::energy::EnergyListener;
use crate::pcm;
use crate::phrases::{Clip, Merge, Note, Phrases};
use crate::providers::{ApiError, AsrFailed};
use crate::vad::{Noted, Segmenter, Vad};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use astarot_audio_routing::identity::Device;

/// `_AUDIO_QUEUE_MAXSIZE`.
const AUDIO_QUEUE: usize = 20;
/// How long the recorder waits for a device to open (`_MIC_OPEN_TIMEOUT_SEC`).
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a stop waits for an engine request in flight (`TRANSCRIPT_STOP_JOIN_TIMEOUT`).
pub const STOP_WAIT: Duration = Duration::from_secs(15);
/// How far back the level a recorder reports reaches (#1622): the screens read it every 500 ms
/// while Mic input runs, as they read realtime captions' (`realtime::session`).
const LEVEL_WINDOW: Duration = Duration::from_millis(500);

/// The settings a recorder starts with (`_create_recorder`, `_create_transcriber`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub threshold: f64,
    pub automatic_threshold: bool,
    /// `*_RECORD_TIMEOUT`, at most the phrase timeout.
    pub record_timeout: f64,
    pub phrase_timeout: f64,
    pub max_phrases: usize,
    /// The VAD that cuts phrases in place of the energy listener (`*_ENABLE_VAD` with an engine
    /// at hand); `None` cuts by energy.
    pub vad: Option<Vad>,
    /// Where the queue, the VAD and the phrase builder are counted (`utterance_diagnostics`);
    /// `None` counts nothing.
    pub diagnostics: Option<Diagnostics>,
}

/// A failure of the pipeline, by its error code and stage (`AudioPipelineFailure`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub code: UiErrorCode,
    pub stage: &'static str,
    /// Why the engine failed, for an `ASR_ERROR` from an engine's answer (`TRANSCRIPTION_API_*`:
    /// a refused key, a rate limit, a timeout, a server error). The code stays `ASR_ERROR`.
    pub cause: Option<UiErrorCode>,
}

impl Failure {
    pub const OPEN: Failure = Failure { code: UiErrorCode::AudioOpenError, stage: "recording", cause: None };
    pub const READ: Failure = Failure { code: UiErrorCode::AudioReadError, stage: "recording", cause: None };
    pub const ASR: Failure = Failure { code: UiErrorCode::AsrError, stage: "asr", cause: None };

    /// The engine failed for every candidate, for this reason.
    pub fn asr(error: ApiError) -> Failure {
        Failure { cause: Some(error.code()), ..Failure::ASR }
    }
}

/// What the owner holds a recorder to. The owner moves both; the recorder only reads them.
#[derive(Clone, Debug, Default)]
pub struct Hold {
    /// While set (mic mute sync), nothing is heard; when it clears, what was heard before is
    /// forgotten.
    pub paused: Arc<AtomicBool>,
    /// The owner's delivery epoch of the source (#1999, RR-02). What is heard belongs to the epoch
    /// it was heard in: once the epoch moves, a request admitted after that does not ask about it,
    /// and the transcript of a request admitted before carries the older epoch. An owner that
    /// pauses and revokes at once sets `paused` first, and revokes again before it clears
    /// `paused`. The epoch is read before `paused` when the capture hands the audio over, and
    /// again by the listener, so audio marked with the epoch of the pause is marked paused too, or
    /// carries an epoch that is no longer current when the owner let go after the epoch was read.
    /// The marks say when the capture handed the audio over, not when the microphone captured it.
    pub epoch: Arc<AtomicU64>,
}

/// What the recorder tells its owner. Called on the recorder's threads.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The rms of a buffer, for the volume meter.
    Energy(u32),
    /// A transcript, with the delivery epoch ([`Hold::epoch`]) its audio was heard and asked
    /// about in; 0 for a recorder started without a hold. The owner delivers it only while that
    /// epoch holds.
    Transcript(Transcript, u64, (Instant, Instant)),
    /// The pipeline stopped; reported once.
    Failed(Failure),
}

/// Recognises an utterance of mono samples at a rate.
pub type Recognize = Box<dyn FnMut(&[i16], u32) -> Result<Option<Transcript>, AsrFailed> + Send>;

struct Shared {
    source: Source,
    diagnostics: Option<Diagnostics>,
    stop: AtomicBool,
    /// Shared with the owner, which sets it.
    hold: Hold,
    failed: AtomicBool,
    clips: Mutex<ClipQueue>,
    ready: Condvar,
    /// An engine request is in flight ([`Asking`]); `answered` tells when it ends.
    asking: Mutex<bool>,
    answered: Condvar,
    on_event: Arc<dyn Fn(Event) + Send + Sync>,
    /// The rms of each piece of audio heard in the last [`LEVEL_WINDOW`], with when it came
    /// (#1622).
    recent: Mutex<VecDeque<(Instant, u32)>>,
}

#[derive(Default)]
struct ClipQueue {
    clips: VecDeque<Clip>,
    format: Option<(u32, usize)>,
    /// A resume or a revocation asks the transcriber to forget what it was building.
    reset: bool,
    /// The delivery epoch the queued clips were heard in. Only the listener moves it, when it
    /// finds the epoch moved and empties the queue.
    epoch: u64,
}

impl Shared {
    fn new(source: Source, diagnostics: Option<Diagnostics>, hold: Hold, on_event: Arc<dyn Fn(Event) + Send + Sync>) -> Shared {
        let heard_in = hold.epoch.load(Ordering::SeqCst);
        Shared {
            source,
            diagnostics,
            stop: AtomicBool::new(false),
            hold,
            failed: AtomicBool::new(false),
            clips: Mutex::new(ClipQueue { epoch: heard_in, ..ClipQueue::default() }),
            ready: Condvar::new(),
            asking: Mutex::new(false),
            answered: Condvar::new(),
            on_event,
            recent: Mutex::new(VecDeque::new()),
        }
    }

    fn fail(&self, failure: Failure) -> bool {
        if self.stop.load(Ordering::SeqCst) || self.failed.swap(true, Ordering::SeqCst) {
            return false;
        }
        self.stop.store(true, Ordering::SeqCst);
        self.ready.notify_all();
        (self.on_event)(Event::Failed(failure));
        true
    }

    fn running(&self) -> bool {
        !self.stop.load(Ordering::SeqCst)
    }

    /// The owner's delivery epoch now ([`Hold::epoch`]).
    fn epoch(&self) -> u64 {
        self.hold.epoch.load(Ordering::SeqCst)
    }

    /// Marks audio as it comes with the epoch, then the pause: in the order the listener reads
    /// them, so audio marked with a new epoch is marked paused too when the owner paused first.
    fn chunk(&self, samples: &[i16], rate: u32, channels: u16) -> Chunk {
        let heard_in = self.epoch();
        let paused = self.hold.paused.load(Ordering::SeqCst);
        Chunk { captured: Instant::now(), samples: samples.to_vec(), rate, channels, heard_in, paused }
    }

    fn heard(&self, level: u32) {
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        recent.push_back((now, level));
        while recent.front().is_some_and(|(heard, _)| now.duration_since(*heard) > LEVEL_WINDOW) {
            recent.pop_front();
        }
    }

    fn level(&self) -> u32 {
        let recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        recent.iter().filter(|(heard, _)| heard.elapsed() <= LEVEL_WINDOW).map(|(_, level)| *level).max().unwrap_or(0)
    }
}

/// Where the recorder's capture causes come from in the diagnostic log (`error.log`) when an
/// underlying capture error does not carry its own origin (#1350).
const CAPTURE_ORIGIN: &str = "transcription.recorder.capture";

/// Diagnostic cause for a capture open failure: keeps the underlying OS cause (such as a WASAPI
/// `HRESULT`) when present, otherwise records the capture's fixed error code name.
fn open_failure_cause(error: &CaptureError) -> DiagnosticCause {
    match error.cause() {
        Some(&cause) => cause,
        None => DiagnosticCause::new(CAPTURE_ORIGIN, error.name()),
    }
}

/// Returned by [`Recorder::start`] when no candidate device could be opened or a worker thread
/// could not start. Carries the deduplicated diagnostic causes so the caller can release locks and
/// notify the UI before writing them to the diagnostic log (`error.log`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFailure {
    pub failure: Failure,
    causes: Vec<DiagnosticCause>,
}

impl StartFailure {
    fn from_open_errors(errors: &[CaptureError]) -> Self {
        let causes = if errors.is_empty() {
            vec![DiagnosticCause::new(CAPTURE_ORIGIN, "no_candidates")]
        } else {
            let mut unique = Vec::new();
            for error in errors {
                let cause = open_failure_cause(error);
                if !unique.contains(&cause) {
                    unique.push(cause);
                }
            }
            unique
        };
        Self { failure: Failure::OPEN, causes }
    }

    fn spawn_failed() -> Self {
        Self {
            failure: Failure::OPEN,
            causes: vec![DiagnosticCause::new(CAPTURE_ORIGIN, "thread_spawn_failed")],
        }
    }

    /// Deduplicated diagnostic causes captured during open attempts.
    pub fn causes(&self) -> &[DiagnosticCause] {
        &self.causes
    }

    /// Writes the captured diagnostic causes to the process-wide diagnostic sink (`error.log`).
    /// Call after releasing recorder locks and notifying the UI of the failure.
    pub fn report_causes(&self) {
        for cause in &self.causes {
            astarot_error_codes::report_cause(self.failure.code.as_str(), cause);
        }
    }
}

/// A running recorder.
pub struct Recorder {
    shared: Arc<Shared>,
    capture: Option<Box<dyn Capture>>,
    /// The device it opened.
    pub device: Device,
}

/// A piece of audio as the capture handed it over, with the delivery epoch it came in and
/// whether the hold paused it then (RR-02). It can wait in the channel while the listener is
/// busy, so a mute that came and went meanwhile still holds it back.
struct Chunk {
    captured: Instant,
    samples: Vec<i16>,
    rate: u32,
    channels: u16,
    heard_in: u64,
    paused: bool,
}

impl Recorder {
    /// Opens the first of `candidates` that opens (the chosen device, then the default, then
    /// the others, as `_start` tried them) and starts. `recognize` is `None` for the volume
    /// meter alone. While the `hold` is paused (mic mute sync) nothing is heard; when it clears,
    /// what was heard before is forgotten (`pauseMicTranscript`, `resumeMicTranscript`). When its
    /// epoch moves, what was heard before is forgotten as well ([`Hold::epoch`]). Without a hold,
    /// nothing is held back.
    /// `Err(StartFailure)` with `failure == Failure::OPEN` when none opened; call
    /// [`StartFailure::report_causes`] after notifying the UI and releasing locks.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        platform: &dyn CapturePlatform,
        source: Source,
        candidates: &[Device],
        settings: Settings,
        recognize: Option<Recognize>,
        energy: bool,
        hold: Option<Hold>,
        on_event: Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Result<Recorder, StartFailure> {
        let shared = Arc::new(Shared::new(source, settings.diagnostics.clone(), hold.unwrap_or_default(), on_event));
        let mut opened = None;
        let mut open_errors = Vec::new();
        for candidate in candidates {
            let (sender, receiver): (SyncSender<Chunk>, Receiver<Chunk>) = sync_channel(256);
            let feeding = Arc::clone(&shared);
            let on_audio = Box::new(move |samples: &[i16], rate: u32, channels: u16, captured_ago: Option<Duration>| {
                if !feeding.running() {
                    return false;
                }
                let mut chunk = feeding.chunk(samples, rate, channels);
                if let Some(at) = captured_ago.and_then(|age| chunk.captured.checked_sub(age)) {
                    chunk.captured = at;
                }
                match sender.try_send(chunk) {
                    Ok(()) | Err(TrySendError::Full(_)) => true,
                    Err(TrySendError::Disconnected(_)) => false,
                }
            });
            let failing = Arc::clone(&shared);
            let on_error = Box::new(move |error: &CaptureError| {
                if failing.fail(Failure::READ)
                    && let Some(cause) = error.cause()
                {
                    astarot_error_codes::report_cause(Failure::READ.code.as_str(), cause);
                }
            });
            match platform.open(source, &Target::Device(candidate.clone()), OPEN_TIMEOUT, on_audio, on_error) {
                Ok(capture) => {
                    opened = Some((capture, candidate.clone(), receiver));
                    break;
                }
                Err(error) => open_errors.push(error),
            }
        }
        let Some((capture, device, receiver)) = opened else {
            return Err(StartFailure::from_open_errors(&open_errors));
        };
        let listener = Arc::clone(&shared);
        let transcribing = recognize.is_some();
        let listening = settings.clone();
        std::thread::Builder::new()
            .name(format!("{}-listener", source.as_str()))
            .spawn(move || listen(listener, receiver, listening, energy, transcribing))
            .map_err(|_| StartFailure::spawn_failed())?;
        if let Some(recognize) = recognize {
            let transcriber = Arc::clone(&shared);
            std::thread::Builder::new()
                .name(format!("{}-transcription", source.as_str()))
                .spawn(move || {
                    let (source, diagnostics) = (transcriber.source, transcriber.diagnostics.clone());
                    transcribe(transcriber, settings, recognize);
                    // A request that ran past the stop's wait is written when it ends (`endTranscript`).
                    if let Some(diagnostics) = diagnostics {
                        diagnostics.flush(Some(source.as_str()), "stop");
                    }
                })
                .map_err(|_| StartFailure::spawn_failed())?;
        }
        Ok(Recorder { shared, capture: Some(capture), device })
    }

    pub fn running(&self) -> bool {
        self.shared.running()
    }

    /// Stops the capture, then waits up to [`STOP_WAIT`] for an engine request in flight, as
    /// `_stop` joined the transcript thread (decision 15 (1)). Its result is dropped, and no new
    /// request starts. What the transcriber is delivering is not waited for: the owner revokes
    /// it. False when the device could not be confirmed released or the request is still
    /// running ([`Recorder::settled`] tells when it ends).
    pub fn stop(&mut self) -> bool {
        self.stop_within(STOP_WAIT)
    }

    /// [`Recorder::stop`], waiting up to `wait` for the request.
    pub fn stop_within(&mut self, wait: Duration) -> bool {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.ready.notify_all();
        let released = match self.capture.take() {
            Some(mut capture) => capture.stop(),
            None => true,
        };
        let asking = self.shared.asking.lock().unwrap_or_else(|e| e.into_inner());
        let (asking, _) =
            self.shared.answered.wait_timeout_while(asking, wait, |asking| *asking).unwrap_or_else(|e| e.into_inner());
        let settled = !*asking;
        drop(asking);
        if let Some(diagnostics) = &self.shared.diagnostics {
            diagnostics.flush(Some(self.shared.source.as_str()), "stop");
        }
        released && settled
    }

    /// True once no engine request of this recorder is running.
    pub fn settled(&self) -> bool {
        !*self.shared.asking.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How loud the device is (#1622): the rms of the loudest piece of audio heard in the last
    /// half second, on the volume meter's scale; 0 when none came in that time. Mute sync does not
    /// lower it: the device is heard while what it hears is held back.
    pub fn level(&self) -> u32 {
        self.shared.level()
    }
}

/// An engine request in flight, for a stop to wait on; ends when dropped, by return or by panic.
struct Asking<'a>(&'a Shared);

impl<'a> Asking<'a> {
    /// `None` once the recorder is stopping: no request starts then. Checked under the lock a
    /// stop waits with, so a stop either sees this request or this sees the stop. `None` as well
    /// once the delivery epoch moved from `heard_in`, the epoch of the audio to ask about: what
    /// was heard before is not sent (RR-02).
    fn begin(shared: &'a Shared, heard_in: u64) -> Option<Asking<'a>> {
        let mut asking = shared.asking.lock().unwrap_or_else(|e| e.into_inner());
        if !shared.running() || shared.epoch() != heard_in {
            return None;
        }
        *asking = true;
        Some(Asking(shared))
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        *self.0.asking.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.0.answered.notify_all();
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.ready.notify_all();
        if let Some(capture) = &self.capture {
            capture.request_stop();
        }
    }
}

fn listen(shared: Arc<Shared>, receiver: Receiver<Chunk>, settings: Settings, energy: bool, transcribing: bool) {
    let mut listener: Option<(Box<dyn Segmenter>, u32, usize)> = None;
    let mut was_paused = false;
    let mut times = crate::capture_times::CaptureTimes::default();
    // The delivery epoch of what the segmenter holds and the queue keeps.
    let mut heard_in = shared.clips.lock().unwrap_or_else(|e| e.into_inner()).epoch;
    while shared.running() {
        let Chunk { captured, samples, rate, channels, heard_in: came_in, paused: came_paused } = match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(chunk) => chunk,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        shared.heard(pcm::rms(&samples));
        // RR-02: once delivery was revoked, what was heard before it is dropped, also when the
        // revocation came with a mute too short for any audio to arrive during it. Read before
        // the pause ([`Hold::epoch`]).
        let epoch = shared.epoch();
        if epoch != heard_in {
            heard_in = epoch;
            if let Some((listener, _, _)) = listener.as_mut() {
                listener.reset();
                times = Default::default();
            }
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            queue.clips.clear();
            queue.reset = true;
            queue.epoch = epoch;
        }
        // Heard before the last revocation: audio that waited in the channel through it is not
        // heard after it either (RR-02). The segmenter was reset when the epoch moved, and none
        // of the audio after that was fed to it, so it is not reset again for each such piece: a
        // reset of the server's detection clears the server too.
        if came_in != epoch {
            continue;
        }
        // Held back when it came or now.
        if came_paused || shared.hold.paused.load(Ordering::SeqCst) {
            if let Some((listener, _, _)) = listener.as_mut() {
                listener.reset();
                times = Default::default();
            }
            was_paused = true;
            continue;
        }
        if std::mem::take(&mut was_paused) {
            // Resumed: what waited is dropped and the utterance starts over.
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            queue.clips.clear();
            queue.reset = true;
        }
        let channels = usize::from(channels.max(1));
        if listener.as_ref().is_none_or(|(_, r, c)| (*r, *c) != (rate, channels)) {
            let limit = settings.record_timeout.min(settings.phrase_timeout);
            let energy = Box::new(EnergyListener::new(rate, channels, settings.threshold, settings.automatic_threshold, limit));
            let created: Box<dyn Segmenter> = match &settings.vad {
                Some(vad) => vad.0.segmenter(rate, channels, crate::vad::MAX_SPEECH_SECONDS, energy),
                None => energy,
            };
            listener = Some((created, rate, channels));
            times = Default::default();
            shared.clips.lock().unwrap_or_else(|e| e.into_inner()).format = Some((rate, channels));
        }
        let (current, _, _) = listener.as_mut().expect("made above");
        let count = (samples.len() / channels) as u64;
        let duration = Duration::from_secs_f64(count as f64 / f64::from(rate.max(1)));
        times.push(count, captured.checked_sub(duration).unwrap_or(captured), u64::from(rate.max(1)) * 60);
        let heard = current.feed(&samples);
        if let Some(diagnostics) = &shared.diagnostics {
            noticed(diagnostics, shared.source, &heard.noted);
        }
        if energy {
            for value in heard.energies {
                if !shared.running() {
                    return;
                }
                (shared.on_event)(Event::Energy(value));
            }
        }
        if transcribing && !heard.segments.is_empty() {
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            let mut dropped = Vec::with_capacity(heard.segments.len());
            for segment in heard.segments {
                dropped.push(queue.clips.len() >= AUDIO_QUEUE);
                if queue.clips.len() >= AUDIO_QUEUE {
                    queue.clips.pop_front();
                }
                let speech = times.from_end(segment.speech, rate.max(1));
                queue.clips.push_back(Clip { samples: segment.samples, ended: Instant::now(), speech, cut: segment.cut });
            }
            drop(queue);
            shared.ready.notify_all();
            if let Some(diagnostics) = &shared.diagnostics {
                for dropped in dropped {
                    diagnostics.queue_result(shared.source.as_str(), dropped);
                }
            }
        }
    }
}

fn transcribe(shared: Arc<Shared>, settings: Settings, mut recognize: Recognize) {
    let mut phrases: Option<(Phrases, u32, usize)> = None;
    while shared.running() {
        let (mut pending, heard_in) = {
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            let timeout = phrases.as_ref().and_then(|(p, _, _)| p.wait_timeout());
            if queue.clips.is_empty() && shared.running() {
                queue = match timeout {
                    Some(timeout) => shared.ready.wait_timeout(queue, timeout).unwrap_or_else(|e| e.into_inner()).0,
                    None => shared.ready.wait_timeout(queue, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0,
                };
            }
            if !shared.running() {
                return;
            }
            // Read after the wait: a resume or a revocation during it is followed by what is
            // heard after it, which must not be joined to what was being built.
            if std::mem::take(&mut queue.reset) {
                phrases = None;
            }
            let Some((rate, channels)) = queue.format else { continue };
            // RR-02: what was heard before delivery was last revoked is not asked about, neither
            // what waits nor the utterance being built. The listener drops both too (`reset`),
            // but only at its next piece of audio, which may come long after the revocation.
            let epoch = shared.epoch();
            if queue.epoch != epoch {
                queue.clips.clear();
                phrases = None;
            }
            if phrases.as_ref().is_none_or(|(_, r, c)| (*r, *c) != (rate, channels)) {
                let built = Phrases::new(rate, channels, settings.phrase_timeout, settings.max_phrases);
                phrases = Some((if settings.vad.is_some() { built.segmented() } else { built }, rate, channels));
            }
            (std::mem::take(&mut queue.clips), epoch)
        };
        let (builder, rate, channels) = phrases.as_mut().expect("made above");
        let (rate, channels) = (*rate, *channels);
        let mut asr = |samples: &[i16]| match Asking::begin(&shared, heard_in) {
            Some(_asking) => recognize(&pcm::to_mono(samples, channels), rate),
            // Stopping, or delivery revoked since this was heard: what is left is not asked
            // about, and nothing is delivered.
            None => Ok(None),
        };
        let drained = builder.drain(&mut pending, &mut asr);
        if let Some(diagnostics) = &shared.diagnostics {
            noted(diagnostics, shared.source, settings.vad.is_some(), builder.take_notes());
        }
        // What was not drained goes back in front of anything newer, unless the listener has
        // dropped what was heard in its epoch meanwhile.
        if !pending.is_empty() {
            let mut queue = shared.clips.lock().unwrap_or_else(|e| e.into_inner());
            if queue.epoch == heard_in {
                while let Some(clip) = pending.pop_back() {
                    queue.clips.push_front(clip);
                }
            }
        }
        if let Err(failed) = drained {
            shared.fail(Failure::asr(failed.error));
            return;
        }
        for (result, interval) in builder.timed_results() {
            if !shared.running() {
                return;
            }
            // The owner keeps this epoch for the whole batch ("Stop and mute" in
            // `docs/spec/cross-cutting.md`): a revocation since the audio was heard drops this
            // transcript and the ones after it.
            (shared.on_event)(Event::Transcript(result, heard_in, interval));
        }
    }
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// What the VAD noticed (`audio_vad`'s `speech_start` and `speech_end`).
fn noticed(diagnostics: &Diagnostics, source: Source, noted: &[Noted]) {
    let name = source.as_str();
    for noted in noted {
        match *noted {
            Noted::Start => diagnostics.record(name, Diagnosed::SpeechStart, &[], None, false),
            Noted::End { cut, length, waited } => diagnostics.record(
                name,
                Diagnosed::SpeechEnd,
                &[(Stage::Segment, milliseconds(length)), (Stage::VadWait, milliseconds(waited))],
                Some(format!(
                    "[VAD][{name}] speech_end reason={} duration_ms={:.1} wait_ms={:.1}",
                    cut.reason(),
                    milliseconds(length),
                    milliseconds(waited)
                )),
                false,
            ),
        }
    }
}

/// What the phrase builder did (`_recordQueueWait` and the `[VAD-merge]` choices of
/// `transcribeAudioQueue`).
fn noted(diagnostics: &Diagnostics, source: Source, vad: bool, notes: Vec<Note>) {
    let name = source.as_str();
    for note in notes {
        match note {
            Note::Waited(waited) => diagnostics.record(
                name,
                Diagnosed::AudioChunk,
                &[(Stage::Queue, milliseconds(waited))],
                Some(format!("[ASR-queue][{name}] wait={:.1}ms vad={vad}", milliseconds(waited))),
                false,
            ),
            Note::Merged { merge, cut, gathered, bytes } => {
                let (event, what) = match merge {
                    Merge::Finalize => (Diagnosed::VadFinalize, "finalize"),
                    Merge::SafetyFinalize => (Diagnosed::VadSafetyFinalize, "safety-net finalize"),
                    Merge::Interim => (Diagnosed::VadInterim, "interim-send"),
                    Merge::Accumulate => (Diagnosed::VadAccumulate, "accumulate"),
                };
                diagnostics.record(
                    name,
                    event,
                    &[(Stage::VadBuffer, milliseconds(gathered))],
                    Some(format!(
                        "[VAD-merge][{name}] {what} reason={} accumulated={:.2}s bytes={bytes}",
                        cut.reason(),
                        gathered.as_secs_f64()
                    )),
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vad::{Cut, Segments, VadEngine};
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn no_request_starts_once_delivery_was_revoked_since_the_audio_was_heard() {
        let hold = Hold::default();
        let shared = Shared::new(Source::Mic, None, hold.clone(), Arc::new(|_| {}));
        let heard_in = shared.epoch();
        drop(Asking::begin(&shared, heard_in).expect("asks about audio heard in the current epoch"));

        hold.epoch.fetch_add(1, Ordering::SeqCst);
        assert!(Asking::begin(&shared, heard_in).is_none(), "asked about audio heard before the revocation");
        drop(Asking::begin(&shared, heard_in + 1).expect("asks about audio heard after the revocation"));

        shared.stop.store(true, Ordering::SeqCst);
        assert!(Asking::begin(&shared, heard_in + 1).is_none(), "asked while stopping");
    }

    /// A VAD that cuts nothing, keeps the first sample of each piece of audio it is fed and counts
    /// its resets.
    #[derive(Default)]
    struct Fed(Arc<Mutex<Vec<i16>>>, Arc<AtomicUsize>);

    impl Segmenter for Fed {
        fn feed(&mut self, samples: &[i16]) -> Segments {
            self.0.lock().unwrap().push(samples[0]);
            Segments::default()
        }

        fn reset(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl VadEngine for Fed {
        fn segmenter(&self, _: u32, _: usize, _: f64, _: Box<dyn Segmenter>) -> Box<dyn Segmenter> {
            Box::new(Fed(Arc::clone(&self.0), Arc::clone(&self.1)))
        }
    }

    fn settings(vad: Option<Vad>) -> Settings {
        Settings {
            threshold: 300.0,
            automatic_threshold: false,
            record_timeout: 0.25,
            phrase_timeout: 0.25,
            max_phrases: 3,
            vad,
            diagnostics: None,
        }
    }

    /// The listener is busy while the capture hands audio over, and a mute comes and goes before
    /// it reads that audio.
    #[test]
    fn audio_that_waited_for_the_listener_through_a_mute_is_not_heard() {
        let hold = Hold::default();
        let shared = Arc::new(Shared::new(Source::Mic, None, hold.clone(), Arc::new(|_| {})));
        let fed = Fed::default();
        let (sender, receiver) = sync_channel(8);
        let piece = |first: i16| shared.chunk(&[first; 160], 16000, 1);
        sender.send(piece(1)).unwrap();
        // VRChat holds the microphone back, as the owner does: the pause, then the revocation.
        hold.paused.store(true, Ordering::SeqCst);
        hold.epoch.fetch_add(1, Ordering::SeqCst);
        sender.send(piece(2)).unwrap();
        hold.paused.store(false, Ordering::SeqCst);
        sender.send(piece(3)).unwrap();
        drop(sender);
        let heard = Arc::clone(&fed.0);
        listen(Arc::clone(&shared), receiver, settings(Some(Vad(Arc::new(fed)))), false, true);

        assert_eq!(*heard.lock().unwrap(), [3], "audio from before the mute or from during it was heard");
        assert_eq!(shared.recent.lock().unwrap().len(), 3, "the meter did not hear all of it");
    }

    /// Pieces the capture handed over before a revocation reach the listener after it. The listener
    /// drops them, and resets the segmenter once, when it finds the epoch moved: how many pieces
    /// waited does not change how often the server's detection is cleared.
    #[test]
    fn audio_heard_before_a_revocation_is_dropped_with_one_reset() {
        let hold = Hold::default();
        let shared = Arc::new(Shared::new(Source::Mic, None, hold.clone(), Arc::new(|_| {})));
        let fed = Fed::default();
        let (heard, resets) = (Arc::clone(&fed.0), Arc::clone(&fed.1));
        let (sender, receiver) = sync_channel(8);
        let listener = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || listen(shared, receiver, settings(Some(Vad(Arc::new(fed)))), false, true))
        };
        let piece = |first: i16| shared.chunk(&[first; 160], 16000, 1);
        sender.send(piece(1)).unwrap();
        until("the first piece was heard", || heard.lock().unwrap().len() == 1);
        // Two pieces are handed over before the revocation and reach the listener after it.
        let waited = [piece(2), piece(3)];
        hold.epoch.fetch_add(1, Ordering::SeqCst);
        for waiting in waited {
            sender.send(waiting).unwrap();
        }
        sender.send(piece(4)).unwrap();
        drop(sender);
        listener.join().unwrap();

        assert_eq!(*heard.lock().unwrap(), [1, 4], "audio from before the revocation was heard after it");
        assert_eq!(resets.load(Ordering::SeqCst), 1, "the segmenter was reset for each piece that waited");
    }

    fn until(what: &str, condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "timed out waiting until {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// No listener runs here, as when the capture delivers nothing after a revocation: only the
    /// transcriber can tell that the epoch moved.
    #[test]
    fn what_was_heard_before_a_revocation_is_not_asked_about_while_nothing_new_is_heard() {
        let hold = Hold::default();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let shared = Arc::new(Shared::new(
            Source::Mic,
            None,
            hold.clone(),
            Arc::new(move |event| sink.lock().unwrap().push(event)),
        ));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let recognize: Recognize = {
            let (asked, hold) = (Arc::clone(&asked), hold.clone());
            Box::new(move |samples, _| {
                let mut asked = asked.lock().unwrap();
                asked.push(samples.len());
                if asked.len() == 1 {
                    // VRChat holds the microphone back while the first request runs.
                    hold.epoch.fetch_add(1, Ordering::SeqCst);
                }
                Ok(Some(crate::Transcript { text: samples.len().to_string(), language: None, asr_ms: 1 }))
            })
        };
        let settings = settings(None);
        // 16 kHz mono. The first two clips make one phrase. The third starts after the phrase
        // timeout, so the first two are asked about, the third starts a phrase that waits, and
        // the fourth waits in the queue.
        let heard = Instant::now().checked_sub(Duration::from_secs(5)).expect("the clock has run 5 s");
        let clip = |samples: usize, ended_ms: u64| Clip {
            speech: None,
            samples: vec![1; samples],
            ended: heard + Duration::from_millis(ended_ms),
            cut: Cut::Silence,
        };
        {
            let mut queue = shared.clips.lock().unwrap();
            queue.format = Some((16000, 1));
            queue.clips.extend([clip(1600, 0), clip(800, 150), clip(1000, 1000), clip(900, 1050)]);
        }
        let worker = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || transcribe(shared, settings, recognize))
        };
        until("the first phrase's transcript came", || !events.lock().unwrap().is_empty());
        until("the transcriber went back to the queue", || shared.clips.lock().unwrap().clips.is_empty());

        let resumed = Instant::now();
        // Something is heard again, as the listener queues it after the revocation.
        {
            let mut queue = shared.clips.lock().unwrap();
            queue.clips.clear();
            queue.reset = true;
            queue.epoch = 1;
            queue.clips.push_back(Clip { speech: None, samples: vec![1; 2000], ended: resumed, cut: Cut::Silence });
        }
        shared.ready.notify_all();
        until("what was heard after the revocation was asked about", || asked.lock().unwrap().contains(&2000));
        shared.stop.store(true, Ordering::SeqCst);
        shared.ready.notify_all();
        worker.join().unwrap();

        assert_eq!(*asked.lock().unwrap(), [2400, 2000], "audio heard before the revocation was asked about");
        let transcript = |text: &str, heard_in: u64, interval| {
            Event::Transcript(crate::Transcript { text: text.into(), language: None, asr_ms: 1 }, heard_in, interval)
        };
        assert_eq!(
            *events.lock().unwrap(),
            [
                transcript("2400", 0, (heard - Duration::from_millis(100), heard + Duration::from_millis(150))),
                transcript("2000", 1, (resumed - Duration::from_millis(125), resumed)),
            ]
        );
    }
}
