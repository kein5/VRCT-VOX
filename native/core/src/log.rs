//! The diagnostic logs: `process.log` (requests, answers and steps) and `error.log`.
//!
//! The rules are those of [`src-python/utils.py`]:
//!
//! - Values of endpoints whose name looks secret (`auth_key`, `token`, `voice_settings`, ...) are
//!   written as `***MASKED***`, and so are such keys inside an aggregate answer.
//! - Conversation text (chat, transcripts, translations, OCR) is never written: the fields that
//!   carry it are replaced with `***CONVERSATION***`, and the high-rate or private notifications
//!   (`/run/realtime_caption`, `/run/io_trace`, ...) are not logged at all.
//! - Successful answers to the states the UI polls, and the volume meters, are not logged.
//! - URLs lose their user info and their query values.
//! - A file over 10 MB is emptied and written again from the start.
//!
//! Each file is written by a thread of its own (#1797). A writer makes its line, with the time it
//! was handed over, and puts it in the file's queue; it never waits for the file, so a write that
//! stalls holds up no one but that file's thread. Up to [`QUEUE_LIMIT`] of lines wait for each
//! file or are being written to it; a line that comes while more do is dropped, and so is every
//! line after it until the file has caught up, which then gets one line that says how many were.
//! The end of a run waits up to [`FLUSH_LIMIT`] for the queues to be written
//! ([`Log::flush`]), before anyone hears that the run ended.
//!
//! [`src-python/utils.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/utils.py

use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions, create_dir_all};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const LIMIT: u64 = 10 * 1024 * 1024;

/// How many bytes of lines a file may hold that are not written yet: those waiting and those
/// being written. A line is taken while fewer are held, so a file holds at most this and one line
/// more, and a single long line is not dropped for its length alone. The value is an estimate, not
/// a measure: room for a long stall, and little memory beside the models.
pub const QUEUE_LIMIT: usize = 4 * 1024 * 1024;

/// How long the end of a run waits for the writer threads to write the lines they were handed.
pub const FLUSH_LIMIT: Duration = Duration::from_secs(2);

/// Python's markers, `client_id` for the Client ID that goes with Papago's secret (core only),
/// `user_model`: the names and file paths of the models a user registers (#403),
/// `translation_catalog`: the names, folders, addresses and keys of the translation entries a
/// user adds (#413, core only), `vocabulary`: the term dictionary in the realtime speech
/// recognition settings, which holds the names of people and places (#446, core only), and
/// `speaker_names`: the names a user gives the voices that speaker diarization tells apart
/// (#447, core only), `saved_phrases`: the phrases a user saves to speak and send (#445,
/// core only), and `proxy_names` and `proxy_transcript`: the user's call names and what proxy
/// conversation heard and answered (#1563, core only). `listening_model` covers both the
/// saved path and the previous path sent in `expected_listening_model` when clearing it.
pub const SENSITIVE_ENDPOINT_MARKERS: [&str; 17] = [
    "auth_key",
    "api_key",
    "password",
    "token",
    "secret",
    "voice_settings",
    "instructions",
    "client_id",
    "user_model",
    "translation_catalog",
    "transcription_catalog",
    "vocabulary",
    "speaker_names",
    "saved_phrases",
    "proxy_names",
    "proxy_transcript",
    "listening_model",
];

/// Notifications that are never written to the log.
pub const UNLOGGED_ENDPOINTS: [&str; 4] = ["/run/vr_panel_pointer", "/run/realtime_caption", "/run/word_filter", "/run/io_trace"];

/// States the UI asks for every 0.5 to 2 s (the flow panel's route map and GPU memory only
/// while it is shown).
pub const POLLED_ENDPOINTS: [&str; 19] = [
    "/get/data/ocr_capture_status",
    // Every second while a Talk AI conversation is open (#388): whether the voice and screen go.
    "/get/data/talk_ai_status",
    // Every two seconds while the proxy conversation's section is shown (#1564): what a start needs.
    "/get/data/talk_ai_proxy_readiness",
    // Every second while a GPU check runs (#288); it carries the report once it ends.
    "/get/data/gpu_check_state",
    "/get/data/voice_status",
    "/get/data/voice_audition_state",
    // Every 500 ms while a saved phrase is recorded into its audio (#1746).
    "/get/data/saved_phrases_recording",
    "/get/data/voice_route",
    "/get/data/direct_voice_state",
    "/get/data/speech_server_state",
    "/get/data/realtime_asr_state",
    // Every 500 ms while the recorder recognises the microphone (#1622).
    "/get/data/recorder_level",
    "/get/data/model_download_state",
    "/get/data/model_download_hardware",
    "/get/data/vc_runtime_state",
    "/get/data/io_flow",
    "/get/data/gpu_memory",
    // Every 2 s while a window shows the resource readout (#1924).
    "/get/data/resource_usage",
    // Every 2 s while the main window is in sight, for the switches' forecast (#1925).
    "/get/data/resource_forecast",
];

const METER_ENDPOINTS: [&str; 2] = ["/run/check_mic_volume", "/run/check_speaker_volume"];

const CONVERSATION_ENDPOINTS: [&str; 4] = [
    "/run/send_message_box",
    "/run/transcription_send_mic_message",
    "/run/transcription_receive_speaker_message",
    "/run/transcription_ocr_message",
];

const CONVERSATION_KEYS: [&str; 6] = ["message", "original", "translation", "translations", "transliteration", "text"];

pub fn is_sensitive_endpoint(endpoint: &str) -> bool {
    let lowered = endpoint.to_lowercase().replace(' ', "_");
    SENSITIVE_ENDPOINT_MARKERS.iter().any(|marker| lowered.contains(marker))
}

/// A successful answer to a polled state, or a meter value: not logged.
pub fn is_quiet_poll(endpoint: &str, status: u16) -> bool {
    status == 200 && (POLLED_ENDPOINTS.contains(&endpoint) || METER_ENDPOINTS.contains(&endpoint))
}

fn mask_value(value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::String(s) if s.is_empty() => value.clone(),
        _ => Value::String("***MASKED***".into()),
    }
}

/// Masks every value under a key that looks secret, at any depth.
pub fn mask_sensitive(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, item)| {
                    let item = if is_sensitive_endpoint(key) { mask_value(item) } else { mask_sensitive(item) };
                    (key.clone(), item)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(mask_sensitive).collect()),
        _ => value.clone(),
    }
}

fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// Replaces the text of a chat, a transcript or a translation.
pub fn redact_conversation(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, item)| {
                    let item = if CONVERSATION_KEYS.contains(&key.as_str()) && !empty(item) {
                        Value::String("***CONVERSATION***".into())
                    } else {
                        redact_conversation(item)
                    };
                    (key.clone(), item)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact_conversation).collect()),
        _ => value.clone(),
    }
}

/// `redact_urls`: user info and query values removed from every URL in the strings of a value.
pub fn redact_urls(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(object.iter().map(|(k, v)| (k.clone(), redact_urls(v))).collect()),
        Value::Array(items) => Value::Array(items.iter().map(redact_urls).collect()),
        Value::String(text) => Value::String(redact_urls_in(text)),
        _ => value.clone(),
    }
}

pub fn redact_urls_in(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < text.len() {
        let rest = &lower[index..];
        let start = [rest.find("http://"), rest.find("https://")].into_iter().flatten().min();
        let Some(offset) = start else {
            out.push_str(&text[index..]);
            break;
        };
        let begin = index + offset;
        out.push_str(&text[index..begin]);
        let end = text[begin..]
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || *c == '<' || *c == '>')
            .map_or(text.len(), |(i, _)| begin + i);
        out.push_str(&redact_url(&text[begin..end]));
        index = end;
    }
    out
}

fn redact_url(url: &str) -> String {
    let (before_fragment, _) = url.split_once('#').unwrap_or((url, ""));
    let (base, query) = before_fragment.split_once('?').map_or((before_fragment, None), |(b, q)| (b, Some(q)));
    let Some((scheme, rest)) = base.split_once("://") else {
        return "[redacted URL]".into();
    };
    let (authority, path) = rest.find('/').map_or((rest, ""), |i| (&rest[..i], &rest[i..]));
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let mut out = format!("{scheme}://{authority}{path}");
    if let Some(query) = query {
        let keys: Vec<String> = query
            .split(['&', ';'])
            .filter(|part| !part.is_empty())
            .map(|part| format!("{}=REDACTED", part.split_once('=').map_or(part, |(k, _)| k)))
            .collect();
        if !keys.is_empty() {
            out.push('?');
            out.push_str(&keys.join("&"));
        }
    }
    out
}

/// The forms of the user's home folder as they appear in paths (`C:\Users\name`, and with `/`),
/// from `USERPROFILE` on Windows and `HOME` elsewhere. Empty when it is unknown or too short to
/// replace safely (`/`).
pub fn home_prefixes() -> Vec<String> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let Some(home) = std::env::var_os(variable).map(|h| h.to_string_lossy().trim_end_matches(['/', '\\']).to_string()) else {
        return Vec::new();
    };
    if home.chars().filter(|c| !matches!(c, '/' | '\\')).count() < 2 {
        return Vec::new();
    }
    let short = short_name(&home);
    home_forms(&home, short)
}

/// How a home folder can be written: as it is, with `/`, with each `\` doubled (Rust's `{:?}` and
/// JSON escapes), and the same for its 8.3 short name (`C:\Users\TARO~1`) when it has one.
fn home_forms(home: &str, short: Option<String>) -> Vec<String> {
    let mut forms = Vec::new();
    for base in std::iter::once(home.to_string()).chain(short) {
        for form in [base.clone(), base.replace('\\', "/"), base.replace('\\', "\\\\")] {
            if !forms.contains(&form) {
                forms.push(form);
            }
        }
    }
    forms
}

/// The 8.3 short form of `path`, when it differs.
#[cfg(windows)]
fn short_name(path: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let length = unsafe { GetShortPathNameW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if length == 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize];
    let written = unsafe { GetShortPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), length) };
    if written == 0 || written >= length {
        return None;
    }
    let short = String::from_utf16(&buffer[..written as usize]).ok()?;
    (!short.eq_ignore_ascii_case(path)).then_some(short)
}

#[cfg(not(windows))]
fn short_name(_path: &str) -> Option<String> {
    None
}

/// Whether the home folder's name ends where `rest` begins: `rest` does not go on with more of a
/// name (`C:\Users\Taro2`, `C:\Users\TARO~1`). A full stop ends it only before a space or the end.
fn ends_name(rest: &str) -> bool {
    let mut chars = rest.chars();
    match chars.next() {
        None => true,
        Some('.') => chars.next().is_none_or(char::is_whitespace),
        Some(c) => !(c.is_alphanumeric() || matches!(c, '_' | '-' | '~' | '$')),
    }
}

/// Every string of a value with the home folder written `~`: the folder's name is the user's
/// name on the OS, which a log attached to a bug report must not carry.
pub fn redact_home(value: &Value, homes: &[String]) -> Value {
    if homes.is_empty() {
        return value.clone();
    }
    match value {
        Value::Object(object) => Value::Object(object.iter().map(|(k, v)| (k.clone(), redact_home(v, homes))).collect()),
        Value::Array(items) => Value::Array(items.iter().map(|v| redact_home(v, homes)).collect()),
        Value::String(text) => Value::String(redact_home_in(text, homes)),
        _ => value.clone(),
    }
}

/// `text` with each home folder written `~` where its name ends ([`ends_name`]): before a
/// separator, a quote, a bracket, a line break or the end. Windows paths are matched without
/// regard to ASCII case.
pub fn redact_home_in(text: &str, homes: &[String]) -> String {
    let mut out = text.to_string();
    for home in homes {
        out = replace_path_prefix(&out, home);
    }
    out
}

fn replace_path_prefix(text: &str, home: &str) -> String {
    let fold = |s: &str| if cfg!(windows) { s.to_ascii_lowercase() } else { s.to_string() };
    let (haystack, needle) = (fold(text), fold(home));
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(offset) = haystack[index..].find(&needle) {
        let begin = index + offset;
        let end = begin + needle.len();
        let boundary = ends_name(&text[end..]);
        out.push_str(&text[index..begin]);
        out.push_str(if boundary { "~" } else { &text[begin..end] });
        index = end;
    }
    out.push_str(&text[index..]);
    out
}

/// The shape of a value without its contents, for an answer that could not be written.
pub fn shape_of(value: &Value, depth: usize) -> Value {
    if depth >= 4 {
        return Value::String("...".into());
    }
    match value {
        Value::Object(object) => Value::Object(object.iter().take(20).map(|(k, v)| (k.clone(), shape_of(v, depth + 1))).collect()),
        Value::Array(items) => {
            let mut shapes: Vec<Value> = items.iter().take(5).map(|v| shape_of(v, depth + 1)).collect();
            if items.len() > 5 {
                shapes.push(Value::String(format!("... {} items", items.len())));
            }
            Value::Array(shapes)
        }
        Value::Null => Value::String("NoneType".into()),
        Value::Bool(_) => Value::String("bool".into()),
        Value::Number(n) => Value::String(if n.is_f64() { "float" } else { "int" }.into()),
        Value::String(_) => Value::String("str".into()),
    }
}

struct LogFile {
    path: PathBuf,
    file: Option<File>,
}

impl LogFile {
    /// Writes one line, which holds its time, name and level already.
    fn write(&mut self, line: &str) {
        if self.file.is_none() {
            if let Some(parent) = self.path.parent() {
                let _ = create_dir_all(parent);
            }
            self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        }
        let Some(file) = self.file.as_mut() else {
            return;
        };
        if file.metadata().is_ok_and(|m| m.len() > LIMIT) {
            // Emptied in place rather than rotated: a numbered backup used to wake the dev file watcher.
            let _ = file.set_len(0);
        }
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

/// The lines waiting for a file's writer thread.
struct Queue {
    lines: VecDeque<String>,
    /// The bytes of the lines taken and not written yet: those in `lines`, and those the writer
    /// took and is writing.
    bytes: usize,
    /// No line is taken while `bytes` is this or more.
    limit: usize,
    /// The lines dropped since the writer last took the queue. While there are any, no line is
    /// taken: the note of them goes after every line taken before them.
    dropped: u64,
    /// The lines handed over since the log was made, the dropped ones included, and how many of
    /// them are done: written, or, when dropped, told of by the note.
    accepted: u64,
    written: u64,
    /// The log was dropped: the writer writes what is left and ends.
    closed: bool,
}

impl Queue {
    fn pending(&self) -> bool {
        !self.lines.is_empty() || self.dropped > 0
    }
}

/// One file, its queue, and what its writer thread waits on.
struct Shared {
    /// The name each line of the file carries: `process` or `error`.
    name: &'static str,
    queue: Mutex<Queue>,
    /// The writer hears that lines came or that the log was dropped.
    arrived: Condvar,
    /// [`Log::flush`] hears that lines were written.
    wrote: Condvar,
    /// The file, held by whoever writes it: the writer thread, or the writer's own thread when the
    /// writer thread could not start. The lines are taken from the queue under this lock, so they
    /// reach the file in the order they came.
    file: Mutex<LogFile>,
    /// Called with each line before it is written (tests): a hook that blocks stalls that line.
    #[cfg(test)]
    before_line: Mutex<Option<Box<dyn Fn(&str) + Send + Sync>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn new(name: &'static str, path: PathBuf) -> Self {
        Self {
            name,
            queue: Mutex::new(Queue { lines: VecDeque::new(), bytes: 0, limit: QUEUE_LIMIT, dropped: 0, accepted: 0, written: 0, closed: false }),
            arrived: Condvar::new(),
            wrote: Condvar::new(),
            file: Mutex::new(LogFile { path, file: None }),
            #[cfg(test)]
            before_line: Mutex::new(None),
        }
    }

    /// The writer thread: writes what comes until the log is dropped and the queue is empty.
    fn run(&self) {
        loop {
            {
                let queue = lock(&self.queue);
                let queue = self.arrived.wait_while(queue, |queue| !queue.pending() && !queue.closed).unwrap_or_else(PoisonError::into_inner);
                if !queue.pending() {
                    return;
                }
            }
            self.write_waiting();
        }
    }

    /// Writes every line in the queue, then one line for the lines dropped meanwhile: they were
    /// dropped after every line taken, as none is taken once one is dropped. Each line is done as
    /// soon as it is written, so a flush does not wait for a later line of the same batch; the
    /// dropped lines are done once the note is written.
    fn write_waiting(&self) {
        let mut file = lock(&self.file);
        let (lines, dropped) = {
            let mut queue = lock(&self.queue);
            (std::mem::take(&mut queue.lines), std::mem::take(&mut queue.dropped))
        };
        for line in lines {
            self.before_line(&line);
            file.write(&line);
            self.done(1, line.len());
        }
        if dropped > 0 {
            let what = if dropped == 1 { "1 line was".to_string() } else { format!("{dropped} lines were") };
            let note = format!("{} - {} - WARNING - {what} dropped: the log could not keep up", timestamp(), self.name);
            self.before_line(&note);
            file.write(&note);
            self.done(dropped, 0);
        }
    }

    /// `lines` lines of `bytes` bytes are done.
    fn done(&self, lines: u64, bytes: usize) {
        {
            let mut queue = lock(&self.queue);
            queue.bytes -= bytes;
            queue.written += lines;
        }
        self.wrote.notify_all();
    }

    #[cfg(test)]
    fn before_line(&self, line: &str) {
        if let Some(hook) = lock(&self.before_line).as_ref() {
            hook(line);
        }
    }

    #[cfg(not(test))]
    fn before_line(&self, _line: &str) {}

    /// How many lines the queue has taken so far.
    fn accepted(&self) -> u64 {
        lock(&self.queue).accepted
    }

    /// Waits up to `limit` until the first `target` lines taken have been written.
    fn wait_for(&self, target: u64, limit: Duration) -> bool {
        let queue = lock(&self.queue);
        let (queue, _) = self.wrote.wait_timeout_while(queue, limit, |queue| queue.written < target).unwrap_or_else(PoisonError::into_inner);
        queue.written >= target
    }

    /// Waits up to `limit` for every line this file has taken so far (tests).
    #[cfg(test)]
    fn flush(&self, limit: Duration) -> bool {
        self.wait_for(self.accepted(), limit)
    }
}

/// A file's writer thread. When the thread could not start, each writer writes the queue itself,
/// as before #1797.
struct Writer {
    shared: Arc<Shared>,
    threaded: bool,
}

impl Writer {
    /// Writes `path`, through a thread of its own when `thread` and it starts.
    fn start(name: &'static str, path: PathBuf, thread: bool) -> Self {
        let shared = Arc::new(Shared::new(name, path));
        let writer = Arc::clone(&shared);
        let threaded = thread && std::thread::Builder::new().name(format!("log_{name}")).spawn(move || writer.run()).is_ok();
        Self { shared, threaded }
    }

    /// Hands a line over with the time now. It is dropped when the queue is full.
    fn hand_over(&self, level: &str, text: &str) {
        let shared = &self.shared;
        {
            let mut queue = lock(&shared.queue);
            // A dropped line counts too: a flush after it waits for the note of it.
            queue.accepted += 1;
            if queue.dropped > 0 || queue.bytes >= queue.limit {
                queue.dropped += 1;
                return;
            }
            // The time under the queue's lock, so the times in a file go in the order of its lines.
            let line = format!("{} - {} - {level} - {text}", timestamp(), shared.name);
            queue.bytes += line.len();
            queue.lines.push_back(line);
        }
        if self.threaded {
            shared.arrived.notify_one();
        } else {
            // Without the thread, the caller that writes also writes what came meanwhile, the note
            // of a line dropped while it wrote included: a dropped line's caller does not write.
            while lock(&shared.queue).pending() {
                shared.write_waiting();
            }
        }
    }
}

impl Drop for Writer {
    /// The writer thread writes what is left and ends. Nothing waits for it here: the end of a
    /// run has waited already ([`Log::flush`]), and a disk that stalls must not hold up whoever
    /// drops the last handle.
    fn drop(&mut self) {
        lock(&self.shared.queue).closed = true;
        self.shared.arrived.notify_all();
    }
}

/// Both files held, as a write that stalls holds them: lines wait in the queues until this is
/// dropped ([`Log::hold_files`]).
pub struct HeldFiles<'a> {
    _files: [MutexGuard<'a, LogFile>; 2],
}

fn timestamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02},{:03} UTC", rem / 3600, rem % 3600 / 60, rem % 60, now.subsec_millis())
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The two log files of one backend run, each written by a thread of its own: a write to one
/// that stalls holds up no line of the other, and the lines of one never take the other's room.
pub struct Log {
    /// `None` when the log writes nowhere.
    files: Option<Files>,
    /// The home folder's forms, written `~` ([`redact_home`]).
    homes: Vec<String>,
}

struct Files {
    process: Writer,
    error: Writer,
}

impl Log {
    /// Logs in `directory` (`<settings folder>/logs`). `process.log` starts empty, as `removeLog` did.
    pub fn new(directory: &Path) -> Self {
        let _ = create_dir_all(directory);
        let _ = File::create(directory.join("process.log"));
        Self::writing(directory, true)
    }

    /// Logs in `directory` after what an earlier run of this process wrote there: a run started
    /// again after a failed one keeps the failed run's record (the 10 MB rule still applies).
    pub fn continuing(directory: &Path) -> Self {
        let _ = create_dir_all(directory);
        Self::writing(directory, true)
    }

    /// Logs in `directory`, through the writer threads when `thread` and they start.
    fn writing(directory: &Path, thread: bool) -> Self {
        let files = Files {
            process: Writer::start("process", directory.join("process.log"), thread),
            error: Writer::start("error", directory.join("error.log"), thread),
        };
        Self { files: Some(files), homes: home_prefixes() }
    }

    /// A log that writes nowhere.
    pub fn disabled() -> Self {
        Self { files: None, homes: Vec::new() }
    }

    /// Writes `home` as `~` instead of the user's home folder (tests).
    pub fn with_home(mut self, home: &str) -> Self {
        self.homes = home_forms(home, None);
        self
    }

    /// Holds both files until the guard is dropped, as a write that stalls would: lines wait in
    /// the queues meanwhile (tests). `None` for a log that writes nowhere.
    pub fn hold_files(&self) -> Option<HeldFiles<'_>> {
        self.files.as_ref().map(|files| HeldFiles { _files: [lock(&files.process.shared.file), lock(&files.error.shared.file)] })
    }

    /// Waits up to `limit` until every line handed to the log before this call has been written,
    /// or, when it was dropped, the note of it; false when the limit passed first. A line the file
    /// refused counts as written.
    pub fn flush(&self, limit: Duration) -> bool {
        self.flush_marked(self.mark(), limit)
    }

    /// How many lines each file has taken so far: what [`Log::flush`] waits for.
    fn mark(&self) -> [u64; 2] {
        self.files.as_ref().map_or([0, 0], |files| [files.error.shared.accepted(), files.process.shared.accepted()])
    }

    /// Waits up to `limit` for the lines of `mark`, taken from both files before either wait: a
    /// line handed to one file while the other is waited for is not waited for.
    fn flush_marked(&self, mark: [u64; 2], limit: Duration) -> bool {
        let Some(files) = &self.files else {
            return true;
        };
        let deadline = Instant::now() + limit;
        [&files.error, &files.process].into_iter().zip(mark).all(|(writer, target)| writer.shared.wait_for(target, deadline.saturating_duration_since(Instant::now())))
    }

    /// `printLog(label, data)`: a step, or a request as it arrived. Secret-looking keys inside
    /// a request are masked as in an answer (the realtime settings' `vocabulary`, #446).
    pub fn step(&self, label: &str, data: Option<&Value>) {
        let Some(files) = &self.files else {
            return;
        };
        let data = data.cloned().unwrap_or(Value::Null);
        let mut logged = if is_sensitive_endpoint(label) { mask_value(&data) } else { mask_sensitive(&data) };
        if CONVERSATION_ENDPOINTS.contains(&label) {
            logged = redact_conversation(&logged);
        }
        let mut record = Map::new();
        record.insert("status".into(), 348.into());
        record.insert("log".into(), Value::String(redact_home_in(&redact_urls_in(label), &self.homes)));
        record.insert("data".into(), redact_home(&redact_urls(&logged), &self.homes));
        files.process.hand_over("INFO", &Value::Object(record).to_string());
    }

    /// `printResponse`: an answer or a notification, with the same masking.
    pub fn response(&self, status: u16, endpoint: Option<&str>, result: &Value) {
        let name = endpoint.unwrap_or("");
        let Some(files) = &self.files else {
            return;
        };
        if UNLOGGED_ENDPOINTS.contains(&name) || is_quiet_poll(name, status) {
            return;
        }
        let mut logged = if is_sensitive_endpoint(name) { mask_value(result) } else { mask_sensitive(result) };
        if CONVERSATION_ENDPOINTS.contains(&name) {
            logged = redact_conversation(&logged);
        }
        let mut record = Map::new();
        record.insert("status".into(), status.into());
        record.insert("endpoint".into(), endpoint.map_or(Value::Null, |e| Value::String(e.into())));
        record.insert("result".into(), redact_home(&redact_urls(&logged), &self.homes));
        files.process.hand_over("INFO", &Value::Object(record).to_string());
    }

    /// A failure: a fixed description, never the text or the value that caused it.
    pub fn error(&self, what: &str) {
        if let Some(files) = &self.files {
            files.error.hand_over("ERROR", &redact_home_in(&redact_urls_in(what), &self.homes));
        }
    }

    /// A failure by its code and why it happened (#1350): `CODE: origin: reason (detail)`. A
    /// cause holds fixed names and numbers only, never the text or the value that caused it.
    pub fn diagnostic(&self, code: impl std::fmt::Display, cause: &crate::errors::DiagnosticCause) {
        self.error(&format!("{code}: {cause}"));
    }
}

/// The sink the crates below the core write their causes through (#1796): the same line as
/// [`Log::diagnostic`].
impl astarot_error_codes::CauseSink for Log {
    fn diagnostic(&self, code: &str, cause: &crate::errors::DiagnosticCause) {
        Log::diagnostic(self, code, cause);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::mpsc;

    const TIMEOUT: Duration = Duration::from_secs(10);

    #[test]
    fn the_home_folder_is_written_as_a_tilde_in_paths_only() {
        let homes = vec![r"C:\Users\Taro".to_string(), "C:/Users/Taro".to_string()];
        assert_eq!(redact_home_in(r"C:\Users\Taro\AppData\Local\VRCT-VOX\translation-models", &homes), r"~\AppData\Local\VRCT-VOX\translation-models");
        assert_eq!(redact_home_in("C:/Users/Taro/certs/key.pem", &homes), "~/certs/key.pem");
        assert_eq!(redact_home_in(r"\\?\C:\Users\Taro\config.json", &homes), r"\\?\~\config.json");
        assert_eq!(redact_home_in(r"C:\Users\Taro", &homes), "~");
        // Another user whose name starts the same keeps the path.
        assert_eq!(redact_home_in(r"C:\Users\Taro2\file", &homes), r"C:\Users\Taro2\file");
        if cfg!(windows) {
            assert_eq!(redact_home_in(r"c:\users\taro\file", &homes), r"~\file");
        }
        let value = json!({ "backup": r"C:\Users\Taro\config.json.broken", "list": ["C:/Users/Taro/a"], "n": 1 });
        assert_eq!(redact_home(&value, &homes), json!({ "backup": r"~\config.json.broken", "list": ["~/a"], "n": 1 }));
        assert_eq!(redact_home(&value, &[]), value);
    }

    #[test]
    fn the_home_folder_is_found_in_brackets_lines_debug_text_and_its_short_name() {
        // #470: these ways of writing a path kept the user's name.
        let homes = home_forms(r"C:\Users\Taro", Some(r"C:\Users\TARO~1".to_string()));
        for (text, redacted) in [
            (r"(C:\Users\Taro)", "(~)"),
            (r"[C:\Users\Taro]", "[~]"),
            (r"C:\Users\Taro: denied", "~: denied"),
            ("C:\\Users\\Taro\nnext", "~\nnext"),
            (r"saved in C:\Users\Taro.", "saved in ~."),
            (r#"Os { path: "C:\\Users\\Taro\\a.txt" }"#, r#"Os { path: "~\\a.txt" }"#),
            (r"C:\Users\TARO~1\AppData", r"~\AppData"),
        ] {
            assert_eq!(redact_home_in(text, &homes), redacted, "{text}");
        }
        if cfg!(windows) {
            assert_eq!(redact_home_in(r"c:\users\taro~1\x", &homes), r"~\x");
        }
        // Other users, and other folders that only start the same, stay.
        for text in [r"C:\Users\Taro2\a", r"C:\Users\Taro.old\a", r"C:\Users\Taro_b", r"C:\Users\TARO~12\a", r"C:\Users\Taro-x"] {
            assert_eq!(redact_home_in(text, &homes), text);
        }
    }

    #[test]
    fn a_diagnostic_line_holds_the_code_and_the_cause_only() {
        use crate::errors::{Detail, DiagnosticCause, UiErrorCode};
        let dir = std::env::temp_dir().join(format!("vrct-log-diagnostic-{}", std::process::id()));
        let log = Log::new(&dir).with_home("/home/taro");
        let cause = DiagnosticCause::new("/home/taro/models", "said: hello").with(Detail::OsError(13));
        log.diagnostic(UiErrorCode::TranslationModelLoadFailed, &cause);
        log.diagnostic(UiErrorCode::SpeechServerExited, &DiagnosticCause::new("speech_server.launch", "exited").with(Detail::ExitStatus(1)));
        assert!(log.flush(TIMEOUT));
        let text = std::fs::read_to_string(dir.join("error.log")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("TRANSLATION_MODEL_LOAD_FAILED: unnamed: unnamed (os error 13)"), "{text}");
        assert!(text.contains("speech_server_exited: speech_server.launch: exited (exit status 1)"), "{text}");
        assert!(!text.contains("taro") && !text.contains("hello"), "{text}");
    }

    #[test]
    fn steps_answers_and_errors_leave_the_home_folder_out_of_the_files() {
        let dir = std::env::temp_dir().join(format!("vrct-log-test-{}", std::process::id()));
        let home = "/home/taro";
        let log = Log::new(&dir).with_home(home);
        log.step("Loaded /home/taro/.config/vrct-vox", Some(&json!({ "path": "/home/taro/.config/vrct-vox/config.json" })));
        log.response(200, Some("/get/data/model_download_catalog"), &json!({ "translation_models_folder": "/home/taro/.local/share/vrct-vox/translation-models" }));
        log.response(200, Some("/run/config_file_unreadable"), &json!({ "backup": "/home/taro/.config/vrct-vox/config.json.unreadable" }));
        log.error("could not open /home/taro/cert.pem");
        assert!(log.flush(TIMEOUT));
        let process = std::fs::read_to_string(dir.join("process.log")).unwrap();
        let errors = std::fs::read_to_string(dir.join("error.log")).unwrap();
        assert!(!process.contains("taro") && !errors.contains("taro"), "{process}\n{errors}");
        assert!(process.contains("~/.local/share/vrct-vox/translation-models"), "{process}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_refused_listening_change_does_not_log_the_previous_path() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let endpoint = "/set/data/speech_server_settings";
        let path = "D:/private-session/recognizer.gguf";
        log.step(endpoint, Some(&json!({"receive_data": {
            "profiles": {"asr": {"listening_model": ""}},
            "expected_listening_model": path,
        }})));
        log.response(409, Some(endpoint), &json!({"error_code":"settings_changed"}));
        log.response(200, Some("/get/data/speech_server_settings"), &json!({"profiles":{"asr":{"listening_model":path}}}));
        assert!(log.flush(TIMEOUT));
        let process = std::fs::read_to_string(dir.path().join("process.log")).unwrap();
        assert!(process.contains("expected_listening_model") && process.contains("settings_changed"));
        assert!(!process.contains("private-session") && !process.contains("recognizer.gguf"));
        assert_eq!(process.matches("***MASKED***").count(), 2);
    }

    #[test]
    fn the_term_dictionary_is_masked_in_a_request_and_its_answer() {
        // #446: the vocabulary holds names of people and places.
        let dir = std::env::temp_dir().join(format!("vrct-log-vocabulary-{}", std::process::id()));
        let log = Log::new(&dir);
        let settings = json!({ "model": "haas-ja", "vocabulary": { "builtin": true, "terms": ["猫丸=ねこまる"] } });
        log.step("/set/data/realtime_asr_settings", Some(&settings));
        log.response(200, Some("/run/initialization_complete"), &json!({ "realtime_asr_settings": settings }));
        assert!(log.flush(TIMEOUT));
        let process = std::fs::read_to_string(dir.join("process.log")).unwrap();
        assert!(!process.contains("猫丸"), "{process}");
        assert_eq!(process.matches("***MASKED***").count(), 2, "{process}");
        assert!(process.contains("haas-ja"), "the rest of the settings is still logged");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap_or_default()
    }

    impl Log {
        /// The writers of `process.log` and `error.log`.
        fn writers(&self) -> [&Writer; 2] {
            let files = self.files.as_ref().expect("the log writes files");
            [&files.process, &files.error]
        }
    }

    #[test]
    fn a_write_that_stalls_holds_up_no_writer() {
        // #1797: a writer hands its line over and goes on; only the file's own thread waits for it.
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(Log::new(dir.path()));
        let held = log.hold_files().expect("the log writes files");
        let (done, finished) = mpsc::channel();
        let writer = Arc::clone(&log);
        std::thread::spawn(move || {
            writer.error("The first failure");
            writer.step("A step", None);
            writer.error("The second failure");
            let _ = done.send(());
        });
        finished.recv_timeout(TIMEOUT).expect("the writers went on while the files were held");
        assert!(!log.flush(Duration::from_millis(50)), "nothing is written while the files are held");
        drop(held);
        assert!(log.flush(TIMEOUT));
        let errors = read(dir.path(), "error.log");
        let (first, second) = (errors.find("The first failure"), errors.find("The second failure"));
        assert!(first.is_some() && first < second, "{errors}");
        assert!(errors.contains(" - error - ERROR - The first failure"), "{errors}");
        let process = read(dir.path(), "process.log");
        assert!(process.contains(" - process - INFO - {") && process.contains("A step"), "{process}");
        assert!(!errors.contains("dropped") && !process.contains("dropped"), "no line was dropped");
    }

    #[test]
    fn unlogged_notifications_and_polls_that_succeed_stay_out_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        log.response(200, Some("/run/realtime_caption"), &json!({ "id": "c-1" }));
        log.response(200, Some("/get/data/voice_status"), &json!({ "state": "idle" }));
        log.response(500, Some("/get/data/voice_status"), &json!({ "state": "failed" }));
        assert!(log.flush(TIMEOUT));
        let process = read(dir.path(), "process.log");
        assert!(!process.contains("realtime_caption"), "{process}");
        assert_eq!(process.matches("/get/data/voice_status").count(), 1, "only the failed poll: {process}");
    }

    #[test]
    fn a_full_queue_drops_new_lines_and_the_file_says_how_many() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        // The first line fills a queue.
        for writer in log.writers() {
            lock(&writer.shared.queue).limit = 1;
        }
        let held = log.hold_files().unwrap();
        for n in 1..=4 {
            log.error(&format!("Failure {n}"));
        }
        log.step("A step", None);
        log.step("Another step", None);
        drop(held);
        assert!(log.flush(TIMEOUT));
        log.error("A failure once the queue had room");
        assert!(log.flush(TIMEOUT));
        let errors = read(dir.path(), "error.log");
        assert!(errors.contains("Failure 1") && !errors.contains("Failure 2") && !errors.contains("Failure 4"), "{errors}");
        let note = errors.find(" - error - WARNING - 3 lines were dropped: the log could not keep up").expect("the note");
        assert_eq!(errors.matches("dropped").count(), 1, "one note: {errors}");
        assert!(errors.find("Failure 1") < Some(note) && Some(note) < errors.find("A failure once the queue had room"), "{errors}");
        let process = read(dir.path(), "process.log");
        assert!(process.contains("A step") && !process.contains("Another step"), "{process}");
        assert!(process.contains(" - process - WARNING - 1 line was dropped: the log could not keep up"), "{process}");
    }

    #[test]
    fn a_file_that_stalls_holds_up_no_line_of_the_other() {
        // The two files had a lock each before #1797; each still has its own thread and room.
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let [process, error] = log.writers();
        lock(&process.shared.queue).limit = 1;
        let held = lock(&process.shared.file);
        for n in 1..=3 {
            log.step(&format!("Step {n}"), None);
        }
        log.error("A failure while process.log is held");
        assert!(error.shared.flush(TIMEOUT), "error.log is written");
        assert!(read(dir.path(), "error.log").contains("A failure while process.log is held"));
        assert!(!process.shared.flush(Duration::from_millis(50)), "process.log waits");
        drop(held);
        assert!(log.flush(TIMEOUT));
        assert!(read(dir.path(), "process.log").contains(" - process - WARNING - 2 lines were dropped"));
    }

    #[test]
    fn a_flush_waits_for_the_lines_left_in_the_queue() {
        // The end of a run: the cause written last is in the file once the flush returns.
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let held = log.hold_files().unwrap();
        log.error("The cause of the last failure");
        std::thread::scope(|scope| {
            let flushed = scope.spawn(|| log.flush(TIMEOUT));
            std::thread::sleep(Duration::from_millis(100));
            assert!(read(dir.path(), "error.log").is_empty(), "the files are held");
            drop(held);
            assert!(flushed.join().unwrap(), "the flush ended once the line was written");
        });
        assert!(read(dir.path(), "error.log").contains("The cause of the last failure"));
    }

    #[test]
    fn a_flush_waits_only_for_the_lines_handed_over_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let [process, error] = log.writers();
        let error_held = lock(&error.shared.file);
        log.error("Handed over before the flush");
        let mark = log.mark();
        // While error.log is waited for, process.log takes a line it cannot write.
        let process_held = lock(&process.shared.file);
        log.step("Handed over after the flush began", None);
        drop(error_held);
        assert!(log.flush_marked(mark, TIMEOUT), "the line handed over before is written");
        assert!(!log.flush(Duration::from_millis(50)), "the later line still waits");
        drop(process_held);
        assert!(log.flush(TIMEOUT));
    }

    #[test]
    fn a_flush_does_not_wait_for_a_later_line_of_the_same_batch() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let process = log.writers()[0];
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        *lock(&process.shared.before_line) = Some(Box::new(move |line: &str| {
            if line.contains("Handed over after the mark") {
                let _ = lock(&released).recv();
            }
        }));
        // Both lines wait, so the writer takes them together, and stalls on the second.
        let held = lock(&process.shared.file);
        log.step("Handed over before the mark", None);
        let mark = log.mark();
        log.step("Handed over after the mark", None);
        drop(held);
        assert!(log.flush_marked(mark, TIMEOUT), "the line before the mark is written");
        let written = read(dir.path(), "process.log");
        assert!(written.contains("before the mark") && !written.contains("after the mark"), "{written}");
        drop(release);
        assert!(log.flush(TIMEOUT));
        assert!(read(dir.path(), "process.log").contains("after the mark"));
    }

    #[test]
    fn a_line_being_written_still_takes_room() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let process = log.writers()[0];
        lock(&process.shared.queue).limit = 1;
        let (entered, writing) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let (entered, released) = (Mutex::new(entered), Mutex::new(released));
        *lock(&process.shared.before_line) = Some(Box::new(move |_line: &str| {
            let _ = lock(&entered).send(());
            let _ = lock(&released).recv();
        }));
        log.step("The line being written", None);
        writing.recv_timeout(TIMEOUT).expect("the writer took the line");
        log.step("A line while the first is written", None);
        drop(release);
        assert!(log.flush(TIMEOUT));
        let written = read(dir.path(), "process.log");
        assert!(written.contains("The line being written") && !written.contains("while the first"), "{written}");
        assert!(written.contains(" - process - WARNING - 1 line was dropped"), "{written}");
        assert_eq!(lock(&process.shared.queue).bytes, 0, "written lines give their room back");
    }

    #[test]
    fn a_flush_waits_for_the_note_of_the_lines_dropped_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let process = log.writers()[0];
        lock(&process.shared.queue).limit = 1;
        let (entered, writing) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let (entered, released) = (Mutex::new(entered), Mutex::new(released));
        *lock(&process.shared.before_line) = Some(Box::new(move |_line: &str| {
            let _ = lock(&entered).send(());
            let _ = lock(&released).recv();
        }));
        log.step("The line being written", None);
        writing.recv_timeout(TIMEOUT).expect("the writer is at the line");
        log.step("A dropped line", None);
        release.send(()).unwrap();
        writing.recv_timeout(TIMEOUT).expect("the writer is at the note");
        assert!(!log.flush(Duration::from_millis(50)), "the note is not written yet");
        release.send(()).unwrap();
        assert!(log.flush(TIMEOUT));
        assert!(read(dir.path(), "process.log").contains(" - process - WARNING - 1 line was dropped"));
    }

    #[test]
    fn once_a_line_is_dropped_none_is_taken_until_the_file_catches_up() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let process = log.writers()[0];
        let (entered, writing) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let (entered, released) = (Mutex::new(entered), Mutex::new(released));
        *lock(&process.shared.before_line) = Some(Box::new(move |line: &str| {
            if line.contains("First") || line.contains("Second") {
                let _ = lock(&entered).send(());
                let _ = lock(&released).recv();
            }
        }));
        // Two lines fill the room, and the writer takes them together.
        let held = lock(&process.shared.file);
        log.step("First", None);
        log.step("Second", None);
        {
            let mut queue = lock(&process.shared.queue);
            queue.limit = queue.bytes;
        }
        drop(held);
        writing.recv_timeout(TIMEOUT).expect("the writer is at the first line");
        log.step("Dropped while the room is full", None);
        release.send(()).unwrap();
        writing.recv_timeout(TIMEOUT).expect("the writer is at the second line");
        // The first line is written, so there is room again; the dropped line came first.
        log.step("After the dropped line", None);
        release.send(()).unwrap();
        assert!(log.flush(TIMEOUT));
        let written = read(dir.path(), "process.log");
        assert!(!written.contains("After the dropped line"), "{written}");
        assert!(written.contains(" - process - WARNING - 2 lines were dropped"), "{written}");
    }

    #[test]
    fn a_dropped_log_still_writes_what_it_was_handed_and_its_thread_ends() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let shared = Arc::clone(&log.writers()[1].shared);
        let held = lock(&shared.file);
        log.error("Handed over before the log was dropped");
        drop(log);
        drop(held);
        assert!(shared.flush(TIMEOUT));
        assert!(read(dir.path(), "error.log").contains("Handed over before the log was dropped"));
        // The error writer's thread held the only other handle.
        let deadline = std::time::Instant::now() + TIMEOUT;
        while Arc::strong_count(&shared) > 1 {
            assert!(std::time::Instant::now() < deadline, "the writer thread did not end");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn without_its_thread_the_log_writes_in_place() {
        // The writer threads could not start: each writer writes the queue itself, as before #1797.
        let dir = tempfile::tempdir().unwrap();
        let log = Log::writing(dir.path(), false);
        log.error("Written before the call returns");
        assert!(read(dir.path(), "error.log").contains("Written before the call returns"));
        assert!(log.flush(Duration::ZERO));
    }

    #[test]
    fn without_its_thread_a_line_dropped_while_another_is_written_is_told_of() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::writing(dir.path(), false);
        let process = log.writers()[0];
        lock(&process.shared.queue).limit = 1;
        let (entered, writing) = mpsc::channel::<()>();
        let (release, released) = mpsc::channel::<()>();
        let (entered, released) = (Mutex::new(entered), Mutex::new(released));
        *lock(&process.shared.before_line) = Some(Box::new(move |line: &str| {
            if line.contains("The line being written") {
                let _ = lock(&entered).send(());
                let _ = lock(&released).recv();
            }
        }));
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| log.step("The line being written", None));
            writing.recv_timeout(TIMEOUT).expect("the caller writes its line");
            log.step("A dropped line", None);
            release.send(()).unwrap();
            writer.join().unwrap();
        });
        log.step("A line after the note", None);
        let written = read(dir.path(), "process.log");
        assert!(written.contains(" - process - WARNING - 1 line was dropped"), "{written}");
        assert!(written.contains("A line after the note") && !written.contains("A dropped line"), "{written}");
    }

    #[test]
    fn a_log_that_writes_nowhere_has_nothing_to_hold_or_wait_for() {
        let log = Log::disabled();
        log.error("Nowhere");
        log.step("Nowhere", None);
        assert!(log.hold_files().is_none());
        assert!(log.flush(Duration::ZERO));
    }
}
