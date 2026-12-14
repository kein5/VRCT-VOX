//! What speech and direct voice need from this computer, in one place tests replace: the
//! speech output, the monitor, the managed route's OS gate, the microphones direct voice can
//! take, its passthrough and the device route of a conversion, and the RVC worker and the
//! downloads of its runtime.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use astarot_audio_routing::graph::Source;
use astarot_audio_routing::monitor::MonitorFactory;
use astarot_audio_routing::router::Output;
use astarot_audio_routing::voice_route::{Gate, GatePair};
use astarot_audio_routing::managed_vc::ManagedVcDevices;
use astarot_audio_routing::windows_route::RouteDevices;
use astarot_audio_routing::{Code, Error, Result};
use astarot_ops::downloads::transport::Transport;
use astarot_voice_conversion::DirectBackend;
use astarot_voice_conversion::runtime::Target;

pub trait VoicePlatform: Send + Sync {
    /// The microphones direct voice can forward or convert (`enumerate_sources`).
    fn direct_sources(&self) -> Result<Vec<Source>>;
    /// The identity of the OS default microphone (Windows): the RVC input's default.
    fn default_microphone(&self) -> Option<String>;
    /// The output speech plays to: a device, or `astarot.managed.tts` on the managed route.
    fn speech_output(&self, device: &str, rate: u32, channels: u16) -> Result<Box<dyn Output>>;
    /// Resolve the default once so two purposes cannot open the same monitor twice.
    fn default_monitor(&self) -> Result<String> {
        Ok(String::new())
    }
    /// How a monitor (a local copy of the speech) opens its device.
    fn monitor_output(&self) -> MonitorFactory;
    /// The managed route's OS gate (Linux).
    fn gate(&self, app_dir: &Path) -> Arc<dyn Gate>;
    /// The microphone forwarded without conversion: to `output` (Windows) or into the managed
    /// route (Linux).
    fn passthrough(&self, app_dir: &Path, output: Option<&str>) -> astarot_voice_conversion::Result<Box<dyn DirectBackend>>;
    /// The capture and output devices of a conversion on a device route (Windows).
    fn route_devices(&self) -> Option<Arc<dyn RouteDevices>>;
    /// The capture of a conversion on the managed route and the managed VC input it plays into
    /// (Linux, decision 11). A new one for each conversion: it observes the graph while it lives.
    fn managed_vc_devices(&self) -> Option<Arc<dyn ManagedVcDevices>> {
        None
    }
    /// The RVC worker the app ships (`build/astarot-rvc-worker`).
    fn rvc_worker(&self, app_dir: &Path) -> PathBuf;
    /// The VOICEVOX worker the app ships (`build/astarot-voicevox-worker`, ADR-019), or `None` in a
    /// package without it: in-app VOICEVOX is then not offered.
    fn voicevox_worker(&self, _app_dir: &Path) -> Option<PathBuf> {
        None
    }
    /// How in-app VOICEVOX starts its worker: the owned child processes of the app.
    fn voicevox_launcher(&self) -> Arc<dyn astarot_tts::in_app_voicevox::Launcher> {
        Arc::new(astarot_tts::in_app_voicevox::OwnedLauncher)
    }
    /// How the worker's runtime is downloaded.
    fn runtime_transport(&self) -> Arc<dyn Transport>;
    fn nvidia_driver(&self) -> bool;
    /// The platform a runtime can be set up for.
    fn runtime_target(&self) -> Option<Target>;
    /// What the runtime setup offers in place of the pinned runtime (tests).
    fn runtime_entries(&self) -> Option<Vec<astarot_voice_conversion::runtime::Runtime>> {
        None
    }
    /// The libraries this process loaded that a runtime may hold (#880).
    fn loaded_libraries(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// This computer: WASAPI on Windows, PipeWire on Linux with the `pipewire` feature.
pub struct NativeVoice;

/// The managed route's gate where there is none: every inspection fails, so the managed route
/// never claims to be open (a Windows saved setting is moved off it at start).
pub struct NoGate;

impl Gate for NoGate {
    fn inspect_pair(&self) -> Result<GatePair> {
        Err(Error::new(astarot_audio_routing::Code::ManagedEndpointMissingOrInvalid))
    }
    fn set_muted(&self, _: bool, _: (u64, u64)) -> Result<astarot_audio_routing::graph::GateState> {
        Err(Error::new(astarot_audio_routing::Code::ManagedEndpointMissingOrInvalid))
    }
    fn set_direct_muted(&self, _: bool, _: (u64, u64)) -> Result<astarot_audio_routing::graph::GateState> {
        Err(Error::new(astarot_audio_routing::Code::ManagedEndpointMissingOrInvalid))
    }
    fn resume(&self, _: (u64, u64), _: (u64, u64), _: bool) -> Result<GatePair> {
        Err(Error::new(astarot_audio_routing::Code::ManagedEndpointMissingOrInvalid))
    }
}

impl VoicePlatform for NativeVoice {
    fn direct_sources(&self) -> Result<Vec<Source>> {
        #[cfg(windows)]
        {
            use astarot_audio_routing::graph::SourceId;
            Ok(astarot_audio_routing::wasapi::enumerate_endpoints("mic")?.into_iter().map(|row| Source { id: SourceId::from(&row.endpoint), label: row.label }).collect())
        }
        #[cfg(all(target_os = "linux", feature = "pipewire"))]
        {
            let graph = astarot_audio_routing::pipewire::read_graph_data(true, None).map_err(|_| Error::new(astarot_audio_routing::Code::SourceBridgeGraphUnavailable))?;
            Ok(astarot_audio_routing::graph::sources(&graph))
        }
        #[cfg(not(any(windows, all(target_os = "linux", feature = "pipewire"))))]
        {
            Err(Error::new(astarot_audio_routing::Code::SourceBridgeGraphUnavailable))
        }
    }

    fn default_microphone(&self) -> Option<String> {
        #[cfg(windows)]
        {
            astarot_audio_routing::wasapi::default_endpoint("mic").ok().map(|endpoint| endpoint.name)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn speech_output(&self, device: &str, rate: u32, channels: u16) -> Result<Box<dyn Output>> {
        astarot_audio_routing::router::open_output(device, rate, channels)
    }

    fn default_monitor(&self) -> Result<String> {
        #[cfg(windows)]
        { astarot_audio_routing::wasapi::output::default_output() }
        #[cfg(all(target_os = "linux", feature = "pipewire"))]
        { astarot_audio_routing::pipewire::output::default_output() }
        #[cfg(not(any(windows, all(target_os = "linux", feature = "pipewire"))))]
        { Err(Error::new(Code::UnsupportedPlatform)) }
    }

    fn monitor_output(&self) -> MonitorFactory {
        Arc::new(astarot_audio_routing::monitor::open_monitor_output)
    }

    fn gate(&self, app_dir: &Path) -> Arc<dyn Gate> {
        #[cfg(all(target_os = "linux", feature = "pipewire"))]
        {
            let helper = crate::resources::locate(app_dir, "build/astarot-voice-gate");
            Arc::new(astarot_audio_routing::pipewire::gate::PipeWireGate::new(helper, astarot_audio_routing::process::ProcessEnv::default()))
        }
        #[cfg(not(all(target_os = "linux", feature = "pipewire")))]
        {
            let _ = app_dir;
            Arc::new(NoGate)
        }
    }

    fn passthrough(&self, app_dir: &Path, output: Option<&str>) -> astarot_voice_conversion::Result<Box<dyn DirectBackend>> {
        match output {
            Some(output) => {
                let devices = self.route_devices().ok_or(Error::new(Code::SourceBridgeLinuxOnly))?;
                Ok(Box::new(astarot_audio_routing::windows_route::WindowsBridge::new(output, devices, astarot_audio_routing::report::reporter())))
            }
            None => {
                #[cfg(all(target_os = "linux", feature = "pipewire"))]
                {
                    let build = crate::resources::locate(app_dir, "build");
                    let system = astarot_audio_routing::pipewire::bridge::PipeWireBridgeSystem { build, env: astarot_audio_routing::process::ProcessEnv::default() };
                    Ok(Box::new(SourceBridgeBackend(astarot_audio_routing::pipewire::bridge::SourceBridge::new(Arc::new(system)))))
                }
                #[cfg(not(all(target_os = "linux", feature = "pipewire")))]
                {
                    let _ = app_dir;
                    Err(Code::SourceBridgeLinuxOnly.into())
                }
            }
        }
    }

    fn route_devices(&self) -> Option<Arc<dyn RouteDevices>> {
        #[cfg(windows)]
        {
            Some(Arc::new(astarot_audio_routing::windows_route::WasapiDevices))
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn managed_vc_devices(&self) -> Option<Arc<dyn ManagedVcDevices>> {
        #[cfg(all(target_os = "linux", feature = "pipewire"))]
        {
            Some(Arc::new(astarot_audio_routing::managed_vc::PipeWireVcDevices::new()))
        }
        #[cfg(not(all(target_os = "linux", feature = "pipewire")))]
        {
            None
        }
    }

    fn rvc_worker(&self, app_dir: &Path) -> PathBuf {
        crate::resources::locate(app_dir, &format!("build/{}", astarot_voice_conversion::worker::worker_name()))
    }

    fn voicevox_worker(&self, app_dir: &Path) -> Option<PathBuf> {
        Some(crate::resources::locate(app_dir, &format!("build/{}", astarot_voicevox::files::worker_name()))).filter(|path| path.is_file())
    }

    fn runtime_transport(&self) -> Arc<dyn Transport> {
        Arc::new(astarot_ops::downloads::transport::Public {
            timeout: astarot_ops::downloads::transport::TIMEOUT,
            hosts: astarot_voice_conversion::runtime::SOURCE_HOSTS.iter().map(|h| h.to_string()).collect(),
        })
    }

    fn nvidia_driver(&self) -> bool {
        astarot_voice_conversion::runtime::nvidia_driver()
    }

    fn runtime_target(&self) -> Option<Target> {
        Target::current()
    }

    fn loaded_libraries(&self) -> Vec<PathBuf> {
        crate::shipped_libraries::loaded_onnx_runtime()
    }
}


/// The Linux source bridge as a direct producer.
#[cfg(all(target_os = "linux", feature = "pipewire"))]
struct SourceBridgeBackend(astarot_audio_routing::pipewire::bridge::SourceBridge);

#[cfg(all(target_os = "linux", feature = "pipewire"))]
impl DirectBackend for SourceBridgeBackend {
    fn start(&self, source: astarot_audio_routing::graph::Endpoint) -> astarot_voice_conversion::Result<()> {
        Ok(self.0.start(Some(source), None)?)
    }
    fn stop(&self) {
        self.0.stop()
    }
    fn close(&self, timeout: std::time::Duration) -> bool {
        self.0.close(timeout)
    }
    fn health(&self) -> astarot_voice_conversion::Health {
        let health = self.0.health();
        astarot_voice_conversion::Health { requested: health.requested, active: health.active, pending: health.pending, stopping: health.stopping, error: health.error, ..Default::default() }
    }
    fn set_monitor_muted(&self, _: bool) {}
}
