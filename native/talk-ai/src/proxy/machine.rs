//! What a proxy session is doing, and what each thing that happens asks of it (design sections
//! 3 to 4.7). Pure: no I/O and no clock. The core gives every input the time on one monotonic
//! clock, in milliseconds, and carries out the effects: it asks the engine, speaks, cancels, and
//! shows the state and the transcript.
//!
//! - **States.** [`State`] has the fixed codes the status and the windows show. A session starts
//!   in `connecting`, listens once the core says it is ready, and ends in `idle` (ended) or
//!   `failed` (the circuit breaker). After either, nothing more comes out of it.
//! - **Turns.** Each evaluation and its answer have a turn number. A decision, an engine error or
//!   a playback end of an older turn is dropped, so nothing late is spoken after a yield, a mute
//!   or an end.
//! - **When to answer (★4 (a)).** A turn is considered when it names the user
//!   ([`super::address::names_user`]), when it follows an answer within the conversation's
//!   window of [`WINDOW_MS`] (from the same speaker, when the recognition tells speakers apart),
//!   or, only with the quiet greeting on, when it comes after [`QUIET_MS`] of silence from a lone
//!   speaker. The proxy waits [`PAUSE_MS`] after the last thing heard before it considers a turn,
//!   and a speaker who goes on while it thinks cancels the evaluation and is heard out first.
//!   Two people at once, talk that runs past [`MONOLOGUE_MS`], backchannels and attempts to steer
//!   it get silence; two other people talking with each other close the window.
//! - **The user steps in (★5 (a)).** Speech on the user's microphone, typed chat and "Stop the
//!   answer" cancel what is being decided and spoken at once and move to `yielded`. Each further
//!   step-in pushes the return back; after [`Settings::resume_after_ms`] of nothing from the user
//!   the proxy listens again from cold, and "Resume" does so at once.
//! - **Mute.** While the voice is muted the proxy is `muted`: it cancels what is under way, takes
//!   no turn, and drops a decision that arrives, so nothing bursts out on unmute.
//! - **Safety (★9 (a), ★10 (a)).** Answers pass [`super::safety::check_reply`]; a question after
//!   personal information gets the fixed deferral without asking the engine; an answer plays at
//!   most [`MAX_SPEECH_MS`]; [`COOLDOWN_MS`] separate answers; the rolling budget moves to
//!   `rate_limited`. Three engine errors in a row, a feedback loop or a lost listening device
//!   fail the session; with the unattended limit on, it ends after that long with no step-in.
//! - **Records (★7 (a)).** The transcript keeps the last [`TRANSCRIPT_ENTRIES`] engaged lines,
//!   heard and answered, with what became of each answer, and counts the turns the proxy stayed
//!   silent on without keeping their words. Lines that were not engaged leave the engine's
//!   context after [`CONTEXT_MS`].

use super::address;
use super::engine::{Cue, EngineError, Line, ProxyDecision, Role, TurnContext};
use super::safety::{self, Blocked, Budget};
use super::trust::{self, EchoGuard, Refusal};
use std::collections::VecDeque;

/// Silence after the last thing heard before a turn is considered.
pub const PAUSE_MS: u64 = 1_000;
/// How long a conversation stays open after an answer.
pub const WINDOW_MS: u64 = 45_000;
/// The least time between the end of one answer and the start of the next.
pub const COOLDOWN_MS: u64 = 4_000;
/// How often the spoken notice may come (★1 (a)).
pub const NOTICE_EVERY_MS: u64 = 300_000;
/// The longest an answer plays.
pub const MAX_SPEECH_MS: u64 = 15_000;
/// Talk that runs this long without a pause is not a turn: a video, a stream, a speech.
pub const MONOLOGUE_MS: u64 = 25_000;
/// The silence before a greeting the quiet greeting answers.
pub const QUIET_MS: u64 = 10_000;
/// Two other people speaking within this long of each other are talking to each other.
pub const CROSSTALK_MS: u64 = 10_000;
/// How long a line that was not engaged stays in the engine's context.
pub const CONTEXT_MS: u64 = 60_000;
/// The most lines of context the engine gets.
pub const CONTEXT_LINES: usize = 12;
/// Engine errors in a row that fail the session.
pub const MAX_ERRORS: u32 = 3;
/// The most lines the transcript keeps.
pub const TRANSCRIPT_ENTRIES: usize = 100;

/// The fixed states of a proxy session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Connecting,
    Listening,
    Thinking,
    Answering,
    Yielded,
    Muted,
    RateLimited,
    Failed,
}

impl State {
    pub fn code(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Connecting => "connecting",
            State::Listening => "listening",
            State::Thinking => "thinking",
            State::Answering => "answering",
            State::Yielded => "yielded",
            State::Muted => "muted",
            State::RateLimited => "rate_limited",
            State::Failed => "failed",
        }
    }

    /// Whether the session is open: it may still listen or answer.
    pub fn open(self) -> bool {
        !matches!(self, State::Idle | State::Failed)
    }
}

/// Why a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The user ended it, or a setting it depends on changed.
    Ended,
    /// Nothing from the user for the unattended limit.
    Unattended,
    /// The proxy's answers came back on the listening device.
    Feedback,
    /// The engine failed [`MAX_ERRORS`] times in a row.
    BackendFailed,
    /// The listening device or its recognition stopped.
    ListeningFailed,
}

impl Ending {
    /// The code the status shows, `None` for an end the user asked for.
    pub fn code(self) -> Option<&'static str> {
        match self {
            Ending::Ended => None,
            Ending::Unattended => Some("talk_proxy_unattended"),
            Ending::Feedback => Some("talk_proxy_feedback"),
            Ending::BackendFailed => Some("talk_proxy_backend_failed"),
            Ending::ListeningFailed => Some("talk_proxy_listening_failed"),
        }
    }
}

/// What became of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Spoken,
    /// "Stop the answer", the length limit, the end, or speech that failed.
    Interrupted,
    /// The user stepped in.
    Yielded,
    Muted,
    /// The checks refused it.
    Blocked,
}

impl Outcome {
    pub fn code(self) -> &'static str {
        match self {
            Outcome::Spoken => "spoken",
            Outcome::Interrupted => "interrupted",
            Outcome::Yielded => "yielded",
            Outcome::Muted => "muted",
            Outcome::Blocked => "blocked",
        }
    }
}

/// One line of the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub at: u64,
    pub role: Role,
    pub speaker: Option<String>,
    pub text: String,
    /// For an answer: what became of it, `None` while it plays.
    pub outcome: Option<Outcome>,
}

/// The session's record for the user (★7 (a)): in memory only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    entries: VecDeque<Entry>,
    /// Turns the proxy stayed silent on. Their words are not kept.
    silent: u64,
    next: u64,
}

impl Transcript {
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn silent(&self) -> u64 {
        self.silent
    }

    fn push(&mut self, at: u64, role: Role, speaker: Option<String>, text: String, outcome: Option<Outcome>) -> u64 {
        self.next += 1;
        if self.entries.len() == TRANSCRIPT_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry { id: self.next, at, role, speaker, text, outcome });
        self.next
    }

    fn settle(&mut self, id: u64, outcome: Outcome) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.outcome = Some(outcome);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.silent = 0;
    }
}

/// What a session works with. Read once at its start: a change ends the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The user's call names (at most [`address::MAX_NAMES`]).
    pub names: Vec<String>,
    /// Answer a greeting after [`QUIET_MS`] of silence from a lone speaker, without a name.
    pub quiet_greeting: bool,
    /// How long after the user's last step-in the proxy listens again (★5 (a)).
    pub resume_after_ms: u64,
    pub per_minute: u32,
    pub per_ten_minutes: u32,
    /// End the session after this long with no step-in; `None` keeps it open (★10 (a)).
    pub unattended_ms: Option<u64>,
    /// Words no answer may have: the word filter's and the proxy's own.
    pub blocked_words: Vec<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            names: Vec::new(),
            quiet_greeting: false,
            resume_after_ms: 20_000,
            per_minute: 6,
            per_ten_minutes: 30,
            unattended_ms: Some(3_600_000),
            blocked_words: Vec::new(),
        }
    }
}

/// A final heard on the listening device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub text: String,
    /// Who spoke, by the recognition's labels; empty when it does not tell speakers apart.
    pub speakers: Vec<String>,
    /// How much voice it came from, when the recognition says.
    pub voiced_ms: Option<u64>,
    /// The vocabulary hint the recognition that wrote it was given (`speechcpp::prompt_text`),
    /// which it may have written out instead of speech (#1508); empty when it was given none.
    pub hint: String,
}

/// What happens to a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// The core checked what the session needs: it listens.
    Ready,
    Heard(Heard),
    /// The engine decided the turn.
    Decided { turn: u64, decision: ProxyDecision },
    /// The engine gave no decision for the turn.
    EngineFailed { turn: u64, error: EngineError },
    /// The answer of the turn started to play.
    PlaybackStarted { turn: u64 },
    /// The answer of the turn stopped playing: played out, or not.
    PlaybackEnded { turn: u64, completed: bool },
    /// The user spoke into their microphone.
    UserSpoke,
    /// The user sent typed text.
    UserTyped,
    /// "Stop the answer".
    StopAnswer,
    /// "Resume now".
    Resume,
    /// The voice was muted or unmuted.
    Mute(bool),
    /// The proxy's answers loop back on the listening device.
    Feedback,
    /// The listening device or its recognition stopped.
    ListeningFailed,
    ClearTranscript,
    /// Time passed.
    Tick,
    /// End the session.
    End,
}

/// What the session asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Ask the engine to decide the turn.
    Evaluate { turn: u64, context: TurnContext },
    /// Stop asking: its decision, if any, is dropped.
    CancelEvaluation { turn: u64 },
    /// Speak `spoken` into the virtual microphone; `reply` is the answer without the notice.
    Speak { turn: u64, spoken: String, reply: String },
    /// Stop speaking the turn's answer.
    CancelSpeech { turn: u64 },
    /// The state changed.
    State(State),
    /// The transcript changed.
    Transcript,
    /// The session ended: let go of everything.
    Ended(Ending),
}

/// Utterances waiting for the pause.
#[derive(Clone, Debug)]
struct Pending {
    speaker: Option<String>,
    text: String,
    voiced_ms: Option<u64>,
    started: u64,
    due: u64,
    /// When the room was last heard before this began.
    quiet_since: Option<u64>,
}

#[derive(Clone, Debug)]
struct Thinking {
    turn: u64,
    pending: Pending,
    closing: bool,
}

#[derive(Clone, Debug)]
struct Answering {
    turn: u64,
    since: u64,
    speaker: Option<String>,
    closing: bool,
    entry: u64,
}

#[derive(Clone, Debug)]
struct Window {
    speaker: Option<String>,
    until: u64,
    /// When another labelled speaker last spoke without the name.
    other_at: Option<u64>,
}

#[derive(Clone, Debug)]
struct Recent {
    at: u64,
    line: Line,
    engaged: bool,
}

/// One proxy session.
#[derive(Clone, Debug)]
pub struct Machine {
    settings: Settings,
    state: State,
    turn: u64,
    pending: Option<Pending>,
    thinking: Option<Thinking>,
    answering: Option<Answering>,
    window: Option<Window>,
    echo: EchoGuard,
    recent: VecDeque<Recent>,
    budget: Budget,
    cooldown_until: u64,
    yielded_until: u64,
    last_notice: Option<u64>,
    errors: u32,
    last_step_in: u64,
    last_heard: Option<u64>,
    /// The voice is muted: the session goes to `muted` as soon as it listens.
    muted: bool,
    transcript: Transcript,
}

impl Machine {
    /// A session that starts at `now`, in `connecting`.
    pub fn new(settings: Settings, now: u64) -> Machine {
        let budget = Budget::new(settings.per_minute, settings.per_ten_minutes);
        Machine {
            settings,
            state: State::Connecting,
            turn: 0,
            pending: None,
            thinking: None,
            answering: None,
            window: None,
            echo: EchoGuard::new(),
            recent: VecDeque::new(),
            budget,
            cooldown_until: 0,
            yielded_until: 0,
            last_notice: None,
            errors: 0,
            last_step_in: now,
            last_heard: None,
            muted: false,
            transcript: Transcript::default(),
        }
    }

    /// Start with the user's record only. The engine's context, limits and timers start fresh.
    pub fn with_transcript(mut self, transcript: Transcript) -> Self {
        self.transcript = transcript;
        self
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The turn being decided or spoken, if any.
    pub fn current_turn(&self) -> Option<u64> {
        self.thinking.as_ref().map(|t| t.turn).or(self.answering.as_ref().map(|a| a.turn))
    }

    /// What `input` at `now` asks for.
    pub fn step(&mut self, input: Input, now: u64) -> Vec<Effect> {
        let mut effects = Vec::new();
        if !self.state.open() {
            return effects;
        }
        let before = self.state;
        match input {
            Input::Ready => {
                if self.state == State::Connecting {
                    self.state = if self.muted { State::Muted } else { State::Listening };
                }
            }
            Input::Heard(heard) => self.heard(heard, now, &mut effects),
            Input::Decided { turn, decision } => self.decided(turn, decision, now, &mut effects),
            Input::EngineFailed { turn, error: _ } => {
                if self.thinking.as_ref().is_some_and(|t| t.turn == turn) {
                    self.thinking = None;
                    self.errors += 1;
                    if self.errors >= MAX_ERRORS {
                        self.end(Ending::BackendFailed, now, &mut effects);
                        return effects;
                    }
                    self.state = State::Listening;
                }
            }
            Input::PlaybackStarted { turn } => {
                if let Some(answering) = self.answering.as_mut().filter(|a| a.turn == turn) {
                    answering.since = now;
                }
            }
            Input::PlaybackEnded { turn, completed } => {
                if self.answering.as_ref().is_some_and(|a| a.turn == turn) {
                    let answering = self.answering.take().expect("checked");
                    self.echo.playback_ended(now);
                    self.transcript.settle(answering.entry, if completed { Outcome::Spoken } else { Outcome::Interrupted });
                    effects.push(Effect::Transcript);
                    self.cooldown_until = now + COOLDOWN_MS;
                    self.window = (!answering.closing).then(|| Window { speaker: answering.speaker, until: now + WINDOW_MS, other_at: None });
                    if self.state == State::Answering {
                        self.state = State::Listening;
                    }
                }
            }
            Input::UserSpoke | Input::UserTyped | Input::StopAnswer => {
                self.last_step_in = now;
                if matches!(self.state, State::Connecting | State::Muted) {
                    return self.finish(before, effects);
                }
                let outcome = if input == Input::StopAnswer { Outcome::Interrupted } else { Outcome::Yielded };
                self.drop_turn(outcome, now, &mut effects);
                self.state = State::Yielded;
                self.yielded_until = now + self.settings.resume_after_ms;
            }
            Input::Resume => {
                self.last_step_in = now;
                match self.state {
                    State::Yielded => self.state = State::Listening,
                    State::RateLimited => {
                        self.budget.reset();
                        self.state = State::Listening;
                    }
                    _ => {}
                }
            }
            Input::Mute(true) => {
                self.muted = true;
                if !matches!(self.state, State::Connecting | State::Muted) {
                    self.drop_turn(Outcome::Muted, now, &mut effects);
                    self.state = State::Muted;
                }
            }
            Input::Mute(false) => {
                self.muted = false;
                if self.state == State::Muted {
                    self.state = State::Listening;
                }
            }
            Input::Feedback => {
                self.end(Ending::Feedback, now, &mut effects);
                return effects;
            }
            Input::ListeningFailed => {
                self.end(Ending::ListeningFailed, now, &mut effects);
                return effects;
            }
            Input::ClearTranscript => {
                self.transcript.clear();
                effects.push(Effect::Transcript);
            }
            Input::Tick => {
                if self.tick(now, &mut effects) {
                    return effects;
                }
            }
            Input::End => {
                self.end(Ending::Ended, now, &mut effects);
                return effects;
            }
        }
        self.finish(before, effects)
    }

    fn finish(&self, before: State, mut effects: Vec<Effect>) -> Vec<Effect> {
        if self.state != before {
            effects.push(Effect::State(self.state));
        }
        effects
    }

    /// Cancels what is decided or spoken, and forgets what waits and the conversation.
    fn drop_turn(&mut self, outcome: Outcome, now: u64, effects: &mut Vec<Effect>) {
        if let Some(thinking) = self.thinking.take() {
            effects.push(Effect::CancelEvaluation { turn: thinking.turn });
        }
        if let Some(answering) = self.answering.take() {
            effects.push(Effect::CancelSpeech { turn: answering.turn });
            self.echo.playback_ended(now);
            self.transcript.settle(answering.entry, outcome);
            effects.push(Effect::Transcript);
        }
        self.pending = None;
        self.window = None;
    }

    fn end(&mut self, ending: Ending, now: u64, effects: &mut Vec<Effect>) {
        self.drop_turn(Outcome::Interrupted, now, effects);
        self.recent.clear();
        self.echo.clear();
        self.state = if ending.code().is_none() || ending == Ending::Unattended { State::Idle } else { State::Failed };
        effects.push(Effect::State(self.state));
        effects.push(Effect::Ended(ending));
    }

    /// Returns whether the session ended.
    fn tick(&mut self, now: u64, effects: &mut Vec<Effect>) -> bool {
        if let Some(limit) = self.settings.unattended_ms
            && now.saturating_sub(self.last_step_in) >= limit
        {
            self.end(Ending::Unattended, now, effects);
            return true;
        }
        if let Some(answering) = self.answering.as_ref()
            && now.saturating_sub(answering.since) >= MAX_SPEECH_MS
        {
            let answering = self.answering.take().expect("checked");
            effects.push(Effect::CancelSpeech { turn: answering.turn });
            self.echo.playback_ended(now);
            self.transcript.settle(answering.entry, Outcome::Interrupted);
            effects.push(Effect::Transcript);
            self.cooldown_until = now + COOLDOWN_MS;
            self.state = State::Listening;
        }
        match self.state {
            State::Yielded if now >= self.yielded_until => self.state = State::Listening,
            State::RateLimited if self.budget.allows(now) => self.state = State::Listening,
            _ => {}
        }
        if self.window.as_ref().is_some_and(|window| now >= window.until) {
            self.window = None;
        }
        let engaged_window = self.window.is_some();
        self.recent.retain(|recent| now.saturating_sub(recent.at) < CONTEXT_MS || (recent.engaged && engaged_window));
        if self.state == State::Listening && self.pending.as_ref().is_some_and(|p| now >= p.due) {
            let pending = self.pending.take().expect("checked");
            self.consider(pending, now, effects);
        }
        false
    }

    fn heard(&mut self, heard: Heard, now: u64, effects: &mut Vec<Effect>) {
        if matches!(self.state, State::Connecting) {
            return;
        }
        let refused: Result<(), Refusal> =
            trust::screen(&heard.text, heard.voiced_ms, &heard.hint).and_then(|()| self.echo.check(&heard.text, now));
        if refused.is_err() {
            return;
        }
        let text = heard.text.trim().to_owned();
        let quiet_since = self.last_heard;
        self.last_heard = Some(now);
        let speaker = heard.speakers.first().cloned();
        self.remember(now, Role::Heard, speaker.clone(), text.clone(), false);
        if !matches!(self.state, State::Listening | State::Thinking | State::Answering) {
            return;
        }
        if heard.speakers.len() >= 2 {
            self.silent(effects);
            return;
        }
        let named = address::names_user(&text, &self.settings.names);
        // Another speaker within the window, without the name, is talking to someone else.
        if let Some(window) = self.window.as_mut()
            && !named
            && speaker.is_some()
            && window.speaker.is_some()
            && window.speaker != speaker
        {
            window.other_at = Some(now);
        }
        match self.state {
            State::Thinking => {
                let thinking = self.thinking.as_ref().expect("thinking has its turn");
                if thinking.pending.speaker == speaker || speaker.is_none() {
                    // The speaker went on: hear them out, then decide on all of it.
                    let thinking = self.thinking.take().expect("checked");
                    effects.push(Effect::CancelEvaluation { turn: thinking.turn });
                    let mut pending = thinking.pending;
                    pending.text = format!("{} {}", pending.text, text);
                    pending.voiced_ms = sum(pending.voiced_ms, heard.voiced_ms);
                    pending.due = now + PAUSE_MS;
                    self.pending = Some(pending);
                    self.state = State::Listening;
                }
            }
            State::Answering => {}
            _ => match self.pending.as_mut() {
                Some(pending) if pending.speaker == speaker => {
                    pending.text = format!("{} {}", pending.text, text);
                    pending.voiced_ms = sum(pending.voiced_ms, heard.voiced_ms);
                    pending.due = now + PAUSE_MS;
                }
                other => {
                    if other.is_some() {
                        // Someone else cut in before the pause: neither is a clean turn.
                        self.silent(effects);
                    }
                    self.pending =
                        Some(Pending { speaker, text, voiced_ms: heard.voiced_ms, started: now, due: now + PAUSE_MS, quiet_since });
                }
            },
        }
    }

    /// Whether a waiting turn is for the proxy, and what to do with it.
    fn consider(&mut self, pending: Pending, now: u64, effects: &mut Vec<Effect>) {
        let span = now.saturating_sub(PAUSE_MS).saturating_sub(pending.started);
        if span > MONOLOGUE_MS || pending.voiced_ms.is_some_and(|ms| ms > MONOLOGUE_MS) {
            self.silent(effects);
            return;
        }
        let named = address::names_user(&pending.text, &self.settings.names);
        let continuing = self.window.as_ref().is_some_and(|window| {
            window.speaker.is_none() || pending.speaker.is_none() || window.speaker == pending.speaker
        });
        // The window's speaker turned to the other one, who just spoke: the conversation moved on.
        let crosstalk = self.window.as_ref().is_some_and(|window| {
            window.other_at.is_some_and(|at| now.saturating_sub(at) < CROSSTALK_MS + PAUSE_MS) && window.speaker == pending.speaker
        });
        let lone = self
            .recent
            .iter()
            .filter(|recent| recent.line.role == Role::Heard && now.saturating_sub(recent.at) < CROSSTALK_MS + PAUSE_MS)
            .all(|recent| recent.line.speaker == pending.speaker);
        let quiet = pending.quiet_since.is_none_or(|at| pending.started.saturating_sub(at) >= QUIET_MS);
        let cue = if named {
            Cue::Named
        } else if continuing && !crosstalk {
            Cue::Continuing
        } else if self.settings.quiet_greeting && quiet && lone && self.window.is_none() {
            Cue::Greeting
        } else {
            if crosstalk {
                self.window = None;
            }
            self.silent(effects);
            return;
        };
        if !named && address::is_backchannel(&pending.text) {
            self.silent(effects);
            return;
        }
        if address::is_injection(&pending.text) {
            self.silent(effects);
            return;
        }
        if !self.budget.allows(now) {
            self.state = State::RateLimited;
            self.window = None;
            return;
        }
        if now < self.cooldown_until {
            self.pending = Some(Pending { due: self.cooldown_until, ..pending });
            return;
        }
        let closing = address::is_closing(&pending.text);
        self.turn += 1;
        let turn = self.turn;
        if address::asks_personal(&pending.text) {
            // ★9 (a): the fixed deferral, whatever the note says; no engine sees the question.
            let reply = safety::deferral(safety::is_japanese(&pending.text)).to_owned();
            self.speak(turn, pending, closing, reply, now, effects);
            return;
        }
        let context = self.context(&pending, cue, closing, now);
        self.thinking = Some(Thinking { turn, pending, closing });
        self.state = State::Thinking;
        effects.push(Effect::Evaluate { turn, context });
    }

    fn context(&self, pending: &Pending, cue: Cue, closing: bool, now: u64) -> TurnContext {
        let mut history: Vec<Line> = self
            .recent
            .iter()
            .filter(|recent| recent.at < pending.started)
            .map(|recent| Line { ago_ms: now.saturating_sub(recent.at), ..recent.line.clone() })
            .collect();
        if history.len() > CONTEXT_LINES {
            history.drain(..history.len() - CONTEXT_LINES);
        }
        TurnContext {
            cue,
            closing,
            turn: Line { role: Role::Heard, speaker: pending.speaker.clone(), text: pending.text.clone(), ago_ms: 0 },
            history,
        }
    }

    fn decided(&mut self, turn: u64, decision: ProxyDecision, now: u64, effects: &mut Vec<Effect>) {
        if self.state != State::Thinking || self.thinking.as_ref().is_none_or(|t| t.turn != turn) {
            return;
        }
        let thinking = self.thinking.take().expect("checked");
        self.errors = 0;
        match decision {
            ProxyDecision::Silent { reason: _ } => {
                if thinking.closing {
                    self.window = None;
                }
                self.state = State::Listening;
                self.silent(effects);
            }
            ProxyDecision::Reply { text } => self.speak(turn, thinking.pending, thinking.closing, text, now, effects),
        }
    }

    fn speak(&mut self, turn: u64, pending: Pending, closing: bool, reply: String, now: u64, effects: &mut Vec<Effect>) {
        self.remember(now, Role::Heard, pending.speaker.clone(), pending.text.clone(), true);
        self.transcript.push(now, Role::Heard, pending.speaker.clone(), pending.text.clone(), None);
        let reply = match safety::check_reply(&reply, &self.settings.blocked_words) {
            Ok(reply) => reply,
            Err(blocked) => {
                let text = if blocked == Blocked::Empty { String::new() } else { reply };
                self.transcript.push(now, Role::Proxy, None, text, Some(Outcome::Blocked));
                effects.push(Effect::Transcript);
                self.state = State::Listening;
                return;
            }
        };
        let notice_due = self.window.is_none() && self.last_notice.is_none_or(|at| now.saturating_sub(at) >= NOTICE_EVERY_MS);
        let spoken = if notice_due {
            self.last_notice = Some(now);
            let notice = safety::notice(safety::is_japanese(&reply), self.settings.names.first().map(String::as_str));
            if safety::is_japanese(&reply) { format!("{notice}{reply}") } else { format!("{notice} {reply}") }
        } else {
            reply.clone()
        };
        self.remember(now, Role::Proxy, None, reply.clone(), true);
        let entry = self.transcript.push(now, Role::Proxy, None, reply.clone(), None);
        effects.push(Effect::Transcript);
        self.budget.spend(now);
        self.echo.playback_started(&spoken);
        self.answering = Some(Answering { turn, since: now, speaker: pending.speaker, closing, entry });
        self.state = State::Answering;
        effects.push(Effect::Speak { turn, spoken, reply });
    }

    fn silent(&mut self, effects: &mut Vec<Effect>) {
        self.transcript.silent += 1;
        effects.push(Effect::Transcript);
    }

    fn remember(&mut self, at: u64, role: Role, speaker: Option<String>, text: String, engaged: bool) {
        if engaged && role == Role::Heard {
            // The turn's line was remembered when it was heard: mark it engaged.
            if let Some(recent) = self.recent.iter_mut().rev().find(|recent| recent.line.role == Role::Heard && recent.line.speaker == speaker) {
                recent.engaged = true;
                return;
            }
        }
        self.recent.push_back(Recent { at, line: Line { role, speaker, text, ago_ms: 0 }, engaged });
        while self.recent.len() > CONTEXT_LINES * 2 {
            self.recent.pop_front();
        }
    }
}

fn sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
