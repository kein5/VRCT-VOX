//! Microphones and speakers in memory, in place of WASAPI and the Linux capture helper: a
//! capture delivers 16-bit PCM paced like a device (10 ms every 10 ms at 44.1 or 48 kHz). The
//! test says what each source "hears": loud blocks that the energy listener takes for speech,
//! then quiet. No real device is touched.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::Endpoint;
use astarot_transcription::capture::{Capture, CaptureError, CapturePlatform, Code, OnAudio, OnError, Source, Target};

/// One stretch of sound: an amplitude for a while.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub level: i16,
    pub duration: Duration,
}

pub fn speech(millis: u64) -> Sound {
    Sound { level: 3000, duration: Duration::from_millis(millis) }
}

pub fn quiet(millis: u64) -> Sound {
    Sound { level: 0, duration: Duration::from_millis(millis) }
}

/// A one-shot pause inside a device call. Dropping the test handle also releases it.
#[derive(Default)]
struct Gate(Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>);

impl Gate {
    fn hold(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (entered, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        *self.0.lock().unwrap() = Some((entered, resume));
        (waiting, release)
    }

    fn wait(&self) {
        let gate = self.0.lock().unwrap().take();
        if let Some((entered, resume)) = gate {
            let _ = entered.send(());
            let _ = resume.recv_timeout(Duration::from_secs(10));
        }
    }
}

#[derive(Default)]
struct Inner {
    /// What each source hears next (mic, speaker); quiet after it.
    script: [Mutex<VecDeque<Sound>>; 2],
    /// Device rate and channels of each source.
    format: Mutex<[(u32, u16); 2]>,
    /// Targets that refuse to open (endpoint IDs or endpoint names), with the code of each refusal.
    refused: Mutex<Vec<(String, CaptureError)>>,
    /// Targets whose open waits until they are let go, as Windows holds a microphone's open until
    /// its permission question is answered.
    held: Mutex<Vec<String>>,
    /// The held targets an open waits for now, once for each open.
    waiting: Mutex<Vec<String>>,
    /// What was opened, in order: (source, endpoint id or name).
    opened: Mutex<Vec<(Source, String)>>,
    running: [AtomicUsize; 2],
    /// Failures to inject into the running capture of a source.
    fail: [AtomicBool; 2],
    /// Ends the running capture thread cleanly without reporting an error.
    disconnect: [AtomicBool; 2],
    /// A source whose capture runs but delivers nothing, as a microphone that stopped.
    stalled: [AtomicBool; 2],
    /// Optional capture age stamped onto delivered blocks (`captured_ago`).
    captured_ago: Mutex<[Option<Duration>; 2]>,
    /// When set, `Capture::stop` returns `false` (the device could not be confirmed released).
    stop_fails: [AtomicBool; 2],
    endpoints: Mutex<Vec<(Source, Endpoint, String)>>,
    listing_gate: Gate,
    stop_gate: Gate,
    /// Why listing a source's endpoints fails, when it does.
    unlisted: Mutex<[Option<CaptureError>; 2]>,
    default: Mutex<[Option<String>; 2]>,
}

#[derive(Clone)]
pub struct FakeCapture(Arc<Inner>);

fn index(source: Source) -> usize {
    match source {
        Source::Mic => 0,
        Source::Speaker => 1,
    }
}

impl Default for FakeCapture {
    fn default() -> Self {
        let fake = FakeCapture(Arc::default());
        *fake.0.format.lock().unwrap() = [(48000, 2), (44100, 2)];
        fake
    }
}

impl FakeCapture {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hear(&self, source: Source, sounds: &[Sound]) {
        self.0.script[index(source)].lock().unwrap().extend(sounds.iter().copied());
    }

    pub fn set_format(&self, source: Source, rate: u32, channels: u16) {
        self.0.format.lock().unwrap()[index(source)] = (rate, channels);
    }

    pub fn refuse(&self, target: &str) {
        self.refuse_with(target, Code::AsrCaptureStreamCreateFailed);
    }

    /// `target`'s open waits until [`let_go`](Self::let_go).
    pub fn hold(&self, target: &str) {
        self.0.held.lock().unwrap().push(target.to_string());
    }

    pub fn let_go(&self, target: &str) {
        self.0.held.lock().unwrap().retain(|held| held != target);
    }

    /// Whether an open of `target` waits for [`let_go`](Self::let_go) now.
    pub fn waiting(&self, target: &str) -> bool {
        self.0.waiting.lock().unwrap().iter().any(|waiting| waiting == target)
    }

    /// `target` refuses to open with `code`, as a WASAPI open that waited too long for Windows'
    /// microphone question does with `asr_capture_start_timeout`.
    pub fn refuse_with(&self, target: &str, error: impl Into<CaptureError>) {
        self.0.refused.lock().unwrap().push((target.to_string(), error.into()));
    }

    pub fn opened(&self) -> Vec<(Source, String)> {
        self.0.opened.lock().unwrap().clone()
    }

    pub fn running(&self, source: Source) -> usize {
        self.0.running[index(source)].load(Ordering::SeqCst)
    }

    /// The running capture of `source` fails as an unplugged device does.
    pub fn break_device(&self, source: Source) {
        self.0.fail[index(source)].store(true, Ordering::SeqCst);
    }

    /// The running capture of `source` ends its loop without reporting an error.
    pub fn disconnect(&self, source: Source) {
        self.0.disconnect[index(source)].store(true, Ordering::SeqCst);
    }

    /// The capture of `source` stays open but delivers nothing (`false` delivers again).
    pub fn stall(&self, source: Source, stalled: bool) {
        self.0.stalled[index(source)].store(stalled, Ordering::SeqCst);
    }

    /// Reports each delivered block of `source` as captured `age` ago (`None`: delivered live).
    pub fn set_captured_ago(&self, source: Source, age: Option<Duration>) {
        self.0.captured_ago.lock().unwrap()[index(source)] = age;
    }

    /// When `fails` is true, [`Capture::stop`] for `source` returns `false`.
    pub fn fail_stop(&self, source: Source, fails: bool) {
        self.0.stop_fails[index(source)].store(fails, Ordering::SeqCst);
    }

    pub fn add_endpoint(&self, source: Source, name: &str, label: &str) -> Endpoint {
        let class = if source == Source::Mic { "Audio/Source" } else { "Audio/Sink" };
        let endpoint = Endpoint { cookie: 7, serial: 100 + self.0.endpoints.lock().unwrap().len() as u64, name: name.into(), media_class: class.into() };
        self.0.endpoints.lock().unwrap().push((source, endpoint.clone(), label.into()));
        endpoint
    }

    pub fn set_default(&self, source: Source, name: Option<&str>) {
        self.0.default.lock().unwrap()[index(source)] = name.map(str::to_string);
    }

    /// Signal entry to the next device listing and wait until the test releases it.
    pub fn hold_next_listing(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        self.0.listing_gate.hold()
    }

    /// Delay confirmation that the next capture stopped.
    pub fn hold_next_stop(&self) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        self.0.stop_gate.hold()
    }

    /// Listing `source`'s endpoints fails with `error`; `None` lists them again.
    pub fn fail_listing(&self, source: Source, error: Option<CaptureError>) {
        self.0.unlisted.lock().unwrap()[index(source)] = error;
    }
}

struct Running {
    stop: Arc<AtomicBool>,
    stop_fails: Arc<Inner>,
    source: Source,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Capture for Running {
    fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn stop(&mut self) -> bool {
        self.request_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.stop_fails.stop_gate.wait();
        !self.stop_fails.stop_fails[index(self.source)].load(Ordering::SeqCst)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.request_stop();
    }
}

impl CapturePlatform for FakeCapture {
    fn open(&self, source: Source, target: &Target, _: Duration, mut on_audio: OnAudio, mut on_error: OnError) -> Result<Box<dyn Capture>, CaptureError> {
        let name = match target {
            Target::Device(device) => device.endpoint_id.clone().unwrap_or_else(|| device.name.clone()),
            Target::Endpoint(endpoint) => endpoint.name.clone(),
        };
        if self.0.held.lock().unwrap().contains(&name) {
            self.0.waiting.lock().unwrap().push(name.clone());
            while self.0.held.lock().unwrap().contains(&name) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let mut waiting = self.0.waiting.lock().unwrap();
            if let Some(at) = waiting.iter().position(|waiting| *waiting == name) {
                waiting.remove(at);
            }
        }
        if let Some((_, error)) = self.0.refused.lock().unwrap().iter().find(|(target, _)| *target == name) {
            return Err(error.clone());
        }
        self.0.opened.lock().unwrap().push((source, name));
        self.0.fail[index(source)].store(false, Ordering::SeqCst);
        self.0.disconnect[index(source)].store(false, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        let (inner, flag) = (Arc::clone(&self.0), Arc::clone(&stop));
        inner.running[index(source)].fetch_add(1, Ordering::SeqCst);
        let thread = std::thread::spawn(move || {
            let mut current: Option<(Sound, Duration)> = None;
            let started = Instant::now();
            let mut sent = 0u64;
            while !flag.load(Ordering::SeqCst) {
                if inner.fail[index(source)].swap(false, Ordering::SeqCst) {
                    on_error(&CaptureError::Route(astarot_audio_routing::Code::AsrCaptureStreamDisconnected.into()));
                    break;
                }
                if inner.disconnect[index(source)].swap(false, Ordering::SeqCst) {
                    break;
                }
                // Device pacing: a block is due every 10 ms.
                let due = started + Duration::from_millis(sent * 10);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                sent += 1;
                if inner.stalled[index(source)].load(Ordering::SeqCst) {
                    continue;
                }
                let (rate, channels) = inner.format.lock().unwrap()[index(source)];
                let block = (rate / 100) as usize;
                let captured_ago = inner.captured_ago.lock().unwrap()[index(source)];
                if current.as_ref().is_none_or(|(sound, played)| *played >= sound.duration) {
                    current = inner.script[index(source)].lock().unwrap().pop_front().map(|s| (s, Duration::ZERO));
                }
                let level = match current.as_mut() {
                    Some((sound, played)) => {
                        *played += Duration::from_millis(10);
                        sound.level
                    }
                    None => 0,
                };
                let effective_channels = usize::from(channels.max(1));
                let samples: Vec<i16> = (0..block * effective_channels)
                    .map(|i| if (i / effective_channels) % 2 == 0 { level } else { -level })
                    .collect();
                if !on_audio(&samples, rate, channels, captured_ago) {
                    break;
                }
            }
            inner.running[index(source)].fetch_sub(1, Ordering::SeqCst);
        });
        Ok(Box::new(Running { stop, stop_fails: Arc::clone(&self.0), source, thread: Some(thread) }))
    }

    fn endpoints(&self, source: Source) -> Result<Vec<(Endpoint, String)>, CaptureError> {
        self.0.listing_gate.wait();
        if let Some(error) = self.0.unlisted.lock().unwrap()[index(source)].clone() {
            return Err(error);
        }
        Ok(self.0.endpoints.lock().unwrap().iter().filter(|(s, _, _)| *s == source).map(|(_, e, l)| (e.clone(), l.clone())).collect())
    }

    fn default_endpoint(&self, source: Source) -> Result<Endpoint, CaptureError> {
        let name = self.0.default.lock().unwrap()[index(source)].clone().ok_or(Code::RealtimeDefaultEndpointMissing)?;
        self.0
            .endpoints
            .lock()
            .unwrap()
            .iter()
            .find(|(s, e, _)| *s == source && e.name == name)
            .map(|(_, e, _)| e.clone())
            .ok_or(Code::RealtimeDefaultEndpointMissing.into())
    }
}
