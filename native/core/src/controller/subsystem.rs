//! How the parts of the core stop at the end of the run (#1344).
//!
//! Each part that runs something past a request (a thread, a server, a device, a file being
//! written) implements [`Subsystem`]: its name, the phases it stops in and its stop.
//! [`Core::subsystems`] names every field of [`Core`]: a field is a part, or says why nothing of
//! it outlives the run. A field added to `Core` does not compile until it is named there.
//! [`Core::shutdown`] stops the parts phase by phase, in [`ShutdownPhase`]'s order, and the parts of
//! one phase in the order `subsystems` lists them.

use super::{Core, adapters, audio_devices, avatar, downloads, gpu_check, lock_order, messages, ocr, overlay, readiness, speech, steamvr, talk_ai, transcription, translation, voice};
use crate::config::Config;
use std::sync::{Arc, OnceLock};

/// When a part stops against the others. The order of the variants is the order of the stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ShutdownPhase {
    /// What holds the microphone, the speakers, the speech.cpp servers or the GPU: the GPU check,
    /// Talk AI, speech recognition and the voice features. They stop first, so that nothing uses
    /// what the next phase closes.
    Users,
    /// What they ran on: the speech.cpp servers, the local translation's model, the model
    /// downloads and the audio devices.
    Providers,
    /// What reads or sends the results: chat reading, OSC, the OBS page and the WebSocket server,
    /// the conversation log, the VR overlays and SteamVR's watch. Some of them write their
    /// switches into the settings as they stop.
    Outputs,
    /// The settings are saved, once nothing changes them any more.
    Settings,
    /// The usage events, after the settings are saved (`model.telemetryShutdown`).
    Telemetry,
}

impl ShutdownPhase {
    pub(crate) const ALL: [ShutdownPhase; 5] =
        [ShutdownPhase::Users, ShutdownPhase::Providers, ShutdownPhase::Outputs, ShutdownPhase::Settings, ShutdownPhase::Telemetry];
}

/// A part of the core that runs something past a request, and its stop at the end of the run.
pub(crate) trait Subsystem: Sync {
    /// The part's name, in the tests of the order.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by the tests of the order"))]
    fn name(&self) -> &'static str;
    /// The phases the part stops in: one, but for the downloads, whose usage events stop last.
    fn shutdown_phases(&self) -> &'static [ShutdownPhase];
    /// Stops what the part runs in `phase`, one of its phases. Called once per phase, by
    /// [`Core::shutdown`] only; a part made on first use that was not made stops nothing.
    fn shutdown(&self, core: &Core, phase: ShutdownPhase);
}

use ShutdownPhase::{Outputs, Providers, Settings, Telemetry, Users};

impl Subsystem for gpu_check::GpuCheck {
    fn name(&self) -> &'static str {
        "gpu_check"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Users]
    }
    fn shutdown(&self, _core: &Core, _phase: ShutdownPhase) {
        self.close();
    }
}

impl Subsystem for Arc<readiness::Watch> {
    fn name(&self) -> &'static str {
        "feature_readiness"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        // First: the parts write their switches into the settings as they stop, which is no
        // change for the switches to show.
        &[Users]
    }
    fn shutdown(&self, _core: &Core, _phase: ShutdownPhase) {
        self.stop();
    }
}

impl Subsystem for lock_order::OrderedMutex<talk_ai::Session> {
    fn name(&self) -> &'static str {
        "talk_ai"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        // Before the recognition: a conversation that sends audio holds the microphone.
        &[Users]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stop();
        core.stop_talk_proxy();
    }
}

impl Subsystem for Arc<transcription::Transcription> {
    fn name(&self) -> &'static str {
        "transcription"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Users]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_transcription();
    }
}

impl Subsystem for OnceLock<Arc<voice::Voice>> {
    fn name(&self) -> &'static str {
        "voice"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        // Before the speech servers close: speech that plays uses them.
        &[Users]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.close_voice();
    }
}

impl Subsystem for speech::SpeechServers {
    fn name(&self) -> &'static str {
        "speech_servers"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Providers]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.close_speech_servers();
    }
}

impl Subsystem for translation::Translators {
    fn name(&self) -> &'static str {
        "local_translation"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        // The local model's server; the providers are asked request by request.
        &[Providers]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.close_local_translation();
    }
}

impl Subsystem for OnceLock<downloads::Ops> {
    fn name(&self) -> &'static str {
        "downloads"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        // The downloads and the hardware probe with the providers; the usage events last.
        &[Providers, Telemetry]
    }
    fn shutdown(&self, core: &Core, phase: ShutdownPhase) {
        match phase {
            Telemetry => core.stop_telemetry(),
            _ => core.close_model_downloads(),
        }
    }
}

impl Subsystem for Arc<audio_devices::AudioDevices> {
    fn name(&self) -> &'static str {
        "audio_devices"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        // After the recognition and the voice features, which capture and play through them.
        &[Providers]
    }
    fn shutdown(&self, _core: &Core, _phase: ShutdownPhase) {
        audio_devices::AudioDevices::shutdown(self);
    }
}

impl Subsystem for Arc<ocr::Ocr> {
    fn name(&self) -> &'static str {
        "ocr"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Outputs]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_ocr();
    }
}

impl Subsystem for OnceLock<Arc<adapters::Adapters>> {
    fn name(&self) -> &'static str {
        "adapters"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Outputs]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_adapters();
    }
}

impl Subsystem for messages::Messages {
    fn name(&self) -> &'static str {
        "conversation_log"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Outputs]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_conversation_log();
    }
}

impl Subsystem for OnceLock<overlay::VrOverlay> {
    fn name(&self) -> &'static str {
        "vr_overlay"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Outputs]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_overlay();
    }
}

impl Subsystem for steamvr::SteamVr {
    fn name(&self) -> &'static str {
        "steamvr"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Outputs]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_steamvr_watch();
    }
}

impl Subsystem for avatar::AvatarLink {
    fn name(&self) -> &'static str {
        "avatar_link"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Outputs]
    }
    fn shutdown(&self, core: &Core, _phase: ShutdownPhase) {
        core.stop_avatar_link();
    }
}

impl Subsystem for Arc<Config> {
    fn name(&self) -> &'static str {
        "settings"
    }
    fn shutdown_phases(&self) -> &'static [ShutdownPhase] {
        &[Settings]
    }
    fn shutdown(&self, _core: &Core, _phase: ShutdownPhase) {
        self.save_now();
    }
}

impl Core {
    /// Every part of the core that stops at the end of the run, in the order they stop within
    /// a phase. Every field of `Core` is named below: the parts, and the others with why nothing
    /// of them outlives the run.
    pub(crate) fn subsystems(&self) -> [&dyn Subsystem; 16] {
        let Core {
            // A selection and a revocation counter, with no workers of their own.
            delivery: _,
            config,
            // Each line is written as it comes.
            log: _,
            // The host's: each line goes out as it is answered.
            output: _,
            // What the parts are made with.
            services: _,
            // `Core::close` stops it, after the shutdown.
            watchdog: _,
            // The shutdown's own flag and guards.
            shutdown_requested: _,
            opening: _,
            shut_down: _,
            // Locks and a value.
            transcription_engine_lock: _,
            language_lock: _,
            credential_lock: _,
            vr_window_lock: _,
            telemetry_lock: _,
            translation_available: _,
            speech,
            ops,
            adapters,
            translation,
            messages,
            // The names in memory; they are not saved.
            speaker_names: _,
            audio,
            vr,
            steamvr,
            avatar,
            ocr,
            transcription,
            voice,
            // Each reading is one run of its own thread, which ends by itself.
            gpu_memory: _,
            resource_usage: _,
            gpu_check,
            // A counter: the checks read `shutdown_requested` before they report.
            update_checks: _,
            talk_ai,
            // Talk AI's stop ends its proxy session too, and the session's thread ends once the
            // shutdown is asked for.
            talk_proxy: _,
            // Who holds the microphone: stopping Talk AI lets it go.
            microphone: _,
            readiness,
            // The memories' sizes: one reading on a thread of its own, which ends by itself
            // within the device list's timeout.
            capacity: _,
            // Counters of the starts under way, each brought back by the start's own guard.
            budget_starts: _,
            // Dictionaries in memory, made from the settings; nothing runs.
            terms: _,
        } = self;
        [readiness, gpu_check, talk_ai, transcription, voice, speech, translation, ops, audio, ocr, avatar, adapters, messages, vr, steamvr, config]
    }

    /// The parts in the order of the stop: `(phase, name)` for each phase a part stops in.
    #[cfg(test)]
    fn shutdown_order(&self) -> Vec<(ShutdownPhase, &'static str)> {
        let parts = self.subsystems();
        ShutdownPhase::ALL
            .into_iter()
            .flat_map(|phase| parts.iter().filter(move |part| part.shutdown_phases().contains(&phase)).map(move |part| (phase, part.name())))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::ShutdownPhase::{self, Outputs, Providers, Settings, Telemetry, Users};
    use crate::config::{Config, Environment, Platform};
    use crate::controller::{Core, Services};
    use crate::dispatch::Output;
    use crate::log::Log;
    use serde_json::Value;
    use std::sync::Arc;

    struct Silent;

    impl Output for Silent {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    /// A core that is made and never started: the parts' order does not depend on what runs.
    fn core(dir: &std::path::Path) -> Arc<Core> {
        let env = Environment {
            version: "0.0.0".into(),
            state_dir: dir.to_path_buf(),
            app_dir: dir.join("app"),
            data_dir: dir.join("data"),
            platform: Platform::current(),
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: Some("test-token".into()),
        };
        let config = Config::open_with(env, crate::config::secrets::MemoryStore::new());
        Core::new(config, Arc::new(Log::disabled()), Arc::new(Silent), Services::default())
    }

    /// The order of the stop as it was written by hand before #1344, which the phases keep. What
    /// the order protects is asserted below with its reason.
    #[test]
    fn the_parts_stop_phase_by_phase_in_the_order_they_always_did() {
        let dir = tempfile::tempdir().unwrap();
        let order = core(dir.path()).shutdown_order();
        let expected: &[(ShutdownPhase, &str)] = &[
            // Added with #1333: it only sends lines.
            (Users, "feature_readiness"),
            (Users, "gpu_check"),
            (Users, "talk_ai"),
            (Users, "transcription"),
            (Users, "voice"),
            (Providers, "speech_servers"),
            (Providers, "local_translation"),
            (Providers, "downloads"),
            (Providers, "audio_devices"),
            (Outputs, "ocr"),
            (Outputs, "avatar_link"),
            (Outputs, "adapters"),
            (Outputs, "conversation_log"),
            (Outputs, "vr_overlay"),
            (Outputs, "steamvr"),
            (Settings, "settings"),
            (Telemetry, "downloads"),
        ];
        assert_eq!(order, expected);

        let at = |phase: ShutdownPhase, name: &str| order.iter().position(|step| *step == (phase, name)).unwrap();
        for user in ["talk_ai", "transcription", "voice"] {
            for provider in ["speech_servers", "audio_devices"] {
                assert!(at(Users, user) < at(Providers, provider), "{user} uses {provider}: it stops first");
            }
        }
        assert!(at(Users, "talk_ai") < at(Users, "transcription"), "Talk AI lets the microphone go before the recognition stops");
        assert!(at(Outputs, "avatar_link") < at(Outputs, "adapters"), "the avatar link resets what it sent while OSC still sends");
        assert_eq!(at(Users, "feature_readiness"), 0, "the switches' needs are not sent again while the parts stop");
        for writer in ["ocr", "adapters", "conversation_log", "vr_overlay", "steamvr"] {
            assert!(at(Outputs, writer) < at(Settings, "settings"), "{writer} may write a setting as it stops: saved after");
        }
        assert_eq!(order.last(), Some(&(Telemetry, "downloads")), "the usage events stop after the settings are saved");
    }

    #[test]
    fn every_part_has_a_name_of_its_own_and_a_phase() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path());
        let parts = core.subsystems();
        let mut names: Vec<&str> = parts.iter().map(|part| part.name()).collect();
        assert!(parts.iter().all(|part| !part.shutdown_phases().is_empty()));
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), parts.len());
    }
}
