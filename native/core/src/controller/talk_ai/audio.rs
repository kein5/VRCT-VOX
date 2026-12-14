use super::{Core, State, invalid, ok};
use crate::errors::UiErrorCode;
use crate::protocol::Reply;
use crate::protocol::input::TranscriptionOff;
use astarot_audio_routing::router::{CancelToken, Output, PlaybackToken};
use astarot_talk_ai::{BYTES_PER_MS, RATE, Talk};
use astarot_transcription::{
    capture::{CapturePlatform, Source, Target},
    pcm,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

enum Destination {
    Headphones(String),
    Virtual(String),
}

#[derive(Default)]
struct Playback {
    token: Arc<CancelToken>,
    generation: u64,
    pending_interrupts: usize,
}

struct Chunk {
    item: String,
    bytes: Vec<u8>,
    generation: u64,
}

pub(super) struct Audio {
    stopped: AtomicBool,
    sending: AtomicBool,
    /// The answer is played into the virtual microphone, where others hear it.
    shares_output: bool,
    planned_return: bool,
    overrun: AtomicBool,
    playback: Mutex<Playback>,
    output: mpsc::SyncSender<Chunk>,
    /// The avatar hears the tone of what is played (#977).
    cues: Arc<super::avatar_cues::Cues>,
}

impl Audio {
    fn playback_result(&self) -> Result<(), &'static str> {
        if self.overrun.load(Ordering::Acquire) {
            Err(UiErrorCode::TalkPlaybackOverrun.as_str())
        } else {
            Ok(())
        }
    }

    pub(super) fn sending(&self) -> bool {
        self.sending.load(Ordering::Acquire) && !self.stopped.load(Ordering::Acquire)
    }

    /// Whether the answer goes into the virtual microphone, while the audio runs.
    pub(super) fn shares_output(&self) -> bool {
        self.shares_output && !self.stopped.load(Ordering::Acquire)
    }

    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.interrupt();
    }

    pub(super) fn interrupt(&self) {
        let mut playback = self.playback.lock().unwrap();
        playback.token.cancel();
        playback.token = Arc::default();
        playback.generation += 1;
    }

    // An event already being delivered may still be waiting for the state
    // lock. Reject it until the conversation processes this request.
    fn begin_interrupt(self: &Arc<Self>) -> impl FnOnce() + Send + 'static + use<> {
        self.playback.lock().unwrap().pending_interrupts += 1;
        self.interrupt();
        let pending = Arc::downgrade(self);
        move || {
            if let Some(audio) = pending.upgrade() {
                audio.playback.lock().unwrap().pending_interrupts -= 1;
            }
        }
    }

    pub(super) fn push(&self, item: String, bytes: Vec<u8>) {
        // The service can speak first, even while mute holds the first microphone block.
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        let generation = {
            let playback = self.playback.lock().unwrap();
            if playback.pending_interrupts != 0 {
                return;
            }
            playback.generation
        };
        if self
            .output
            .try_send(Chunk {
                item,
                bytes,
                generation,
            })
            .is_err()
        {
            self.overrun.store(true, Ordering::Release);
            self.stop();
        }
    }
}

/// `/set/enable/talk_ai_audio`: the conversation takes the microphone and starts sending audio.
///
/// The microphone is claimed under the session lock, and the session lock is let go while the
/// recognition stops on it (#1344): the stop may wait for a realtime session to end, and neither
/// the end of the run nor another request waits behind it. The audio is placed under the session
/// lock again, if the session is still the one that asked.
pub(super) fn start(core: &Arc<Core>, data: &Value) -> Reply {
    // The microphone the conversation would record, resolved once and outside the session lock:
    // the system's default may have to be read from the device.
    let capture = (core.services().transcription.capture)(core.config().environment());
    let microphone = microphone(core, capture.as_ref());
    let (state, lease, destination) = {
        let session = core.talk_ai.lock().unwrap();
        let (Some(state), Some(_)) = (&session.state, &session.talk) else {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        };
        {
            let state = state.lock().unwrap();
            if state.phase != "ready" || data["session_id"].as_u64() != Some(state.id) {
                return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
            }
            if state.audio.is_some() {
                return Reply::conflict(UiErrorCode::TalkAudioAlreadyRunning.as_str());
            }
        }
        if data["indicator_visible"] != true {
            return invalid(UiErrorCode::TalkIndicatorRequired.as_str());
        }
        let destination = match &data["output"] {
            Value::Null => Destination::Headphones(String::new()),
            Value::String(device) if device.len() <= 1024 && !device.chars().any(char::is_control) => {
                if astarot_audio_routing::graph::is_virtual_name(device)
                    || astarot_audio_routing::naming::is_virtual_cable(device)
                {
                    if data["share_output"] != true {
                        return invalid(UiErrorCode::TalkOutputConsentRequired.as_str());
                    }
                    Destination::Virtual(device.clone())
                } else {
                    Destination::Headphones(device.clone())
                }
            }
            _ => return invalid(UiErrorCode::TalkOutputInvalid.as_str()),
        };
        // The microphone is checked against where the answer goes before anything is taken or
        // stopped (#1402).
        if microphone
            .as_ref()
            .is_some_and(|microphone| hears_the_answer(microphone, &destination))
        {
            return invalid(UiErrorCode::TalkMicrophoneFeedback.as_str());
        }
        // Another start of this conversation's audio holds it already.
        let Ok(lease) = core.microphone.claim_for_talk() else {
            return Reply::conflict(UiErrorCode::TalkAudioAlreadyRunning.as_str());
        };
        (Arc::clone(state), lease, destination)
    };
    // The recognition gives the microphone up: the selected microphone's recorder and any
    // realtime session. A recognition start in flight sees the claim where it would place what it
    // started; this stop comes after it otherwise. Dropping the lease on a refusal lets the
    // microphone go.
    let mut lease = Some(lease);
    let handover = core.pause_planned_mic(&mut lease);
    if handover.is_none() {
        core.set_disable_transcription(Source::Mic, TranscriptionOff { settings_pause: false });
        core.stop_realtime_for_recorder(Source::Mic);
    }
    if !core.drain_realtime(Source::Mic) {
        if handover.is_some() {
            core.cancel_mic_return();
        }
        return Reply::conflict(super::super::microphone::IN_USE.as_str());
    }
    core.run(200, "/set/disable/transcription_send", json!(false));

    let session = core.talk_ai.lock().unwrap();
    // The conversation may have ended, or another taken its place, while the recognition stopped.
    let (Some(current), Some(talk)) = (&session.state, &session.talk) else {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    };
    if core.shutdown_requested() || !Arc::ptr_eq(current, &state) {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    }
    let (output, chunks) = mpsc::sync_channel(64);
    let cues = Arc::clone(&state.lock().unwrap().cues);
    let audio = Arc::new(Audio {
        stopped: AtomicBool::new(false),
        sending: AtomicBool::new(false),
        planned_return: handover.is_some(),
        shares_output: matches!(destination, Destination::Virtual(_)),
        overrun: AtomicBool::new(false),
        playback: Mutex::default(),
        output,
        cues,
    });
    {
        let mut state = state.lock().unwrap();
        if state.phase != "ready" {
            return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
        }
        state.audio = Some(Arc::clone(&audio));
        state.microphone = lease;
    }
    let (talk_ref, core_ref) = (Arc::downgrade(talk), Arc::downgrade(core));
    let worker_state = Arc::clone(&state);
    let worker_handover = handover.clone();
    let worker = std::thread::Builder::new()
        .name("talk-ai-audio".into())
        .spawn(move || {
            let _handover = worker_handover;
            let result = run(
                &core_ref,
                &talk_ref,
                &audio,
                destination,
                &capture,
                microphone,
                chunks,
            );
            if let Err(code) = result {
                fail(&worker_state, code);
                if let Some(talk) = talk_ref.upgrade() {
                    talk.cancel();
                }
            }
        });
    if worker.is_err() {
        fail(&state, UiErrorCode::TalkAudioWorker.as_str());
        talk.cancel();
    }
    ok(session.status())
}

fn fail(state: &Mutex<State>, code: &'static str) {
    let mut state = state.lock().unwrap();
    state.stop_media();
    state.phase = "failed";
    state.error = Some(code);
}

pub(super) fn control(core: &Core, data: &Value, end_turn: bool) -> Reply {
    let session = core.talk_ai.lock().unwrap();
    let (Some(state), Some(talk)) = (&session.state, &session.talk) else {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    };
    let state = state.lock().unwrap();
    let Some(audio) = state.audio.as_ref().filter(|audio| !audio.stopped.load(Ordering::Acquire) && (!end_turn || audio.sending())) else {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    };
    if data["session_id"].as_u64() != Some(state.id) {
        return Reply::conflict(UiErrorCode::TalkNotReady.as_str());
    }
    if end_turn {
        if !state.local {
            return invalid(UiErrorCode::TalkAutomaticTurns.as_str());
        }
        talk.end_turn();
        // The user's turn is over: the avatar thinks until the answer plays (#977).
        state.cues.hear(super::avatar_cues::Happening::TurnEnded);
    } else {
        talk.interrupt_then(audio.begin_interrupt());
        // The user stopped the answer: the avatar listens again, whether or not audio played.
        state.cues.hear(super::avatar_cues::Happening::Stopped);
    }
    ok(true)
}

fn open_output(core: &Core, destination: &Destination) -> Result<Box<dyn Output>, &'static str> {
    let voice = &core.services().voice;
    let opened = match destination {
        Destination::Headphones(device) => {
            let exclude = if cfg!(windows) {
                core.services()
                    .audio
                    .outputs(&[])
                    .map_err(|_| UiErrorCode::TalkOutputFailed.as_str())?
                    .into_iter()
                    .map(|output| output.id)
                    .filter(|id| astarot_audio_routing::naming::is_virtual_cable(id))
                    .collect()
            } else {
                Vec::new()
            };
            (voice.monitor_output())(device, RATE, 1, &exclude)
        }
        Destination::Virtual(device) => voice.speech_output(device, RATE, 1),
    };
    opened.map_err(|_| UiErrorCode::TalkOutputFailed.as_str())
}

/// The microphone the conversation records: the one of the Device page (the chosen one, or the
/// default it follows), else the system's default endpoint. `None` when there is none.
fn microphone(core: &Core, capture: &dyn CapturePlatform) -> Option<Target> {
    core.audio_devices()
        .target(Source::Mic, true)
        .filter(|device| !device.is_no_device())
        .map(Target::Device)
        .or_else(|| {
            capture
                .default_endpoint(Source::Mic)
                .ok()
                .map(Target::Endpoint)
        })
}

/// Whether `microphone` records what the answer is played into, so the conversation would hear
/// its own answers (#1402). That is the other end of the virtual cable the answer goes into, by
/// the naming rules the captions use (`carries_own_voice`: the Steam Streaming Microphone pair,
/// VB-CABLE, Voicemeeter and the other cables they classify), or, on Linux, one of the app's own
/// nodes such as the virtual microphone that the managed TTS input feeds. The answer reaches a
/// cable only when it is shared: a cable's name is a `Virtual` destination, and the system's
/// output is refused when it is a cable (`open_monitor_output`).
fn hears_the_answer(microphone: &Target, destination: &Destination) -> bool {
    let Destination::Virtual(output) = destination else {
        return false;
    };
    let (name, node) = match microphone {
        Target::Device(device) => (device.name.as_str(), device.node_name.as_deref()),
        Target::Endpoint(endpoint) => (endpoint.name.as_str(), Some(endpoint.name.as_str())),
    };
    node.is_some_and(astarot_audio_routing::graph::is_own_name)
        || astarot_audio_routing::naming::carries_own_voice(name, output)
}

fn run(
    core: &Weak<Core>,
    talk: &Weak<Talk>,
    audio: &Arc<Audio>,
    destination: Destination,
    capture: &Arc<dyn CapturePlatform>,
    microphone: Option<Target>,
    chunks: mpsc::Receiver<Chunk>,
) -> Result<(), &'static str> {
    let Some(app) = core.upgrade() else {
        return Ok(());
    };
    let target = microphone.ok_or(UiErrorCode::TalkMicrophoneMissing.as_str())?;
    let mut output = Some(open_output(&app, &destination)?);
    drop(app);
    if audio.stopped.load(Ordering::Acquire) {
        if let Some(mut opened) = output.take() {
            let _ = opened.close(false, &CancelToken::default());
        }
        return audio.playback_result();
    }
    let mic_fault = Arc::new(AtomicBool::new(false));
    let fault = Arc::clone(&mic_fault);
    let mut resample = None;
    let mut pending = Vec::new();
    let mut microphone = capture
        .open(
            Source::Mic,
            &target,
            Duration::from_secs(5),
            Box::new({
                let (talk, core, audio) = (talk.clone(), core.clone(), audio.clone());
                move |samples, rate, channels, _| {
                    if audio.stopped.load(Ordering::Acquire) {
                        return false;
                    }
                    if core.upgrade().is_none_or(|app| app.mic_held_back()) {
                        resample = None;
                        pending.clear();
                        return true;
                    }
                    if rate == 0 || channels == 0 {
                        return true;
                    }
                    audio.sending.store(true, Ordering::Release);
                    if resample.as_ref().is_none_or(|(old_rate, old_channels, _)| {
                        (*old_rate, *old_channels) != (rate, channels)
                    }) {
                        resample = Some((rate, channels, pcm::Resampler::new(rate, RATE)));
                        pending.clear();
                    }
                    let (_, _, resampler) = resample.as_mut().unwrap();
                    let mono = pcm::to_mono(samples, channels.into());
                    pending.extend(pcm::to_i16(&resampler.process(&pcm::to_f32(&mono))));
                    let Some(talk) = talk.upgrade() else {
                        return false;
                    };
                    const FRAME: usize = RATE as usize / 50;
                    for block in pending.chunks_exact(FRAME) {
                        if audio.stopped.load(Ordering::Acquire) {
                            return false;
                        }
                        talk.send_audio(pcm::bytes(block));
                    }
                    let consumed = pending.len() / FRAME * FRAME;
                    pending.drain(..consumed);
                    true
                }
            }),
            Box::new(move |_| fault.store(true, Ordering::Release)),
        )
        .map_err(|error| {
            // A timed-out WASAPI open requests stop but does not join its
            // worker. No automatic restart without a confirmed release.
            if audio.planned_return && error.code() == UiErrorCode::AsrCaptureStartTimeout.as_str()
                && let Some(app) = core.upgrade()
            {
                app.cancel_mic_return();
            }
            if audio.planned_return && let Some(mut opened) = output.take() {
                let _ = opened.close(false, &CancelToken::default());
            }
            UiErrorCode::TalkMicrophoneFailed.as_str()
        })?;

    let result = play(
        core,
        talk,
        audio,
        destination,
        &chunks,
        &mic_fault,
        &mut output,
    );
    audio.stop();
    microphone.request_stop();
    if !microphone.stop() && audio.planned_return && let Some(app) = core.upgrade() {
        app.cancel_mic_return();
    }
    if let Some(mut output) = output {
        let _ = output.close(false, &CancelToken::default());
    }
    result
}

/// Tells the windows that the voice is sent (RR-16, #1999). `sending` rises in the capture
/// callback, on the capture thread, which takes no lock and sends nothing; this thread sees it on
/// the next turn of its playback loop, which waits up to 20 ms for the answer's audio, and sends
/// the status once, while `audio` is still the open conversation's. The status is read and sent under the session's lock and the
/// state's, which a stop takes to stop the audio, so what a stop says comes after this notice,
/// and none follows a stop. Nothing orders it against the answer of `/set/enable/talk_ai_audio`
/// (RO-02, RO-23).
fn tell_sending(core: &Weak<Core>, audio: &Audio) {
    let Some(core) = core.upgrade() else {
        return;
    };
    let session = core.talk_ai.lock().unwrap();
    let Some(state) = &session.state else {
        return;
    };
    let state = state.lock().unwrap();
    // A stop takes the audio out of its state and stops it under these locks, and an audio that
    // stops on its own stays in it: an audio that still sends is the open conversation's.
    if audio.sending() {
        core.notify("talk_ai_status", state.status());
    }
}

fn play(
    core: &Weak<Core>,
    talk: &Weak<Talk>,
    audio: &Audio,
    destination: Destination,
    chunks: &mpsc::Receiver<Chunk>,
    mic_fault: &AtomicBool,
    output: &mut Option<Box<dyn Output>>,
) -> Result<(), &'static str> {
    let mut item = String::new();
    let mut bytes = 0_u64;
    let mut current_generation = 0;
    let mut told_sending = false;
    while !audio.stopped.load(Ordering::Acquire) {
        if mic_fault.load(Ordering::Acquire) {
            return Err(UiErrorCode::TalkMicrophoneFailed.as_str());
        }
        if !told_sending && audio.sending.load(Ordering::Acquire) {
            told_sending = true;
            tell_sending(core, audio);
        }
        // Read the generation after the wait. An interrupt may have cancelled the
        // old token and queued the first chunk of a new answer while we waited.
        let received = chunks.recv_timeout(Duration::from_millis(20));
        let (token, generation) = {
            let playback = audio.playback.lock().unwrap();
            (Arc::clone(&playback.token), playback.generation)
        };
        if current_generation != generation {
            if let Some(mut opened) = output.take() {
                let _ = opened.close(false, &CancelToken::default());
            }
            current_generation = generation;
            item.clear();
            bytes = 0;
        }
        let chunk = match received {
            Ok(chunk) => chunk,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                audio.cues.idle_tick();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };

        if chunk.generation != generation {
            continue;
        }
        if item != chunk.item {
            item = chunk.item;
            bytes = 0;
        }
        // Into the virtual microphone the answer follows the voice's Mute, as speech does (PR #1497
        // ★5): a muted chunk is not played, and counts as played so the conversation goes on.
        let muted = matches!(destination, Destination::Virtual(_))
            && core
                .upgrade()
                .and_then(|core| core.voice().map(|voice| voice.muted()))
                .unwrap_or(false);
        if !muted && output.is_none() {
            let Some(core) = core.upgrade() else {
                return Ok(());
            };
            *output = Some(open_output(&core, &destination)?);
        }
        if !muted
            && output
                .as_mut()
                .unwrap()
                .write(&chunk.bytes, token.as_ref())
                .is_err()
        {
            if token.is_set() || audio.stopped.load(Ordering::Acquire) {
                continue;
            }
            return Err(UiErrorCode::TalkOutputFailed.as_str());
        }
        // A muted chunk counts as played for the avatar too, without a tone: it speaks with its
        // mouth shut and listens again once the answer is over, rather than thinking on.
        audio.cues.played(if muted { &[] } else { &chunk.bytes }, RATE);
        bytes += chunk.bytes.len() as u64;
        if let Some(talk) = talk.upgrade() {
            talk.played(&item, bytes / BYTES_PER_MS);
        }
    }
    audio.playback_result()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting() -> (Arc<Audio>, mpsc::Receiver<Chunk>) {
        let (output, chunks) = mpsc::sync_channel(1);
        let audio = Arc::new(Audio {
            stopped: AtomicBool::new(false),
            sending: AtomicBool::new(false),
            shares_output: false,
            planned_return: false,
            overrun: AtomicBool::new(false),
            playback: Mutex::default(),
            output,
            cues: Arc::new(super::super::avatar_cues::Cues::new(1, Weak::new())),
        });
        (audio, chunks)
    }

    #[test]
    fn old_audio_cannot_enter_the_queue_while_interrupts_wait_on_the_conversation_thread() {
        let (audio, chunks) = waiting();
        let old = audio.playback.lock().unwrap().token.clone();
        let first = audio.begin_interrupt();
        let second = audio.begin_interrupt();
        assert!(old.is_set());
        first();
        audio.push("old".into(), vec![1]);
        assert!(chunks.try_recv().is_err());
        second();
        audio.push("new".into(), vec![2]);
        let chunk = chunks.try_recv().unwrap();
        assert_eq!(chunk.item, "new");
        let playback = audio.playback.lock().unwrap();
        assert_eq!(chunk.generation, playback.generation);
        assert!(!playback.token.is_set());
    }

    #[test]
    fn overflow_before_the_microphone_opens_is_a_playback_failure() {
        let (audio, _chunks) = waiting();
        audio.push("first".into(), vec![1]);
        audio.push("second".into(), vec![2]);
        assert!(audio.stopped.load(Ordering::Acquire));
        assert_eq!(audio.playback_result(), Err(UiErrorCode::TalkPlaybackOverrun.as_str()));
    }
}
