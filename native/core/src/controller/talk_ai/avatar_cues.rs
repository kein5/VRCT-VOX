//! What the AI's avatar on the screen shows (#977): the conversation's state, the emotion of the
//! answer and the tone of its voice. The core hears all three; the renderer turns them into expressions
//! and draws them in the avatar window (`native/app/src/avatar`).
//!
//! - The state: listening, thinking (the service started an answer, or the user ended a turn) and
//!   speaking (the answer's audio plays).
//! - The emotion: an emoji in the answer's transcript, from the set Irodori-TTS reads as the
//!   feeling of a line (its emoji palette), so the face and a voice made from the same text agree.
//!   A few everyday emoji join them. The last emoji of the answer so far counts.
//! - The tone: for each 40 ms of the audio that is played, how loud it is, its pitch and how bright
//!   it sounds, measured from the PCM the app plays.
//!
//! Nothing is sent while the avatar is off (`TALK_AI_AVATAR_OVERLAY`). The cues carry no words of
//! the conversation: only a state, an emotion name and numbers.

use serde_json::{Value, json};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};

use super::Core;
use crate::config::keys;

/// The notice the cues go out on: `/run/talk_ai_avatar`.
pub(crate) const NOTICE: &str = "talk_ai_avatar";
/// The tone is measured over frames of this many milliseconds.
pub(crate) const FRAME_MS: u32 = 40;
/// The most frames of tone one notice carries (four seconds); a longer piece of audio goes in
/// several.
pub(crate) const MAX_NOTICE_FRAMES: usize = 100;
/// How long no audio may play before the speaking avatar listens again. The answer's audio comes in
/// bursts faster than it plays, so a gap shorter than this is not the end.
const SILENCE: Duration = Duration::from_millis(400);

/// The emotions an avatar's face can show: the expressions every VRM model has (VRM 1.0 presets;
/// VRM 0.x's `joy`, `angry`, `sorrow` and `fun` are read as these).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Emotion {
    Happy,
    Angry,
    Sad,
    Relaxed,
    Surprised,
}

impl Emotion {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Emotion::Happy => "happy",
            Emotion::Angry => "angry",
            Emotion::Sad => "sad",
            Emotion::Relaxed => "relaxed",
            Emotion::Surprised => "surprised",
        }
    }
}

/// An emoji, the emotion it shows and how strongly (0 to 1).
type Feeling = (&'static str, Emotion, f32);

/// The emoji of Irodori-TTS's palette that carry a feeling (Aratako/Irodori-TTS,
/// `irodori_tts/gradio_emoji_palette.py` at f01c08cd, MIT), each with its emotion. The palette's
/// sounds and ways of speaking (a whisper 👂, a pause ⏸️, an echo 📢, on the phone 📞, quickly ⏩,
/// slowly 🐢, a cough 🤧 …) show no feeling and are left out, as is 🤔 (a question).
const IRODORI: &[Feeling] = &[
    ("😆", Emotion::Happy, 1.0),     // 喜び
    ("😊", Emotion::Happy, 0.8),     // 楽しげ
    ("🤭", Emotion::Happy, 0.7),     // 笑い
    ("😎", Emotion::Happy, 0.6),     // 得意げ
    ("😏", Emotion::Happy, 0.5),     // からかう
    ("🎵", Emotion::Happy, 0.5),     // 鼻歌
    ("🫣", Emotion::Happy, 0.4),     // 照れ
    ("🫶", Emotion::Relaxed, 0.8),   // 優しく
    ("😌", Emotion::Relaxed, 0.9),   // 安堵
    ("😮‍💨", Emotion::Relaxed, 0.5), // 吐息
    ("😪", Emotion::Relaxed, 0.6),   // 眠そう
    ("🥱", Emotion::Relaxed, 0.6),   // あくび
    ("😴", Emotion::Relaxed, 0.7),   // 寝言
    ("🥴", Emotion::Relaxed, 0.5),   // 酔う
    ("😭", Emotion::Sad, 1.0),       // 泣き声
    ("🥺", Emotion::Sad, 0.7),       // 震え声
    ("😟", Emotion::Sad, 0.6),       // 心配
    ("😖", Emotion::Sad, 0.8),       // 苦しげ
    ("🙏", Emotion::Sad, 0.4),       // 懇願
    ("😠", Emotion::Angry, 0.9),     // 怒り
    ("😒", Emotion::Angry, 0.5),     // 舌打ち
    ("🙄", Emotion::Angry, 0.4),     // 呆れ
    ("😲", Emotion::Surprised, 0.9), // 驚き
    ("😱", Emotion::Surprised, 1.0), // 悲鳴
    ("😮", Emotion::Surprised, 0.7), // 息をのむ
    ("😰", Emotion::Surprised, 0.6), // 慌てる
];

/// Everyday emoji an answer may carry that are not in the palette.
const EVERYDAY: &[Feeling] = &[
    ("😀", Emotion::Happy, 0.8),
    ("😃", Emotion::Happy, 0.8),
    ("😄", Emotion::Happy, 0.9),
    ("😁", Emotion::Happy, 0.9),
    ("😂", Emotion::Happy, 1.0),
    ("🤣", Emotion::Happy, 1.0),
    ("🙂", Emotion::Happy, 0.4),
    ("😉", Emotion::Happy, 0.5),
    ("🥰", Emotion::Happy, 0.9),
    ("😍", Emotion::Happy, 0.9),
    ("😇", Emotion::Relaxed, 0.6),
    ("😢", Emotion::Sad, 0.8),
    ("😞", Emotion::Sad, 0.7),
    ("😔", Emotion::Sad, 0.6),
    ("😡", Emotion::Angry, 1.0),
    ("🤬", Emotion::Angry, 1.0),
    ("😤", Emotion::Angry, 0.6),
    ("😳", Emotion::Surprised, 0.6),
    ("😯", Emotion::Surprised, 0.6),
    ("🤯", Emotion::Surprised, 0.9),
];

/// The feeling of the last emoji in `text` that carries one, if any. A longer emoji is matched
/// before a shorter one it starts with (😮‍💨 before 😮), and a variation selector or skin tone
/// after it does not matter.
pub(crate) fn feeling_of(text: &str) -> Option<(Emotion, f32)> {
    let mut found = None;
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let matched = IRODORI
            .iter()
            .chain(EVERYDAY)
            .filter(|(emoji, ..)| rest.starts_with(emoji))
            .max_by_key(|(emoji, ..)| emoji.len());
        match matched {
            Some((emoji, emotion, weight)) => {
                found = Some((*emotion, *weight));
                rest = &rest[emoji.len()..];
            }
            None => rest = &rest[first.len_utf8()..],
        }
    }
    found
}

/// The tone of one frame of the answer's audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tone {
    /// How loud, 0 (-50 dBFS or less) to 1 (-10 dBFS or more).
    pub(crate) level: f32,
    /// The voice's pitch in Hz, or 0 where the frame is unvoiced or too quiet to tell.
    pub(crate) pitch: f32,
    /// How bright the sound is, 0 to 1: the share of zero crossings, which is high for "i" and "e"
    /// and for hiss, and low for "o" and "u".
    pub(crate) brightness: f32,
}

const QUIET_DB: f32 = -50.0;
const LOUD_DB: f32 = -10.0;
/// The pitch is looked for between these, which covers speaking voices.
const LOWEST_PITCH: f32 = 70.0;
const HIGHEST_PITCH: f32 = 450.0;
/// Below this level a frame has no pitch: noise between words would give a random one.
const VOICED_LEVEL: f32 = 0.2;
/// How alike a frame must be to itself one period later for that period to be its pitch.
const PERIODIC: f32 = 0.45;

/// The tone of 16-bit little-endian mono PCM at `rate`, frame by frame. A part of a frame at the
/// end is measured as a frame of its own when it is at least half a frame.
pub(crate) fn tones(pcm: &[u8], rate: u32) -> Vec<Tone> {
    let samples: Vec<f32> = pcm.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0).collect();
    let frame = (rate as usize * FRAME_MS as usize / 1000).max(1);
    samples.chunks(frame).filter(|part| part.len() * 2 >= frame).map(|part| tone(part, rate)).collect()
}

fn tone(frame: &[f32], rate: u32) -> Tone {
    let energy = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
    let db = 10.0 * energy.max(1e-12).log10();
    let level = ((db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0.0, 1.0);
    let crossings = frame.windows(2).filter(|pair| (pair[0] >= 0.0) != (pair[1] >= 0.0)).count();
    // A crossing every other sample is the most a signal has; a third of that is already bright.
    let brightness = (crossings as f32 / frame.len().max(1) as f32 * 3.0).clamp(0.0, 1.0);
    let pitch = if level >= VOICED_LEVEL { pitch(frame, rate, energy) } else { 0.0 };
    Tone { level, pitch, brightness }
}

/// The period at which the frame is most like itself (normalized autocorrelation), as a pitch.
fn pitch(frame: &[f32], rate: u32, energy: f32) -> f32 {
    let shortest = (rate as f32 / HIGHEST_PITCH).floor() as usize;
    let longest = ((rate as f32 / LOWEST_PITCH).ceil() as usize).min(frame.len() / 2);
    if shortest == 0 || shortest >= longest || energy <= 0.0 {
        return 0.0;
    }
    let alike: Vec<(usize, f32)> = (shortest..=longest)
        .map(|lag| {
            let overlap = frame.len() - lag;
            let sum: f32 = frame[..overlap].iter().zip(&frame[lag..]).map(|(a, b)| a * b).sum();
            (lag, sum / overlap as f32 / energy)
        })
        .collect();
    let most = alike.iter().map(|(_, value)| *value).fold(0.0_f32, f32::max);
    if most < PERIODIC {
        return 0.0;
    }
    // Two periods are as alike as one: the shortest period that is nearly the most alike is the
    // pitch, not an octave below it.
    let Some(mut at) = alike.iter().position(|(_, value)| *value >= most * 0.9) else { return 0.0 };
    // From there up to the top of that peak.
    while at + 1 < alike.len() && alike[at + 1].1 > alike[at].1 {
        at += 1;
    }
    rate as f32 / alike[at].0 as f32
}

/// What the avatar is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// No conversation is ready.
    Idle,
    Listening,
    Thinking,
    Speaking,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Listening => "listening",
            Phase::Thinking => "thinking",
            Phase::Speaking => "speaking",
        }
    }
}

/// What happens to the conversation, as the avatar hears it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Happening {
    Ready,
    /// The user started speaking.
    UserSpeaking,
    /// The service started an answer.
    Answering,
    /// The user ended a turn: the service is to answer it.
    TurnEnded,
    /// Audio of the answer came from the service (it may not be playing yet).
    AudioCame,
    /// Words of the answer, as it is spoken.
    Transcript(String),
    /// The service finished sending an answer (it may still be playing). It may be an earlier
    /// answer's that ends late, after the next one started.
    AnswerDone,
    /// The user stopped the answer.
    Stopped,
    /// This much of the answer was played: its tone, or none while the avatar is off and the
    /// tone is not measured.
    Played(Vec<Tone>),
    /// No answer audio played for a while, or it was stopped.
    Quiet,
    Closed,
}

/// The cues of one conversation, as pure state: [`Cues::hear`] answers the notice to send, if the
/// avatar changes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CueState {
    phase: Phase,
    feeling: Option<(Emotion, f32)>,
    /// Answers the service started and finished: every answer it starts it also finishes, so the
    /// latest one is done once as many finished as started (a service that never says it starts
    /// one, Gemini Live, finishes more).
    started: u64,
    finished: u64,
    /// Audio of the latest answer came: its end is then the end of its audio, not of its sending.
    audio_came: bool,
}

impl Default for CueState {
    fn default() -> Self {
        CueState { phase: Phase::Idle, feeling: None, started: 0, finished: 0, audio_came: false }
    }
}

impl CueState {
    /// The notice for `happening`, or none when the avatar would show the same as before.
    pub(crate) fn hear(&mut self, session_id: u64, happening: Happening) -> Option<Value> {
        // What the avatar shows; the counts behind it are not shown.
        let before = (self.phase, self.feeling);
        let mut tone = Vec::new();
        match happening {
            Happening::Ready => {
                self.phase = Phase::Listening;
                self.feeling = None;
            }
            Happening::UserSpeaking => {
                if self.phase != Phase::Idle {
                    self.phase = Phase::Listening;
                }
            }
            Happening::AudioCame => self.audio_came = true,
            Happening::Stopped => {
                if matches!(self.phase, Phase::Thinking | Phase::Speaking) {
                    self.phase = Phase::Listening;
                }
            }
            Happening::TurnEnded => {
                if self.phase != Phase::Idle {
                    self.phase = Phase::Thinking;
                }
            }
            Happening::Answering => {
                self.started += 1;
                self.audio_came = false;
                if self.phase != Phase::Idle {
                    self.phase = Phase::Thinking;
                    // A new answer starts with no feeling until its words carry one.
                    self.feeling = None;
                }
            }
            Happening::Transcript(text) => {
                if let Some(feeling) = feeling_of(&text) {
                    self.feeling = Some(feeling);
                }
            }
            // The latest answer ended without any audio (a text-only answer, or one cut short):
            // the avatar listens again. An earlier answer's late end, or an answer whose audio
            // came and is still to play, leaves it as it is.
            Happening::AnswerDone => {
                self.finished += 1;
                if self.phase == Phase::Thinking && self.finished >= self.started && !self.audio_came {
                    self.phase = Phase::Listening;
                }
            }
            Happening::Played(tones) => {
                if self.phase == Phase::Idle {
                    return None;
                }
                self.phase = Phase::Speaking;
                tone = tones;
            }
            Happening::Quiet => {
                if self.phase == Phase::Speaking {
                    self.phase = Phase::Listening;
                }
            }
            Happening::Closed => *self = CueState::default(),
        }
        (!tone.is_empty() || (self.phase, self.feeling) != before).then(|| self.notice(session_id, &tone))
    }

    fn notice(&self, session_id: u64, tone: &[Tone]) -> Value {
        let round = |value: f32| (f64::from(value) * 1000.0).round() / 1000.0;
        json!({
            "session_id": session_id,
            "state": self.phase.name(),
            "emotion": self.feeling.map(|(emotion, _)| emotion.name()),
            "emotion_weight": self.feeling.map_or(0.0, |(_, weight)| round(weight)),
            "tone": if tone.is_empty() { Value::Null } else { json!({
                "frame_ms": FRAME_MS,
                "level": tone.iter().map(|t| round(t.level)).collect::<Vec<_>>(),
                "pitch": tone.iter().map(|t| (f64::from(t.pitch)).round()).collect::<Vec<_>>(),
                "brightness": tone.iter().map(|t| round(t.brightness)).collect::<Vec<_>>(),
            }) },
        })
    }
}

/// What the cues of one conversation hold between the threads that tell them: the state, when
/// audio last played, and a count that changes whenever the avatar stops speaking, so a tone measured
/// before that is not shown after it.
#[derive(Default)]
struct Shared {
    cues: CueState,
    last_played: Option<Instant>,
    speech_ended: Option<Instant>,
    epoch: u64,
}

impl Shared {
    fn snapshot(&self, session_id: u64, now: Instant) -> Value {
        let mut notice = self.cues.notice(session_id, &[]);
        if let Some(ended) = self.speech_ended {
            notice["elapsed_since_speech_ms"] = json!(now.saturating_duration_since(ended).as_millis());
        }
        notice
    }
}

enum Source<'a> {
    Event,
    Playback(u64, &'a dyn Fn() -> u64),
    Measurement(u64),
}

/// Where the cues go: the core's notice, while the avatar is on.
fn deliver(core: &Weak<Core>, session_id: u64, shared: &Mutex<Shared>, happening: Happening, source: Source<'_>) -> Option<u64> {
    let core = core.upgrade()?;
    publish(shared, session_id, happening, source, |notice| {
        if core.config().read(keys::TALK_AI_AVATAR_OVERLAY) {
            core.notify(NOTICE, notice);
        }
    })
}

fn publish(shared: &Mutex<Shared>, session_id: u64, happening: Happening, source: Source<'_>, send: impl FnOnce(Value)) -> Option<u64> {
    // Serialize the output with the transition. A stop cannot overtake a measured tone
    // between checking its generation and putting the notice on the core's feed.
    let mut state = shared.lock().unwrap();
    match source {
        Source::Playback(generation, current) => {
            if generation != current() {
                return None;
            }
            state.last_played = Some(Instant::now());
        }
        Source::Measurement(epoch) if epoch != state.epoch => return None,
        _ => {}
    }
    let was = state.cues.phase;
    let notice = state.cues.hear(session_id, happening);
    if was == Phase::Speaking && state.cues.phase != Phase::Speaking {
        state.epoch += 1;
        state.speech_ended = Some(Instant::now());
    }
    if matches!(state.cues.phase, Phase::Speaking | Phase::Idle) {
        state.speech_ended = None;
    }
    if let Some(notice) = notice {
        send(notice);
    }
    Some(state.epoch)
}

/// Audio to measure, with the count of [`Shared`] when it played.
type Measure = (Vec<u8>, u32, u64);
/// How many pieces of audio may wait to be measured; more are not measured (the avatar's mouth
/// misses them), so the audio never waits for the avatar.
const WAITING_MEASURES: usize = 16;

/// The cues of one conversation and where they go. Shared by the conversation's events and the
/// thread that plays its audio. The tone is measured on a thread of its own, so playing the answer
/// never waits for it.
pub(crate) struct Cues {
    session_id: u64,
    core: Weak<Core>,
    shared: Arc<Mutex<Shared>>,
    measure: Mutex<Option<mpsc::SyncSender<Measure>>>,
}

impl Cues {
    pub(crate) fn new(session_id: u64, core: Weak<Core>) -> Cues {
        let shared = Arc::new(Mutex::new(Shared::default()));
        Cues { session_id, core, shared, measure: Mutex::new(None) }
    }

    /// Serialize the initial snapshot with live cues. Never replay a measured tone.
    pub(super) fn show_current(&self) {
        let Some(core) = self.core.upgrade() else { return };
        let state = self.shared.lock().unwrap();
        if state.cues.phase != Phase::Idle && core.config().read(keys::TALK_AI_AVATAR_OVERLAY) {
            core.notify(NOTICE, state.snapshot(self.session_id, Instant::now()));
        }
    }

    pub(crate) fn hear(&self, happening: Happening) {
        deliver(&self.core, self.session_id, &self.shared, happening, Source::Event);
    }

    /// Called while the audio thread waits for audio: a pause long enough ends the speaking.
    pub(crate) fn idle_tick(&self) {
        let quiet = {
            let state = self.shared.lock().unwrap();
            state.cues.phase == Phase::Speaking && state.last_played.is_some_and(|last| last.elapsed() >= SILENCE)
        };
        if quiet {
            self.hear(Happening::Quiet);
        }
    }

    /// What was just played. That the answer speaks is followed at once; its tone is measured on
    /// the measuring thread and comes in notices of at most [`MAX_NOTICE_FRAMES`] frames, only while
    /// the avatar is on and has a model to show.
    pub(crate) fn played(&self, generation: u64, current: impl Fn() -> u64, pcm: &[u8], rate: u32) {
        let Some(epoch) = deliver(&self.core, self.session_id, &self.shared, Happening::Played(Vec::new()), Source::Playback(generation, &current)) else { return };
        let wanted = !pcm.is_empty()
            && self.core.upgrade().is_some_and(|core| {
                core.config().read(keys::TALK_AI_AVATAR_OVERLAY) && !core.config().read(keys::TALK_AI_AVATAR_MODEL).is_empty()
            });
        if !wanted {
            return;
        }
        let mut measure = self.measure.lock().unwrap();
        if measure.is_none() {
            *measure = self.start_measuring();
        }
        if let Some(sender) = measure.as_ref() {
            // Full: this piece goes unmeasured rather than holding up the audio.
            let _ = sender.try_send((pcm.to_vec(), rate, epoch));
        }
    }

    /// The measuring thread. It ends when the conversation's cues go (the sender with them).
    fn start_measuring(&self) -> Option<mpsc::SyncSender<Measure>> {
        let (sender, pieces) = mpsc::sync_channel::<Measure>(WAITING_MEASURES);
        let (core, session_id, shared) = (self.core.clone(), self.session_id, Arc::clone(&self.shared));
        std::thread::Builder::new()
            .name("talk-ai-avatar-tone".into())
            .spawn(move || {
                for (pcm, rate, epoch) in pieces {
                    for part in tones(&pcm, rate).chunks(MAX_NOTICE_FRAMES) {
                        deliver(&core, session_id, &shared, Happening::Played(part.to_vec()), Source::Measurement(epoch));
                    }
                }
            })
            .ok()
            .map(|_| sender)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabling_after_speech_keeps_the_age_until_the_next_playback() {
        let shared = Mutex::new(Shared::default());
        let hear = |event| publish(&shared, 1, event, Source::Event, |_| {});
        hear(Happening::Ready);
        hear(Happening::Played(vec![]));
        hear(Happening::Quiet);
        let ended = shared.lock().unwrap().speech_ended.unwrap();
        let snapshot = |ms| shared.lock().unwrap().snapshot(1, ended + Duration::from_millis(ms));
        assert_eq!(snapshot(3000)["elapsed_since_speech_ms"], 3000);
        hear(Happening::UserSpeaking);
        assert_eq!(snapshot(6000)["elapsed_since_speech_ms"], 6000);
        hear(Happening::TurnEnded);
        assert_eq!(snapshot(6100)["state"], "thinking");
        hear(Happening::Played(vec![]));
        assert!(snapshot(6200).get("elapsed_since_speech_ms").is_none());
    }

    #[test]
    fn a_stop_cannot_overtake_publication_or_be_undone_by_a_late_measurement() {
        let shared = Mutex::new(Shared::default());
        publish(&shared, 1, Happening::Ready, Source::Event, |_| {});
        let epoch = publish(&shared, 1, Happening::Played(vec![]), Source::Playback(0, &|| 0), |notice| {
            assert!(shared.try_lock().is_err());
            assert_eq!(notice["state"], "speaking");
        });
        publish(&shared, 1, Happening::Stopped, Source::Event, |notice| assert_eq!(notice["state"], "listening"));
        let late = Happening::Played(vec![Tone { level: 1., pitch: 180., brightness: 0. }]);
        assert_eq!(publish(&shared, 1, late, Source::Measurement(epoch.unwrap()), |_| panic!("late tone")), None);
    }

    #[test]
    fn a_cancelled_write_cannot_restart_speech_but_the_next_generation_can() {
        let shared = Mutex::new(Shared::default());
        publish(&shared, 1, Happening::Ready, Source::Event, |_| {});
        let current = || {
            assert!(shared.try_lock().is_err());
            1
        };
        let played = || Happening::Played(vec![]);
        assert_eq!(publish(&shared, 1, played(), Source::Playback(0, &current), |_| panic!("cancelled")), None);
        assert!(shared.lock().unwrap().last_played.is_none());
        assert!(publish(&shared, 1, played(), Source::Playback(1, &current), |n| assert_eq!(n["state"], "speaking")).is_some());
    }

    fn sine(hz: f32, amplitude: f32, ms: u32, rate: u32) -> Vec<u8> {
        let count = (rate * ms / 1000) as usize;
        (0..count)
            .flat_map(|n| {
                let value = (amplitude * (2.0 * std::f32::consts::PI * hz * n as f32 / rate as f32).sin() * 32767.0) as i16;
                value.to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn the_last_emoji_of_the_palette_or_of_every_day_gives_the_feeling() {
        assert_eq!(feeling_of("こんにちは😆"), Some((Emotion::Happy, 1.0)));
        assert_eq!(feeling_of("😆うれしい、でも😭"), Some((Emotion::Sad, 1.0)));
        assert_eq!(feeling_of("Wow 😲!"), Some((Emotion::Surprised, 0.9)));
        assert_eq!(feeling_of("Oh no 😢"), Some((Emotion::Sad, 0.8)));
        // A sound or a way of speaking is not a feeling, and plain words have none.
        assert_eq!(feeling_of("👂ねえ⏸️聞いて📞"), None);
        assert_eq!(feeling_of("ふつうの返事です。"), None);
        assert_eq!(feeling_of(""), None);
    }

    #[test]
    fn a_longer_emoji_wins_over_the_one_it_starts_with_and_selectors_do_not_matter() {
        // 😮‍💨 (a sigh) starts with 😮 (a gasp).
        assert_eq!(feeling_of("はあ😮‍💨"), Some((Emotion::Relaxed, 0.5)));
        assert_eq!(feeling_of("えっ😮"), Some((Emotion::Surprised, 0.7)));
        // A variation selector after a match is passed over.
        assert_eq!(feeling_of("😊\u{fe0f}"), Some((Emotion::Happy, 0.8)));
    }

    #[test]
    fn every_emoji_has_one_feeling_with_a_weight_from_zero_to_one() {
        let all: Vec<_> = IRODORI.iter().chain(EVERYDAY).collect();
        for (index, (emoji, emotion, weight)) in all.iter().enumerate() {
            assert!(*weight > 0.0 && *weight <= 1.0, "{emoji}");
            assert!(!all[index + 1..].iter().any(|(other, ..)| other == emoji), "{emoji} twice");
            assert_eq!(feeling_of(emoji), Some((*emotion, *weight)), "{emoji}");
        }
    }

    #[test]
    fn a_voiced_tone_has_its_pitch_and_silence_has_none() {
        let rate = 24_000;
        let voiced = tones(&sine(200.0, 0.3, 120, rate), rate);
        assert_eq!(voiced.len(), 3);
        for tone in &voiced {
            assert!((tone.pitch - 200.0).abs() < 8.0, "{tone:?}");
            assert!(tone.level > 0.5 && tone.level <= 1.0, "{tone:?}");
        }
        let silence = tones(&vec![0; 2 * 960], rate);
        assert_eq!(silence, vec![Tone { level: 0.0, pitch: 0.0, brightness: 0.0 }]);
        // Louder is a higher level; a higher sound is brighter.
        let quiet = tones(&sine(200.0, 0.02, 40, rate), rate)[0];
        assert!(quiet.level < voiced[0].level);
        let high = tones(&sine(2000.0, 0.3, 40, rate), rate)[0];
        assert!(high.brightness > voiced[0].brightness);
        // Half a frame or more at the end counts; less is left.
        assert_eq!(tones(&sine(200.0, 0.3, 60, rate), rate).len(), 2);
        assert_eq!(tones(&sine(200.0, 0.3, 50, rate), rate).len(), 1);
        assert!(tones(&[], rate).is_empty());
    }

    #[test]
    fn the_avatar_listens_thinks_speaks_and_listens_again() {
        let mut cues = CueState::default();
        let state = |notice: Option<Value>| notice.map(|n| n["state"].as_str().unwrap().to_owned());
        // Nothing shows before the conversation is ready.
        assert_eq!(cues.hear(1, Happening::UserSpeaking), None);
        assert_eq!(cues.hear(1, Happening::Played(vec![Tone { level: 0.5, pitch: 0.0, brightness: 0.0 }])), None);
        assert_eq!(state(cues.hear(1, Happening::Ready)), Some("listening".into()));
        assert_eq!(cues.hear(1, Happening::UserSpeaking), None, "the same as before");
        assert_eq!(state(cues.hear(1, Happening::Answering)), Some("thinking".into()));
        let spoken = cues.hear(1, Happening::Played(vec![Tone { level: 0.5, pitch: 180.4, brightness: 0.25 }])).unwrap();
        assert_eq!(spoken["state"], "speaking");
        assert_eq!(spoken["tone"], json!({ "frame_ms": 40, "level": [0.5], "pitch": [180.0], "brightness": [0.25] }));
        assert_eq!(state(cues.hear(1, Happening::Quiet)), Some("listening".into()));
        assert_eq!(cues.hear(1, Happening::Quiet), None);
        // Audio played while the avatar is off says it speaks, without a tone.
        cues.hear(1, Happening::AnswerDone);
        cues.hear(1, Happening::Answering);
        let quiet = cues.hear(1, Happening::Played(Vec::new())).unwrap();
        assert_eq!((quiet["state"].as_str(), quiet["tone"].is_null()), (Some("speaking"), true));
        assert_eq!(cues.hear(1, Happening::Played(Vec::new())), None, "the same as before");
        cues.hear(1, Happening::AnswerDone);
        cues.hear(1, Happening::Quiet);
        // An answer that ends before any audio came leaves the avatar listening; one that played
        // keeps speaking until the audio pauses.
        cues.hear(1, Happening::Answering);
        assert_eq!(state(cues.hear(1, Happening::AnswerDone)), Some("listening".into()));
        cues.hear(1, Happening::Answering);
        cues.hear(1, Happening::Played(vec![Tone { level: 0.5, pitch: 0.0, brightness: 0.0 }]));
        assert_eq!(cues.hear(1, Happening::AnswerDone), None);
        cues.hear(1, Happening::Quiet);
        // Audio that came and waits to play: the end of its sending does not end the thinking.
        cues.hear(1, Happening::Answering);
        cues.hear(1, Happening::AudioCame);
        assert_eq!(cues.hear(1, Happening::AnswerDone), None);
        assert_eq!(state(cues.hear(1, Happening::Played(Vec::new()))), Some("speaking".into()));
        cues.hear(1, Happening::Quiet);
        // An earlier answer that ends late (it was cut, and the next started) does not end the
        // next one's thinking; the next one's own end does.
        cues.hear(1, Happening::Answering);
        cues.hear(1, Happening::Stopped);
        cues.hear(1, Happening::Answering);
        assert_eq!(cues.hear(1, Happening::AnswerDone), None, "the cut answer's late end");
        assert_eq!(state(cues.hear(1, Happening::AnswerDone)), Some("listening".into()));
        // The user's own end of a turn thinks; stopping the answer listens again.
        cues.hear(1, Happening::TurnEnded);
        assert_eq!(state(cues.hear(1, Happening::Stopped)), Some("listening".into()));
        let closed = cues.hear(1, Happening::Closed).unwrap();
        assert_eq!((closed["state"].as_str(), closed["tone"].is_null()), (Some("idle"), true));
    }

    #[test]
    fn the_feeling_of_an_answer_lasts_until_the_next_answer() {
        let mut cues = CueState::default();
        cues.hear(7, Happening::Ready);
        cues.hear(7, Happening::Answering);
        let felt = cues.hear(7, Happening::Transcript("やったね😆".into())).unwrap();
        assert_eq!((felt["session_id"].as_u64(), felt["emotion"].as_str(), felt["emotion_weight"].as_f64()), (Some(7), Some("happy"), Some(1.0)));
        // Words without an emoji keep it; the same feeling again says nothing new.
        assert_eq!(cues.hear(7, Happening::Transcript("それでね".into())), None);
        assert_eq!(cues.hear(7, Happening::Transcript("😆".into())), None);
        let tone = cues.hear(7, Happening::Played(vec![Tone { level: 0.4, pitch: 0.0, brightness: 0.1 }])).unwrap();
        assert_eq!(tone["emotion"], "happy");
        cues.hear(7, Happening::Quiet);
        let next = cues.hear(7, Happening::Answering).unwrap();
        assert_eq!((next["emotion"].clone(), next["emotion_weight"].clone()), (Value::Null, json!(0.0)));
    }
}
