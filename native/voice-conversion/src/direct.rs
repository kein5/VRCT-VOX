//! One direct producer at a time, independently of ASR, TTS and global mute
//! ([`direct_voice.py`]).
//!
//! Start, stop and health never block: slow work belongs to a backend's own thread, and
//! `close` reaps it. Endpoint connectivity is never taken as proof of conversion.
//!
//! [`direct_voice.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/voice_conversion/direct_voice.py

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::Value;
use astarot_audio_routing::graph::{Endpoint, SourceId};
use astarot_audio_routing::monitor::MonitorSpec;
use astarot_audio_routing::sync::monotonic_ns;
use astarot_audio_routing::windows_route::WindowsBridge;

use crate::code::Code;
use crate::error::{self, Error};
use crate::process::{Health, SpeakFailure, VcProcess};

/// A started direct producer: the microphone passed through, or converted.
pub trait DirectBackend: Send + Sync {
    fn start(&self, source: Endpoint) -> error::Result<()>;
    fn stop(&self);
    fn close(&self, timeout: Duration) -> bool;
    /// True once the backend has ended without confirming its cleanup. `close` then never
    /// confirms its end, so no start after it can begin until ASTAROT restarts.
    fn cleanup_failed(&self) -> bool {
        false
    }
    fn health(&self) -> Health;
    fn set_monitor_muted(&self, muted: bool);
    fn set_direct_suppressed(&self, _suppressed: bool) {}
    fn speaking_available(&self) -> bool {
        false
    }
    fn speak(
        &self,
        _chunks: &mut dyn Iterator<Item = Result<Vec<u8>, String>>,
        _check: &dyn Fn() -> Result<(), String>,
        _first: &mut dyn FnMut(i64, u32) -> Result<(), String>,
    ) -> Result<(), SpeakFailure> {
        Err(SpeakFailure::Unavailable)
    }
}

impl DirectBackend for VcProcess {
    fn start(&self, source: Endpoint) -> error::Result<()> {
        VcProcess::start(self, source)
    }
    fn stop(&self) {
        VcProcess::stop(self)
    }
    fn close(&self, timeout: Duration) -> bool {
        VcProcess::close(self, timeout)
    }
    fn cleanup_failed(&self) -> bool {
        VcProcess::cleanup_failed(self)
    }
    fn health(&self) -> Health {
        VcProcess::health(self)
    }
    fn set_monitor_muted(&self, muted: bool) {
        VcProcess::set_monitor_muted(self, muted)
    }
    fn set_direct_suppressed(&self, suppressed: bool) {
        VcProcess::set_direct_suppressed(self, suppressed)
    }
    fn speaking_available(&self) -> bool {
        VcProcess::speaking_available(self)
    }
    fn speak(
        &self,
        chunks: &mut dyn Iterator<Item = Result<Vec<u8>, String>>,
        check: &dyn Fn() -> Result<(), String>,
        first: &mut dyn FnMut(i64, u32) -> Result<(), String>,
    ) -> Result<(), SpeakFailure> {
        VcProcess::speak(self, chunks, check, first)
    }
}

impl DirectBackend for WindowsBridge {
    fn start(&self, source: Endpoint) -> error::Result<()> {
        Ok(WindowsBridge::start(self, source)?)
    }
    fn stop(&self) {
        WindowsBridge::stop(self)
    }
    fn close(&self, timeout: Duration) -> bool {
        WindowsBridge::close(self, timeout)
    }
    fn health(&self) -> Health {
        let health = WindowsBridge::health(self);
        Health { requested: health.requested, active: health.active, pending: health.pending, stopping: health.stopping, error: health.error, ..Health::default() }
    }
    fn set_monitor_muted(&self, muted: bool) {
        WindowsBridge::set_monitor_muted(self, muted)
    }
}

/// Makes the passthrough backend: `Some(device)` writes to a device (Windows), `None` uses
/// the managed route (Linux).
pub type PassthroughFactory = Arc<dyn Fn(Option<&str>) -> error::Result<Box<dyn DirectBackend>> + Send + Sync>;

/// Makes the converted backend from its start options, its monitor and its output device.
/// An error is a refused start (`vc_start_failed`), its own code left in the diagnostic log.
pub type ConvertedFactory = Arc<dyn Fn(&Value, Option<MonitorSpec>, Option<&str>) -> error::Result<Box<dyn DirectBackend>> + Send + Sync>;

/// What `health()` returns (`DirectVoice.health`).
#[derive(Debug, Clone, PartialEq)]
pub struct DirectHealth {
    pub requested: bool,
    pub active: bool,
    pub pending: bool,
    pub stopping: bool,
    pub mode: String,
    pub source: Option<SourceId>,
    pub generation: u64,
    pub observation_id: String,
    pub error: Option<String>,
    pub conversion_state: Option<String>,
    pub conversion_verified: bool,
    pub monitor_error: Option<String>,
    pub round_trip_ms: Option<i64>,
    pub conversion_device: Option<String>,
    pub conversion_latency_ms: Option<i64>,
    /// The block the microphone is cut into before it is converted (#531).
    pub conversion_block_ms: Option<i64>,
}

impl DirectHealth {
    /// The fields in Python's order.
    pub fn to_json(&self) -> serde_json::Map<String, Value> {
        let fields: [(&str, Value); 16] = [
            ("requested", self.requested.into()),
            ("active", self.active.into()),
            ("pending", self.pending.into()),
            ("stopping", self.stopping.into()),
            ("mode", self.mode.clone().into()),
            ("source", self.source.as_ref().map(SourceId::to_json).into()),
            ("generation", self.generation.into()),
            ("observation_id", self.observation_id.clone().into()),
            ("error", self.error.clone().into()),
            ("conversion_state", self.conversion_state.clone().into()),
            ("conversion_verified", self.conversion_verified.into()),
            ("monitor_error", self.monitor_error.clone().into()),
            ("round_trip_ms", self.round_trip_ms.into()),
            ("conversion_device", self.conversion_device.clone().into()),
            ("conversion_latency_ms", self.conversion_latency_ms.into()),
            ("conversion_block_ms", self.conversion_block_ms.into()),
        ];
        fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
    }
}

struct State {
    backend: Option<Arc<dyn DirectBackend>>,
    source: Option<Endpoint>,
    mode: String,
    options: Value,
    generation: u64,
    observation: u64,
    requested: bool,
    closed: bool,
    error: Option<String>,
    monitor_muted: bool,
    monitor_enabled: bool,
    suppressed: bool,
    direct_suppressed: bool,
}

pub struct DirectVoice {
    passthrough: PassthroughFactory,
    converted: Option<ConvertedFactory>,
    state: Mutex<State>,
}

impl DirectVoice {
    pub fn new(passthrough: PassthroughFactory, converted: Option<ConvertedFactory>) -> Self {
        Self {
            passthrough,
            converted,
            state: Mutex::new(State {
                backend: None,
                source: None,
                mode: "off".into(),
                options: Value::Object(Default::default()),
                generation: 0,
                observation: 0,
                requested: false,
                closed: false,
                error: None,
                monitor_muted: true,
                monitor_enabled: false,
                suppressed: false,
                direct_suppressed: false,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send_mute(state: &State) {
        if state.requested
            && state.monitor_enabled
            && let Some(backend) = &state.backend
        {
            backend.set_monitor_muted(state.monitor_muted || state.suppressed);
        }
    }

    /// Speech through the conversion (ADR-007): silence the microphone's blocks only.
    pub fn set_direct_suppressed(&self, suppressed: bool) {
        let mut state = self.state();
        state.direct_suppressed = suppressed;
        if state.requested
            && let Some(backend) = &state.backend
        {
            backend.set_direct_suppressed(suppressed);
        }
    }

    /// Latch the route's mute intent, also before a start; never toggles a producer.
    pub fn set_monitor_muted(&self, muted: bool) {
        let mut state = self.state();
        state.monitor_muted = muted;
        Self::send_mute(&state);
    }

    /// Device route: translated speech replaces the voice (an OS gate does this on Linux).
    pub fn set_suppressed(&self, suppressed: bool) {
        let mut state = self.state();
        state.suppressed = suppressed;
        Self::send_mute(&state);
    }

    fn converting(state: &State) -> Option<Arc<dyn DirectBackend>> {
        let backend = state.backend.as_ref().filter(|_| state.requested && state.mode == "converted")?;
        backend.speaking_available().then(|| backend.clone())
    }

    /// Whether a conversion is asked for: started and not stopped, whether or not it runs yet.
    /// Read without counting as an observation of the health (the resource budget, #1971).
    pub fn converting_requested(&self) -> bool {
        let state = self.state();
        state.requested && state.mode == "converted"
    }

    /// The options of the conversion asked for, as its start took them (the request's, which may
    /// differ from the saved settings); None while none is. Read as [`Self::converting_requested`].
    pub fn converting_options(&self) -> Option<Value> {
        let state = self.state();
        (state.requested && state.mode == "converted").then(|| state.options.clone())
    }

    /// True while a conversion runs that speech can be sent through.
    pub fn speaking_available(&self) -> bool {
        Self::converting(&self.state()).is_some()
    }

    /// Convert speech (48 kHz mono s16le) in place of the microphone while it lasts.
    pub fn speak(
        &self,
        chunks: &mut dyn Iterator<Item = Result<Vec<u8>, String>>,
        check: &dyn Fn() -> Result<(), String>,
        first: &mut dyn FnMut(i64, u32) -> Result<(), String>,
    ) -> Result<(), SpeakFailure> {
        let backend = Self::converting(&self.state()).ok_or(SpeakFailure::Unavailable)?;
        backend.speak(chunks, check, first)
    }

    /// Start a producer. `monitor` applies to converted output only; `output` names the device
    /// to write to when no managed route exists (then mute is this owner's job). A backend that
    /// cannot be made or started is `vc_start_failed`, its own code left in the diagnostic log.
    pub fn start(&self, source: Endpoint, expected_generation: u64, mode: &str, options: Value, monitor: Option<MonitorSpec>, output: Option<&str>) -> error::Result<()> {
        let mut state = self.state();
        if state.closed {
            return Err(Code::SourceBridgeClosed.into());
        }
        if expected_generation != state.generation {
            return Err(astarot_audio_routing::Code::SourceBridgeStaleStart.into());
        }
        if state.requested {
            if state.source.as_ref() == Some(&source) && state.mode == mode && state.options == options {
                return Ok(());
            }
            return Err(Code::VcStopRequired.into());
        }
        if mode == "converted" && self.converted.is_none() {
            return Err(Code::VcEngineUnavailable.into());
        }
        if let Some(backend) = state.backend.take()
            && !backend.close(Duration::ZERO)
        {
            // A backend still stopping ends in a moment (`source_bridge_stopping`). One whose
            // cleanup failed stays until ASTAROT restarts, so the start says that instead
            // (`vc_cleanup_failed`, decided on 2026-12-11).
            let refused: Error = if backend.cleanup_failed() { Code::VcCleanupFailed.into() } else { astarot_audio_routing::Code::SourceBridgeStopping.into() };
            state.backend = Some(backend);
            return Err(refused);
        }
        state.generation += 1;
        state.source = Some(source.clone());
        state.mode = mode.to_owned();
        state.options = options.clone();
        state.monitor_enabled = output.is_some() || (mode == "converted" && monitor.is_some());
        state.error = None;
        let made = if mode == "passthrough" { (self.passthrough)(output) } else { (self.converted.as_ref().expect("checked above"))(&options, monitor, output) };
        let backend: Arc<dyn DirectBackend> = match made {
            Ok(backend) => Arc::from(backend),
            Err(error) => {
                state.requested = false;
                return Err(Self::start_failed(&mut state, &error));
            }
        };
        state.backend = Some(backend.clone());
        state.requested = true;
        Self::send_mute(&state);
        backend.set_direct_suppressed(state.direct_suppressed);
        if let Err(error) = backend.start(source) {
            state.requested = false;
            backend.stop();
            return Err(Self::start_failed(&mut state, &error));
        }
        Ok(())
    }

    /// `vc_start_failed`, shown in place of why the backend did not start; that goes to the log.
    fn start_failed(state: &mut State, error: &Error) -> Error {
        error::shown_as("voice_conversion.direct", Code::VcStartFailed, error);
        state.error = Some(Code::VcStartFailed.as_str().into());
        Code::VcStartFailed.into()
    }

    fn stop_locked(state: &mut State) {
        state.requested = false;
        state.generation += 1;
        if let Some(backend) = &state.backend {
            backend.stop();
        }
    }

    pub fn stop(&self) {
        Self::stop_locked(&mut self.state());
    }

    /// Refuse further starts, stop and wait up to `timeout`.
    pub fn close(&self, timeout: Duration) -> bool {
        let backend = {
            let mut state = self.state();
            state.closed = true;
            Self::stop_locked(&mut state);
            state.backend.clone()
        };
        backend.is_none_or(|backend| backend.close(timeout))
    }

    pub fn health(&self) -> DirectHealth {
        let mut state = self.state();
        let mut backend_health = state.backend.as_ref().map(|b| b.health()).unwrap_or_default();
        if state.requested && (!backend_health.requested || backend_health.error.is_some()) {
            state.error = backend_health.error.clone();
            Self::stop_locked(&mut state);
            backend_health = state.backend.as_ref().map(|b| b.health()).unwrap_or_default();
        }
        state.observation = (monotonic_ns()).max(state.observation + 1);
        let converted = state.requested && state.mode == "converted";
        DirectHealth {
            requested: state.requested,
            active: state.requested && backend_health.active,
            pending: backend_health.pending || backend_health.stopping,
            stopping: backend_health.stopping,
            mode: if state.requested { state.mode.clone() } else { "off".into() },
            source: state.source.as_ref().map(SourceId::from),
            generation: state.generation,
            observation_id: state.observation.to_string(),
            error: state.error.clone().or(backend_health.error),
            conversion_state: converted.then(|| backend_health.state.clone()).filter(|s| !s.is_empty()),
            conversion_verified: converted && backend_health.conversion_verified,
            monitor_error: if converted { backend_health.monitor_error } else { None },
            round_trip_ms: if converted { backend_health.round_trip_ms } else { None },
            conversion_device: if converted { backend_health.device } else { None },
            conversion_latency_ms: if converted { backend_health.latency_ms } else { None },
            conversion_block_ms: if converted { backend_health.block_ms } else { None },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::recorded;

    fn microphone() -> Endpoint {
        Endpoint { cookie: 1, serial: 2, name: "mic".into(), media_class: "Audio/Source".into() }
    }

    /// A backend that starts, or one whose start fails with the source bridge's code.
    struct Backend {
        starts: bool,
    }

    impl DirectBackend for Backend {
        fn start(&self, _: Endpoint) -> error::Result<()> {
            if self.starts { Ok(()) } else { Err(astarot_audio_routing::Code::SourceBridgeLaunchFailed.into()) }
        }
        fn stop(&self) {}
        fn close(&self, _: Duration) -> bool {
            true
        }
        fn health(&self) -> Health {
            Health::default()
        }
        fn set_monitor_muted(&self, _: bool) {}
    }

    fn passthrough(made: fn() -> error::Result<Box<dyn DirectBackend>>) -> DirectVoice {
        DirectVoice::new(Arc::new(move |_: Option<&str>| made()), None)
    }

    #[test]
    fn a_backend_that_cannot_be_made_or_started_is_vc_start_failed_and_its_code_is_logged() {
        recorded::start();
        let unmade = passthrough(|| Err(Code::VcEngineUnavailable.into()));
        assert_eq!(unmade.start(microphone(), 0, "passthrough", Value::Null, None, None).unwrap_err(), Code::VcStartFailed);
        assert_eq!(unmade.health().error.as_deref(), Some("vc_start_failed"));
        let failing = passthrough(|| Ok(Box::new(Backend { starts: false })));
        assert_eq!(failing.start(microphone(), 0, "passthrough", Value::Null, None, None).unwrap_err(), Code::VcStartFailed);
        assert_eq!(failing.health().error.as_deref(), Some("vc_start_failed"));
        let logged = recorded::from("voice_conversion.direct");
        for line in ["vc_start_failed: voice_conversion.direct: vc_engine_unavailable", "vc_start_failed: voice_conversion.direct: source_bridge_launch_failed"] {
            assert!(logged.iter().any(|logged| logged == line), "{line} in {logged:?}");
        }
    }

    #[test]
    fn a_start_is_refused_by_the_state_of_direct_voice() {
        let voice = passthrough(|| Ok(Box::new(Backend { starts: true })));
        assert_eq!(voice.start(microphone(), 0, "converted", Value::Null, None, None).unwrap_err(), Code::VcEngineUnavailable, "no conversion");
        assert_eq!(voice.start(microphone(), 7, "passthrough", Value::Null, None, None).unwrap_err().code(), "source_bridge_stale_start");
        voice.start(microphone(), 0, "passthrough", Value::Null, None, None).unwrap();
        assert!(voice.start(microphone(), 1, "passthrough", Value::Null, None, None).is_ok(), "the same start again");
        assert_eq!(voice.start(microphone(), 1, "passthrough", serde_json::json!({ "other": 1 }), None, None).unwrap_err(), Code::VcStopRequired);
        assert!(voice.close(Duration::ZERO));
        assert_eq!(voice.start(microphone(), 2, "passthrough", Value::Null, None, None).unwrap_err(), Code::SourceBridgeClosed);
    }

    /// What the test's recording backends were told, and how they answer.
    #[derive(Default)]
    struct Told {
        /// Each `set_monitor_muted`.
        muted: Vec<bool>,
        /// Each `set_direct_suppressed`.
        suppressed: Vec<bool>,
        stops: usize,
        spoken: usize,
        /// Whether a backend ends when asked to close.
        stays: bool,
        /// Whether a backend that stays has failed its cleanup, rather than still stopping.
        cleanup_failed: bool,
        /// Whether a converting backend takes speech.
        speaks: bool,
        health: Health,
    }

    /// A backend that records what it is told in the [`Told`] its owner keeps.
    struct Recording(Arc<Mutex<Told>>);

    impl DirectBackend for Recording {
        fn start(&self, _: Endpoint) -> error::Result<()> {
            let mut told = self.0.lock().unwrap();
            told.health = Health { requested: true, active: true, ..Health::default() };
            Ok(())
        }
        fn stop(&self) {
            let mut told = self.0.lock().unwrap();
            told.stops += 1;
            told.health.requested = false;
            told.health.active = false;
        }
        fn close(&self, _: Duration) -> bool {
            !self.0.lock().unwrap().stays
        }
        fn cleanup_failed(&self) -> bool {
            self.0.lock().unwrap().cleanup_failed
        }
        fn health(&self) -> Health {
            self.0.lock().unwrap().health.clone()
        }
        fn set_monitor_muted(&self, muted: bool) {
            self.0.lock().unwrap().muted.push(muted);
        }
        fn set_direct_suppressed(&self, suppressed: bool) {
            self.0.lock().unwrap().suppressed.push(suppressed);
        }
        fn speaking_available(&self) -> bool {
            self.0.lock().unwrap().speaks
        }
        fn speak(
            &self,
            chunks: &mut dyn Iterator<Item = Result<Vec<u8>, String>>,
            check: &dyn Fn() -> Result<(), String>,
            first: &mut dyn FnMut(i64, u32) -> Result<(), String>,
        ) -> Result<(), SpeakFailure> {
            check().map_err(SpeakFailure::Caller)?;
            for chunk in chunks {
                chunk.map_err(SpeakFailure::Caller)?;
            }
            first(0, 48000).map_err(SpeakFailure::Caller)?;
            self.0.lock().unwrap().spoken += 1;
            Ok(())
        }
    }

    /// Direct voice whose passthrough and converted backends record into `told`.
    fn recorded_voice(told: &Arc<Mutex<Told>>) -> DirectVoice {
        let (passthrough, converted) = (told.clone(), told.clone());
        DirectVoice::new(
            Arc::new(move |_: Option<&str>| Ok(Box::new(Recording(passthrough.clone())) as Box<dyn DirectBackend>)),
            Some(Arc::new(move |_: &Value, _: Option<MonitorSpec>, _: Option<&str>| Ok(Box::new(Recording(converted.clone())) as Box<dyn DirectBackend>))),
        )
    }

    fn monitor() -> Option<MonitorSpec> {
        Some(MonitorSpec { device: "headphones".into(), volume: 80 })
    }

    fn told() -> Arc<Mutex<Told>> {
        Arc::new(Mutex::new(Told::default()))
    }

    #[test]
    fn the_mute_reaches_a_running_backend_only_when_this_owner_has_a_monitor_or_output_to_mute() {
        // `_send_mute`: the latched mute or the suppression, to a requested backend with a monitor
        // (converted) or a device output (no OS gate behind it).
        let told = told();
        let voice = recorded_voice(&told);
        voice.set_monitor_muted(false);
        voice.start(microphone(), 0, "converted", Value::Null, monitor(), None).unwrap();
        assert_eq!(told.lock().unwrap().muted, [false], "the mute latched before the start");
        voice.set_suppressed(true);
        voice.set_suppressed(false);
        voice.set_monitor_muted(true);
        assert_eq!(told.lock().unwrap().muted, [false, true, false, true]);
        voice.stop();
        voice.set_monitor_muted(false);
        assert_eq!(told.lock().unwrap().muted.len(), 4, "not while stopped");
        // Neither a monitor nor a device: the managed route's OS gate mutes, nothing is sent.
        for (mode, monitor) in [("converted", None), ("passthrough", monitor())] {
            let told = self::told();
            let voice = recorded_voice(&told);
            voice.start(microphone(), 0, mode, Value::Null, monitor, None).unwrap();
            voice.set_monitor_muted(true);
            voice.set_suppressed(true);
            assert!(told.lock().unwrap().muted.is_empty(), "{mode}");
        }
        // A device output, passed through: muted here.
        let told = self::told();
        let voice = recorded_voice(&told);
        voice.start(microphone(), 0, "passthrough", Value::Null, None, Some("Speakers")).unwrap();
        voice.set_suppressed(true);
        assert_eq!(told.lock().unwrap().muted, [true, true]);
    }

    #[test]
    fn the_direct_suppression_is_latched_and_told_to_a_running_backend() {
        // Speech through the conversion (ADR-007): set before a start, it reaches the backend as it
        // starts; while it runs, each change does; once stopped, none does.
        let told = told();
        let voice = recorded_voice(&told);
        voice.set_direct_suppressed(true);
        assert!(told.lock().unwrap().suppressed.is_empty());
        voice.start(microphone(), 0, "converted", Value::Null, None, None).unwrap();
        voice.set_direct_suppressed(false);
        assert_eq!(told.lock().unwrap().suppressed, [true, false]);
        voice.stop();
        voice.set_direct_suppressed(true);
        assert_eq!(told.lock().unwrap().suppressed, [true, false]);
    }

    #[test]
    fn speech_goes_only_through_a_running_conversion_that_takes_it() {
        let speak = |voice: &DirectVoice| voice.speak(&mut [Ok(vec![0u8; 4])].into_iter(), &|| Ok(()), &mut |_, _| Ok(()));
        let told = told();
        told.lock().unwrap().speaks = true;
        let voice = recorded_voice(&told);
        assert!(!voice.speaking_available());
        assert_eq!(speak(&voice), Err(SpeakFailure::Unavailable), "nothing runs");
        voice.start(microphone(), 0, "passthrough", Value::Null, None, None).unwrap();
        assert!(!voice.speaking_available(), "the microphone passed through converts nothing");
        assert_eq!(speak(&voice), Err(SpeakFailure::Unavailable));
        voice.stop();
        voice.start(microphone(), 2, "converted", Value::Null, None, None).unwrap();
        assert!(voice.speaking_available());
        assert_eq!(speak(&voice), Ok(()));
        // The caller's own failures come back as they were.
        let failed = voice.speak(&mut [Err("tts_stream_failed".to_owned())].into_iter(), &|| Ok(()), &mut |_, _| Ok(()));
        assert_eq!(failed, Err(SpeakFailure::Caller("tts_stream_failed".into())));
        assert_eq!(told.lock().unwrap().spoken, 1);
        // A conversion that cannot take speech now, and one stopped.
        told.lock().unwrap().speaks = false;
        assert_eq!(speak(&voice), Err(SpeakFailure::Unavailable));
        told.lock().unwrap().speaks = true;
        voice.stop();
        assert_eq!(speak(&voice), Err(SpeakFailure::Unavailable));
        // A backend that does not take speech at all, passed through or converting.
        let backend = || Ok(Box::new(Backend { starts: true }) as Box<dyn DirectBackend>);
        let silent = DirectVoice::new(Arc::new(move |_: Option<&str>| backend()), Some(Arc::new(move |_: &Value, _: Option<MonitorSpec>, _: Option<&str>| backend())));
        for (generation, mode) in [(0, "passthrough"), (2, "converted")] {
            silent.start(microphone(), generation, mode, Value::Null, monitor(), None).unwrap();
            assert!(!silent.speaking_available(), "{mode}");
            silent.stop();
        }
    }

    #[test]
    fn a_start_waits_until_the_backend_before_it_has_closed() {
        // `source_bridge_stopping`: the earlier backend stays until it ends; the start changes
        // nothing, so the same generation starts once it has.
        let told = told();
        let voice = recorded_voice(&told);
        voice.start(microphone(), 0, "passthrough", Value::Null, None, None).unwrap();
        voice.stop();
        told.lock().unwrap().stays = true;
        assert_eq!(voice.start(microphone(), 2, "converted", Value::Null, None, None).unwrap_err().code(), "source_bridge_stopping");
        let health = voice.health();
        assert_eq!((health.requested, health.mode.as_str(), health.generation), (false, "off", 2));
        told.lock().unwrap().stays = false;
        voice.start(microphone(), 2, "converted", Value::Null, None, None).unwrap();
        assert_eq!(voice.health().mode, "converted");
    }

    #[test]
    fn a_start_after_a_failed_cleanup_asks_for_a_restart() {
        // `vc_cleanup_failed`: a backend whose cleanup failed never ends, so every start, either
        // mode, says ASTAROT needs restarting rather than to wait (decided on 2026-12-11). The
        // backend stays and the start changes nothing.
        let told = told();
        let voice = recorded_voice(&told);
        voice.start(microphone(), 0, "converted", Value::Null, None, None).unwrap();
        voice.stop();
        {
            let mut told = told.lock().unwrap();
            told.stays = true;
            told.cleanup_failed = true;
        }
        for mode in ["converted", "passthrough", "converted"] {
            assert_eq!(voice.start(microphone(), 2, mode, Value::Null, None, None).unwrap_err().code(), "vc_cleanup_failed", "{mode}");
        }
        let health = voice.health();
        assert_eq!((health.requested, health.mode.as_str(), health.generation), (false, "off", 2));
    }

    #[test]
    fn a_stop_moves_the_generation_on_and_a_start_made_before_it_is_stale() {
        let told = told();
        let voice = recorded_voice(&told);
        voice.stop();
        assert_eq!(voice.health().generation, 1, "also before any start");
        assert_eq!(voice.start(microphone(), 0, "passthrough", Value::Null, None, None).unwrap_err().code(), "source_bridge_stale_start");
        voice.start(microphone(), 1, "passthrough", Value::Null, None, None).unwrap();
        voice.stop();
        // A backend still winding down may say it is active; direct voice, stopped, is not.
        told.lock().unwrap().health.active = true;
        let health = voice.health();
        assert_eq!((health.requested, health.active, health.mode.as_str(), health.generation), (false, false, "off", 3));
        assert_eq!(told.lock().unwrap().stops, 1);
    }

    #[test]
    fn a_backend_that_ends_on_its_own_stops_direct_voice_with_its_error() {
        // `health`: a backend no longer requested, or failed, while direct voice still is.
        let told = told();
        let voice = recorded_voice(&told);
        voice.start(microphone(), 0, "converted", Value::Null, None, None).unwrap();
        told.lock().unwrap().health = Health { requested: true, active: true, error: Some("vc_worker_eof".into()), ..Health::default() };
        let health = voice.health();
        assert_eq!((health.requested, health.active, health.mode.as_str(), health.error.as_deref()), (false, false, "off", Some("vc_worker_eof")));
        assert_eq!((health.generation, told.lock().unwrap().stops), (2, 1));
        // The error stays until the next start.
        assert_eq!(voice.health().error.as_deref(), Some("vc_worker_eof"));
        voice.start(microphone(), 2, "passthrough", Value::Null, None, None).unwrap();
        assert_eq!(voice.health().error, None);
        // Ended without an error: stopped all the same.
        told.lock().unwrap().health.requested = false;
        let health = voice.health();
        assert_eq!((health.requested, health.error), (false, None));
    }

    #[test]
    fn the_health_shows_the_conversion_only_while_one_runs() {
        let told = told();
        let voice = recorded_voice(&told);
        let converting = Health {
            requested: true,
            active: true,
            state: "converted".into(),
            conversion_verified: true,
            monitor_error: Some("monitor_output_missing".into()),
            round_trip_ms: Some(31),
            device: Some("gpu".into()),
            latency_ms: Some(52),
            block_ms: Some(40),
            ..Health::default()
        };
        voice.start(microphone(), 0, "converted", Value::Null, None, None).unwrap();
        told.lock().unwrap().health = converting.clone();
        let health = voice.health();
        assert_eq!(health.conversion_state.as_deref(), Some("converted"));
        assert!(health.conversion_verified);
        assert_eq!((health.monitor_error.as_deref(), health.round_trip_ms, health.conversion_device.as_deref()), (Some("monitor_output_missing"), Some(31), Some("gpu")));
        assert_eq!((health.conversion_latency_ms, health.conversion_block_ms), (Some(52), Some(40)));
        assert_eq!(health.source, Some(SourceId::from(&microphone())));
        // A state the conversion has not named yet is none.
        told.lock().unwrap().health.state = String::new();
        assert_eq!(voice.health().conversion_state, None);
        // Passed through, the same report names no conversion; a stopping backend is pending.
        voice.stop();
        voice.start(microphone(), 2, "passthrough", Value::Null, None, None).unwrap();
        told.lock().unwrap().health = Health { stopping: true, ..converting };
        let health = voice.health();
        assert_eq!((health.conversion_state, health.conversion_verified, health.monitor_error, health.round_trip_ms), (None, false, None, None));
        assert_eq!((health.conversion_device, health.conversion_latency_ms, health.conversion_block_ms), (None, None, None));
        assert!(health.pending && health.stopping);
        // Each report is newer than the one before, also when the clock has not moved on since.
        voice.state().observation = monotonic_ns() + 3_600_000_000_000;
        let (first, second) = (voice.health().observation_id, voice.health().observation_id);
        assert_eq!(second.parse::<u64>().unwrap(), first.parse::<u64>().unwrap() + 1);
    }

    /// The resource budget counts a conversion by the options its start took (#1971), not by the
    /// settings saved since; a passthrough, or a conversion stopped, has none.
    #[test]
    fn the_options_of_the_conversion_asked_for_are_its_starts() {
        let told = told();
        let voice = recorded_voice(&told);
        assert_eq!(voice.converting_options(), None);
        let options = serde_json::json!({ "engine": "rvc", "device": "cuda" });
        voice.start(microphone(), 0, "converted", options.clone(), None, None).unwrap();
        assert_eq!(voice.converting_options(), Some(options));
        voice.stop();
        assert_eq!(voice.converting_options(), None);
        voice.start(microphone(), 2, "passthrough", Value::Null, None, None).unwrap();
        assert_eq!(voice.converting_options(), None);
    }

    #[test]
    fn the_health_is_sent_with_the_fields_the_screen_reads() {
        // `/get/data/direct_voice_state` (tests/contracts/core_payloads.json), before the
        // core adds its own fields.
        let health = DirectHealth {
            requested: true,
            active: true,
            pending: false,
            stopping: false,
            mode: "converted".into(),
            source: Some(SourceId::from(&microphone())),
            generation: 3,
            observation_id: "17".into(),
            error: None,
            conversion_state: Some("converted".into()),
            conversion_verified: true,
            monitor_error: None,
            round_trip_ms: Some(31),
            conversion_device: Some("gpu".into()),
            conversion_latency_ms: Some(52),
            conversion_block_ms: Some(40),
        };
        let json = Value::Object(health.to_json());
        assert_eq!(
            json,
            serde_json::json!({
                "requested": true, "active": true, "pending": false, "stopping": false, "mode": "converted",
                "source": { "cookie": "1", "serial": "2", "name": "mic", "media_class": "Audio/Source" },
                "generation": 3, "observation_id": "17", "error": null, "conversion_state": "converted", "conversion_verified": true,
                "monitor_error": null, "round_trip_ms": 31, "conversion_device": "gpu", "conversion_latency_ms": 52, "conversion_block_ms": 40,
            })
        );
        let off = DirectHealth { source: None, conversion_state: None, round_trip_ms: None, conversion_device: None, conversion_latency_ms: None, conversion_block_ms: None, ..health };
        let json = off.to_json();
        assert_eq!(json.len(), 16);
        assert!(["source", "conversion_state", "round_trip_ms", "conversion_device", "conversion_latency_ms", "conversion_block_ms"].iter().all(|key| json[*key].is_null()));
    }
}
