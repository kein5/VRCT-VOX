//! What the tests of the settings' pages share: a core started in-process with stand-ins, in a
//! folder of its own, and the waits. Nothing a test sends leaves the process.

#![allow(dead_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::manager::{DeviceBackend, Topology, Watch as DeviceWatch};
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::snapshot::{DefaultMic, RawLists};
use astarot_audio_routing::tracker::{Flow, MeterFactory, MeterSource};
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_core::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Services;
use astarot_ui::core_link::{CoreLink, Hooks, endpoint};
use serde_json::{Value, json};

/// How long a wait may take on a busy machine before the test says what it saw.
pub const TIMEOUT: Duration = Duration::from_secs(20);
// ------------------------------------------------------------------------- stand-ins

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
impl DeviceWatch for NoWatch {}

/// A PC with no audio device.
#[derive(Clone)]
struct NoAudio;

impl DeviceBackend for NoAudio {
    fn enumerate(&self) -> RawLists {
        RawLists {
            default_mic_device: DefaultMic::none(),
            default_speaker_device: Device::no_device(),
            mic_devices: Vec::new(),
            speaker_devices: Vec::new(),
        }
    }
    fn endpoint_ids(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn DeviceWatch>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for NoAudio {
    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(Vec::new())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

/// A PC with two microphones under one audio system and two speakers. None can be opened: the
/// lists are all there is.
#[derive(Clone)]
pub struct TwoOfEach;

/// The audio system the microphones of [`TwoOfEach`] are listed under.
pub const AUDIO_SYSTEM: &str = "Windows WASAPI";

impl TwoOfEach {
    fn device(index: i64, name: &str) -> Device {
        Device { index, name: name.to_owned(), host_api: Some("0".to_owned()), endpoint_id: Some(format!("endpoint-{name}")), ..Device::default() }
    }
}

impl DeviceBackend for TwoOfEach {
    fn enumerate(&self) -> RawLists {
        let mics = vec![Self::device(0, "Mic A"), Self::device(1, "Mic B")];
        let speakers = vec![Self::device(2, "Speaker A"), Self::device(3, "Speaker B")];
        RawLists {
            default_mic_device: DefaultMic { host: astarot_audio_routing::snapshot::Host { index: 0, name: AUDIO_SYSTEM.to_owned() }, device: mics[0].clone() },
            default_speaker_device: speakers[0].clone(),
            mic_devices: vec![(AUDIO_SYSTEM.to_owned(), mics)],
            speaker_devices: speakers,
        }
    }
    fn endpoint_ids(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn DeviceWatch>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for TwoOfEach {
    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(Vec::new())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

fn services() -> Services {
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(NoAudio),
        ..Services::default()
    };
    services.translation.transport = astarot_translation::http::loopback_only();
    services.transcription.transport = astarot_translation::http::loopback_only();
    services.translation.endpoints = astarot_translation::providers::Endpoints::all_at("http://provider.invalid");
    services.transcription.endpoints = astarot_transcription::providers::Endpoints::all_at("http://provider.invalid");
    services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
    services.ops.telemetry_forced_off = Arc::new(|| true);
    // SteamVR cannot start this app, whatever stands beside the test's executable: the tests
    // that expect no such setting do not depend on where they are built.
    services.vr.steamvr_install = None;
    services
}

/// A core started through a link, with its settings in a folder of its own.
pub struct Run {
    pub link: Arc<CoreLink>,
    dir: Option<tempfile::TempDir>,
}

impl Run {
    pub fn start() -> Self {
        Self::start_with(|_, _| {})
    }

    /// A core whose saved settings and services a test changed before it started: `change` is
    /// given the settings as `config.json` holds them, and the stand-in services.
    pub fn start_with(change: impl FnOnce(&mut Value, &mut Services)) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        // Nothing a test sends leaves the process: no message goes to a VRChat that may run here.
        let mut settings = json!({
            "OSC_QUERY": false,
            "SELECTED_TRANSCRIPTION_ENGINE": null,
            "CHECK_SOFTWARE_UPDATES": false,
            "SEND_MESSAGE_TO_VRC": false,
        });
        let mut services = services();
        change(&mut settings, &mut services);
        std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("write config.json");
        Self::open(dir, services)
    }

    fn open(dir: tempfile::TempDir, services: Services) -> Self {
        let mut options = Options::new(Environment {
            version: "0.8.0-cpui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.watchdog = None;
        options.services = services;
        let link = CoreLink::start(options, Hooks::default());
        Self { link, dir: Some(dir) }
    }

    pub fn restart(mut self) -> Self {
        assert!(self.link.shutdown(TIMEOUT));
        let dir = self.dir.take().unwrap();
        drop(self);
        let reopened = Self::open(dir, services());
        reopened.ready();
        reopened
    }

    pub fn ready(&self) {
        assert!(self.link.backend().wait_ready(Duration::from_secs(60)), "the core did not finish its start-up");
        eventually("the link hears that the core is ready", || self.link.is_ready());
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
    }

    /// The endpoints received by the core, including requests that were refused.
    pub fn received(&self) -> Vec<String> {
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
        assert!(self.link.backend().core().log().flush(TIMEOUT));
        let log = std::fs::read_to_string(self.dir.as_ref().unwrap().path().join("logs/process.log")).unwrap();
        log.lines()
            .filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok())
            .filter(|record| record["data"].get("receive_data").is_some())
            .map(|record| record["log"].as_str().expect("a received endpoint").to_owned())
            .collect()
    }

    /// The answer to a read of `name`, waited for.
    pub fn read(&self, name: &str) -> Value {
        let id = self.link.request(&endpoint::get_data(name), None);
        let mut reply = None;
        eventually("the read is answered", || {
            reply = self.link.take_reply(id);
            reply.is_some()
        });
        reply.expect("answered").outcome.expect("a read is not refused")
    }
}

impl Drop for Run {
    /// A test that failed before its own stop still stops its core: the core's workers wait
    /// until they are told to, and would go on beside the tests that run after it. A core that
    /// was stopped already is left alone, and nothing here fails a test.
    fn drop(&mut self) {
        if self.link.exit_code().is_none() {
            let _ = self.link.shutdown(Duration::from_secs(5));
        }
    }
}

pub fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ------------------------------------------------------------------------- a screen drawn off screen

/// A screen drawn off screen, pressed and typed into as a user would.
pub struct Stage<A: cpui::App> {
    pub ctx: cpui::Context,
    pub target: cpui::Offscreen,
    pub app: A,
    /// What the last press put on the clipboard.
    pub clipboard: Option<String>,
    start: Instant,
    ms: u64,
}

impl<A: cpui::App> Stage<A> {
    pub fn new(app: A, theme: cpui::Theme, width: f32, height: f32) -> Self {
        let mut ctx = cpui::Context::new(theme);
        ctx.set_window_focused(true);
        let target = cpui::Offscreen::new(width, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, clipboard: None, start: Instant::now(), ms: 0 };
        stage.frames(3);
        stage
    }

    /// Draws `count` frames, 16 ms apart.
    pub fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let output = self.ctx.frame(&mut self.target, &mut self.app);
            if output.clipboard.is_some() {
                self.clipboard = output.clipboard;
            }
        }
    }

    /// Draws frames until `condition` holds, as a screen woken by the core's answers does.
    pub fn frames_until(&mut self, what: &str, mut condition: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.frames(1);
            if condition(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn key(&mut self, key: cpui::Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    pub fn type_text(&mut self, text: &str) {
        self.ctx.input.text.push_str(text);
        self.frames(3);
    }

    /// Presses and releases in the middle of a widget, then takes the pointer away.
    pub fn click(&mut self, role: cpui::accesskit::Role, label: &str) {
        let b = self.node(role, label).bounds().expect("bounds");
        self.ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    pub fn find(&self, role: cpui::accesskit::Role, label: &str) -> Option<cpui::accesskit::Node> {
        self.ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    pub fn node(&self, role: cpui::accesskit::Role, label: &str) -> cpui::accesskit::Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.labels(role)))
    }

    /// The names of the widgets of a role, in the order they are declared.
    pub fn labels(&self, role: cpui::accesskit::Role) -> Vec<String> {
        self.ctx.accessibility().nodes.into_iter().filter(|(_, n)| n.role() == role).map(|(_, n)| n.label().unwrap_or_default().to_owned()).collect()
    }

    pub fn says(&self, words: &str) -> bool {
        self.ctx.accessibility().nodes.iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The role and the name of the widget that has the keyboard.
    pub fn focused(&self) -> Option<(cpui::accesskit::Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != cpui::accesskit::Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    /// Presses Tab until the widget has the keyboard.
    pub fn tab_to(&mut self, role: cpui::accesskit::Role, label: &str) {
        for _ in 0..80 {
            if self.focused().is_some_and(|(r, l)| r == role && l == label) {
                return;
            }
            self.key(cpui::Key::Tab);
        }
        panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
    }
}