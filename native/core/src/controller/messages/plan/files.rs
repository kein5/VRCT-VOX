//! Local recording is a separate, explicit grant for the active plan. Producers
//! never wait for a disk or a worker, including at stop.
use super::{Core, Project};
use astarot_tts::events::AudioFrame;
use std::{
    fs::{self, File},
    io::{self, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const SOURCES: [&str; 4] = ["mic", "chat", "speaker", "ocr"];
pub const TXT: u8 = 1;
pub const SRT: u8 = 2;
pub const WAV: u8 = 4;
pub const TRANSLATED: u8 = 8;
const GOOD: u64 = u64::MAX;

#[derive(Default)]
pub(super) struct Recorder {
    state: Mutex<State>,
    enabled: std::sync::atomic::AtomicBool,
}
#[derive(Default)]
struct State {
    run: Option<Run>,
    results: Vec<(String, Arc<AtomicU64>)>,
    workers: Vec<(std::thread::JoinHandle<()>, Arc<Progress>)>,
}
struct Run {
    start: Instant,
    speech_ns: i64,
    outputs: Vec<Output>,
}
struct Output {
    source: &'static str,
    kind: u8,
    tx: SyncSender<Packet>,
    progress: Arc<Progress>,
}
struct Progress {
    missing: Arc<AtomicU64>,
    audio_us: AtomicU64,
}
struct Packet {
    at: u64,
    end: u64,
    data: Data,
}
enum Data {
    Text(String),
    Audio(AudioFrame, u64),
}

impl Progress {
    fn fail(&self, at: u64) {
        self.missing.fetch_min(at, Relaxed);
    }
    fn live(&self) -> bool {
        self.missing.load(Relaxed) == GOOD
    }
}
impl Output {
    fn send(&self, packet: Packet) {
        let at = packet.at;
        if self.progress.live() && self.tx.try_send(packet).is_err() {
            self.progress.fail(at);
        }
    }
}

impl Core {
    pub fn saving_files(&self) -> bool {
        self.delivery
            .files
            .state
            .lock()
            .unwrap()
            .run
            .as_ref()
            .is_some_and(|r| r.outputs.iter().any(|o| o.progress.live()))
    }
    pub fn incomplete_files(&self) -> Vec<(String, u64)> {
        self.delivery
            .files
            .state
            .lock()
            .unwrap()
            .results
            .iter()
            .filter_map(|(name, at)| {
                let at = at.load(Relaxed);
                (at != GOOD).then(|| (name.clone(), at))
            })
            .collect()
    }
    pub fn stop_files(&self) {
        let mut state = self.delivery.files.state.lock().unwrap();
        self.delivery.files.enabled.store(false, Relaxed);
        state.run = None;
    }

    /// Shutdown may wait briefly after closing admission. Neither the audio
    /// worker nor the Stop button waits here.
    pub(crate) fn finish_files(&self) {
        let jobs = std::mem::take(&mut self.delivery.files.state.lock().unwrap().workers);
        let deadline = Instant::now() + Duration::from_secs(2);
        for (job, progress) in jobs {
            while !job.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if job.is_finished() {
                let _ = job.join();
            } else {
                progress.fail(0);
            }
        }
    }
    pub fn start_files(&self, project: &Project, folder: &Path, epoch: u64) -> io::Result<()> {
        if !folder.is_absolute() || !folder.is_dir() || !project.has_files() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let selected = self.delivery.selected.read().unwrap();
        let mut state = self.delivery.files.state.lock().unwrap();
        if selected.as_ref() != Some(project)
            || !self.delivery.current(epoch)
            || self.shutdown_requested()
            || state.run.as_ref().is_some_and(|r| r.outputs.iter().any(|o| o.progress.live()))
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let mut run = Run { start: Instant::now(), speech_ns: astarot_tts::clock::monotonic_ns(), outputs: vec![] };
        state.workers.retain(|(job, _)| !job.is_finished());
        if state.workers.len() > 32 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // A preceding worker may still be syncing its file. Keep its error
        // visible even if a new run starts before that operation finishes.
        state.results.retain(|(_, status)| Arc::strong_count(status) > 1);
        if state.results.len() > 64 {
            let remove = state.results.len() - 64;
            state.results.drain(..remove);
        }
        for (source, bits) in SOURCES.into_iter().zip(project.files) {
            for (kind, ext) in [(TXT, "txt"), (SRT, "srt"), (WAV, "wav"), (TRANSLATED, "translated.srt")] {
                if bits & kind == 0 {
                    continue;
                }
                let name = format!("astarot-{id}-{source}.{ext}");
                let path = folder.join(&name);
                let (tx, rx) = sync_channel(256);
                let missing = Arc::new(AtomicU64::new(GOOD));
                state.results.push((name, missing.clone()));
                let progress = Arc::new(Progress { missing, audio_us: AtomicU64::new(0) });
                let worker = progress.clone();
                match std::thread::Builder::new().name("plan-file".into()).spawn(move || {
                    let mut at = 0;
                    if !matches!(
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write_stream(
                            path,
                            kind,
                            rx,
                            &worker,
                            &mut at,
                            create_part
                        ))),
                        Ok(Ok(()))
                    ) {
                        worker.fail(at)
                    }
                }) {
                    Ok(job) => state.workers.push((job, progress.clone())),
                    Err(_) => progress.fail(0),
                }
                run.outputs.push(Output { source, kind, tx, progress });
            }
        }
        state.run = Some(run);
        self.delivery.files.enabled.store(true, Relaxed);
        Ok(())
    }

    pub(crate) fn file_audio(&self, source: &str, stamp: i64, frame: Option<&AudioFrame>) {
        if !self.delivery.files.enabled.load(Relaxed) {
            return;
        }
        if source == "mic" && self.mic_held_back() {
            return;
        }
        let mut state = self.delivery.files.state.lock().unwrap();
        let Some(run) = &mut state.run else { return };
        if stamp < run.speech_ns {
            return;
        }
        for out in run.outputs.iter().filter(|o| o.source == source && o.kind == WAV && o.progress.live()) {
            let at = run.start.elapsed().as_millis() as u64;
            let Some(frame) = frame else {
                out.progress.fail(at);
                continue;
            };
            let us = (frame.pcm().len() as u64 * 500_000)
                .div_ceil(u64::from(frame.sample_rate()) * u64::from(frame.channels()));
            if out.progress.audio_us.fetch_add(us, Relaxed) + us > 2_000_000 {
                out.progress.fail(at);
                continue;
            }
            out.send(Packet { at, end: at, data: Data::Audio(frame.clone(), us) });
        }
        // Disconnect a failed branch even if the worker is waiting for its first packet.
        run.outputs.retain(|out| out.progress.live());
    }

    pub(crate) fn file_text(
        &self,
        source: &str,
        admitted: Instant,
        span: Option<(Instant, Instant)>,
        text: Option<&str>,
        translated: bool,
    ) {
        if !self.delivery.files.enabled.load(Relaxed) {
            return;
        }
        let mut state = self.delivery.files.state.lock().unwrap();
        let Some(run) = &mut state.run else { return };
        if admitted < run.start || span.is_some_and(|(start, _)| start < run.start) {
            return;
        }
        let (start, end) = span.unwrap_or((admitted, admitted + Duration::from_secs(2)));
        let at = start.saturating_duration_since(run.start).as_millis() as u64;
        let end = end.saturating_duration_since(run.start).as_millis() as u64;
        for out in run.outputs.iter().filter(|o| {
            o.source == source && o.kind != WAV && (o.kind == TRANSLATED) == translated && o.progress.live()
        }) {
            if out.kind != TXT && span.is_none() && matches!(source, "mic" | "speaker") {
                out.progress.fail(at);
                continue;
            }
            if let Some(text) = text.filter(|s| !s.trim().is_empty() && s.len() <= 65536) {
                out.send(Packet { at, end: end.max(at + 1), data: Data::Text(text.replace(['\r', '\n'], " ")) });
            } else {
                out.progress.fail(at)
            }
        }
        run.outputs.retain(|out| out.progress.live());
    }
}

fn time(ms: u64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3600000, ms / 60000 % 60, ms / 1000 % 60, ms % 1000)
}

fn create_part(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn write_stream(
    path: PathBuf,
    kind: u8,
    rx: Receiver<Packet>,
    progress: &Progress,
    at: &mut u64,
    open: fn(&Path) -> io::Result<File>,
) -> io::Result<()> {
    let mut segment = 0;
    let mut packets = rx.into_iter().peekable();
    while packets.peek().is_some() {
        *at = packets.peek().unwrap().at;
        let target = if segment == 0 { path.clone() } else { path.with_extension(format!("{segment}.wav")) };
        let part = target.with_added_extension("part");
        let mut file = open(&part)?;
        let mut size = 0u32;
        let mut format = None;
        let mut count = 0u64;
        while let Some(packet) = packets.peek() {
            if !progress.live() {
                progress.fail(packet.at);
                return Ok(());
            }
            if count > 0 && packet.at < *at {
                progress.fail(packet.at);
                return Ok(());
            }
            *at = packet.at;
            count += 1;
            match &packet.data {
                Data::Text(text) => {
                    if kind == TXT {
                        writeln!(file, "{text}")?
                    } else {
                        writeln!(file, "{count}\n{} --> {}\n{text}\n", time(packet.at), time(packet.end))?
                    }
                }
                Data::Audio(frame, us) => {
                    let fmt = (frame.sample_rate(), frame.channels());
                    let len = frame.pcm().len() as u32;
                    if format.is_some_and(|f| f != fmt) || size > u32::MAX - 36 - len {
                        break;
                    }
                    if format.is_none() {
                        file.write_all(&astarot_transcription::pcm::wav(&[], fmt.0, fmt.1))?;
                        format = Some(fmt)
                    }
                    file.write_all(frame.pcm())?;
                    size += len;
                    progress.audio_us.fetch_sub(*us, Relaxed);
                }
            }
            packets.next();
        }
        if !progress.live() {
            return Ok(());
        }
        if let Some((rate, channels)) = format {
            let mut header = astarot_transcription::pcm::wav(&[], rate, channels);
            header[4..8].copy_from_slice(&(36 + size).to_le_bytes());
            header[40..44].copy_from_slice(&size.to_le_bytes());
            file.rewind()?;
            file.write_all(&header)?;
        }
        file.sync_all()?;
        drop(file);
        // Publish without replacing another recording, also on Windows.
        if !progress.live() {
            return Ok(());
        }
        fs::hard_link(&part, &target)?;
        fs::remove_file(part)?;
        segment += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};
    use std::time::Duration;

    fn wait_for(folder: &Path, suffix: &str) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(path) = fs::read_dir(folder)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.to_string_lossy().ends_with(suffix))
            {
                return fs::read(path).unwrap();
            }
            assert!(Instant::now() < deadline, "missing {suffix}");
            std::thread::yield_now();
        }
    }

    #[test]
    fn explicit_consent_separates_inputs_and_preserves_audio_and_utterance_times() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files = [0, TXT | WAV | SRT, SRT | TRANSLATED, 0];
        let p = core.save_project(p).unwrap();
        assert!(core.start_files(&p, dir.path(), core.delivery_epoch()).is_err());
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        let epoch = core.delivery_epoch();
        assert!(!core.saving_files());
        let stale = Instant::now();
        core.start_files(&p, dir.path(), epoch).unwrap();
        let start = core.delivery.files.state.lock().unwrap().run.as_ref().unwrap().start;
        let at = |ms| start + Duration::from_millis(ms);
        core.file_text("chat", stale, None, Some("old"), false);
        core.file_text("mic", at(1), None, Some("private"), false);
        core.file_text("chat", at(14), None, Some("one\nline"), false);
        core.file_text("chat", at(500), None, Some("two"), false);
        let interval = Some((at(123), at(2345)));
        core.file_text("speaker", at(4000), interval, Some("original"), false);
        core.file_text("speaker", at(5000), interval, Some("translated"), true);
        let audio = AudioFrame::mono(vec![42; 16000], 8000).unwrap();
        core.file_audio("chat", 0, Some(&audio));
        core.file_audio("chat", i64::MAX, Some(&audio));
        core.revoke_delivery();
        assert!(!core.saving_files());
        assert!(core.start_files(&p, dir.path(), epoch).is_err());
        core.file_text("chat", at(6000), None, Some("late"), false);
        assert_eq!(wait_for(dir.path(), "chat.txt"), b"one line\ntwo\n");
        assert!(wait_for(dir.path(), "chat.srt").starts_with(b"1\n00:00:00,014 --> 00:00:02,014\n"));
        for suffix in ["speaker.srt", "speaker.translated.srt"] {
            assert!(wait_for(dir.path(), suffix).starts_with(b"1\n00:00:00,123 --> 00:00:02,345\n"));
        }
        let wav = wait_for(dir.path(), "chat.wav");
        assert_eq!(&wav[44..], audio.pcm());
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 16000);
        assert!(core.incomplete_files().is_empty());
    }

    #[test]
    fn disk_full_reports_the_first_missing_time_and_never_publishes_a_complete_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("speech.txt");
        let progress = Progress { missing: Arc::new(AtomicU64::new(GOOD)), audio_us: AtomicU64::new(0) };
        let (tx, rx) = sync_channel(1);
        tx.send(Packet { at: 1234, end: 2345, data: Data::Text("a".into()) }).unwrap();
        drop(tx);
        let mut at = 0;
        #[cfg(target_os = "linux")]
        let full = |_: &Path| File::options().write(true).open("/dev/full");
        #[cfg(not(target_os = "linux"))]
        let full = |_: &Path| Err(io::Error::from(io::ErrorKind::StorageFull));
        let err = write_stream(path.clone(), TXT, rx, &progress, &mut at, full).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert_eq!(at, 1234);
        assert!(!path.exists());
    }

    #[test]
    fn a_slow_or_dead_worker_does_not_block_the_sender() {
        for dead in [false, true] {
            let (tx, rx) = sync_channel(1);
            let out = Output {
                source: "mic",
                kind: TXT,
                tx,
                progress: Arc::new(Progress { missing: Arc::new(AtomicU64::new(GOOD)), audio_us: AtomicU64::new(0) }),
            };
            let packet = |at| Packet { at, end: at + 1, data: Data::Text("line".into()) };
            out.send(packet(1));
            if dead {
                drop(rx)
            }
            out.send(packet(5));
            assert_eq!(out.progress.missing.load(Relaxed), 5);
        }
    }

    #[test]
    fn an_audio_overflow_does_not_stop_text_or_change_the_selected_plan() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files[1] = TXT | WAV;
        let p = core.save_project(p).unwrap();
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        core.file_audio("chat", i64::MAX, Some(&AudioFrame::mono(vec![0; 32002], 8000).unwrap()));
        assert!(core.saving_files());
        assert!(core.incomplete_files()[0].0.ends_with("chat.wav"));
        core.process_message(&crate::controller::messages::CHAT, "next", None, None, None, None);
        core.stop_files();
        assert_eq!(wait_for(dir.path(), "chat.txt"), b"next\n");
        assert_eq!(core.active_project(), Some(p));
    }
}
