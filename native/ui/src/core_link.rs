//! The CPUI screens' link to the core: its state, numbered, and its endpoints.
//!
//! The core runs in the app's process ([`astarot_core::Backend`]). A screen needs two things of
//! it, and [`CoreLink`] holds both:
//!
//! - **The state.** The core numbers every change the windows can see (`astarot_core::ui_snapshot`,
//!   #1352). The link keeps the typed slices of the latest change and its generation, and
//!   remembers the generation each slice last changed at. A screen keeps a [`Watch`] and asks it
//!   once a frame which slices changed since it last asked; it reads again only those.
//! - **The endpoints.** [`CoreLink::request`] sends any endpoint with an id of its own, and the
//!   answer line that repeats the id comes back as a [`Reply`]: the result of a 200, or what the
//!   core refused with (the status and its error code). A screen polls for it once a frame
//!   ([`CoreLink::take_reply`]), usually through a [`RequestSlot`].
//!
//! The core also sends lines nobody asked for by id: its notifications, and refusals of what
//! was sent without one. The link keeps the last of them, numbered, and a screen reads on from
//! the last one it saw ([`CoreLink::pushes_since`]).
//!
//! Making a link starts the core and listens to it. It sends nothing by itself: no request goes
//! out until a caller sends one, and listening reads only the settings the core holds.
//!
//! # Nothing goes back
//!
//! - A change older than the one kept is not taken, so the slices only move forward
//!   (as `src-tauri/src/ui_state.rs` takes them).
//! - A [`RequestSlot`] belongs to one control. Sending from it again gives up the request before,
//!   so the answer to an earlier choice never arrives after the answer to a later one. This is the
//!   matching of request ids `RealtimeController` does for its stop and its caption switch, for
//!   any endpoint.
//! - While a control's slot is pending, the screen keeps what the user chose and does not read the
//!   setting again. The slot remembers a change it passed over meanwhile
//!   ([`RequestSlot::reads_again`]) and asks for the read in the frame its answer is taken, so the
//!   control ends on the core's latest value: after a refusal, and after another writer's change.
//!   A [`Reply`] carries the generation of its line, for a screen that compares it with what it
//!   read.
//! - A slot's request belongs to the link it was sent to. Another link does not answer it, though
//!   both number their requests from one. A slot asked with another link ([`RequestSlot::poll`])
//!   gives its request up on the link it went to and has the control read again, so a screen that
//!   goes on to another link shows that link's value and not the choice left behind.
//! - A [`Watch`] counts in the generations of the link it last asked. Asked with another link, it
//!   names every slice once, as the first time: the two links number their changes apart.
//! - Once the run has ended the link is not ready, whatever the core says after its end. A [`Watch`]
//!   hears the readiness go as a change of the status, whether the core or the end took it away.
//!
//! # Threads and locks
//!
//! The core calls the link on its own threads, one line at a time, while it holds the order of its
//! lines. The link keeps everything under one lock, which it holds for a short time only and never
//! across a call into the core, a wake or a caller's closure. A caller may therefore send from any
//! thread, also from inside [`CoreLink::with_slices`].
//!
//! A lock of the caller's own that its line handler ([`Hooks::line`]) takes is another matter. The
//! core answers the endpoints of `astarot_core::dispatch::IMMEDIATE_ENDPOINTS` (the stops, such as
//! `/run/stop_voice`) inside the call that sends them, on the caller's thread, and whatever their
//! outcome: the line handler runs before the call returns, and a handler that waits for a lock
//! the caller holds never gets it. Release such a lock before sending a request that may be
//! answered at once.
//!
//! Holding it is safe only for a request whose line the handler cannot hear during the call,
//! also when the request fails. That is so for every other endpoint the link sends: the call
//! only puts the request in the core's queue, known to the core or not, or drops it once the run
//! is ending, and a worker of the core answers it later on its own thread. `RealtimeController`
//! sends under its state's lock only such requests (the switches of the recognition, of the
//! microphone's automatic choice and of the caption overlay, and the microphone chosen), from its
//! own calls and from its line handler; it sends its stops (`/run/stop_realtime_asr`,
//! `/run/stop_voice`, `/run/disable_tts`) with the lock released.
//!
//! # A settings page, in a few lines
//!
//! ```no_run
//! use astarot_core::ui_snapshot::Changed;
//! use astarot_ui::core_link::{CoreLink, RequestSlot, Watch, endpoint};
//! use serde_json::json;
//!
//! struct Page {
//!     watch: Watch,
//!     scaling: RequestSlot,
//!     shown: i64,
//!     error: Option<String>,
//! }
//!
//! fn frame(page: &mut Page, link: &CoreLink, chosen: Option<i64>) {
//!     // Once a frame, for everything the page shows.
//!     let changed = page.watch.poll(link);
//!     // The user moved the control: send it, and keep showing what they chose.
//!     if let Some(percent) = chosen {
//!         page.shown = percent;
//!         page.scaling.send(link, &endpoint::set_data("ui_scaling"), Some(&json!(percent)));
//!     }
//!     // The answer to the latest choice only. A refusal leaves the setting as it was.
//!     if let Some(reply) = page.scaling.poll(link) {
//!         page.error = reply.outcome.err().map(|error| error.to_string());
//!     }
//!     // After the slot's `poll`: the setting is read when it changed, but not over a choice whose
//!     // answer is on its way. The slot asks for that read in the frame the answer is taken, and
//!     // in the first frame with another link, where `poll` gave the choice up.
//!     if page.scaling.reads_again(changed.touches(Changed::APPEARANCE)) {
//!         page.shown = link.with_slices(|slices| slices.appearance.ui_scaling);
//!     }
//! }
//! ```

pub mod output;
pub mod talk_ai;
pub mod voice_settings;

pub mod project;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use astarot_core::ui_snapshot::{Changed, Slices, UiChange, UiLine, UiSnapshot};
use astarot_core::{Backend, Options, Sink};
use cpui::Waker;
use serde_json::{Map, Value};

/// What the ids of [`CoreLink::request`] start with. `RealtimeController` names its own requests
/// `cpui-stop-…` and `cpui-overlay-desktop-…`; the link takes neither for one of its own.
pub const REQUEST_ID_PREFIX: &str = "cpui-req-";

/// How an answer line repeats one of the link's ids. Only a line that holds it is parsed.
const REPLY_MARKER: &str = "\"request_id\":\"cpui-req-";

/// The lines of the level meters, sent for every block of sound while a meter runs.
const METER_ENDPOINTS: [&str; 2] = ["/run/check_mic_volume", "/run/check_speaker_volume"];

/// The lines of which only the newest matters, and which are not kept in order: the level of a
/// meter, that the core stopped a volume check by itself, and whether VAD can be used. The last
/// two are no `/run/…` lines, so they would not be kept at all; the first come too often to
/// keep. A screen reads the newest of each with [`CoreLink::latest_push`].
const NEWEST_ONLY: [&str; 5] = [
    "/run/check_mic_volume",
    "/run/check_speaker_volume",
    "/set/disable/check_mic_threshold",
    "/set/disable/check_speaker_threshold",
    "/get/data/vad_available",
];

/// How many of the lines the core sent by itself are kept for the screens to read.
const PUSHES_KEPT: usize = 256;

/// Keep the latest state even after the ordered queue fills up. In particular,
/// the VR page can be switched on long after the overlay announces its layout.
const STATE_LINES: [&str; 4] = [
    "/run/enable_osc_query",
    "/run/steamvr_auto_launch",
    "/run/software_update_info",
    "/run/vr_panel_layout",
];

/// A line the core sent by itself: a notification, or a refusal no request asked for by id.
/// The screens read them in order with [`CoreLink::pushes_since`].
#[derive(Debug, Clone, PartialEq)]
pub struct Push {
    /// Its number among the lines kept, counted up from 1. A screen keeps the last one it read.
    pub seq: u64,
    pub endpoint: String,
    pub status: u16,
    pub result: Value,
}

/// Every part of the state a change can name.
const SLICES: [Changed; 6] = [
    Changed::STATUS,
    Changed::APPEARANCE,
    Changed::COMPANION,
    Changed::QUICK_CHAT,
    Changed::WINDOWS,
    Changed::SETTINGS,
];

/// The names of the endpoints, as `docs/spec/ipc-protocol.md` lists them.
pub mod endpoint {
    /// `/get/data/<name>`: reads a setting or a list.
    pub fn get_data(name: &str) -> String {
        format!("/get/data/{name}")
    }

    /// `/set/data/<name>`: writes a setting.
    pub fn set_data(name: &str) -> String {
        format!("/set/data/{name}")
    }

    /// `/set/enable/<name>` or `/set/disable/<name>`: turns a switch on or off.
    pub fn set_enabled(name: &str, enabled: bool) -> String {
        if enabled {
            format!("/set/enable/{name}")
        } else {
            format!("/set/disable/{name}")
        }
    }

    /// `/run/<name>`: an action.
    pub fn run(name: &str) -> String {
        format!("/run/{name}")
    }
}

/// The link's name for one request ([`CoreLink::request`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(u64);

impl RequestId {
    #[cfg(test)]
    pub(crate) fn for_test(id: u64) -> Self {
        Self(id)
    }

    /// The id as the request line carries it and the answer line repeats it.
    fn wire(self) -> String {
        format!("{REQUEST_ID_PREFIX}{}", self.0)
    }

    fn parse(text: &str) -> Option<Self> {
        text.strip_prefix(REQUEST_ID_PREFIX)?.parse().ok().map(Self)
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{REQUEST_ID_PREFIX}{}", self.0)
    }
}

/// Why a request has no result.
#[derive(Clone, Debug, PartialEq)]
pub enum CoreError {
    /// The core answered with a status other than 200.
    Refused {
        status: u16,
        /// `error_code` of the answer, when it has one (`docs/spec/error-codes.md`).
        error_code: Option<String>,
        /// `message` of the answer, when it has one.
        message: Option<String>,
        /// The answer's whole result.
        result: Value,
    },
    /// The run ended before it answered, or had ended when the request was sent.
    RunEnded { exit_code: i32 },
}

impl CoreError {
    fn refused(status: u16, result: Value) -> Self {
        // Not named `text`: the UI text check reads a call of that name as text on the screen.
        let member = |name: &str| {
            result
                .get(name)
                .and_then(Value::as_str)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Self::Refused {
            status,
            error_code: member("error_code"),
            message: member("message"),
            result,
        }
    }

    /// The status the core answered with; `None` when the run ended.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Refused { status, .. } => Some(*status),
            Self::RunEnded { .. } => None,
        }
    }

    /// The error code the core answered with, when it gave one.
    pub fn error_code(&self) -> Option<&str> {
        match self {
            Self::Refused { error_code, .. } => error_code.as_deref(),
            Self::RunEnded { .. } => None,
        }
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused {
                status,
                error_code,
                message,
                result,
            } => match (error_code, message) {
                (Some(code), Some(message)) => write!(f, "{code}: {message}"),
                (Some(code), None) => f.write_str(code),
                (None, Some(message)) => f.write_str(message),
                (None, None) => match result.as_str().filter(|text| !text.is_empty()) {
                    Some(text) => f.write_str(text),
                    None => write!(f, "HTTP {status}"),
                },
            },
            Self::RunEnded { exit_code } => write!(f, "the core ended (exit code {exit_code})"),
        }
    }
}

impl std::error::Error for CoreError {}

/// The answer to one request.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: RequestId,
    pub endpoint: String,
    /// The generation of the answer's line, or the one kept when the run ended.
    pub generation: u64,
    /// The result of a 200, or why there is none.
    pub outcome: Result<Value, CoreError>,
}

/// What a host hears besides the link: each line as the core sent it, and the run's end.
///
/// Both are called as the functions of an [`astarot_core::Sink`] are: on whichever thread of the
/// core sends the line or ends the run, which is the caller's own thread for an endpoint the core
/// answers at once.
///
/// What they may do is what a [waker](CoreLink::set_waker) may do: keep what they heard under a
/// lock of their own, and wake someone. See there for what they must leave alone.
#[derive(Clone, Default)]
pub struct Hooks {
    /// One line, before the link hears the change it carries. Called while the core holds the
    /// order of its lines: the next line waits until this returns.
    pub line: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    /// The run's end, after its last line and after the link has heard it
    /// ([`CoreLink::exit_code`] is known). The core's stop is not over until this returns, so a
    /// wait for it from here ([`CoreLink::shutdown`]) only runs out.
    pub exit: Option<Arc<dyn Fn(i32) + Send + Sync>>,
}

struct State {
    /// The generation of the last change taken: the core's number for it, and [`State::ahead`].
    generation: u64,
    /// How many changes the link numbered itself, which the core's numbers do not count: one once
    /// the end took the readiness away without the core having said so, none otherwise. Every
    /// number of the core is taken that much further on, so the changes keep their order.
    ahead: u64,
    /// Shared, so a reader takes them out of the lock without copying them. Not ready once the
    /// run has ended.
    slices: Arc<Slices>,
    /// The generation each of [`SLICES`] last changed at.
    changed_at: [u64; SLICES.len()],
    talk: talk_ai::Session,
    transcript_revision: u64,
    partial_speakers: HashSet<(u64, String, String)>,
    /// First request issued after the latest recognition connection notification.
    asr_request_floor: u64,
    next_request: u64,
    /// The requests not answered yet, with their endpoints.
    pending: HashMap<RequestId, String>,
    /// The answers not taken yet.
    done: HashMap<RequestId, (Instant, Reply)>,
    exit_code: Option<i32>,
    waker: Option<Waker>,
    /// The lines the core sent by itself, newest last, each with its number. Only the last
    /// [`PUSHES_KEPT`] are kept.
    pushes: VecDeque<Push>,
    /// Pending input belongs to the main draft, even if other pushes age out.
    held_mic: String,
    /// The number of the last line kept.
    push_seq: u64,
    /// The newest line of each of [`STATE_LINES`], kept apart from the lines above: a screen
    /// reads what holds now from it however many other lines came since. Also the newest of
    /// each of [`NEWEST_ONLY`], numbered by `newest_seq`.
    latest: HashMap<&'static str, Push>,
    /// The number of the last line of [`NEWEST_ONLY`] kept: a count of their own, since they are
    /// not among the lines kept in order.
    newest_seq: u64,
    /// Whether the core's start-up has ended at some time in this run.
    was_ready: bool,
}

impl State {
    fn allocate_id(&mut self) -> RequestId {
        let id = RequestId(self.next_request);
        self.next_request += 1;
        id
    }

    // A visible final settles as held immediately after its row. Without a
    // caption, the microphone notification carries the text itself.
    fn held_text<'a>(rows: &'a VecDeque<Push>, push: &'a Push) -> Option<&'a str> {
        if push.status != 200 {
            return None;
        }
        let result = &push.result;
        match push.endpoint.as_str() {
            "/run/transcription_send_mic_message" if result["delivery_reason"] == "held" => result["original"]["message"].as_str(),
            "/run/realtime_caption" if result["source"] == "mic" && result["state"] == "outcome"
                && result["outcome"] == "not_delivered" && result["reason"] == "held" => {
                let namespace = result["namespace"].as_str()?;
                let item = result["item_id"].as_str()?;
                let row = rows.iter().rev().find(|row| {
                    row.endpoint == push.endpoint && row.status == 200 && row.result["source"] == "mic"
                        && row.result["generation"] == result["generation"]
                        && row.result["namespace"] == namespace && row.result["item_id"] == item
                        && row.result["state"] == "final"
                })?;
                row.result["text"].as_str()
            }
            _ => None,
        }
    }

    /// Listening can end without a final or discarded caption. Both replies to
    /// controls and unsolicited connection changes carry the speaker state.
    fn retire_speaker_partials(&mut self, line: &UiLine) -> bool {
        let was_speaking = !self.partial_speakers.is_empty();
        if !was_speaking && line.endpoint.as_deref() != Some("/get/data/realtime_asr_state") {
            return false;
        }
        match line.endpoint.as_deref() {
            Some("/set/disable/transcription_receive") if line.status == 200 => self.partial_speakers.clear(),
            Some("/set/enable/transcription_receive") if line.status == 400 => {
                let Ok(reply) = serde_json::from_str::<Value>(&line.text) else { return false };
                if reply["result"]["error_code"] != "TRANSCRIPTION_RECEIVE_NOT_READY" {
                    return false;
                }
                self.partial_speakers.clear();
            }
            Some("/run/stop_realtime_asr" | "/run/start_realtime_asr" | "/get/data/realtime_asr_state") if line.status == 200 => {
                let Ok(reply) = serde_json::from_str::<Value>(&line.text) else { return false };
                let speaker = &reply["result"]["speaker"];
                let Some(state) = speaker["state"].as_str() else { return false };
                // The core announces a replacement before its first caption. Remember
                // it even while quiet. A poll may have sampled the old namespace and
                // still needs to answer its caller, but cannot retire the new caption.
                if line.endpoint.as_deref() == Some("/get/data/realtime_asr_state") && reply["request_id"].is_null() {
                    self.asr_request_floor = self.next_request;
                }
                let older_request = reply["request_id"].as_str().and_then(RequestId::parse)
                    .is_some_and(|id| id.0 < self.asr_request_floor);
                let current = speaker["generation"].as_u64();
                self.partial_speakers.retain(|(generation, namespace, _)| {
                    current.is_some_and(|n| n < *generation)
                        || (older_request && current == Some(*generation))
                        || (state == "ready" && speaker["requested"] != false
                            && current.is_none_or(|n| n == *generation)
                            && speaker["namespace"].as_str() == Some(namespace.as_str()))
                });
            }
            _ => return false,
        }
        was_speaking && self.partial_speakers.is_empty()
    }

    /// Keeps `line` when the core sent it by itself: a notification (`/run/…`) or a refusal,
    /// which no request of this app's own asked for by id. Answers whether it did.
    fn push(&mut self, line: &UiLine) -> bool {
        let Some(endpoint) = line.endpoint.as_deref() else { return false };
        if let Some(name) = NEWEST_ONLY.iter().find(|name| **name == endpoint).filter(|_| line.status == 200) {
            return self.keep_newest(name, line);
        }
        let told = endpoint.starts_with("/run/") || line.status != 200;
        // The level meters send a line for every block of sound: kept, they would push the
        // notices out before a screen reads them, and no screen reads them here.
        if !told || METER_ENDPOINTS.contains(&endpoint) {
            return false;
        }
        let result = match serde_json::from_str::<Value>(&line.text) {
            // A line that names a request is the answer to it, whoever chose its id, and so no
            // line the core sent by itself.
            Ok(Value::Object(object)) if object.get("request_id").is_some_and(|id| !id.is_null()) => return false,
            Ok(Value::Object(mut object)) => object.remove("result").unwrap_or(Value::Null),
            _ => Value::Null,
        };
        if line.status == 200 && endpoint == "/run/talk_ai_proxy_transcript" {
            // Keep a change counter, never 256 copies of private text. A view reads
            // the current record even after missing notifications or clearing it.
            self.transcript_revision += 1;
            return true;
        }
        if line.status == 200 && endpoint == "/run/realtime_caption" && result["source"] == "speaker" {
            let key = (
                result["generation"].as_u64().unwrap_or_default(),
                result["namespace"].as_str().unwrap_or_default().to_owned(),
                result["item_id"].as_str().unwrap_or_default().to_owned(),
            );
            match result["state"].as_str() {
                Some("partial") => {
                    self.partial_speakers.retain(|(generation, namespace, _)| *generation == key.0 && namespace == &key.1);
                    self.partial_speakers.insert(key);
                }
                Some("final" | "discarded") => {
                    self.partial_speakers.remove(&key);
                }
                _ => {}
            }
        }
        self.push_seq += 1;
        if self.pushes.len() == PUSHES_KEPT {
            self.pushes.pop_front();
        }
        let push = Push { seq: self.push_seq, endpoint: endpoint.to_owned(), status: line.status, result };
        if let Some(name) = STATE_LINES.iter().find(|name| **name == endpoint) {
            self.latest.insert(name, push.clone());
        }
        if endpoint == "/run/talk_ai_status" && line.status == 200 {
            self.talk_notification(&push.result);
        }
        if let Some(text) = Self::held_text(&self.pushes, &push).filter(|s| !s.is_empty()) {
            if !self.held_mic.is_empty() {
                self.held_mic.push(' ');
            }
            self.held_mic.push_str(text);
        }
        self.pushes.push_back(push);
        true
    }

    /// Keeps `line` as the newest of its kind ([`NEWEST_ONLY`]), unless it answers a request.
    /// Answers whether it did.
    fn keep_newest(&mut self, name: &'static str, line: &UiLine) -> bool {
        let result = match serde_json::from_str::<Value>(&line.text) {
            Ok(Value::Object(object)) if object.get("request_id").is_some_and(|id| !id.is_null()) => return false,
            Ok(Value::Object(mut object)) => object.remove("result").unwrap_or(Value::Null),
            _ => return false,
        };
        self.newest_seq += 1;
        self.latest.insert(name, Push { seq: self.newest_seq, endpoint: name.to_owned(), status: line.status, result });
        true
    }

    /// Keeps `line` when it answers a pending request. Answers whether it did.
    fn answer(&mut self, line: &UiLine, generation: u64) -> bool {
        if self.pending.is_empty() || !line.text.contains(REPLY_MARKER) {
            return false;
        }
        let Ok(Value::Object(mut object)) = serde_json::from_str::<Value>(&line.text) else {
            return false;
        };
        let id = object
            .get("request_id")
            .and_then(Value::as_str)
            .and_then(RequestId::parse);
        let Some(id) = id else { return false };
        let Some(endpoint) = self.pending.remove(&id) else {
            return false;
        };
        let result = object.remove("result").unwrap_or(Value::Null);
        let outcome = if line.status == 200 {
            Ok(result)
        } else {
            Err(CoreError::refused(line.status, result))
        };
        if self.talk.answer(id, &outcome) {
            self.clear_inactive_control();
            return true;
        }
        self.done.insert(
            id,
            (Instant::now(), Reply {
                id,
                endpoint,
                generation,
                outcome,
            }),
        );
        true
    }

    fn changed_since(&self, generation: u64) -> Changed {
        let mut changed = Changed::NOTHING;
        for (slice, at) in SLICES.iter().zip(self.changed_at) {
            if at > generation {
                changed |= *slice;
            }
        }
        changed
    }
}

/// What the core's threads and the screens share. It knows nothing of the backend, so the core's
/// sink can hold it.
struct Shared {
    state: Mutex<State>,
}

impl Shared {
    fn new(first_generation: u64) -> Self {
        Self {
            state: Mutex::new(State {
                generation: first_generation,
                ahead: 0,
                slices: Arc::default(),
                changed_at: [first_generation; SLICES.len()],
                talk: Default::default(),
                transcript_revision: 0,
                partial_speakers: HashSet::new(),
                asr_request_floor: 1,
                next_request: 1,
                pending: HashMap::new(),
                done: HashMap::new(),
                exit_code: None,
                waker: None,
                pushes: VecDeque::new(),
                held_mic: String::new(),
                push_seq: 0,
                latest: HashMap::new(),
                newest_seq: 0,
                was_ready: false,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// One change, as the core's observer hears it: kept when it is newer than the one kept, with
    /// the answer its line carries. Reads nothing back from the core.
    fn observe(&self, change: &UiChange) {
        let waker = {
            let mut state = self.lock();
            let generation = change.generation + state.ahead;
            if generation <= state.generation {
                return;
            }
            // An answer to a read changes no setting. Counting it would wake a screen that reads
            // again on `SETTINGS` with its own answer, for ever.
            let read = change
                .line
                .as_ref()
                .and_then(|line| line.endpoint.as_deref())
                .is_some_and(|endpoint| endpoint.starts_with("/get/"));
            // The core's start-up may say "ready" after the run's end was heard, when the two cross.
            // A run that ended stays not ready here, and that is no change of the status.
            let ended = state.exit_code.is_some();
            // Kept for good once the start-up has ended, also when the run ends before a screen
            // has looked.
            state.was_ready |= !ended && change.slices.status.ready;
            let not_ready;
            let slices = if ended && change.slices.status.ready {
                not_ready = Slices {
                    status: Default::default(),
                    ..change.slices.clone()
                };
                &not_ready
            } else {
                &change.slices
            };
            let typed = slices.changed_from(&state.slices);
            let heard = change.changed | typed;
            let mut changed = Changed::NOTHING;
            for (index, slice) in SLICES.iter().enumerate() {
                let kept = (read && *slice == Changed::SETTINGS)
                    || (ended && *slice == Changed::STATUS);
                if heard.contains(*slice) && !kept {
                    state.changed_at[index] = generation;
                    changed |= *slice;
                }
            }
            state.generation = generation;
            if !typed.is_empty() {
                state.slices = Arc::new(slices.clone());
            }
            if typed.contains(Changed::STATUS) && !state.slices.status.ready {
                state.reset_talk();
            }
            // Even if the user closed the view and dropped its request slot, a
            // clear after the session ended has no separate worker notification.
            if change.line.as_ref().is_some_and(|line| {
                line.status == 200 && line.endpoint.as_deref() == Some("/set/data/talk_ai_proxy_clear_transcript")
            }) {
                state.transcript_revision += 1;
            }
            let retired = change.line.as_ref().is_some_and(|line| state.retire_speaker_partials(line));
            let answered = change
                .line
                .as_ref()
                .is_some_and(|line| state.answer(line, generation));
            let pushed = !answered && change.line.as_ref().is_some_and(|line| state.push(line));
            if changed.is_empty() && !answered && !pushed && !retired {
                return;
            }
            state.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// The snapshot read once the run has started. A change heard meanwhile is newer and stays.
    fn seed(&self, snapshot: &UiSnapshot) {
        let mut state = self.lock();
        let generation = snapshot.generation + state.ahead;
        if generation < state.generation {
            return;
        }
        state.generation = generation;
        let mut slices = snapshot.slices.clone();
        if state.exit_code.is_some() {
            slices.status.ready = false;
        }
        state.slices = Arc::new(slices);
    }

    /// Whether the start-up has ended and the run has not.
    fn is_ready(&self) -> bool {
        let state = self.lock();
        state.exit_code.is_none() && state.slices.status.ready
    }

    /// The run ended: every request still pending is answered with that.
    fn ended(&self, exit_code: i32) {
        let waker = {
            let mut state = self.lock();
            state.exit_code = Some(exit_code);
            state.reset_talk();
            // The core says "not ready" before it tells of the end; made sure of here. That is a
            // change of the status like any other, so a screen that watches it reads it again. The
            // core gave it no number: the link takes the next one, and stays that far ahead.
            if state.slices.status.ready {
                Arc::make_mut(&mut state.slices).status.ready = false;
                state.ahead += 1;
                state.generation += 1;
                let generation = state.generation;
                for (index, slice) in SLICES.iter().enumerate() {
                    if *slice == Changed::STATUS {
                        state.changed_at[index] = generation;
                    }
                }
            }
            let generation = state.generation;
            let pending: Vec<_> = state.pending.drain().collect();
            for (id, endpoint) in pending {
                let outcome = Err(CoreError::RunEnded { exit_code });
                state.done.insert(
                    id,
                    (Instant::now(), Reply {
                        id,
                        endpoint,
                        generation,
                        outcome,
                    }),
                );
            }
            state.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Names a request to `endpoint` and answers whether its line is to be sent: not when the run
    /// has ended, and the request is answered with that already.
    fn begin(&self, endpoint: &str) -> (RequestId, bool) {
        let mut state = self.lock();
        let id = state.allocate_id();
        match state.exit_code {
            Some(exit_code) => {
                let generation = state.generation;
                let outcome = Err(CoreError::RunEnded { exit_code });
                state.done.insert(
                    id,
                    (Instant::now(), Reply {
                        id,
                        endpoint: endpoint.to_owned(),
                        generation,
                        outcome,
                    }),
                );
                (id, false)
            }
            None => {
                state.pending.insert(id, endpoint.to_owned());
                (id, true)
            }
        }
    }

    fn wake(&self) {
        let waker = self.lock().waker.clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// One request line that names itself, as the UI writes it (`docs/spec/ipc-protocol.md`).
fn request_line_with_id(endpoint: &str, data: Option<&Value>, request_id: &str) -> String {
    let mut object = Map::new();
    object.insert("endpoint".into(), Value::String(endpoint.to_string()));
    if let Some(data) = data {
        object.insert(
            "data".into(),
            Value::String(astarot_core::protocol::encode_data(data)),
        );
    }
    object.insert("request_id".into(), Value::String(request_id.to_string()));
    Value::Object(object).to_string()
}

/// How far the first [`CoreLink::shutdown`] has come.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum StopPhase {
    #[default]
    NotAsked,
    /// The first call is doing what only it does.
    Opening,
    /// The first call has done it: the stop may be asked of the core.
    Open,
}

/// Whose stop it is. Of the calls to [`CoreLink::shutdown`], which may come from several threads
/// at once, the first owns the stop: it alone does what goes before the stop, and no call asks the
/// core to stop until that is done.
#[derive(Default)]
struct StopOnce {
    phase: Mutex<StopPhase>,
    moved: Condvar,
}

impl StopOnce {
    fn lock(&self) -> MutexGuard<'_, StopPhase> {
        self.phase.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `first` in the first call, and in no other. A later call waits until the first one's
    /// `first` has returned, up to `deadline`. Answers whether it has: the stop may be asked then.
    fn open(&self, deadline: Instant, first: impl FnOnce()) -> bool {
        let mut phase = self.lock();
        if *phase == StopPhase::NotAsked {
            *phase = StopPhase::Opening;
            drop(phase);
            // Also when `first` panics: the calls after it must not wait for ever.
            struct Opened<'a>(&'a StopOnce);
            impl Drop for Opened<'_> {
                fn drop(&mut self) {
                    *self.0.lock() = StopPhase::Open;
                    self.0.moved.notify_all();
                }
            }
            let _opened = Opened(self);
            first();
            return true;
        }
        while *phase != StopPhase::Open {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            phase = self
                .moved
                .wait_timeout(phase, left)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }
}

/// The link between the CPUI screens and one run of the core. See the [module](self).
pub struct CoreLink {
    backend: Backend,
    shared: Arc<Shared>,
    stop: StopOnce,
    talk_commands: Mutex<()>,
}

impl CoreLink {
    /// Starts the core with `options` and listens to it. `hooks` hear each line and the end as
    /// well. An observer already in `options` keeps hearing the changes, before the link.
    ///
    /// Nothing is sent, and the microphone, the models and the audio routes stay as the core's
    /// own start-up leaves them.
    pub fn start(mut options: Options, hooks: Hooks) -> Arc<Self> {
        let shared = Arc::new(Shared::new(options.first_generation));
        let observed = Arc::clone(&shared);
        let earlier = options.ui_observer.take();
        options.ui_observer = Some(Arc::new(move |change: &UiChange| {
            if let Some(earlier) = &earlier {
                earlier(change);
            }
            observed.observe(change);
        }));
        let ended = Arc::clone(&shared);
        let Hooks { line, exit } = hooks;
        let sink = Sink {
            line: Arc::new(move |raw| {
                if let Some(line) = &line {
                    line(&raw);
                }
            }),
            exit: Arc::new(move |code| {
                ended.ended(code);
                if let Some(exit) = &exit {
                    exit(code);
                }
            }),
        };
        options.quick_chat_default = Some(crate::hotkeys_page::quick_chat_default);
        let backend = Backend::start(options, sink);
        // The settings as saved, until the first change says more. Only the typed slices: the
        // reads of every setting are not made here.
        shared.seed(&backend.ui_snapshot(false));
        Arc::new(Self {
            backend,
            shared,
            stop: StopOnce::default(),
            talk_commands: Mutex::new(()),
        })
    }

    /// The core this link listens to.
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Who is woken when a slice changes, when a request is answered and when the run ends, so the
    /// next frame is drawn and reads them.
    ///
    /// The waker is called with no lock of the link held, on the thread that brought the news:
    ///
    /// - for a change or an answer, the core's thread that sent the line, while the core still
    ///   holds the order of its lines (for an endpoint the core answers at once, that is the
    ///   thread inside [`CoreLink::request`] or [`CoreLink::send`]);
    /// - for the end, the thread that ends the run, before the core's stop is over;
    /// - for a request sent after the end, the thread that sent it.
    ///
    /// So it only asks for the next frame, as the waker of a `cpui` window does, and returns. It
    /// must not call [`CoreLink::snapshot`], send a request ([`CoreLink::request`],
    /// [`CoreLink::send`], [`CoreLink::send_with_id`], [`RequestSlot::send`]) or wait for the end
    /// ([`CoreLink::shutdown`]): the first two may need the order of the lines, which its thread may
    /// be holding, and would then never return; the last waits for the thread it runs on. Reading what the
    /// link keeps ([`CoreLink::generation`], [`CoreLink::with_slices`], [`CoreLink::take_reply`])
    /// is safe, and is the frame's work all the same.
    pub fn set_waker(&self, waker: Waker) {
        self.shared.lock().waker = Some(waker);
    }

    /// The generation of the last change taken. It is the core's own number for that change,
    /// except after an end that took the readiness away without the core having said "not ready":
    /// the link numbers that change itself, and counts one more than the core from then on.
    pub fn generation(&self) -> u64 {
        self.shared.lock().generation
    }

    /// The typed slices now.
    pub fn slices(&self) -> Slices {
        self.with_slices(Slices::clone)
    }

    /// Reads the typed slices now without copying them. `read` runs with no lock of the link
    /// held, so it may call the link and the core; a change heard meanwhile shows in the next read.
    pub fn with_slices<T>(&self, read: impl FnOnce(&Slices) -> T) -> T {
        let slices = Arc::clone(&self.shared.lock().slices);
        read(&slices)
    }

    /// Whether the core's start-up has ended and its run has not. False from the moment
    /// [`CoreLink::exit_code`] is known, also when the core's start-up says "ready" after it.
    pub fn is_ready(&self) -> bool {
        self.shared.is_ready()
    }

    /// Which slices changed after `generation`. An answer to a read (`/get/…`) is not a change of
    /// [`Changed::SETTINGS`] here: it changes no setting.
    pub fn changed_since(&self, generation: u64) -> Changed {
        self.shared.lock().changed_since(generation)
    }

    /// Whether the core's start-up has ended at some time in this run, also after the run has
    /// ended: tells a core that stopped from one that never started.
    pub fn was_ready(&self) -> bool {
        self.shared.lock().was_ready
    }

    /// The exit code of the run once it has ended.
    pub fn exit_code(&self) -> Option<i32> {
        self.shared.lock().exit_code
    }

    /// The core's snapshot, read now; with `settings`, and once the core is ready, every
    /// `/get/data/` read a settings window shows when it opens. It makes those reads on the
    /// calling thread, so it is for opening a screen, not for every frame. Not to be called from
    /// [`Hooks`].
    pub fn snapshot(&self, settings: bool) -> UiSnapshot {
        self.backend.ui_snapshot(settings)
    }

    /// Sends a request whose answer the caller does not wait for here: it reaches [`Hooks::line`]
    /// like every line.
    pub fn send(&self, endpoint: &str, data: Option<&Value>) {
        self.backend.send_request(endpoint, data);
    }

    /// [`CoreLink::send`], with the caller's own name for the request, which the answer repeats.
    /// A name that starts with [`REQUEST_ID_PREFIX`] is the link's to give.
    pub fn send_with_id(&self, endpoint: &str, data: Option<&Value>, request_id: &str) {
        self.backend
            .write_line(&request_line_with_id(endpoint, data, request_id));
    }

    /// Sends a request and keeps its answer for [`CoreLink::take_reply`]. Take the answer or
    /// [`forget`](CoreLink::forget) the request: an answer nobody takes is kept as long as the
    /// link. `/run/feed_watchdog` answers without the id; send it with [`CoreLink::send`].
    pub fn request(&self, endpoint: &str, data: Option<&Value>) -> RequestId {
        let (id, send) = self.shared.begin(endpoint);
        if send {
            // With no lock held: an endpoint that answers at once does so inside this call.
            self.backend
                .write_line(&request_line_with_id(endpoint, data, &id.wire()));
        } else {
            self.shared.wake();
        }
        id
    }

    /// Whether the request has not been answered yet.
    pub fn is_pending(&self, id: RequestId) -> bool {
        self.shared.lock().pending.contains_key(&id)
    }

    /// The answer to the request, once: `None` while it is pending, and after it was taken or
    /// forgotten.
    pub fn take_reply(&self, id: RequestId) -> Option<Reply> {
        self.shared.lock().done.remove(&id).map(|(_, reply)| reply)
    }

    /// The lines the core sent by itself after the one numbered `seq`, oldest first: its
    /// notifications (`/run/…`) and the refusals no request asked for by id. A screen keeps
    /// the number of the last one it read and asks from there once a frame; 0 asks for every
    /// line still kept. Each line wakes the screens as a change does. Only the last few hundred
    /// are kept, so a screen that reads seldom misses the oldest.
    pub fn pushes_since(&self, seq: u64) -> Vec<Push> {
        self.shared.lock().pushes.iter().filter(|push| push.seq > seq).cloned().collect()
    }

    /// The newest line the core sent of a state it says by itself (`/run/enable_osc_query`), or
    /// none while it has not said it in this run. Unlike [`Self::pushes_since`] it does not
    /// depend on how many other lines came since: a screen that was not shown meanwhile still
    /// reads what holds now. None for an endpoint that is not such a state. The level of a
    /// volume check, that the core stopped one, and whether VAD can be used are read this way
    /// too; their lines are numbered among themselves, apart from the lines kept in order.
    pub fn latest_push(&self, endpoint: &str) -> Option<Push> {
        self.shared.lock().latest.get(endpoint).cloned()
    }

    pub(crate) fn proxy_updates(&self) -> (u64, bool) {
        let state = self.shared.lock();
        (state.transcript_revision, !state.partial_speakers.is_empty())
    }

    pub(crate) fn take_held_mic(&self) -> String {
        std::mem::take(&mut self.shared.lock().held_mic)
    }

    /// The number of the last line the core sent by itself, for a screen that wants only what
    /// comes from now on.
    pub fn push_seq(&self) -> u64 {
        self.shared.lock().push_seq
    }

    /// Gives up the request: its answer is dropped, now or when it comes. The core still carries
    /// the request out.
    pub fn forget(&self, id: RequestId) {
        let mut state = self.shared.lock();
        state.pending.remove(&id);
        state.done.remove(&id);
    }

    /// Stops the run and waits up to `limit`, counted from this call, until the core has stopped
    /// what it ran, saved the settings, written its log and told of its end. Every pending request
    /// is then answered with [`CoreError::RunEnded`].
    ///
    /// The stop runs on a thread of its own ([`Backend::kill_and_wait`] waits for the core's
    /// workers before it starts to count), so the caller is held for `limit` at most, besides one
    /// write of the settings file: the settings as they are now are saved first, on the calling
    /// thread, so a limit that runs out loses none of them when the process ends right after.
    ///
    /// Only the first call saves, and only while the run has not ended: once it has, another run
    /// may hold the settings folder. A call that comes while the first is still saving does not
    /// save and does not ask the core to stop before that save is over; it waits for it, and then
    /// for the stop, within its own `limit`.
    ///
    /// False when the limit ran out. The stop goes on then, and [`CoreLink::exit_code`] tells of
    /// its end.
    pub fn shutdown(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let left = move || deadline.saturating_duration_since(Instant::now());
        let saved = self.stop.open(deadline, || {
            // No `shutdown` can end the run between this look and the save: none asks the core
            // to stop before this returns.
            if self.exit_code().is_none() {
                self.backend.core().config().save_now();
            }
        });
        if !saved {
            // The first call is still saving, and stops the run once it has.
            return false;
        }
        let backend = self.backend.clone();
        let (done, stopped) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("core_link_stop".into())
            .spawn(move || {
                let stopped = backend.kill_and_wait(limit);
                // A stop already under way on another thread is not over until the end is told.
                let ended = backend.wait(left()).is_some();
                let _ = done.send(stopped && ended);
            });
        match spawned {
            Ok(_) => stopped.recv_timeout(left()).unwrap_or(false),
            Err(_) => self.backend.kill_and_wait(left()),
        }
    }
}

/// One screen's place in the changes: which slices changed since it last asked.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    /// The link last asked: every link numbers its changes by itself.
    origin: Weak<Shared>,
    /// The generation of that link at the last call.
    seen: Option<u64>,
}

impl Watch {
    pub fn new() -> Self {
        Self::default()
    }

    /// The slices that changed since the last call; every slice the first time, so a screen reads
    /// all it shows once. The first call with another link than the one before is a first time
    /// too: that link's settings are its own.
    pub fn poll(&mut self, link: &CoreLink) -> Changed {
        self.poll_shared(&link.shared)
    }

    fn poll_shared(&mut self, shared: &Arc<Shared>) -> Changed {
        if !std::ptr::eq(Weak::as_ptr(&self.origin), Arc::as_ptr(shared)) {
            self.origin = Arc::downgrade(shared);
            self.seen = None;
        }
        self.poll_state(&shared.lock())
    }

    fn poll_state(&mut self, state: &State) -> Changed {
        let changed = match self.seen {
            Some(generation) => state.changed_since(generation),
            None => SLICES
                .iter()
                .fold(Changed::NOTHING, |all, slice| all | *slice),
        };
        self.seen = Some(state.generation);
        changed
    }
}

/// One control's requests: only the answer to the latest one is given.
///
/// A slot is not copied: two slots that held one request would each give it up for the other,
/// and the one left without its answer would stay pending. A control that needs another slot
/// makes a new one.
///
/// ```compile_fail
/// let slot = astarot_ui::core_link::RequestSlot::new();
/// let copy = slot.clone();
/// ```
#[derive(Debug, Default)]
pub struct RequestSlot {
    /// The latest request and the link it was sent to: every link numbers its requests from one.
    latest: Option<(Weak<Shared>, RequestId)>,
    /// The control may not show the core's value: it passed over a change while its request was
    /// pending, or its request was answered or given up.
    stale: bool,
}

impl RequestSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends a request and gives up the one sent before, answered or not, on the link it went to.
    pub fn send(&mut self, link: &CoreLink, endpoint: &str, data: Option<&Value>) -> RequestId {
        self.cancel();
        let id = link.request(endpoint, data);
        self.latest = Some((Arc::downgrade(&link.shared), id));
        id
    }

    /// The answer to the latest request, once.
    ///
    /// Asked with a link other than the one the request was sent to, the slot gives the request
    /// up on the link it went to, as [`RequestSlot::cancel`] does, and answers `None`: the screen
    /// has gone on to another core, whose own requests are left as they are. The slot is no
    /// longer pending then, and the next [`RequestSlot::reads_again`] asks for the read, so the
    /// control shows the value of the link it is at.
    pub fn poll(&mut self, link: &CoreLink) -> Option<Reply> {
        self.poll_shared(&link.shared)
    }

    fn poll_shared(&mut self, shared: &Arc<Shared>) -> Option<Reply> {
        self.take_timed(shared).map(|(_, reply)| reply)
    }

    /// Keep the receipt time independent of when the next frame polls the slot.
    pub(crate) fn poll_timed(&mut self, link: &CoreLink) -> Option<(Instant, Reply)> {
        self.take_timed(&link.shared)
    }

    fn take_timed(&mut self, shared: &Arc<Shared>) -> Option<(Instant, Reply)> {
        let (origin, id) = self.latest.as_ref()?;
        if !std::ptr::eq(Weak::as_ptr(origin), Arc::as_ptr(shared)) {
            self.cancel();
            return None;
        }
        let reply = shared.lock().done.remove(id)?;
        self.latest = None;
        self.stale = true;
        Some(reply)
    }

    /// Whether the latest request has not been answered, or its answer not taken.
    pub fn is_pending(&self) -> bool {
        self.latest.is_some()
    }

    /// Whether the control is to read its setting from the core's state in this frame. `changed`
    /// says whether the setting changed since the last frame (a [`Watch`] tells). Call it once a
    /// frame, after [`RequestSlot::poll`].
    ///
    /// Never while a request is pending: the control keeps what the user chose, and the change is
    /// remembered. Once in the frame the answer was taken or the request given up, changed or not:
    /// the core may have refused the choice, or another writer's value may have come meanwhile.
    /// A request is given up also when [`RequestSlot::poll`] is asked with another link than the
    /// one it was sent to, which is why that call comes first.
    pub fn reads_again(&mut self, changed: bool) -> bool {
        if self.latest.is_some() {
            self.stale |= changed;
            return false;
        }
        std::mem::take(&mut self.stale) || changed
    }

    /// Gives up the latest request, on the link it was sent to.
    pub fn cancel(&mut self) {
        let Some((origin, id)) = self.latest.take() else {
            return;
        };
        self.stale = true;
        if let Some(shared) = origin.upgrade() {
            let mut state = shared.lock();
            state.pending.remove(&id);
            state.done.remove(&id);
        }
    }
}

/// A slot that goes away gives up its request: the link outlives the screens, and an answer
/// nobody is left to take would otherwise be kept as long as the link.
impl Drop for RequestSlot {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::protocol::{ReplyTo, response_line_for};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(super) fn line(status: u16, endpoint: &str, result: Value, request_id: Option<String>) -> UiLine {
        let to = ReplyTo {
            origin: None,
            request_id,
        };
        UiLine {
            text: response_line_for(status, Some(endpoint), &result, &to),
            status,
            endpoint: Some(endpoint.to_owned()),
            origin: None,
        }
    }

    pub(super) fn change(
        generation: u64,
        changed: Changed,
        slices: &Slices,
        line: Option<UiLine>,
    ) -> UiChange {
        UiChange {
            generation,
            changed,
            slices: slices.clone(),
            line,
        }
    }

    /// A link's shared half with a waker that counts.
    fn counted(first_generation: u64) -> (Shared, Arc<AtomicUsize>) {
        let shared = Shared::new(first_generation);
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&wakes);
        shared.lock().waker = Some(Waker::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        (shared, wakes)
    }

    #[test]
    fn proxy_keeps_speech_from_a_replacement_connection_when_an_earlier_poll_arrives() {
        let (shared, _) = counted(0);
        let slices = Slices::default();
        let state = "/get/data/realtime_asr_state";
        let hear = |generation, endpoint, result, request| {
            shared.observe(&change(generation, Changed::NOTHING, &slices, Some(line(200, endpoint, result, request))));
        };
        let ready = |namespace: &str| json!({"speaker":{
            "state":"ready", "generation":4, "namespace":namespace, "connection_revision":0
        }});
        let partial = |namespace: &str| json!({
            "source":"speaker", "generation":4, "namespace":namespace, "item_id":"1", "state":"partial"
        });
        let (poll, _) = shared.begin(state);
        let sampled = ready("a");
        // The replacement is announced before its first caption, even when A was quiet.
        hear(1, state, ready("b"), None);
        hear(2, "/run/realtime_caption", partial("b"), None);
        hear(3, state, sampled, Some(poll.wire()));
        assert_eq!(shared.lock().partial_speakers.len(), 1, "the older poll erased B's partial");
        assert!(shared.lock().done.contains_key(&poll), "the poll must still answer its caller");
        hear(4, state, ready("c"), None);
        assert!(shared.lock().partial_speakers.is_empty(), "a replacement still retires B's partial");
        hear(5, "/run/realtime_caption", partial("c"), None);
        let (fresh, _) = shared.begin(state);
        hear(6, state, json!({"speaker":{"generation":4,"state":"closed"}}), Some(fresh.wire()));
        assert!(shared.lock().partial_speakers.is_empty(), "a fresh poll still reports the stop");
    }

    #[test]
    fn proxy_drops_partial_speech_when_listening_stops_or_changes_connection() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let hear = |generation, endpoint, result, request| {
            shared.observe(&change(generation, Changed::NOTHING, &slices, Some(line(200, endpoint, result, request))));
        };
        let partial = || json!({"source":"speaker", "namespace":"old", "item_id":"a", "state":"partial", "generation":4});
        let speaking = || !shared.lock().partial_speakers.is_empty();
        let caption = "/run/realtime_caption";
        let state = "/get/data/realtime_asr_state";
        hear(1, caption, partial(), None);
        hear(2, "/run/stop_realtime_asr", json!({"speaker":{"state":"ready","namespace":"old","generation":4}}), None);
        assert!(speaking(), "stopping only the microphone must preserve listening");
        let before = wakes.load(Ordering::SeqCst);
        hear(3, state, json!({"speaker":{"state":"ready","namespace":"new","generation":4}}), None);
        assert_eq!(wakes.load(Ordering::SeqCst), before + 1);
        assert!(!speaking(), "the new connection has no partial");
        hear(4, caption, partial(), None);
        hear(5, "/run/stop_realtime_asr", json!({"speaker":{"state":"idle","generation":5}}), Some("stop".into()));
        assert!(!speaking());
        hear(6, caption, partial(), None);
        hear(7, state, json!({"speaker":{"state":"idle","generation":3}}), None);
        assert!(speaking(), "a late state from an earlier generation cannot stop the current one");
        hear(8, "/set/disable/transcription_receive", json!(false), None);
        assert!(!speaking());
        hear(9, caption, partial(), None);
        hear(10, state, json!({"speaker":{"state":"ready","namespace":"old","generation":5}}), None);
        assert!(!speaking());
        hear(11, caption, partial(), None);
        let failed = line(400, "/set/enable/transcription_receive", json!({"error_code":"TRANSCRIPTION_RECEIVE_NOT_READY"}), None);
        shared.observe(&change(12, Changed::NOTHING, &slices, Some(failed)));
        assert!(!speaking());
    }

    #[test]
    fn proxy_changes_wake_the_page_without_retaining_the_record_in_push_history() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let update = line(200, "/run/talk_ai_proxy_transcript", json!({"entries":[{"text":"private"}]}), None);
        shared.observe(&change(1, Changed::NOTHING, &slices, Some(update)));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        let mut state = shared.lock();
        assert_eq!(state.transcript_revision, 1);
        assert!(state.pushes.is_empty());
        let caption = |source, item, status| line(200, "/run/realtime_caption",
            json!({"source":source,"item_id":item,"state":status}), None);
        state.push(&caption("mic", "a", "partial"));
        assert!(state.partial_speakers.is_empty());
        state.push(&caption("speaker", "a", "partial"));
        state.push(&caption("speaker", "b", "partial"));
        state.push(&caption("speaker", "a", "final"));
        assert_eq!(state.partial_speakers.len(), 1);
        state.push(&caption("speaker", "b", "discarded"));
        assert!(state.partial_speakers.is_empty());
    }

    #[test]
    fn the_lines_the_core_sends_by_itself_are_kept_in_order_and_wake_the_screens() {
        let (shared, wakes) = counted(40);
        let slices = Slices::default();
        let hear = |generation: u64, line: UiLine| shared.observe(&change(generation, Changed::NOTHING, &slices, Some(line)));
        // A notification, and a refusal of something sent without an id.
        hear(41, line(200, "/run/initialization_progress", json!(2), None));
        hear(42, line(400, "/set/enable/transcription_send", json!({ "error_code": "DEVICE_NO_MIC" }), None));
        // Not kept: an answer to a read or a write that was no refusal, and the answers to this
        // app's own requests, whichever part of it asked.
        hear(43, line(200, "/set/enable/translation", json!(true), None));
        hear(44, line(200, "/get/data/voice_status", json!({}), None));
        hear(45, line(400, "/run/stop_voice", json!({}), Some("cpui-stop-3".into())));
        hear(46, line(200, "/run/send_message_box", json!({}), Some("cpui-req-9".into())));
        // Nor is an answer to an id its caller chose.
        hear(47, line(200, "/run/stop_voice", json!({}), Some("stop-1".into())));
        // A line of a level meter is not kept in order: only the newest one is, apart.
        hear(48, line(200, "/run/check_mic_volume", json!(310), None));
        // The level of the virtual microphone's test is kept: its lines are few, the test is
        // short, and the guide reads them while it runs.
        hear(49, line(200, "/run/virtual_mic_level", json!({ "playback": "CABLE Input", "level": 0.4 }), None));
        let state = shared.lock();
        let kept: Vec<(u64, &str, u16)> = state.pushes.iter().map(|push| (push.seq, push.endpoint.as_str(), push.status)).collect();
        assert_eq!(kept, [(1, "/run/initialization_progress", 200), (2, "/set/enable/transcription_send", 400), (3, "/run/virtual_mic_level", 200)]);
        assert_eq!(state.pushes[0].result, json!(2));
        assert_eq!(state.pushes[1].result["error_code"], "DEVICE_NO_MIC");
        assert_eq!(state.latest.get("/run/check_mic_volume").map(|push| push.result.clone()), Some(json!(310)));
        drop(state);
        assert_eq!(wakes.load(Ordering::SeqCst), 4, "each line kept wakes the screens, and no other does");
    }

    #[test]
    fn the_newest_level_and_what_the_core_stopped_are_kept_apart_from_the_lines_in_order() {
        let (shared, _) = counted(1);
        let slices = Slices::default();
        let hear = |generation: u64, line: UiLine| shared.observe(&change(generation, Changed::NOTHING, &slices, Some(line)));
        hear(2, line(200, "/run/check_speaker_volume", json!(120), None));
        hear(3, line(200, "/run/check_speaker_volume", json!(480), None));
        // The core stopped a check by itself, and VAD became usable: neither is a `/run/` line.
        hear(4, line(200, "/set/disable/check_speaker_threshold", json!(false), None));
        hear(5, line(200, "/get/data/vad_available", json!(true), None));
        // The answer to this app's own request of the same name is not such a line.
        hear(6, line(200, "/set/disable/check_mic_threshold", json!(false), Some("cpui-req-4".into())));
        let state = shared.lock();
        assert!(state.pushes.is_empty(), "none of them is among the lines kept in order");
        let newest = |name: &str| state.latest.get(name).map(|push| (push.seq, push.result.clone()));
        assert_eq!(newest("/run/check_speaker_volume"), Some((2, json!(480))));
        assert_eq!(newest("/set/disable/check_speaker_threshold"), Some((3, json!(false))));
        assert_eq!(newest("/get/data/vad_available"), Some((4, json!(true))));
        assert_eq!(newest("/set/disable/check_mic_threshold"), None);
    }

    #[test]
    fn the_newest_line_of_a_state_stays_however_many_lines_come_after_it() {
        let (shared, _) = counted(1);
        let slices = Slices::default();
        let hear = |generation: u64, line: UiLine| shared.observe(&change(generation, Changed::NOTHING, &slices, Some(line)));
        hear(2, line(200, "/run/enable_osc_query", json!({ "data": false, "reason": "turned_off" }), None));
        hear(3, line(200, "/run/enable_osc_query", json!({ "data": true }), None));
        // More lines than are kept in order: the state's own line is no longer among them.
        for n in 0..(PUSHES_KEPT as u64 + 5) {
            hear(4 + n, line(200, "/run/initialization_progress", json!(1), None));
        }
        let state = shared.lock();
        assert!(state.pushes.iter().all(|push| push.endpoint != "/run/enable_osc_query"));
        assert_eq!(state.latest.get("/run/enable_osc_query").map(|push| push.result.clone()), Some(json!({ "data": true })), "the newest one");
        // A line that says no such state is not kept this way.
        assert!(!state.latest.contains_key("/run/initialization_progress"));
    }

    #[test]
    fn only_the_last_lines_are_kept_and_their_numbers_go_on() {
        let (shared, _wakes) = counted(0);
        let slices = Slices::default();
        for n in 1..=(PUSHES_KEPT as u64 + 10) {
            shared.observe(&change(n, Changed::NOTHING, &slices, Some(line(200, "/run/virtual_mic_level", json!(n), None))));
        }
        let state = shared.lock();
        assert_eq!(state.pushes.len(), PUSHES_KEPT);
        assert_eq!(state.pushes.front().map(|push| push.seq), Some(11));
        assert_eq!(state.push_seq, PUSHES_KEPT as u64 + 10);
    }

    #[test]
    fn the_marker_is_how_the_core_repeats_an_id() {
        let id = RequestId(7);
        assert_eq!(id.wire(), "cpui-req-7");
        assert_eq!(id.to_string(), id.wire());
        assert_eq!(RequestId::parse(&id.wire()), Some(id));
        assert_eq!(RequestId::parse("cpui-stop-7"), None);
        assert_eq!(RequestId::parse("cpui-req-x"), None);
        assert_eq!(
            REPLY_MARKER,
            format!("\"request_id\":\"{REQUEST_ID_PREFIX}")
        );
        let answer = line(200, "/get/data/ui_language", json!("en"), Some(id.wire()));
        assert!(answer.text.contains(REPLY_MARKER), "{}", answer.text);
    }

    #[test]
    fn a_request_line_names_itself_and_carries_its_value_as_the_ui_writes_it() {
        let written = request_line_with_id("/set/data/ui_scaling", Some(&json!(120)), "cpui-req-3");
        let astarot_core::protocol::Incoming::Request(request) =
            astarot_core::protocol::parse_line(&written)
        else {
            panic!("not a request: {written}");
        };
        assert_eq!(request.endpoint.as_deref(), Some("/set/data/ui_scaling"));
        assert_eq!(request.data, json!(120));
        assert_eq!(request.reply_to.request_id.as_deref(), Some("cpui-req-3"));
        let bare = request_line_with_id("/run/stop_voice", None, "cpui-stop-1");
        assert_eq!(
            serde_json::from_str::<Value>(&bare).unwrap(),
            json!({ "endpoint": "/run/stop_voice", "request_id": "cpui-stop-1" })
        );
    }

    #[test]
    fn the_endpoints_are_named_as_the_protocol_names_them() {
        assert_eq!(endpoint::get_data("ui_language"), "/get/data/ui_language");
        assert_eq!(endpoint::set_data("ui_language"), "/set/data/ui_language");
        assert_eq!(
            endpoint::set_enabled("translation", true),
            "/set/enable/translation"
        );
        assert_eq!(
            endpoint::set_enabled("translation", false),
            "/set/disable/translation"
        );
        assert_eq!(endpoint::run("stop_voice"), "/run/stop_voice");
    }

    #[test]
    fn a_change_moves_the_generation_names_its_slices_and_wakes() {
        let (shared, wakes) = counted(40);
        let mut watch = Watch::new();
        let all = watch.poll_state(&shared.lock());
        assert!(
            SLICES.iter().all(|slice| all.contains(*slice)),
            "the first poll reads everything"
        );
        assert!(watch.poll_state(&shared.lock()).is_empty());

        let mut slices = Slices::default();
        slices.appearance.language = "ja".into();
        let set = line(200, "/set/data/ui_language", json!("ja"), None);
        shared.observe(&change(
            41,
            Changed::APPEARANCE | Changed::SETTINGS,
            &slices,
            Some(set),
        ));
        assert_eq!(shared.lock().generation, 41);
        assert_eq!(shared.lock().slices.appearance.language, "ja");
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert_eq!(
            watch.poll_state(&shared.lock()),
            Changed::APPEARANCE | Changed::SETTINGS
        );
        assert!(
            watch.poll_state(&shared.lock()).is_empty(),
            "each change is given once"
        );

        // The core names no slice, but the slices differ from the ones kept: still a change.
        slices.quick_chat.clear_on_send = false;
        shared.observe(&change(42, Changed::NOTHING, &slices, None));
        assert_eq!(watch.poll_state(&shared.lock()), Changed::QUICK_CHAT);
        assert_eq!(
            shared.lock().changed_since(40),
            Changed::APPEARANCE | Changed::SETTINGS | Changed::QUICK_CHAT
        );
        assert_eq!(shared.lock().changed_since(41), Changed::QUICK_CHAT);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_watch_taken_to_another_link_reads_everything_there_once() {
        let everything = SLICES
            .iter()
            .fold(Changed::NOTHING, |all, slice| all | *slice);
        // The first link is far ahead of the second in its numbers, and holds other settings.
        let first = Arc::new(Shared::new(40));
        let second = Arc::new(Shared::new(0));
        let mut slices = Slices::default();
        slices.appearance.language = "ja".into();
        second.observe(&change(3, Changed::APPEARANCE, &slices, None));

        let mut watch = Watch::new();
        assert_eq!(watch.poll_shared(&first), everything);
        assert!(watch.poll_shared(&first).is_empty());
        assert_eq!(
            watch.poll_shared(&second),
            everything,
            "the generations of one link say nothing of another's"
        );
        assert!(watch.poll_shared(&second).is_empty(), "once");

        // On the link it is at, the watch tells the changes apart as before.
        slices.quick_chat.clear_on_send = false;
        second.observe(&change(4, Changed::QUICK_CHAT, &slices, None));
        assert_eq!(watch.poll_shared(&second), Changed::QUICK_CHAT);

        // Back at the first link, whose numbers are ahead of the watch's own: everything again.
        assert_eq!(watch.poll_shared(&first), everything);
        assert!(watch.poll_shared(&first).is_empty());

        // A copy stays where the watch was, and a link that is gone is no link the next one is.
        let mut copy = watch.clone();
        assert!(copy.poll_shared(&first).is_empty());
        drop(first);
        let third = Arc::new(Shared::new(40));
        assert_eq!(copy.poll_shared(&third), everything);
        assert!(format!("{copy:?}").starts_with("Watch"));
    }

    #[test]
    fn an_older_change_does_not_take_the_slices_back() {
        let (shared, wakes) = counted(0);
        let mut newer = Slices::default();
        newer.appearance.ui_scaling = 150;
        shared.observe(&change(5, Changed::APPEARANCE, &newer, None));
        let mut older = Slices::default();
        older.appearance.ui_scaling = 80;
        shared.observe(&change(4, Changed::APPEARANCE, &older, None));
        shared.observe(&change(5, Changed::APPEARANCE, &older, None));
        let state = shared.lock();
        assert_eq!(state.generation, 5);
        assert_eq!(state.slices.appearance.ui_scaling, 150);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_snapshot_read_at_the_start_does_not_replace_a_newer_change() {
        let shared = Shared::new(10);
        let mut saved = Slices::default();
        saved.appearance.language = "ja".into();
        shared.seed(&UiSnapshot {
            generation: 10,
            slices: saved.clone(),
            settings: None,
        });
        assert_eq!(
            shared.lock().slices.appearance.language,
            "ja",
            "the settings as saved"
        );

        let mut changed = saved.clone();
        changed.appearance.language = "de".into();
        shared.observe(&change(12, Changed::APPEARANCE, &changed, None));
        shared.seed(&UiSnapshot {
            generation: 11,
            slices: saved,
            settings: None,
        });
        let state = shared.lock();
        assert_eq!(state.generation, 12);
        assert_eq!(state.slices.appearance.language, "de");
    }

    #[test]
    fn an_answer_to_a_read_is_not_a_change_of_the_settings() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let read = line(200, "/get/data/ui_language", json!("en"), None);
        shared.observe(&change(1, Changed::SETTINGS, &slices, Some(read)));
        assert!(shared.lock().changed_since(0).is_empty());
        assert_eq!(
            shared.lock().generation,
            1,
            "the generation moves all the same"
        );
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "nothing to draw again");
        let told = line(200, "/run/selected_mic_device", json!("Mic"), None);
        shared.observe(&change(2, Changed::SETTINGS, &slices, Some(told)));
        assert_eq!(shared.lock().changed_since(0), Changed::SETTINGS);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_answer_goes_to_the_request_it_names_with_its_result_or_its_error() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let (first, sent) = shared.begin("/get/data/ui_language");
        assert!(sent);
        let (second, _) = shared.begin("/set/data/ui_scaling");
        assert_ne!(first, second);

        // The second is answered first, with a refusal; a line of another request passes by.
        let refusal = json!({ "error_code": "VALIDATION_CONFIG_VALUE_INVALID", "message": "Out of range", "data": 999 });
        shared.observe(&change(
            1,
            Changed::NOTHING,
            &slices,
            Some(line(
                400,
                "/set/data/ui_scaling",
                refusal.clone(),
                Some(second.wire()),
            )),
        ));
        shared.observe(&change(
            2,
            Changed::SETTINGS,
            &slices,
            Some(line(
                200,
                "/get/data/ui_language",
                json!("xx"),
                Some("cpui-stop-1".into()),
            )),
        ));
        shared.observe(&change(
            3,
            Changed::SETTINGS,
            &slices,
            Some(line(
                200,
                "/get/data/ui_language",
                json!("en"),
                Some(first.wire()),
            )),
        ));

        let mut state = shared.lock();
        assert!(state.pending.is_empty());
        let (_, refused) = state.done.remove(&second).expect("the refusal is kept");
        assert_eq!(refused.endpoint, "/set/data/ui_scaling");
        assert_eq!(refused.generation, 1);
        let error = refused.outcome.unwrap_err();
        assert_eq!(error.status(), Some(400));
        assert_eq!(error.error_code(), Some("VALIDATION_CONFIG_VALUE_INVALID"));
        assert_eq!(
            error.to_string(),
            "VALIDATION_CONFIG_VALUE_INVALID: Out of range"
        );
        assert_eq!(
            error,
            CoreError::Refused {
                status: 400,
                error_code: Some("VALIDATION_CONFIG_VALUE_INVALID".into()),
                message: Some("Out of range".into()),
                result: refusal,
            }
        );
        let (_, read) = state.done.remove(&first).expect("the result is kept");
        assert_eq!(
            (read.id, read.generation, read.outcome),
            (first, 3, Ok(json!("en")))
        );
        assert!(state.done.is_empty());
        drop(state);
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            2,
            "one wake for each answer, none for the line passing by"
        );
    }

    #[test]
    fn a_run_that_ended_is_not_ready_whatever_the_core_says_after_it() {
        let (shared, wakes) = counted(0);
        let mut ready = Slices::default();
        ready.status.ready = true;
        // The run ends while its start-up is about to say "ready": the end is heard first.
        shared.ended(-1);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        shared.observe(&change(1, Changed::STATUS, &ready, None));
        assert!(!shared.is_ready());
        assert!(!shared.lock().slices.status.ready);
        assert!(shared.lock().changed_since(0).is_empty(), "no change of the status");
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "nothing to draw again");
        // What the start-up sends after it changes its own slice only.
        ready.appearance.language = "ja".into();
        let told = line(200, "/run/selected_mic_device", json!("Mic"), None);
        shared.observe(&change(2, Changed::APPEARANCE | Changed::SETTINGS, &ready, Some(told)));
        assert_eq!(shared.lock().changed_since(0), Changed::APPEARANCE | Changed::SETTINGS);
        assert_eq!(shared.lock().slices.appearance.language, "ja");
        assert!(!shared.is_ready());

        // In the usual order the end takes the readiness away with it.
        let (shared, _) = counted(0);
        shared.observe(&change(1, Changed::STATUS, &ready, None));
        assert!(shared.is_ready());
        shared.ended(0);
        assert!(!shared.is_ready());
        assert!(!shared.lock().slices.status.ready);
    }

    #[test]
    fn an_end_that_takes_the_readiness_away_is_a_change_of_the_status() {
        let (shared, wakes) = counted(0);
        let mut ready = Slices::default();
        ready.status.ready = true;
        shared.observe(&change(1, Changed::STATUS, &ready, None));
        let mut watch = Watch::new();
        watch.poll_state(&shared.lock());
        assert!(watch.poll_state(&shared.lock()).is_empty());

        // The end is heard, and the core has not said "not ready" before it.
        shared.ended(0);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert_eq!(shared.lock().changed_since(1), Changed::STATUS);
        assert_eq!(
            watch.poll_state(&shared.lock()),
            Changed::STATUS,
            "a screen that shows the readiness reads it again"
        );
        assert!(watch.poll_state(&shared.lock()).is_empty(), "once");
        assert_eq!(shared.lock().generation, 2, "the link numbered the change");

        // What the core numbers after it is still taken, one further on, and in its order.
        ready.appearance.language = "ja".into();
        shared.observe(&change(2, Changed::APPEARANCE, &ready, None));
        assert_eq!(watch.poll_state(&shared.lock()), Changed::APPEARANCE);
        assert_eq!(shared.lock().slices.appearance.language, "ja");
        assert_eq!(shared.lock().generation, 3);
        shared.observe(&change(2, Changed::QUICK_CHAT, &ready, None));
        assert_eq!(shared.lock().generation, 3, "a change taken is not taken twice");
        assert!(!shared.is_ready());

        // In the usual order the core says "not ready" first, and the end adds no change.
        let (shared, _) = counted(0);
        shared.observe(&change(1, Changed::STATUS, &ready, None));
        shared.observe(&change(2, Changed::STATUS, &Slices::default(), None));
        let mut watch = Watch::new();
        watch.poll_state(&shared.lock());
        shared.ended(0);
        assert!(watch.poll_state(&shared.lock()).is_empty());
        assert_eq!(shared.lock().generation, 2, "the core's own numbers");
    }

    #[test]
    fn only_the_first_stop_saves_and_the_others_wait_until_it_has() {
        let far = || Instant::now() + Duration::from_secs(20);
        let stop = Arc::new(StopOnce::default());
        let saves = Arc::new(AtomicUsize::new(0));
        let (entered, is_saving) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let first = {
            let (stop, saves) = (Arc::clone(&stop), Arc::clone(&saves));
            std::thread::spawn(move || {
                stop.open(far(), || {
                    entered.send(()).unwrap();
                    // The save is held up, as by a disk that stalls.
                    released.recv().unwrap();
                    saves.fetch_add(1, Ordering::SeqCst);
                })
            })
        };
        is_saving.recv().unwrap();

        // A call that comes meanwhile neither saves nor goes on to stop the run: its limit runs out.
        let count = || { saves.fetch_add(1, Ordering::SeqCst); };
        let began = Instant::now();
        assert!(!stop.open(began + Duration::from_millis(50), count));
        assert!(began.elapsed() >= Duration::from_millis(50));
        assert_eq!(saves.load(Ordering::SeqCst), 0);

        // One that is still waiting goes on once the save is over, and does not save either.
        let second = {
            let (stop, saves) = (Arc::clone(&stop), Arc::clone(&saves));
            std::thread::spawn(move || stop.open(far(), || { saves.fetch_add(1, Ordering::SeqCst); }))
        };
        release.send(()).unwrap();
        assert!(first.join().unwrap());
        assert!(second.join().unwrap());
        assert!(stop.open(Instant::now(), count), "and so does every call after it");
        assert_eq!(saves.load(Ordering::SeqCst), 1, "saved once, by the first call");

        // A first call that panics does not leave the others waiting.
        let stop = Arc::new(StopOnce::default());
        let panicking = Arc::clone(&stop);
        assert!(std::thread::spawn(move || panicking.open(far(), || panic!("the save failed"))).join().is_err());
        assert!(stop.open(Instant::now(), || unreachable!()));
    }

    #[test]
    fn a_control_reads_again_only_once_its_request_is_no_longer_pending() {
        let mut slot = RequestSlot::new();
        assert!(!slot.reads_again(false));
        assert!(slot.reads_again(true), "nothing pending: a change is read at once");
        assert!(!slot.reads_again(false));

        // A change passed over while the request is pending is read once the answer is taken.
        let shared = Arc::new(Shared::new(0));
        let (id, _) = shared.begin("/set/data/ui_scaling");
        slot.latest = Some((Arc::downgrade(&shared), id));
        assert!(!slot.reads_again(true));
        assert!(!slot.reads_again(false));
        slot.cancel();
        assert!(shared.lock().pending.is_empty(), "given up on the link it was sent to");
        assert!(slot.reads_again(false), "the choice shown was given up");
        assert!(!slot.reads_again(false), "once");

        // A request given up after its link is gone leaves the slot free.
        slot.latest = Some((Weak::new(), id));
        slot.cancel();
        assert!(!slot.is_pending());
    }

    #[test]
    fn a_slot_that_goes_away_leaves_no_request_and_no_answer_on_its_link() {
        let slices = Slices::default();
        let shared = Arc::new(Shared::new(0));

        // Gone while its request is pending: the answer that comes later is not kept.
        let (id, _) = shared.begin("/set/data/ui_scaling");
        let mut slot = RequestSlot::new();
        slot.latest = Some((Arc::downgrade(&shared), id));
        drop(slot);
        assert!(shared.lock().pending.is_empty());
        let late = line(200, "/set/data/ui_scaling", json!(150), Some(id.wire()));
        shared.observe(&change(1, Changed::APPEARANCE, &slices, Some(late)));
        assert!(shared.lock().done.is_empty());

        // Gone with an answer it never took: the answer goes with it.
        let (id, _) = shared.begin("/set/data/ui_scaling");
        let mut slot = RequestSlot::new();
        slot.latest = Some((Arc::downgrade(&shared), id));
        let answered = line(200, "/set/data/ui_scaling", json!(160), Some(id.wire()));
        shared.observe(&change(2, Changed::APPEARANCE, &slices, Some(answered)));
        assert!(shared.lock().done.contains_key(&id));
        drop(slot);
        assert!(shared.lock().done.is_empty());

        // A slot whose link is gone goes away quietly.
        let mut slot = RequestSlot::new();
        slot.latest = Some((Weak::new(), id));
        drop(slot);
    }

    #[test]
    fn a_slot_asked_with_another_link_gives_up_its_request_and_reads_again() {
        let slices = Slices::default();
        let first = Arc::new(Shared::new(0));
        let second = Arc::new(Shared::new(0));
        let (id, _) = first.begin("/set/data/ui_scaling");
        let mut slot = RequestSlot::new();
        slot.latest = Some((Arc::downgrade(&first), id));
        // The other link holds an answer under the same number.
        let (other, _) = second.begin("/get/data/ui_scaling");
        assert_eq!(other, id, "each link numbers its requests from one");
        let read = line(200, "/get/data/ui_scaling", json!(120), Some(other.wire()));
        second.observe(&change(1, Changed::NOTHING, &slices, Some(read)));

        // The screen goes on to the other link while its choice is pending on the first.
        assert!(!slot.reads_again(true), "pending: the choice is kept on the link it was sent to");
        assert_eq!(slot.poll_shared(&second), None, "the other link's answer is not the slot's");
        assert!(!slot.is_pending(), "the request was left behind with its link");
        assert!(first.lock().pending.is_empty(), "given up on the link it was sent to");
        assert!(second.lock().done.contains_key(&other), "the other link's requests are left alone");
        assert!(slot.reads_again(false), "the control reads the other link's value");
        assert!(!slot.reads_again(false), "once");

        // The answer that comes on the first link after that is dropped.
        let late = line(200, "/set/data/ui_scaling", json!(150), Some(id.wire()));
        first.observe(&change(1, Changed::APPEARANCE, &slices, Some(late)));
        assert!(first.lock().done.is_empty());
        assert_eq!(slot.poll_shared(&first), None);

        // An answer not taken yet is given up the same way.
        let (id, _) = first.begin("/set/data/ui_scaling");
        slot.latest = Some((Arc::downgrade(&first), id));
        let answered = line(200, "/set/data/ui_scaling", json!(160), Some(id.wire()));
        first.observe(&change(2, Changed::APPEARANCE, &slices, Some(answered)));
        assert_eq!(slot.poll_shared(&second), None);
        assert!(first.lock().done.is_empty());
        assert!(slot.reads_again(false));

        // So is the request of a link that is gone.
        slot.latest = Some((Weak::new(), id));
        assert_eq!(slot.poll_shared(&second), None);
        assert!(!slot.is_pending());
        assert!(slot.reads_again(false));

        // On the link the request was sent to, the slot waits for the answer and takes it once.
        let (id, _) = second.begin("/set/data/ui_scaling");
        slot.latest = Some((Arc::downgrade(&second), id));
        assert_eq!(slot.poll_shared(&second), None);
        assert!(slot.is_pending());
        assert!(!slot.reads_again(true));
        let answered = line(200, "/set/data/ui_scaling", json!(170), Some(id.wire()));
        second.observe(&change(2, Changed::APPEARANCE, &slices, Some(answered)));
        assert_eq!(slot.poll_shared(&second).map(|reply| reply.outcome), Some(Ok(json!(170))));
        assert!(!slot.is_pending());
        assert!(slot.reads_again(false), "the change passed over is read with the answer");
        assert!(format!("{slot:?}").starts_with("RequestSlot"));
        assert!(!RequestSlot::default().is_pending());
    }

    #[test]
    fn an_error_without_a_code_says_what_the_core_said() {
        assert_eq!(
            CoreError::refused(404, json!("Invalid endpoint")).to_string(),
            "Invalid endpoint"
        );
        assert_eq!(
            CoreError::refused(409, json!({ "error_code": "tts_disabled" })).to_string(),
            "tts_disabled"
        );
        assert_eq!(
            CoreError::refused(400, json!({ "message": "No" })).to_string(),
            "No"
        );
        assert_eq!(CoreError::refused(500, Value::Null).to_string(), "HTTP 500");
        let ended = CoreError::RunEnded { exit_code: -1 };
        assert_eq!((ended.status(), ended.error_code()), (None, None));
        assert_eq!(ended.to_string(), "the core ended (exit code -1)");
    }

    #[test]
    fn an_answer_to_a_request_given_up_is_dropped() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        let (id, _) = shared.begin("/set/data/ui_scaling");
        shared.lock().pending.remove(&id);
        shared.observe(&change(
            1,
            Changed::NOTHING,
            &slices,
            Some(line(
                400,
                "/set/data/ui_scaling",
                json!({}),
                Some(id.wire()),
            )),
        ));
        assert!(shared.lock().done.is_empty());
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_runs_end_answers_what_is_pending_and_what_is_sent_after_it() {
        let (shared, wakes) = counted(0);
        let slices = Slices::default();
        shared.observe(&change(3, Changed::STATUS, &slices, None));
        let (pending, _) = shared.begin("/set/data/ui_scaling");
        shared.ended(-1);
        assert_eq!(wakes.load(Ordering::SeqCst), 2, "the change, then the end");
        let (late, sent) = shared.begin("/get/data/ui_language");
        assert!(!sent, "nothing is written to a run that ended");

        let mut state = shared.lock();
        assert_eq!(state.exit_code, Some(-1));
        assert!(state.pending.is_empty());
        for (id, endpoint) in [
            (pending, "/set/data/ui_scaling"),
            (late, "/get/data/ui_language"),
        ] {
            let (_, reply) = state.done.remove(&id).expect("answered with the end");
            assert_eq!(
                reply,
                Reply {
                    id,
                    endpoint: endpoint.into(),
                    generation: 3,
                    outcome: Err(CoreError::RunEnded { exit_code: -1 })
                }
            );
        }
    }
}
