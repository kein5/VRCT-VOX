//! The app's own log: `logs/startup.log` in the settings folder.
//!
//! The core writes `process.log` and `error.log` while it runs. This log covers what happens
//! around it: the start before the core is up, the shell's own work with the OS (the tray, the
//! hotkeys, a second launch) and the end after the core stopped. The file and its line format
//! match 0.8.x, so both versions write one
//! record that the same tools read.
//!
//! Why a call into the system failed goes here as a [`DiagnosticCause`] ([`report`]): fixed
//! names and an OS error's number, never the error's text, which may name a file or a window.
//! Nothing here sees what the user said or wrote.

use std::fs::{OpenOptions, create_dir_all};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use astarot_error_codes::DiagnosticCause;

/// `logs/startup.log` in the settings folder `state_dir`.
pub fn log_path(state_dir: &Path) -> PathBuf {
    state_dir.join("logs").join("startup.log")
}

static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Names the settings folder the log lives in. Call it once the folders are settled and before
/// the first line; the first call wins. Lines written before it go to the standard error.
pub fn init(state_dir: &Path) {
    let _ = LOG_PATH.set(log_path(state_dir));
}

/// Writes one line to the start-up log. A log that cannot be written never stops the app.
pub fn line(message: &str) {
    log_or_echo(LOG_PATH.get().map(PathBuf::as_path), message, &mut std::io::stderr());
}

/// Appends `message` to the log at `log_path`, or, when there is no log yet or the write fails
/// at any step, writes it once to `fallback` (the standard error), so that a settings folder the
/// app cannot write to still leaves the line somewhere. The fallback's own failure is ignored,
/// where `eprintln!` would panic.
fn log_or_echo(log_path: Option<&Path>, message: &str, fallback: &mut impl Write) {
    let written = log_path.is_some_and(|path| append_line(path, message).is_ok());
    if !written {
        let _ = writeln!(fallback, "[startup] {message}");
    }
}

/// One line with the time in seconds, in a log whose folder is made first.
fn append_line(log_path: &Path, message: &str) -> std::io::Result<()> {
    if let Some(directory) = log_path.parent() {
        create_dir_all(directory)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(log_path)?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
    // One write for the whole line: the start-up and the cause writer both append to this file,
    // and a line written in pieces could have the other's line in its middle.
    file.write_all(format!("[{timestamp}] {message}\n").as_bytes())
}

/// Writes why `what` failed to the log as one line, `what: origin: reason (detail)`.
///
/// `what` is a fixed name for the step that failed, such as `tray_unavailable`. The line goes to
/// a thread of its own, which writes it: the caller does not wait for the disk before it lets go
/// of what it holds. A line that cannot be handed over (the queue is full, or the thread could
/// not be started) is dropped, never written in place.
pub fn report(what: &str, cause: &DiagnosticCause) {
    write_line(format!("{what}: {cause}"));
}

/// What the writer's thread is handed.
enum Task {
    Line(String),
    /// Answer once every line before it is written.
    Flush(SyncSender<()>),
}

/// How many lines may wait for the writer. A line that comes while the queue is full is dropped,
/// so a disk that stalls holds up no caller.
const QUEUED: usize = 256;

fn writer() -> Option<&'static SyncSender<Task>> {
    static WRITER: OnceLock<Option<SyncSender<Task>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (sender, receiver) = sync_channel(QUEUED);
            std::thread::Builder::new()
                .name("astarot-cause-log".into())
                .spawn(move || write_all(receiver, line))
                .ok()?;
            Some(sender)
        })
        .as_ref()
}

/// Writes each line with `write`, in order, and answers each flush once the lines before it are.
fn write_all(tasks: Receiver<Task>, write: impl Fn(&str)) {
    for task in tasks {
        match task {
            Task::Line(text) => write(&text),
            Task::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

fn write_line(text: String) {
    if let Some(writer) = writer() {
        // Full or gone: the line is dropped, as the caller must not wait for the disk.
        let _ = writer.try_send(Task::Line(text));
    }
}

/// Waits up to `limit` for the causes handed to the writer so far to be written: at the end of
/// the run, so that the last ones are not lost with the process.
pub fn flush(limit: Duration) {
    let Some(writer) = writer() else { return };
    let (done, written) = sync_channel(1);
    let deadline = Instant::now() + limit;
    let mut task = Task::Flush(done);
    // The queue may be full for a moment: try again until the limit.
    loop {
        match writer.try_send(task) {
            Ok(()) => break,
            Err(TrySendError::Full(back)) if Instant::now() < deadline => {
                task = back;
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return,
        }
    }
    let _ = written.recv_timeout(deadline.saturating_duration_since(Instant::now()));
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use astarot_error_codes::Detail;

    use super::*;

    #[test]
    fn a_line_is_appended_with_its_time_and_the_folder_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = log_path(dir.path());
        assert_eq!(path, dir.path().join("logs").join("startup.log"));
        let mut echoed = Vec::new();
        log_or_echo(Some(&path), "ASTAROT startup began", &mut echoed);
        log_or_echo(Some(&path), "Main window is ready", &mut echoed);
        assert!(echoed.is_empty(), "written to the file, not echoed");

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        for (line, message) in lines.iter().zip(["ASTAROT startup began", "Main window is ready"]) {
            let (stamp, rest) = line.split_once("] ").expect("a time, then the message");
            assert!(stamp.strip_prefix('[').is_some_and(|seconds| seconds.parse::<u64>().is_ok()), "{line}");
            assert_eq!(rest, message);
        }
    }

    #[test]
    fn a_line_that_cannot_be_written_is_echoed_once() {
        let dir = tempfile::tempdir().unwrap();
        // A file where the log's folder should be: the folder cannot be made.
        std::fs::write(dir.path().join("logs"), b"").unwrap();
        let mut echoed = Vec::new();
        log_or_echo(Some(&log_path(dir.path())), "no folder", &mut echoed);
        assert_eq!(String::from_utf8(echoed).unwrap(), "[startup] no folder\n");

        // Before the folders are settled there is no log yet.
        let mut echoed = Vec::new();
        log_or_echo(None, "too early", &mut echoed);
        assert_eq!(String::from_utf8(echoed).unwrap(), "[startup] too early\n");
    }

    #[test]
    fn causes_are_written_in_order_and_a_flush_waits_for_them() {
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&lines);
        let (sender, receiver) = sync_channel(QUEUED);
        let thread = std::thread::spawn(move || write_all(receiver, |text| sink.lock().unwrap().push(text.to_owned())));

        let cause = DiagnosticCause::new("app.tray", "add_icon").with(Detail::OsError(5));
        sender.try_send(Task::Line(format!("tray_unavailable: {cause}"))).unwrap();
        sender.try_send(Task::Line("hotkey_unavailable: app.hotkeys: register".into())).unwrap();
        let (done, written) = sync_channel(1);
        sender.try_send(Task::Flush(done)).unwrap();
        written.recv_timeout(Duration::from_secs(5)).expect("the flush is answered");

        let seen = lines.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].starts_with("tray_unavailable: app.tray: add_icon"), "{}", seen[0]);
        assert!(seen[0].contains('5'), "the OS error's number: {}", seen[0]);
        assert_eq!(seen[1], "hotkey_unavailable: app.hotkeys: register");

        drop(sender);
        thread.join().unwrap();
    }
}
