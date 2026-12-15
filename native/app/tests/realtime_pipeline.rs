//! End-to-end mechanical verification of the CPUI in-process realtime audio pipeline:
//! microphone capture -> VAD/ASR -> translation -> TTS audio output + VRChat OSC Chatbox +
//! `astarot-overlay` Caption backend + `SettingsApp` UI state & rendering.
//!
//! Uses only loopback HTTP/UDP fakes and in-memory audio/overlay stand-ins (zero real hardware,
//! external network calls, or model weights).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use astarot_adapters::osc::{OscArg, decode_packet};
use astarot_app::start_realtime_controller;
use astarot_ui::io_flow::ProjectAction;
use astarot_audio_routing::graph::{Endpoint, OutputOption, Source as RouteSource};
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::manager::{DeviceBackend, Topology, Watch};
use astarot_audio_routing::monitor::MonitorFactory;
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::router::Output;
use astarot_audio_routing::snapshot::{DefaultMic, Host, RawLists};
use astarot_audio_routing::tracker::{Flow, MeterFactory, MeterSource};
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_audio_routing::voice_route::Gate;
use astarot_audio_routing::windows_route::RouteDevices;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Services;
use astarot_core::controller::voice::{NoGate, VoicePlatform};
use astarot_ops::downloads::transport::Transport;
use astarot_overlay::{
    OverlayBackend, OverlayCapabilities, OverlayError, OverlayKind, OverlayWindowSpec,
};
use astarot_platform::Platform;
use astarot_test_fakes::output::{Played, Recorder as OutputRecorder};
use astarot_test_fakes::transport::Served;
use astarot_transcription::capture::{
    Capture, CaptureError, CapturePlatform, Code as CaptureCode, OnAudio, OnError,
    Source as CaptureSource, Target as CaptureTarget,
};
use astarot_translation::fake::FakeProviders;
use astarot_ui::{RealtimePhase, SettingsApp};
use astarot_voice_conversion::DirectBackend;
use astarot_voice_conversion::runtime::Target as RuntimeTarget;
use cpui::{Context, Offscreen};
use segal_cpui::{FontConfig, SegalTheme};
use serde_json::json;

const WASAPI: &str = "Windows WASAPI";
const FAKE_TTS_OUTPUT: &str = "Windows WASAPI: CABLE Input (VB-Audio Virtual Cable)";
const FAKE_OPENAI_KEY: &str = "fake-openai-key";
const FAKE_DEEPL_KEY: &str = "fake-deepl-test-key";

// ------------------------------------------------------------------------- fake audio devices

struct NoMeters;
impl MeterFactory for NoMeters {
    fn available(&self) -> bool {
        false
    }
    fn open(&self, _: Flow) -> Option<Box<dyn MeterSource>> {
        None
    }
}

struct NoWatch;
impl Watch for NoWatch {}

#[derive(Clone)]
struct FakeAudio {
    lists: Arc<Mutex<RawLists>>,
    outputs: Arc<Mutex<Vec<OutputOption>>>,
}

impl FakeAudio {
    fn with_mics(mics: &[(&str, &str)], default_mic: Option<&str>, outputs: &[(&str, &str)]) -> Self {
        let mic_rows: Vec<Device> = mics
            .iter()
            .enumerate()
            .map(|(i, (name, native))| Device {
                index: i as i64,
                name: (*name).into(),
                host_api: Some("2".into()),
                default_sample_rate: Some(48000.0),
                max_input_channels: Some(2),
                is_loopback: Some(false),
                endpoint_id: Some((*native).into()),
                ..Device::default()
            })
            .collect();
        let default_row = default_mic
            .and_then(|id| mic_rows.iter().find(|d| d.endpoint_id.as_deref() == Some(id)).cloned())
            .map_or_else(DefaultMic::none, |device| DefaultMic {
                host: Host {
                    index: 2,
                    name: WASAPI.into(),
                },
                device,
            });
        let lists = RawLists {
            default_mic_device: default_row,
            default_speaker_device: Device::no_device(),
            mic_devices: if mic_rows.is_empty() {
                Vec::new()
            } else {
                vec![(WASAPI.into(), mic_rows)]
            },
            speaker_devices: Vec::new(),
        };
        let out_rows = outputs
            .iter()
            .map(|(id, label)| OutputOption {
                id: (*id).into(),
                label: (*label).into(),
            })
            .collect();
        Self {
            lists: Arc::new(Mutex::new(lists)),
            outputs: Arc::new(Mutex::new(out_rows)),
        }
    }
}

impl DeviceBackend for FakeAudio {
    fn enumerate(&self) -> RawLists {
        self.lists.lock().unwrap().clone()
    }
    fn endpoint_ids(&self) -> HashMap<String, Vec<String>> {
        HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn Watch>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for FakeAudio {
    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(self.outputs.lock().unwrap().clone())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

// ------------------------------------------------------------------------- fake mic PCM capture

#[derive(Clone, Copy)]
struct Sound {
    level: i16,
    duration: Duration,
}

fn speech(ms: u64) -> Sound {
    Sound {
        level: 3000,
        duration: Duration::from_millis(ms),
    }
}

fn quiet(ms: u64) -> Sound {
    Sound {
        level: 0,
        duration: Duration::from_millis(ms),
    }
}

#[derive(Clone, Default)]
struct FakeCapture {
    script: Arc<Mutex<VecDeque<Sound>>>,
    opened: Arc<Mutex<Vec<(CaptureSource, String)>>>,
    endpoints: Arc<Mutex<Vec<(Endpoint, String)>>>,
    endpoints_queried: Arc<AtomicBool>,
    default_endpoint_queried: Arc<AtomicBool>,
}

impl FakeCapture {
    fn hear(&self, sounds: &[Sound]) {
        self.script.lock().unwrap().extend(sounds.iter().copied());
    }

    fn opened(&self) -> Vec<(CaptureSource, String)> {
        self.opened.lock().unwrap().clone()
    }

    fn set_endpoints(&self, items: Vec<(Endpoint, String)>) {
        *self.endpoints.lock().unwrap() = items;
    }
}

struct RunningCapture {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Capture for RunningCapture {
    fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
    fn stop(&mut self) -> bool {
        self.request_stop();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        true
    }
}

impl Drop for RunningCapture {
    fn drop(&mut self) {
        self.request_stop();
    }
}

impl CapturePlatform for FakeCapture {
    fn open(
        &self,
        source: CaptureSource,
        target: &CaptureTarget,
        _: Duration,
        mut on_audio: OnAudio,
        _: OnError,
    ) -> Result<Box<dyn Capture>, CaptureError> {
        let id = match target {
            CaptureTarget::Device(device) => device
                .endpoint_id
                .clone()
                .unwrap_or_else(|| device.name.clone()),
            CaptureTarget::Endpoint(ep) => ep.name.clone(),
        };
        self.opened.lock().unwrap().push((source, id));
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let script = Arc::clone(&self.script);
        let thread = std::thread::spawn(move || {
            let rate = 48_000_u32;
            let channels = 2_u16;
            let block = (rate / 100) as usize;
            let mut current: Option<(Sound, Duration)> = None;
            let started = Instant::now();
            let mut sent = 0_u64;
            while !flag.load(Ordering::SeqCst) {
                let due = started + Duration::from_millis(sent * 10);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                sent += 1;
                if current
                    .as_ref()
                    .is_none_or(|(sound, played)| *played >= sound.duration)
                {
                    current = script
                        .lock()
                        .unwrap()
                        .pop_front()
                        .map(|s| (s, Duration::ZERO));
                }
                let level = match current.as_mut() {
                    Some((sound, played)) => {
                        *played += Duration::from_millis(10);
                        sound.level
                    }
                    None => 0,
                };
                let samples: Vec<i16> = (0..block * usize::from(channels))
                    .map(|i| {
                        if (i / usize::from(channels)) % 2 == 0 {
                            level
                        } else {
                            -level
                        }
                    })
                    .collect();
                if !on_audio(&samples, rate, channels, None) {
                    break;
                }
            }
        });
        Ok(Box::new(RunningCapture {
            stop,
            thread: Some(thread),
        }))
    }

    fn endpoints(&self, _: CaptureSource) -> Result<Vec<(Endpoint, String)>, CaptureError> {
        self.endpoints_queried.store(true, Ordering::SeqCst);
        Ok(self.endpoints.lock().unwrap().clone())
    }

    fn default_endpoint(&self, _: CaptureSource) -> Result<Endpoint, CaptureError> {
        self.default_endpoint_queried.store(true, Ordering::SeqCst);
        Err(CaptureCode::RealtimeDefaultEndpointMissing.into())
    }
}

// ------------------------------------------------------------------------- loopback HTTP ASR & TTS fakes

struct LoopbackHttp {
    url: String,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<String>>>,
}

impl Drop for LoopbackHttp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl LoopbackHttp {
    fn start(
        handler: impl Fn(&str, &str, &[u8]) -> (u16, &'static str, Vec<(&'static str, &'static str)>, Vec<u8>)
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let req_log = Arc::clone(&requests);
        let bodies = Arc::new(Mutex::new(Vec::<String>::new()));
        let body_log = Arc::clone(&bodies);
        let handler = Arc::new(handler);
        std::thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                let handler = Arc::clone(&handler);
                let req_log = Arc::clone(&req_log);
                let body_log = Arc::clone(&body_log);
                std::thread::spawn(move || {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut reader = BufReader::new(stream);
                    let mut request_line = String::new();
                    if reader.read_line(&mut request_line).is_err() {
                        return;
                    }
                    let mut parts = request_line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    req_log.lock().unwrap().push(format!("{method} {path}"));
                    let mut content_len = 0_usize;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        match reader.read_line(&mut line) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                let trimmed = line.trim();
                                if trimmed.is_empty() {
                                    break;
                                }
                                if let Some((k, v)) = trimmed.split_once(':')
                                    && k.eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                    let mut body = vec![0_u8; content_len];
                    if content_len > 0 {
                        let _ = reader.read_exact(&mut body);
                    }
                    body_log
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(&body[..body.len().min(300)]).into_owned());
                    let (status, content_type, extra_headers, payload) =
                        handler(&method, &path, &body);
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        _ => "Error",
                    };
                    let mut resp = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        payload.len()
                    );
                    for (k, v) in extra_headers {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str("\r\n");
                    let mut stream = reader.into_inner();
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&payload);
                    let _ = stream.flush();
                });
            }
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            stop,
            requests,
            bodies,
        }
    }
}

// ------------------------------------------------------------------------- fake TTS VoicePlatform

#[derive(Clone, Default)]
struct FakeVoice {
    monitor: bool,
    played: Arc<Mutex<Vec<Arc<Mutex<Played>>>>>,
    served: Served,
}

impl FakeVoice {
    fn played_bytes_on(&self, device: &str) -> usize {
        self.played
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.lock().unwrap())
            .filter(|p| p.device == device)
            .map(|p| p.bytes.len())
            .sum()
    }
}

impl VoicePlatform for FakeVoice {
    fn direct_sources(&self) -> astarot_audio_routing::Result<Vec<RouteSource>> {
        Ok(Vec::new())
    }
    fn default_microphone(&self) -> Option<String> {
        None
    }
    fn speech_output(
        &self,
        device: &str,
        rate: u32,
        channels: u16,
    ) -> astarot_audio_routing::Result<Box<dyn Output>> {
        let played = Arc::new(Mutex::new(Played {
            device: device.into(),
            rate,
            channels,
            ..Played::default()
        }));
        self.played.lock().unwrap().push(Arc::clone(&played));
        Ok(Box::new(OutputRecorder::new(played)))
    }
    fn monitor_output(&self) -> MonitorFactory {
        if self.monitor {
            let voice = self.clone();
            return Arc::new(move |device, rate, channels, _| voice.speech_output(device, rate, channels));
        }
        Arc::new(|_, _, _, _| {
            Err(astarot_audio_routing::Error::new(
                astarot_audio_routing::Code::OutputMissing,
            ))
        })
    }
    fn gate(&self, _: &Path) -> Arc<dyn Gate> {
        Arc::new(NoGate)
    }
    fn passthrough(
        &self,
        _: &Path,
        _: Option<&str>,
    ) -> astarot_voice_conversion::Result<Box<dyn DirectBackend>> {
        Err(astarot_voice_conversion::Error::new(
            astarot_voice_conversion::Code::VcEngineUnavailable,
        ))
    }
    fn route_devices(&self) -> Option<Arc<dyn RouteDevices>> {
        None
    }
    fn rvc_worker(&self, _: &Path) -> PathBuf {
        PathBuf::new()
    }
    fn runtime_transport(&self) -> Arc<dyn Transport> {
        Arc::new(self.served.clone())
    }
    fn nvidia_driver(&self) -> bool {
        false
    }
    fn runtime_target(&self) -> Option<RuntimeTarget> {
        None
    }
}

// ------------------------------------------------------------------------- recording Caption overlay backend

#[derive(Clone, Default)]
struct RecordingOverlayState {
    open: BTreeMap<OverlayKind, OverlayWindowSpec>,
    titles: Vec<String>,
    closed_kinds: Vec<OverlayKind>,
}

struct RecordingOverlayBackend {
    state: Arc<Mutex<RecordingOverlayState>>,
}

impl OverlayBackend for RecordingOverlayBackend {
    fn capabilities(&self) -> OverlayCapabilities {
        OverlayCapabilities {
            always_on_top: true,
            frameless: true,
            transparent: true,
            click_through: true,
            skip_taskbar: true,
            programmatic_placement: true,
        }
    }

    fn open(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        let mut st = self.state.lock().unwrap();
        st.open.insert(spec.kind, spec.clone());
        st.titles.push(spec.title.clone());
        Ok(())
    }

    fn update(&mut self, spec: &OverlayWindowSpec) -> Result<(), OverlayError> {
        let mut st = self.state.lock().unwrap();
        if !st.open.contains_key(&spec.kind) {
            return Err(OverlayError::NotOpen(spec.kind));
        }
        st.open.insert(spec.kind, spec.clone());
        st.titles.push(spec.title.clone());
        Ok(())
    }

    fn set_click_through(&mut self, kind: OverlayKind, enabled: bool) -> Result<(), OverlayError> {
        let mut st = self.state.lock().unwrap();
        let Some(spec) = st.open.get_mut(&kind) else {
            return Err(OverlayError::NotOpen(kind));
        };
        spec.click_through = enabled;
        Ok(())
    }

    fn close(&mut self, kind: OverlayKind) -> Result<(), OverlayError> {
        let mut st = self.state.lock().unwrap();
        st.open.remove(&kind);
        st.closed_kinds.push(kind);
        Ok(())
    }

    fn is_open(&self, kind: OverlayKind) -> bool {
        self.state.lock().unwrap().open.contains_key(&kind)
    }

    fn supports_caption_glyph_rendering(&self) -> bool {
        true
    }
}

fn wait_until_dbg(
    timeout: Duration,
    description: &str,
    mut cond: impl FnMut() -> bool,
    dbg: impl Fn() -> String,
) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for: {description}; state={}", dbg());
}

fn wait_until(timeout: Duration, description: &str, cond: impl FnMut() -> bool) {
    wait_until_dbg(timeout, description, cond, || String::from("<none>"));
}

#[test]
fn realtime_audio_pipeline_end_to_end_with_fake_devices_and_providers() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. Loopback fakes: ASR (OpenAI Whisper API), Translation (DeepL), TTS (speech.cpp), OSC UDP.
    let fake_asr = LoopbackHttp::start(|method, path, _| match (method, path) {
        ("GET", "/openai/v1/models") => (
            200,
            "application/json",
            Vec::new(),
            serde_json::to_vec(&json!({ "data": [{ "id": "whisper-1" }] })).unwrap(),
        ),
        ("POST", "/openai/v1/audio/transcriptions") => (
            200,
            "application/json",
            Vec::new(),
            serde_json::to_vec(&json!({
                "text": "こんにちは世界",
                "language": "japanese",
                "segments": [{
                    "text": "こんにちは世界",
                    "avg_logprob": -0.1,
                    "no_speech_prob": 0.01
                }]
            }))
            .unwrap(),
        ),
        _ => (404, "text/plain", Vec::new(), Vec::new()),
    });

    let fake_translation = FakeProviders::start();
    fake_translation.key("/deepl", FAKE_DEEPL_KEY);

    let fake_tts = LoopbackHttp::start(|method, path, _| match (method, path) {
        ("GET", "/health") => (200, "application/json", Vec::new(), br#"{"status":"ok"}"#.to_vec()),
        ("GET", "/v1/models") => (
            200,
            "application/json",
            Vec::new(),
            serde_json::to_vec(&json!({
                "data": [{
                    "id": "qwen3-tts",
                    "speech": {
                        "task": "synthesis",
                        "voices": [{ "name": "ryan", "language": "en" }],
                        "options": []
                    }
                }]
            }))
            .unwrap(),
        ),
        ("POST", "/v1/audio/speech") => {
            let pcm: Vec<u8> = (0..4800_usize)
                .map(|i| ((i % 60) as i16 - 30) * 200)
                .flat_map(i16::to_le_bytes)
                .collect();
            (
                200,
                "audio/pcm",
                vec![("X-Sample-Rate", "24000")],
                pcm,
            )
        }
        _ => (404, "text/plain", Vec::new(), Vec::new()),
    });

    let osc_receiver = UdpSocket::bind(("127.0.0.1", 0)).expect("bind UDP OSC socket");
    let osc_port = osc_receiver.local_addr().unwrap().port();
    osc_receiver
        .set_read_timeout(Some(Duration::from_secs(6)))
        .unwrap();

    // Pre-seed config.json with fake ASR/DeepL/OSC settings (using MemoryStore so OS keyring is untouched).
    let saved_config = json!({
        "OSC_IP_ADDRESS": "127.0.0.1",
        "OSC_PORT": osc_port,
        "OSC_QUERY": false,
        "SEND_MESSAGE_TO_VRC": true,
        "ENABLE_TRANSLATION": true,
        "SELECTED_TRANSLATION_ENGINES": { "1": "DeepL_API", "2": "DeepL_API", "3": "DeepL_API" },
        "AUTH_KEYS": { "DeepL_API": FAKE_DEEPL_KEY },
        "SELECTED_TRANSCRIPTION_ENGINE": "OpenAI_Whisper",
        "TRANSCRIPTION_AUTH_KEYS": {
            "Groq_Whisper": null,
            "OpenAI_Whisper": FAKE_OPENAI_KEY,
            "Custom_Whisper": null,
            "Deepgram": null
        },
        "MIC_ENABLE_VAD": false,
        "VOICE_SETTINGS": {
            "mode": "translated",
            "mic_mode": "translated",
            "output_device": FAKE_TTS_OUTPUT,
            "multilingual_server": "external",
            "multilingual_url": fake_tts.url
        }
    });
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string_pretty(&saved_config).unwrap(),
    )
    .expect("write config.json");

    let fake_audio = FakeAudio::with_mics(
        &[("Mic A", "{a}"), ("Mic B", "{b}")],
        Some("{a}"),
        &[(FAKE_TTS_OUTPUT, "CABLE Input (VB-Audio Virtual Cable)")],
    );
    let fake_capture = FakeCapture::default();
    let fake_voice = FakeVoice::default();
    let overlay_state = Arc::new(Mutex::new(RecordingOverlayState::default()));

    let capture_for_service = fake_capture.clone();
    let audio_for_service = fake_audio.clone();
    let voice_for_service = fake_voice.clone();
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(audio_for_service),
        voice: Arc::new(voice_for_service),
        ..Services::default()
    };
    // This test draws the settings: the one-time notice about usage data would stand over them.
    // The notice has its own tests (`telemetry_notice.rs`).
    services.ops.telemetry_forced_off = Arc::new(|| true);
    services.transcription.capture = Arc::new(move |_| {
        Arc::new(capture_for_service.clone()) as Arc<dyn CapturePlatform>
    });
    services.transcription.endpoints =
        astarot_transcription::providers::Endpoints::all_at(&fake_asr.url);
    services.translation.endpoints =
        astarot_translation::providers::Endpoints::all_at(&fake_translation.url());
    services.transcription.recorder_stop_wait = Duration::from_millis(500);

    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        // Use Windows platform profile so the recorder path runs identically on both Windows and Linux CI.
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    };

    let overlay_backend: Box<dyn OverlayBackend> = Box::new(RecordingOverlayBackend {
        state: Arc::clone(&overlay_state),
    });

    let bundled_font = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(std::path::Path::parent)
        .expect("repo root")
        .join("fonts")
        .join("NotoSansJP[wght].ttf");
    let realtime = start_realtime_controller(env, true, Some(services), Ok(overlay_backend));
    realtime.set_caption_font_path(Some(bundled_font.clone()));
    assert!(
        realtime.wait_ready(Duration::from_secs(10)),
        "in-process core backend must finish init"
    );

    // 2. Startup safety: microphone must NOT auto-start, and enumerated mics must populate.
    wait_until(Duration::from_secs(5), "ready + mic options", || {
        let s = realtime.snapshot();
        s.ready && s.mic_options.len() == 2
    });
    let initial = realtime.snapshot();
    assert_eq!(initial.phase, RealtimePhase::Idle);
    assert!(!initial.mic_active, "mic must never auto-enable on startup");
    assert!(initial.mic_options.iter().any(|m| m.label.contains("Mic A")));
    assert!(initial.mic_options.iter().any(|m| m.label.contains("Mic B")));

    let core = realtime.backend().core();
    let mut plans = astarot_ui::io_flow::IoFlow::new();
    let mut draft = core.default_project().duplicate("Conversation".into());
    draft.routes.get_mut("ocr_caption").unwrap().on = false;
    let saved = plans.save(&realtime, draft).unwrap();
    assert_eq!(core.active_project(), None);
    use astarot_ui::core_link::talk_ai::{Consent, Phase};
    assert!(realtime.link().start_talk_ai(Consent::Audio { provider: "openai", destination: "test" }));
    assert_eq!(realtime.link().talk_ai().phase, Phase::Starting);
    plans.switch(&realtime, ProjectAction::Apply(Box::new(saved.clone())));
    assert_eq!(realtime.link().talk_ai().phase, Phase::Idle);
    wait_until(Duration::from_secs(12), "apply stopped copy", || !plans.finish_switch(&realtime));
    assert_eq!(core.active_project(), Some(saved.clone()));
    assert!(fake_capture.opened().is_empty());

    // 3. Switch microphone to enumerated "Mic B" ("{b}") and enable TTS independently.
    let mic_b_id = initial
        .mic_options
        .iter()
        .find(|m| m.label.contains("Mic B"))
        .expect("Mic B option")
        .id
        .clone();
    realtime.select_mic_device(&mic_b_id);
    wait_until_dbg(
        Duration::from_secs(5),
        "selected mic B with auto_mic_select disabled",
        || {
            let s = realtime.snapshot();
            s.selected_mic_name == "Mic B" && !s.auto_mic_select
        },
        || format!("{:?}", realtime.snapshot()),
    );

    assert!(!initial.caption_overlay_enabled, "desktop caption overlay must default to OFF per config.json");

    realtime.set_caption_overlay_enabled(true);
    wait_until_dbg(
        Duration::from_secs(5),
        "caption overlay enabled and persisted",
        || {
            realtime.snapshot().caption_overlay_enabled
                && realtime.config().read(astarot_core::config::keys::OVERLAY_DESKTOP)
        },
        || format!("{:?}", realtime.snapshot()),
    );

    realtime.set_translation_enabled(true);
    wait_until_dbg(
        Duration::from_secs(5),
        "translation enabled",
        || realtime.snapshot().translation_enabled,
        || format!("{:?}", realtime.snapshot()),
    );

    realtime.set_tts_enabled(true);
    wait_until_dbg(
        Duration::from_secs(5),
        "tts enabled",
        || realtime.snapshot().tts_enabled,
        || format!("{:?}", realtime.snapshot()),
    );

    // 4. Start realtime mic pipeline and verify capture opened Mic B ("{b}").
    realtime.start_mic_pipeline();
    wait_until_dbg(
        Duration::from_secs(5),
        "listening state",
        || {
            let s = realtime.snapshot();
            s.mic_active && s.phase == RealtimePhase::Listening
        },
        || format!("{:?}", realtime.snapshot()),
    );
    assert_eq!(
        fake_capture.opened(),
        vec![(CaptureSource::Mic, "{b}".to_string())],
        "pipeline must capture from the user-selected enumerated microphone"
    );

    // The old settings control cannot acquire a second recorder for the same plan.
    let again = realtime.link().request("/set/enable/transcription_send", None);
    wait_until(Duration::from_secs(5), "repeat start answered", || realtime.link().take_reply(again).is_some());
    assert_eq!(fake_capture.opened().len(), 1);

    // 5. Feed spoken PCM utterance: quiet -> speech -> quiet.
    fake_capture.hear(&[quiet(200), speech(900), quiet(1200)]);

    wait_until_dbg(
        Duration::from_secs(10),
        "translated state and caption overlay update",
        || {
            let s = realtime.snapshot();
            s.phase == RealtimePhase::Translated
                && s.utterance_count >= 1
                && s.caption_overlay_open
                && s.caption_updates >= 1
        },
        || {
            format!(
                "snap={:?} asr_reqs={:?} tts_reqs={:?}",
                realtime.snapshot(),
                fake_asr.requests.lock().unwrap(),
                fake_tts.requests.lock().unwrap()
            )
        },
    );

    let after = realtime.snapshot();
    assert_eq!(after.latest_original, "こんにちは世界");
    assert_eq!(after.latest_translation, "deepl:EN-US:こんにちは世界");
    assert!(after.caption_overlay_open);
    assert!(after.caption_glyph_rendering);
    assert!(after.caption_updates >= 1);

    // 5b. Verify the captured OverlayWindowSpec carries both title and caption_text + bundled
    // font path, and rasterizes visible Japanese/English glyph pixels end-to-end.
    let caption_spec = overlay_state
        .lock()
        .unwrap()
        .open
        .get(&OverlayKind::Caption)
        .cloned()
        .expect("caption overlay spec recorded");
    assert!(caption_spec.title.contains("deepl:EN-US:こんにちは世界"));
    assert_eq!(
        caption_spec.caption_text.as_deref(),
        Some("deepl:EN-US:こんにちは世界 (こんにちは世界)")
    );
    assert_eq!(
        caption_spec.font_path.as_deref(),
        Some(bundled_font.as_path())
    );
    let mut caption_renderer = astarot_overlay::caption::CaptionRenderer::new();
    let rendered = caption_renderer.render_caption(
        caption_spec.caption_text.as_deref().unwrap(),
        caption_spec.bounds.width,
        caption_spec.bounds.height,
        caption_spec.opacity,
        caption_spec.transparent,
        caption_spec.font_path.as_deref(),
    );
    assert_eq!(rendered.pixels_bgra[3], 0, "rounded corner must stay transparent");
    assert!(
        rendered.bright_glyph_pixel_count() > 400,
        "end-to-end pipeline caption must rasterize visible Japanese/English glyphs, got {}",
        rendered.bright_glyph_pixel_count()
    );

    // 6. Verify VRChat Chatbox OSC UDP output arrived via core's existing OSC route.
    let mut buf = [0_u8; 4096];
    let mut chatbox_msg = None;
    for _ in 0..8 {
        if let Ok((size, _)) = osc_receiver.recv_from(&mut buf)
            && let Ok(packets) = decode_packet(&buf[..size])
        {
            for msg in packets {
                if let ("/chatbox/input", Some(OscArg::String(text))) =
                    (msg.address.as_str(), msg.args.first())
                {
                    chatbox_msg = Some(text.clone());
                    break;
                }
            }
        }
        if chatbox_msg.is_some() {
            break;
        }
    }
    let chatbox_text = chatbox_msg.expect("VRChat OSC /chatbox/input packet must arrive");
    assert!(
        chatbox_text.contains("deepl:EN-US:こんにちは世界"),
        "chatbox message must contain translated text: {chatbox_text}"
    );

    // 7. Verify TTS synthesis and audio playback via core's speech bus (recorder-mode mic ASR
    // does not publish TTS; core's `VOICE_SETTINGS.mode` speaks chat messages and `mic_mode`
    // speaks SpeechCpp realtime finals).
    realtime.send_chat_message("cpui-tts-1", "読み上げテスト");
    wait_until_dbg(
        Duration::from_secs(5),
        "TTS PCM playback",
        || fake_voice.played_bytes_on(FAKE_TTS_OUTPUT) > 0,
        || {
            let played_summary: Vec<(String, usize, bool)> = fake_voice
                .played
                .lock()
                .unwrap()
                .iter()
                .map(|p| {
                    let g = p.lock().unwrap();
                    (g.device.clone(), g.bytes.len(), g.closed)
                })
                .collect();
            let proc_log = std::fs::read_to_string(dir.path().join("logs").join("process.log"))
                .unwrap_or_default();
            format!(
                "snap={:?} tts_reqs={:?} tts_bodies={:?} played={:?} proc_log={}",
                realtime.snapshot(),
                fake_tts.requests.lock().unwrap(),
                fake_tts.bodies.lock().unwrap(),
                played_summary,
                proc_log,
            )
        },
    );

    // 8. Verify Caption overlay received the translated text via `astarot-overlay`.
    {
        let st = overlay_state.lock().unwrap();
        assert!(st.open.contains_key(&OverlayKind::Caption));
        assert!(
            st.titles
                .iter()
                .any(|t| t.contains("deepl:EN-US:こんにちは世界")),
            "Caption overlay must receive translated caption: {:?}",
            st.titles
        );
    }

    // 9. Verify `SettingsApp` renders cleanly with live realtime controls and status readout.
    let _language = astarot_i18n::testing::use_language("ja");
    let mut app = SettingsApp::new(
        realtime.config(),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_realtime(Arc::clone(&realtime))
    .with_close_config_on_exit(false)
    .with_bench_disabled();
    // The voice route is on the speech recognition page of the settings.
    app.settings_frame_mut().open_page(astarot_ui::PageId::Transcription);
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let mut target = Offscreen::with_fonts(860.0, 640.0, 1.25, &FontConfig::default().to_cpui_font_set())
        .expect("offscreen");
    let mut ctx = Context::new(theme.to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    // The outputs are switches, and while the microphone runs "stop" can be pressed.
    let controls = |ctx: &mut Context| -> Vec<(cpui::accesskit::Role, String, bool)> {
        ctx.accessibility()
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(|label| (n.role(), label.to_owned(), n.is_disabled())))
            .collect()
    };
    let disabled = |found: &[(cpui::accesskit::Role, String, bool)], name: &str| {
        found
            .iter()
            .find(|(role, label, _)| *role == cpui::accesskit::Role::Button && label == name)
            .map(|(_, _, disabled)| *disabled)
    };
    let running = controls(&mut ctx);
    for output in ["翻訳を有効化", "チャットボックスに送信（OSC）", "字幕を重ねて表示", "テキスト読み上げ（TTS）"] {
        assert!(
            running.iter().any(|(role, label, _)| *role == cpui::accesskit::Role::Switch && label == output),
            "{output} is a switch: {running:?}"
        );
    }
    assert!(!running.iter().any(|(role, _, _)| *role == cpui::accesskit::Role::CheckBox));
    assert_eq!(disabled(&running, "停止"), Some(false), "something runs: it can be stopped");
    // The automatic choice of the microphone is a switch of its own, and the microphone's select
    // cannot be changed while that switch is on.
    let automatic = realtime.snapshot().auto_mic_select;
    assert!(running.iter().any(|(role, label, _)| *role == cpui::accesskit::Role::Switch && label == "マイクの自動選択"));
    let select = running
        .iter()
        .find(|(role, label, _)| *role == cpui::accesskit::Role::ComboBox && label == "マイクデバイス")
        .expect("the microphone's select");
    assert_eq!(select.2, automatic, "disabled while the microphone is chosen automatically");
    assert_eq!(disabled(&running, "開始"), Some(true), "already started");
    // The read-aloud volume stays in the route window, not on the speech recognition page.
    assert!(
        !ctx.accessibility().nodes.iter().any(|(_, n)| {
            [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains("読み上げの音量"))
        }),
        "read-aloud volume must not appear on the speech recognition page"
    );
    // Each control of the voice route's rows carries its row's description, the words its row's
    // tooltip shows while the control has the keyboard (DESIGN.md).
    {
        use astarot_i18n::Key;
        use astarot_i18n::keys::cpui::settings::voice_route as route_text;
        use cpui::accesskit::Role;
        let nodes = ctx.accessibility().nodes;
        let described = |role: Role, name: Key, row: Key| {
            let (name, words) = (name.to_string(), row.to_string());
            assert!(
                nodes.iter().any(|(_, n)| n.role() == role && n.label() == Some(name.as_str()) && n.description() == Some(words.as_str())),
                "{role:?} {name} is described by {words:?}"
            );
        };
        for button in [route_text::START, route_text::STOP, route_text::REFRESH_DEVICES] {
            described(Role::Button, button, route_text::START_STOP_DESCRIPTION);
        }
        described(Role::Switch, route_text::AUTO_MIC_SELECT, route_text::AUTO_MIC_SELECT_DESCRIPTION);
        described(Role::ComboBox, route_text::MICROPHONE, route_text::MICROPHONE_DESCRIPTION);
        for output in [route_text::TRANSLATION, route_text::CHATBOX, route_text::CAPTION_OVERLAY, astarot_i18n::keys::main_page::TTS] {
            described(Role::Switch, output, route_text::OUTPUTS_DESCRIPTION);
        }
    }

    // While the microphone can be stopped, the speech recognition page stays in the menu even if
    // the user switches uses to voice_changer and moves to another page.
    let transcription_label = astarot_ui::PageId::Transcription.label().to_string();
    let menu_has_transcription = |ctx: &mut Context| {
        ctx.accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == cpui::accesskit::Role::Link && n.label() == Some(transcription_label.as_str()))
    };
    realtime.config().write(astarot_core::config::keys::USAGE_PRESETS, vec!["voice_changer".to_string()]).expect("uses");
    app.settings_frame_mut().open_page(astarot_ui::settings_frame::PageId::Device);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert!(menu_has_transcription(&mut ctx), "speech recognition stays in the menu while running");

    // 10. Returning to the default must stop the same pipeline and keep the copy.
    plans.switch(&realtime, ProjectAction::Apply(Box::new(core.default_project())));
    wait_until(Duration::from_secs(12), "return to default", || !plans.finish_switch(&realtime));
    assert_eq!(core.active_project(), None);
    assert_eq!(core.saved_projects().len(), 1);
    assert_eq!(fake_capture.opened().len(), 1);
    wait_until(Duration::from_secs(5), "stopped state", || {
        let s = realtime.snapshot();
        !s.mic_active && s.phase == RealtimePhase::Stopped && !s.caption_overlay_open
    });
    // Once stopped, the menu returns to the usage filter while another page is open.
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert!(!menu_has_transcription(&mut ctx), "speech recognition follows the usage filter once stopped");
    app.settings_frame_mut().open_page(astarot_ui::settings_frame::PageId::Transcription);
    // Nothing runs any more: there is nothing to stop, as on the Tauri app's stop button.
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let stopped = controls(&mut ctx);
    assert_eq!(disabled(&stopped, "停止"), Some(true), "{stopped:?}");
    assert_eq!(disabled(&stopped, "開始"), Some(false));
    {
        let st = overlay_state.lock().unwrap();
        assert!(!st.open.contains_key(&OverlayKind::Caption));
        assert!(st.closed_kinds.contains(&OverlayKind::Caption));
    }

    // A newer delivery epoch invalidates the switch even if its stops already replied.
    plans.switch(&realtime, ProjectAction::Apply(Box::new(saved)));
    core.revoke_delivery();
    assert!(!plans.finish_switch(&realtime));
    assert_eq!(plans.stop_notice(), Some(astarot_i18n::keys::io_flow::STOP_FAILED));
    assert_eq!(core.active_project(), None);

    realtime.shutdown();
    assert!(
        !realtime.is_ready(),
        "is_ready() must return false after shutdown"
    );
}

#[test]
fn realtime_pipeline_surfaces_errors_and_unsupported_overlay_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string(&json!({
            "SELECTED_TRANSCRIPTION_ENGINE": null,
            "OSC_QUERY": false
        }))
        .unwrap(),
    )
    .expect("write config.json");

    let fake_audio = FakeAudio::with_mics(&[("Mic A", "{a}")], Some("{a}"), &[]);
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(fake_audio),
        ..Services::default()
    };
    // This test draws the settings: the one-time notice about usage data would stand over them.
    services.ops.telemetry_forced_off = Arc::new(|| true);

    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    };

    let realtime = start_realtime_controller(
        env,
        true,
        Some(services),
        Err(OverlayError::Unsupported(
            "wayland layer-shell (zwlr_layer_shell_v1) is not implemented",
        )),
    );
    assert!(realtime.wait_ready(Duration::from_secs(10)));
    wait_until(Duration::from_secs(5), "ready", || realtime.snapshot().ready);

    let snap = realtime.snapshot();
    assert!(!snap.caption_overlay_available);
    assert!(
        snap.caption_overlay_note
            .as_deref()
            .is_some_and(|n| n.contains("wayland layer-shell")),
        "unsupported overlay reason must be surfaced: {:?}",
        snap.caption_overlay_note
    );

    // Attempting to start without an engine must transition cleanly to Error with clear error code.
    realtime.start_mic_pipeline();
    wait_until(Duration::from_secs(5), "error state", || {
        realtime.snapshot().phase == RealtimePhase::Error
    });
    let err_snap = realtime.snapshot();
    assert!(!err_snap.mic_active);
    assert!(
        err_snap
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("TRANSCRIPTION_ENGINE_NOT_SELECTED")),
        "expected TRANSCRIPTION_ENGINE_NOT_SELECTED error, got: {:?}",
        err_snap.last_error
    );

    // SettingsApp must render both the danger error banner and warning overlay note cleanly,
    // in the language of the UI. A control is named by its item alone: the row's description is
    // told as the control's description, not as part of its name.
    let japanese = [
        "リアルタイム音声",
        "状態: エラー | 発話: 0件 | 字幕: 非対応 | Chatbox: ",
        "音声経路エラー: ",
        "字幕オーバーレイ注記: ",
        "音声認識の開始／停止",
        "開始",
        "停止",
        "デバイス更新",
        "マイクデバイス",
        "出力・連携スイッチ",
        "翻訳を有効化",
        "チャットボックスに送信（OSC）",
        "字幕を重ねて表示",
        "テキスト読み上げ（TTS）",
    ];
    let english = [
        "Realtime voice",
        "State: Error | Utterances: 0 | Captions: Not supported | Chatbox: ",
        "Voice route error: ",
        "Caption overlay: ",
        "Start or stop speech recognition",
        "Start",
        "Stop",
        "Refresh devices",
        "Microphone device",
        "Outputs and integrations",
        "Translate",
        "Send to chatbox (OSC)",
        "Caption overlay",
        "Text to speech (TTS)",
    ];
    for (language, expected) in [("ja", japanese), ("en", english)] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut app = SettingsApp::new(
            realtime.config(),
            Platform::noop("0.8.0-cpui-test", true),
            FontConfig::default(),
        )
        .with_realtime(Arc::clone(&realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
        app.settings_frame_mut().open_page(astarot_ui::PageId::Transcription);
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.25, &FontConfig::default().to_cpui_font_set())
            .expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        assert!(ctx.frame(&mut target, &mut app).drawn);
        let _ = ctx.frame(&mut target, &mut app);
        let nodes = ctx.accessibility().nodes;
        let texts: Vec<&str> = nodes.iter().flat_map(|(_, n)| [n.label(), n.value(), n.description()]).flatten().collect();
        for words in expected {
            assert!(texts.iter().any(|text| text.starts_with(words)), "{language}: {words} in {texts:?}");
        }
    }

    realtime.shutdown();
    assert!(
        !realtime.is_ready(),
        "is_ready() must return false after shutdown"
    );
}

#[test]
fn host_audio_device_enumeration_initializes_without_auto_starting_mic() {
    check_host_audio(None);
}

#[cfg(all(target_os = "linux", feature = "pipewire"))]
#[path = "../../audio-routing/tests/private_graph/mod.rs"]
mod private_graph;

// Run alone because the private graph sets the process's PipeWire environment.
#[cfg(all(target_os = "linux", feature = "pipewire"))]
#[test]
#[ignore = "requires a private PipeWire graph"]
fn private_graph_mic_is_selectable_without_recording() {
    let _graph = private_graph::PrivateGraph::start("astarot-app-test");
    let mut mic = private_graph::microphone("astarot.test.mic");
    check_host_audio(Some("astarot.test.mic"));
    let _ = mic.kill();
    mic.wait().unwrap();
}

fn check_host_audio(required: Option<&str>) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string(&json!({
            "SELECTED_TRANSCRIPTION_ENGINE": null,
            "OSC_QUERY": false
        }))
        .unwrap(),
    )
    .expect("write config.json");

    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: if cfg!(windows) {
            CorePlatform::Windows
        } else {
            CorePlatform::Linux
        },
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    };

    // Uses real host `Services::default()` (real OS audio device enumeration) without starting
    // capture, so no hardware stream is opened and no permission prompt is triggered.
    let realtime = start_realtime_controller(
        env,
        true,
        None,
        Err(OverlayError::Unsupported("headless test")),
    );
    assert!(
        realtime.wait_ready(Duration::from_secs(15)),
        "host backend must complete init"
    );
    wait_until(Duration::from_secs(5), "host ready", || {
        realtime.snapshot().ready
    });

    realtime.refresh_mic_devices();
    let snap = realtime.snapshot();
    assert_eq!(snap.phase, RealtimePhase::Idle);
    assert!(!snap.mic_active, "mic must never auto-enable on startup");
    for option in &snap.mic_options {
        assert!(
            !option.label.trim().is_empty(),
            "enumerated mic option must have a non-empty label: {option:?}"
        );
    }

    if let Some(name) = required {
        wait_until_dbg(Duration::from_secs(10), "private microphone listed", || {
            realtime.refresh_mic_devices();
            realtime.snapshot().mic_options.iter().any(|m| m.id.contains(name) || m.label.contains(name))
        }, || format!("{:?}", realtime.snapshot().mic_options));
        let mic = realtime.snapshot().mic_options.into_iter()
            .find(|m| m.id.contains(name) || m.label.contains(name)).unwrap();
        assert!(!mic.id.is_empty() && !mic.label.trim().is_empty());
        realtime.select_mic_device(&mic.id);
        wait_until_dbg(Duration::from_secs(5), "private microphone selected", || {
            let s = realtime.snapshot();
            s.selected_mic_id == mic.id && !s.auto_mic_select
        }, || format!("{:?}", realtime.snapshot()));
        assert!(!realtime.snapshot().mic_active);
    }

    realtime.shutdown();
    assert!(
        !realtime.is_ready(),
        "is_ready() must return false after shutdown"
    );
}

#[test]
fn realtime_capture_endpoint_uses_manually_selected_mic_after_back_to_back_select_and_start() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Loopback server that fails `/v1/models` AFTER `capture_endpoint` succeeds. If
    // `capture_endpoint` failed (due to `auto == true` or stale `Mic A`), `prepare_realtime`
    // would abort at line 1015 and never send `GET /v1/models`.
    let survey_server = LoopbackHttp::start(|_, _, _| (503, "application/json", Vec::new(), b"{}".to_vec()));
    let saved_config = json!({
        "OSC_QUERY": false,
        "AUTO_MIC_SELECT": true,
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": {
            "server": "external",
            "base_url": survey_server.url,
            "model": "whisper-rt",
            "mic": { "follow_devices": true }
        }
    });
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string_pretty(&saved_config).unwrap(),
    )
    .expect("write config.json");

    // OS default is Mic A ("{a}"), user rapidly selects Mic B ("{b}") then Mic C ("{c}") and
    // immediately clicks Start.
    let fake_audio = FakeAudio::with_mics(
        &[("Mic A", "{a}"), ("Mic B", "{b}"), ("Mic C", "{c}")],
        Some("{a}"),
        &[],
    );
    let fake_capture = FakeCapture::default();
    // Expose ONLY Mic C in `endpoints()` and refuse `default_endpoint()`.
    // - If `capture_endpoint` saw `auto == true`, it fails with `realtime_default_endpoint_missing`.
    // - If Start raced before Mic C replaced Mic B (or stale Mic A), `endpoint_of_device` fails
    //   with `realtime_device_missing` and never reaches `GET /v1/models`.
    // Only strict single-flight serialization (`disable_auto` -> `Mic B` -> `Mic C` -> `Start`)
    // lets `capture_endpoint` resolve Mic C and reach `GET /v1/models`.
    fake_capture.set_endpoints(vec![(
        Endpoint {
            cookie: 1,
            serial: 3,
            name: "{c}".to_string(),
            media_class: "Audio/Source".to_string(),
        },
        "Mic C".to_string(),
    )]);

    let capture_for_service = fake_capture.clone();
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(fake_audio),
        ..Services::default()
    };
    services.transcription.capture = Arc::new(move |_| {
        Arc::new(capture_for_service.clone()) as Arc<dyn CapturePlatform>
    });

    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    };

    let realtime = start_realtime_controller(
        env,
        true,
        Some(services),
        Err(OverlayError::Unsupported("headless test")),
    );
    assert!(realtime.wait_ready(Duration::from_secs(10)));
    wait_until(Duration::from_secs(5), "ready with auto mic on", || {
        let s = realtime.snapshot();
        s.ready && s.auto_mic_select && s.mic_options.len() == 3
    });

    let mic_b_id = realtime
        .snapshot()
        .mic_options
        .iter()
        .find(|m| m.label.contains("Mic B"))
        .expect("Mic B")
        .id
        .clone();
    let mic_c_id = realtime
        .snapshot()
        .mic_options
        .iter()
        .find(|m| m.label.contains("Mic C"))
        .expect("Mic C")
        .id
        .clone();

    // First select Mic B and wait for auto-select to be disabled so `auto_mic_select == false`.
    realtime.select_mic_device(&mic_b_id);
    wait_until(Duration::from_secs(5), "Mic B selected and auto off", || {
        let s = realtime.snapshot();
        !s.auto_mic_select && s.selected_mic_name == "Mic B"
    });

    // Install a deterministic synchronization gate on `AudioDevices::on_choice` (which runs
    // synchronously inside `/set/data/selected_mic_device_id` before its `200` reply reaches the
    // UI controller):
    //   step 1: hold Mic B's reply -> request Mic C + Start while Mic B is guaranteed in flight.
    //   step 2: release Mic B, hold Mic C's reply -> assert Start is NOT sent after Mic B's reply
    //           while Mic C is still in flight.
    //   step 3: release Mic C -> verify Start runs and resolves Mic C on `capture_endpoint`.
    #[derive(Default)]
    struct SelectionGate {
        phase: u8,
        mic_b_entered: bool,
        release_mic_b: bool,
        mic_c_entered: bool,
        release_mic_c: bool,
    }
    let gate = Arc::new((Mutex::new(SelectionGate::default()), Condvar::new()));
    struct ReleaseSelectionGateOnDrop(Arc<(Mutex<SelectionGate>, Condvar)>);
    impl Drop for ReleaseSelectionGateOnDrop {
        fn drop(&mut self) {
            let (lock, cv) = &*self.0;
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            g.release_mic_b = true;
            g.release_mic_c = true;
            g.phase = 3;
            cv.notify_all();
        }
    }
    let _release_gate = ReleaseSelectionGateOnDrop(Arc::clone(&gate));
    {
        let gate_hook = Arc::clone(&gate);
        realtime
            .backend()
            .core()
            .audio_devices()
            .on_choice(Arc::new(move |_| {
                let (lock, cv) = &*gate_hook;
                let mut g = lock.lock().unwrap();
                match g.phase {
                    1 => {
                        g.mic_b_entered = true;
                        cv.notify_all();
                        while !g.release_mic_b {
                            g = cv.wait(g).unwrap();
                        }
                        g.phase = 2;
                    }
                    2 => {
                        g.mic_c_entered = true;
                        cv.notify_all();
                        while !g.release_mic_c {
                            g = cv.wait(g).unwrap();
                        }
                        g.phase = 3;
                    }
                    _ => {}
                }
            }));
    }

    let read_process_log = || {
        assert!(
            realtime
                .backend()
                .core()
                .log()
                .flush(Duration::from_secs(2)),
            "process.log flush must succeed"
        );
        std::fs::read_to_string(dir.path().join("logs").join("process.log")).unwrap_or_default()
    };

    // Arm step 1 (hold Mic B's reply) and send Mic B selection.
    gate.0.lock().unwrap().phase = 1;
    realtime.select_mic_device(&mic_b_id);
    {
        let (lock, cv) = &*gate;
        let mut g = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !g.mic_b_entered {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for Mic B selection to enter core");
            g = cv.wait_timeout(g, rem).unwrap().0;
        }
    }

    // Mic B's reply is now deterministically held in core. Queue Mic C and Start while Mic B is
    // still in flight; Start must wait behind both Mic B and Mic C.
    realtime.select_mic_device(&mic_c_id);
    realtime.start_mic_pipeline();
    assert!(
        !read_process_log().contains("\"/set/enable/transcription_send\""),
        "Dispatcher must not receive /set/enable/transcription_send while Mic B is in flight"
    );

    // Release Mic B's reply and wait until Mic C's selection enters `on_choice`.
    // Because `Feed::send` holds its mutex across the entire `Sink::line` (`handle_backend_line`)
    // call and `AudioDevices::publish_locked` emits notifications through `Feed::send` strictly
    // BEFORE invoking `on_choice`, reaching `mic_c_entered` guarantees Mic B's reply handler has
    // completely returned and advanced `ui_snapshot().generation`.
    let gen_before_mic_b_release = realtime.backend().ui_snapshot(false).generation;
    {
        let (lock, cv) = &*gate;
        let mut g = lock.lock().unwrap();
        g.release_mic_b = true;
        cv.notify_all();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !g.mic_c_entered {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for Mic C selection to enter core");
            g = cv.wait_timeout(g, rem).unwrap().0;
        }
    }
    assert!(
        realtime.backend().ui_snapshot(false).generation > gen_before_mic_b_release,
        "Mic B's Sink::line handler must have completed and advanced ui_snapshot generation"
    );

    // While Mic C's reply is still held (and Mic B's reply has already been handled by
    // `RealtimeController`), directly verify at `Dispatcher::receive` (via `process.log`) that
    // `/set/data/selected_mic_device_id` was received while `/set/enable/transcription_send` has
    // NOT been submitted to the dispatcher yet.
    let log_while_mic_c_held = read_process_log();
    assert!(
        log_while_mic_c_held.contains("\"/set/data/selected_mic_device_id\""),
        "process.log must record received device-selection requests"
    );
    assert!(
        !log_while_mic_c_held.contains("\"/set/enable/transcription_send\""),
        "Dispatcher must not receive /set/enable/transcription_send before Mic C completes"
    );
    assert_eq!(realtime.snapshot().phase, RealtimePhase::Starting);

    // Release Mic C's reply -> now Start must fire and resolve Mic C via `capture_endpoint`.
    {
        let (lock, cv) = &*gate;
        let mut g = lock.lock().unwrap();
        g.release_mic_c = true;
        cv.notify_all();
    }

    wait_until_dbg(
        Duration::from_secs(10),
        "realtime start resolves Mic C then reaches server probe",
        || realtime.snapshot().phase == RealtimePhase::Error,
        || format!("{:?}", realtime.snapshot()),
    );

    let snap = realtime.snapshot();
    assert!(
        read_process_log().contains("\"/set/enable/transcription_send\""),
        "Dispatcher must receive /set/enable/transcription_send once Mic C completes"
    );
    assert!(!snap.auto_mic_select, "auto_mic_select must be disabled");
    assert_eq!(snap.selected_mic_name, "Mic C");
    assert!(
        !fake_capture.default_endpoint_queried.load(Ordering::SeqCst),
        "capture_endpoint must not query OS default_endpoint after manual selection"
    );
    assert!(
        fake_capture.endpoints_queried.load(Ordering::SeqCst),
        "capture_endpoint must resolve manually selected Mic C via endpoints()"
    );
    assert!(
        survey_server
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|req| req == "GET /v1/models"),
        "prepare_realtime must resolve Mic C via capture_endpoint and proceed to GET /v1/models; requests={:?}, err={:?}",
        survey_server.requests.lock().unwrap(),
        snap.last_error
    );

    realtime.shutdown();
    assert!(!realtime.is_ready());
}

#[test]
fn stop_cancels_inflight_speechcpp_start_without_error() {
    let dir = tempfile::tempdir().expect("tempdir");

    // Hold `GET /v1/models` inside `prepare_realtime` (which holds `/lock/set/transcription_send`)
    // even AFTER Stop is pressed, proving `/run/stop_realtime_asr` cancels `speechcpp::survey`
    // immediately via its cancel token and settles cleanly to `Stopped` without waiting for the
    // server response, opening capture, or surfacing `realtime_stale_start` as an error.
    let probe_gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    struct ReleaseProbeOnDrop(Arc<(Mutex<(bool, bool)>, Condvar)>);
    impl Drop for ReleaseProbeOnDrop {
        fn drop(&mut self) {
            let (lock, cv) = &*self.0;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.1 = true;
            cv.notify_all();
        }
    }
    let _release_probe = ReleaseProbeOnDrop(Arc::clone(&probe_gate));

    let probe_gate_srv = Arc::clone(&probe_gate);
    let survey_server = LoopbackHttp::start(move |_, _, _| {
        let (lock, cv) = &*probe_gate_srv;
        let mut state = lock.lock().unwrap();
        state.0 = true;
        cv.notify_all();
        while !state.1 {
            state = cv.wait(state).unwrap();
        }
        (
            200,
            "application/json",
            Vec::new(),
            br#"{"data":[{"id":"whisper-rt"}]}"#.to_vec(),
        )
    });

    let saved_config = json!({
        "OSC_QUERY": false,
        "AUTO_MIC_SELECT": false,
        "SELECTED_MIC_HOST": WASAPI,
        "SELECTED_MIC_DEVICE": "Mic C",
        "SELECTED_MIC_DEVICE_ID": format!("win:{WASAPI}:{{c}}"),
        "SELECTED_TRANSCRIPTION_ENGINE": "SpeechCpp",
        "REALTIME_ASR_SETTINGS": {
            "server": "external",
            "base_url": survey_server.url,
            "model": "whisper-rt",
            "mic": { "follow_devices": true }
        }
    });
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string_pretty(&saved_config).unwrap(),
    )
    .expect("write config.json");

    let fake_audio = FakeAudio::with_mics(&[("Mic C", "{c}")], Some("{c}"), &[]);
    let fake_capture = FakeCapture::default();
    fake_capture.set_endpoints(vec![(
        Endpoint {
            cookie: 1,
            serial: 3,
            name: "{c}".to_string(),
            media_class: "Audio/Source".to_string(),
        },
        "Mic C".to_string(),
    )]);

    let capture_for_service = fake_capture.clone();
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(fake_audio),
        ..Services::default()
    };
    services.transcription.capture = Arc::new(move |_| {
        Arc::new(capture_for_service.clone()) as Arc<dyn CapturePlatform>
    });

    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    };

    let realtime = start_realtime_controller(
        env,
        true,
        Some(services),
        Err(OverlayError::Unsupported("headless test")),
    );
    assert!(realtime.wait_ready(Duration::from_secs(10)));
    wait_until(Duration::from_secs(5), "ready", || realtime.snapshot().ready);

    realtime.start_mic_pipeline();
    {
        let (lock, cv) = &*probe_gate;
        let mut state = lock.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !state.0 {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for SpeechCpp /v1/models probe");
            state = cv.wait_timeout(state, rem).unwrap().0;
        }
    }

    // Press Stop while `/set/enable/transcription_send` is blocked inside `prepare_realtime`,
    // keeping the `/v1/models` HTTP response held: immediate `/run/stop_realtime_asr` must cancel
    // the probe and allow the queued Stop request to settle cleanly to `Stopped` before the
    // server ever responds.
    realtime.stop_mic_pipeline();

    wait_until_dbg(
        Duration::from_secs(2),
        "cancelled SpeechCpp start settles to Stopped while /v1/models is still held",
        || realtime.snapshot().phase == RealtimePhase::Stopped,
        || format!("{:?}", realtime.snapshot()),
    );

    let snap = realtime.snapshot();
    assert!(!snap.mic_active);
    assert!(
        snap.last_error.is_none(),
        "stale-start cancellation must not surface as an error: {:?}",
        snap.last_error
    );
    assert!(
        fake_capture.opened().is_empty(),
        "capture must not open after Stop cancelled the pending SpeechCpp start"
    );

    realtime.shutdown();
    assert!(!realtime.is_ready());
}

#[test]
fn caption_overlay_switch_initializes_from_config_and_persists_toggles() {
    // 1. Fresh/default config.json (`OVERLAY_DESKTOP` omitted -> false): caption overlay starts OFF
    //    even when an overlay backend is available.
    {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("config.json"),
            serde_json::to_string(&json!({
                "UI_LANGUAGE": "ja",
                "OSC_QUERY": false
            }))
            .unwrap(),
        )
        .expect("write config.json");

        let services = Services {
            secret_store: Arc::new(|_| MemoryStore::new()),
            audio: Arc::new(FakeAudio::with_mics(&[("Mic A", "{a}")], Some("{a}"), &[])),
            ..Services::default()
        };
        let env = Environment {
            version: env!("CARGO_PKG_VERSION").to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let fake_overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlayBackend {
            state: Arc::new(Mutex::new(RecordingOverlayState::default())),
        });
        let realtime = start_realtime_controller(
            env,
            true,
            Some(services),
            Ok(fake_overlay),
        );
        // Must be OFF synchronously from Config even before `/run/initialization_complete`.
        assert!(
            !realtime.snapshot().caption_overlay_enabled,
            "default OVERLAY_DESKTOP=false must keep caption_overlay_enabled false before init completes"
        );
        assert!(realtime.wait_ready(Duration::from_secs(10)));
        wait_until(Duration::from_secs(5), "ready", || realtime.snapshot().ready);
        let snap = realtime.snapshot();
        assert!(snap.caption_overlay_available);
        assert!(
            !snap.caption_overlay_enabled,
            "default OVERLAY_DESKTOP=false must keep caption_overlay_enabled false after init"
        );

        // Toggle ON -> persisted in Config and written to config.json on save.
        realtime.set_caption_overlay_enabled(true);
        wait_until(Duration::from_secs(5), "OVERLAY_DESKTOP persisted true", || {
            realtime.config().read(astarot_core::config::keys::OVERLAY_DESKTOP)
        });
        assert!(realtime.snapshot().caption_overlay_enabled);
        realtime.config().save_now();
        realtime.shutdown();

        let saved: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("config.json")).expect("read config.json"),
        )
        .expect("parse config.json");
        assert_eq!(saved["OVERLAY_DESKTOP"], json!(true));
        // Also verify `astarot-app`'s real package version (not "0.0.0") is written as NEWEST_SAVING_VERSION.
        assert_ne!(
            saved[astarot_core::config::NEWEST_SAVING_VERSION],
            json!("0.0.0"),
            "astarot-app must not stamp 0.0.0 into NEWEST_SAVING_VERSION"
        );
        assert_eq!(
            saved[astarot_core::config::NEWEST_SAVING_VERSION],
            json!(env!("CARGO_PKG_VERSION"))
        );

        // 2. Restarting against the same config.json (OVERLAY_DESKTOP: true) restores ON,
        //    and toggling OFF persists false back to config.json.
        let services2 = Services {
            secret_store: Arc::new(|_| MemoryStore::new()),
            audio: Arc::new(FakeAudio::with_mics(&[("Mic A", "{a}")], Some("{a}"), &[])),
            ..Services::default()
        };
        let env2 = Environment {
            version: env!("CARGO_PKG_VERSION").to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let fake_overlay2: Box<dyn OverlayBackend> = Box::new(RecordingOverlayBackend {
            state: Arc::new(Mutex::new(RecordingOverlayState::default())),
        });
        let realtime2 = start_realtime_controller(
            env2,
            true,
            Some(services2),
            Ok(fake_overlay2),
        );
        assert!(
            realtime2.snapshot().caption_overlay_enabled,
            "persisted OVERLAY_DESKTOP=true must initialize caption_overlay_enabled true"
        );
        assert!(realtime2.wait_ready(Duration::from_secs(10)));
        wait_until(Duration::from_secs(5), "ready2", || realtime2.snapshot().ready);
        assert!(realtime2.snapshot().caption_overlay_enabled);

        realtime2.set_caption_overlay_enabled(false);
        wait_until(Duration::from_secs(5), "OVERLAY_DESKTOP persisted false", || {
            !realtime2.config().read(astarot_core::config::keys::OVERLAY_DESKTOP)
        });
        assert!(!realtime2.snapshot().caption_overlay_enabled);
        realtime2.config().save_now();
        realtime2.shutdown();

        let saved2: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("config.json")).expect("read config.json"),
        )
        .expect("parse config.json");
        assert_eq!(saved2["OVERLAY_DESKTOP"], json!(false));
    }
}

#[test]
fn shutdown_immediately_after_caption_overlay_disable_still_persists_false() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("config.json"),
        serde_json::to_string(&json!({
            "SELECTED_TAB_NO": "1",
            "OVERLAY_DESKTOP": true,
            "AUTO_MIC_SELECT": true,
            "ENABLE_TRANSLATION": false,
            "SEND_MESSAGE_TO_VRC": false,
            "ENABLE_TTS": false,
            "VRC_MIC_MUTE_SYNC": false,
            "USE_OSC_QUERY": false
        }))
        .expect("serialize config"),
    )
    .expect("write config.json");

    let services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(FakeAudio::with_mics(&[("Mic A", "{a}")], Some("{a}"), &[])),
        ..Services::default()
    };
    let env = Environment {
        version: env!("CARGO_PKG_VERSION").to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    };
    let fake_overlay: Box<dyn OverlayBackend> = Box::new(RecordingOverlayBackend {
        state: Arc::new(Mutex::new(RecordingOverlayState::default())),
    });
    let realtime = start_realtime_controller(env, true, Some(services), Ok(fake_overlay));
    assert!(realtime.snapshot().caption_overlay_enabled);

    // Immediately disable captions and shut down without waiting for `ready`, `/set/disable`
    // reply, or an explicit `save_now()` call: the shutdown drain/fallback must still persist
    // `OVERLAY_DESKTOP: false` to `config.json`.
    realtime.set_caption_overlay_enabled(false);
    realtime.shutdown();

    let saved: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dir.path().join("config.json")).expect("read config.json"),
    )
    .expect("parse config.json");
    assert_eq!(saved["OVERLAY_DESKTOP"], json!(false));
}

mod support;
#[path = "support/talk_page.rs"]
mod talk_page;

// CT-17 (docs/spec/contracts.md): run the desktop band, core and real WebSocket
// transport together. Only the microphone, speaker and peer are stand-ins.
#[test]
fn talk_ai_waits_for_each_band_before_connecting_and_recording() {
    check_talk_bands(false);
}

#[test]
fn talk_ai_reviews_the_screen_separately_and_waits_for_the_source_band() {
    check_talk_bands(true);
}

fn check_talk_bands(share: bool) {
    use astarot_core::controller::talk_ai::{BgrImage, ScreenReader};
    use astarot_ui::core_link::talk_ai::{Consent, Phase};
    use cpui::accesskit::Role;
    use support::{Run, Stage, eventually};
    use tungstenite::Message;

    let folder = tempfile::tempdir().unwrap();
    let broken = folder.path().join("broken.vrm");
    std::fs::write(&broken, b"invalid").unwrap();
    let _language = astarot_i18n::testing::use_language("en");
    struct Mirror;
    impl ScreenReader for Mirror {
        fn frame(&mut self) -> Result<Option<BgrImage>, &'static str> {
            Ok(Some(BgrImage::filled(32, 16, 128)))
        }
    }

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let capture = FakeCapture::default();
    let run = Run::start_with(|settings, services| {
        settings["EXPERIMENTAL_FEATURES"] = json!({"talk_ai_conversation": true});
        settings["TALK_AI_AVATAR_OVERLAY"] = true.into();
        settings["TALK_AI_AVATAR_MODEL"] = json!(broken);
        settings["TALK_AI_LOCAL_VISION"] = share.into();
        services.talk_ai.screen = Arc::new(|source, _| {
            assert_eq!(source, "vr");
            Ok(Box::new(Mirror))
        });
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["TALK_AI_LOCAL_URL"] = address.clone().into();
        services.audio = Arc::new(FakeAudio::with_mics(&[("Mic A", "{a}")], Some("{a}"), &[]));
        services.voice = Arc::new(FakeVoice { monitor: true, ..Default::default() });
        let mic = capture.clone();
        services.transcription.capture = Arc::new(move |_| Arc::new(mic.clone()));
    });
    run.ready();
    let link = &run.link;
    let app = SettingsApp::new(Arc::clone(link.backend().core().config()), Platform::noop("test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_avatar_renderer(env!("CARGO_BIN_EXE_astarot-app").into())
        .with_bench_disabled()
        .with_core_link(Arc::clone(link));
    let theme = app.theme().to_cpui_theme();
    let mut stage = Stage::new(app, theme, 900., 700.);
    let consent = || Consent::Audio { provider: "vllm_omni", destination: &address };
    assert!(link.start_talk_ai(consent()));
    stage.frames(1);
    assert!(link.stop_talk_ai());
    assert!(link.start_talk_ai(consent()));
    stage.app.sync_talk_band(false);
    assert_eq!(link.talk_ai().phase, Phase::Idle);
    assert!(link.start_talk_ai(consent()));
    stage.app.sync_talk_band(true); // the cancelled generation's frame
    assert!(!run.received().iter().any(|name| name == "/set/enable/talk_ai"));
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    stage.frames(1);
    assert!(stage.says("vllm_omni"));
    stage.app.sync_talk_band(true);
    let mut client = None;
    eventually("connection after the band", || {
        client = listener.accept().ok();
        client.is_some()
    });
    let stream = client.unwrap().0;
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(support::TIMEOUT)).unwrap();
    let mut socket = tungstenite::accept(stream).unwrap();
    socket.send(Message::text(r#"{"type":"session.created","session":{}}"#)).unwrap();
    let read = |message: Message| serde_json::from_str::<serde_json::Value>(message.to_text().unwrap()).unwrap();
    assert_eq!(read(socket.read().unwrap())["type"], "session.update");
    socket.send(Message::text(r#"{"type":"session.updated","session":{}}"#)).unwrap();
    eventually("ready", || link.talk_ai().phase == Phase::Ready);
    assert!(!run.received().iter().any(|name| name == "/set/enable/talk_ai_audio"));
    assert!(capture.opened().is_empty());
    stage.frames(1);
    assert!(stage.says("vLLM-Omni"));
    stage.app.sync_talk_band(true);
    assert_eq!(read(socket.read().unwrap())["type"], "input_audio_buffer.append");
    eventually("sending", || link.talk_ai().sending_audio);
    let error = astarot_i18n::keys::talk_ai::avatar::problem::AVATAR_MODEL_NOT_VRM.to_string();
    stage.frames_until("the broken model reports an error without stopping audio", |stage| {
        stage.app.sync_talk_band(true);
        stage.says(&error)
    });
    assert_eq!(link.talk_ai().phase, Phase::Ready);
    assert!(link.talk_ai().sending_audio);
    if share {
        let mut page = talk_page::mount(&run, 900.);
        let start = "Start screen sharing";
        page.frames_until("screen controls", |s| s.find(Role::Button, start).is_some());
        page.tab_to(Role::ComboBox, "Screen to show");
        page.key(cpui::Key::Down);
        page.click(Role::Button, start);
        assert!(page.says("Headset view"));
        assert_eq!(page.focused(), Some((Role::Button, "Cancel".into())));
        page.key(cpui::Key::Enter);
        assert!(page.find(Role::Button, "Agree and share").is_none());
        assert!(link.talk_ai().sending_audio);
        assert!(link.talk_ai().screen_source.is_none());
        page.click(Role::Button, start);
        stage.frames(1);
        page.click(Role::Button, "Agree and share");
        stage.app.sync_talk_band(true); // The earlier band showed audio alone.
        stage.frames(1);
        assert!(stage.says("Preparing to share Headset view"));
        assert!(!run.received().iter().any(|name| name == "/set/enable/talk_ai_screen"));
        stage.app.sync_talk_band(true);
        stage.app.sync_talk_band(true);
        eventually("screen sharing", || {
            link.refresh_talk_ai();
            link.talk_ai().sending_screen
        });
        page.frames(3);
        page.click(Role::Button, "Stop sharing (ends the conversation)");
        eventually("stop sharing", || link.talk_ai().phase == Phase::Idle);
        for endpoint in ["/set/enable/talk_ai_screen", "/set/disable/talk_ai_screen"] {
            assert_eq!(run.received().iter().filter(|name| *name == endpoint).count(), 1);
        }
    } else {
        stage.app.sync_talk_band(true);
        stage.app.sync_talk_band(false);
        eventually("stop on indicator loss", || link.talk_ai().phase == Phase::Idle);
    }
    assert_eq!(capture.opened().len(), 1);
    assert_eq!(run.received().iter().filter(|name| *name == "/set/enable/talk_ai_audio").count(), 1);
}
