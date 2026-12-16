//! What the core reaches outside the process through, by the part of the core that uses it
//! (#1355). The app gives the real ones ([`Services::default`] and a few of its own); the tests
//! and the integration tests' host give stand-ins.
//!
//! Each part with more than one dependency has a port of its own ([`TranslationPorts`],
//! [`TranscriptionPorts`], ...); a part with one has it as a field of [`Services`]. A part is made
//! from its port alone where it can be: [`super::translation::Translators::new`] reads
//! [`TranslationPorts`], the downloads [`OpsPorts`], the adapters [`AdapterPorts`].

use super::{adapters, clipboard, downloads, messages, ocr, overlay, speech, steamvr, talk_ai, telemetry, translation, updates, voice};
use super::RealtimeLimits;
use std::sync::Arc;
use std::time::Duration;

/// What reaches outside the process, replaceable in tests. A test changes what it needs with
/// [`Services::with`]: `Setup::default().services.with(|s| s.vr.runtime = Arc::new(fake))`.
#[derive(Clone)]
pub struct Services {
    /// How the speech.cpp servers are launched: the app's checked bundle, or a stand-in in tests.
    pub speech_server_launch: Arc<dyn Fn(&crate::config::Environment) -> astarot_speech_server::server::Launch + Send + Sync>,
    /// The model downloads and the usage events ([`super::downloads`], [`super::telemetry`]).
    pub ops: OpsPorts,
    /// The translation providers and the local translation model ([`super::translation`]).
    pub translation: TranslationPorts,
    /// Speech recognition: the captures, the cloud engines and the waits ([`super::transcription`]).
    pub transcription: TranscriptionPorts,
    /// OSC towards VRChat and what mic mute sync tells besides the recognition ([`super::adapters`]).
    pub adapters: AdapterPorts,
    /// What the message pipeline reads with and pastes into ([`super::messages`]).
    pub messages: MessagePorts,
    /// The PC's audio devices (`native/audio-routing`): the lists the device manager watches,
    /// the speech outputs and the virtual microphone check. Tests give fakes.
    pub audio: Arc<dyn astarot_audio_routing::platform::AudioPlatform>,
    /// SteamVR: the overlays, the VR panel and the watch of SteamVR's auto-launch
    /// ([`super::overlay`], [`super::steamvr`]).
    pub vr: VrPorts,
    /// Chat reading ([`super::ocr`]).
    pub ocr: OcrPorts,
    /// Talk AI's screen and cloud service ([`super::talk_ai`]).
    pub talk_ai: TalkAiPorts,
    /// Speech output, the monitor, the managed route's gate, direct voice and the RVC worker
    /// with its runtime downloads ([`voice::NativeVoice`]). Tests give fakes.
    pub voice: Arc<dyn voice::VoicePlatform>,
    /// The app's own updater behind the update endpoints ([`updates`]). Switched off by
    /// default, as Python shipped it; the app gives the updater of its update page.
    pub software_updates: Arc<dyn updates::SoftwareUpdates>,
    /// Where the API keys are kept instead of `config.json`: the OS credential store by default,
    /// with `secrets.json` in the settings folder as the place keys move from
    /// ([`crate::config::secrets`]). Tests give a [`MemoryStore`] (alone, or standing in for the
    /// OS store) to look in or to make fail; they never touch the PC's own credentials.
    ///
    /// [`MemoryStore`]: crate::config::secrets::MemoryStore
    pub secret_store: crate::config::secrets::StoreSource,
    /// Reads the GPUs' memory for the flow panel ([`crate::gpu_memory`]); tests give a fixed one.
    pub gpu_memory: crate::gpu_memory::Reader,
    /// Reads the main memory and processor time of the app's processes for the resource readout
    /// ([`crate::process_usage`], #1924); tests give a fixed one.
    pub process_usage: crate::process_usage::Reader,
    /// How old the latest reading of the processes grows before a request starts the next one:
    /// the flow panel's [`super::gpu_memory::REFRESH`]. A test that counts the readings gives
    /// `Duration::MAX`, under which no reading ever grows old, so that no second one starts while
    /// it looks.
    pub resource_usage_refresh: std::time::Duration,
    /// Reads the sizes of the GPU memory and the main memory safe mode's limit is drawn from
    /// ([`super::resource_budget`], #1971), once per run off the request thread. Tests give fixed
    /// sizes, or none.
    pub machine_memory: Arc<dyn Fn() -> super::resource_budget::Machine + Send + Sync>,
}

/// The model downloads and the usage events ([`super::downloads`], [`super::telemetry`]).
#[derive(Clone)]
pub struct OpsPorts {
    /// The model download manager of a root: the reviewed catalog over the public transport.
    /// Tests give a catalog and a transport of their own.
    pub model_downloads: downloads::DownloadsSource,
    /// Where the checked speech.cpp of the bundle is (`bundled_binary()`), for the hardware
    /// probe of the downloads and for the hardware in the usage events.
    pub speech_binary: downloads::SpeechBinary,
    /// Whether nothing runs on a download's target ("japanese", "multilingual", "asr": the
    /// speech server profile is stopped or failed; "rvc": the voice conversion is not
    /// requested, pending or stopping). An apply is refused with `model_target_busy` otherwise.
    /// The default says idle; the core also asks its own speech servers and voice area.
    pub model_target_idle: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// The usage-event sender, to ASTAROT's own receiver by default.
    pub telemetry: Arc<dyn Fn() -> astarot_ops::telemetry::Telemetry + Send + Sync>,
    /// `ASTAROT_TELEMETRY=off` or `VRCT_TELEMETRY=off` by default.
    pub telemetry_forced_off: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// The translation providers and the local translation model ([`super::translation`]).
#[derive(Clone)]
pub struct TranslationPorts {
    /// Whether the local translation model of a weight is present and complete.
    pub weight_available: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// Remove the Python backend's CTranslate2 weights after start-up ([`super::legacy_weights`]).
    /// Only the host running the core as the default backend sets it: while the Python sidecar
    /// is the default, its local translation keeps its weights.
    pub retire_legacy_weights: bool,
    /// How the translation providers reach the network, and speech.cpp's server on this PC is
    /// asked for its models (realtime recognition's model list): through the proxy of the
    /// environment or Windows' Internet Settings, as the recognition engines (#924, item 18).
    /// This PC and the LAN go straight.
    pub transport: astarot_translation::http::Transport,
    /// Where the providers with a fixed address are.
    pub endpoints: astarot_translation::providers::Endpoints,
    /// The local translation model ([`translation::default_local_translation`]).
    pub local: translation::LocalTranslationSource,
    /// How long the end of the run waits for the local model to stop
    /// ([`translation::LOCAL_STOP_WAIT`], 5 s); tests shorten it.
    pub local_stop_wait: Duration,
}

/// Speech recognition: the captures, the cloud engines and the waits ([`super::transcription`]).
#[derive(Clone)]
pub struct TranscriptionPorts {
    /// Use the built-in microphone, message and direct voice plans. False selects the old routes for comparison. This never starts capture.
    pub caption_plan: bool,
    /// The app itself. Tests supply the worker entry point of a fixture binary.
    pub caption_worker: astarot_transcription::realtime::session::CaptionWorker,
    /// The microphone and speaker captures (WASAPI, or the PipeWire capture of
    /// `astarot-audio-routing` on Linux); tests feed PCM of their own. Talk AI's microphone opens
    /// through it too.
    pub capture: TranscriptionCapture,
    /// How the cloud recognition engines reach the network: through the proxy of the
    /// environment or Windows' Internet Settings ([`astarot_translation::http::system_proxy`],
    /// decision 15 (4)). Tests keep it on this PC.
    pub transport: astarot_translation::http::Transport,
    /// Where the cloud recognition engines are (Groq, OpenAI, Deepgram).
    pub endpoints: astarot_transcription::providers::Endpoints,
    /// A VAD engine the recorders use while `*_ENABLE_VAD` is on, in place of Silero VAD on the
    /// speech.cpp server of realtime recognition ([`astarot_transcription::server_vad`], decision
    /// 13). `None` uses the server. Tests give a fake.
    pub vad: Option<astarot_transcription::vad::Vad>,
    /// How long realtime recognition waits for speech.cpp and for its previous session; tests
    /// shorten them.
    pub realtime_limits: RealtimeLimits,
    /// How long turning a recorder off waits for an engine request in flight
    /// ([`astarot_transcription::recorder::STOP_WAIT`], 15 s); tests shorten it.
    pub recorder_stop_wait: Duration,
}

/// OSC towards VRChat, and who hears mic mute sync besides the microphone's recognition
/// ([`super::adapters`]).
#[derive(Clone)]
pub struct AdapterPorts {
    /// Opens the OSC link to VRChat for an address and a port ([`adapters::open_osc`]).
    pub osc: adapters::OpenOsc,
    /// What mic mute sync tells, after the microphone's recognition has heard it (the core wires
    /// the recognition itself when it makes the adapters). Nothing by default; tests record it.
    pub mic_mute: adapters::MicMuteHooks,
}

/// What the message pipeline reads with and pastes into ([`super::messages`]).
#[derive(Clone)]
pub struct MessagePorts {
    /// The morphological analyzer of the readings for the settings' environment, made on the
    /// first message: Sudachi with the dictionary shipped beside the app
    /// ([`messages::shipped_readings`]). Tests give fixed morphemes.
    pub transliteration: messages::ReadingsSource,
    /// Copies a recognised message and pastes it into the game SteamVR runs when it can
    /// ([`clipboard::steamvr_clipboard`] over [`VrPorts::runtime`]). Tests give a recorder, or that
    /// clipboard over a fake desktop.
    pub clipboard: clipboard::ClipboardFn,
}

/// SteamVR: the overlays, the VR panel and the watch of SteamVR's auto-launch
/// ([`super::overlay`], [`super::steamvr`]).
#[derive(Clone)]
pub struct VrPorts {
    /// SteamVR for the VR overlays and the clipboard: OpenVR, loaded when SteamVR runs
    /// ([`super::overlay`]). One connection serves both ([`astarot_vr_overlay::shared::SharedVr`]).
    pub runtime: Arc<dyn astarot_vr_overlay::runtime::Vr>,
    /// Where the VR panel's page is captured. The app hands its page to it
    /// ([`astarot_vr_overlay::surface::Native`], #1491) and gives it here; `None`, the default,
    /// where nothing hands a page over and the VR panel cannot run.
    pub panel_surface: Option<Arc<dyn astarot_vr_overlay::surface::PanelSurface>>,
    /// The subtitle fonts, from the settings' environment ([`overlay::default_fonts`]).
    pub fonts: Arc<dyn Fn(&crate::config::Environment) -> Arc<astarot_vr_overlay::fonts::FontLibrary> + Send + Sync>,
    /// How often the overlay looks for SteamVR while it does not run (10 seconds), and the
    /// watch of SteamVR's auto-launch looks whether it runs ([`super::steamvr`]).
    pub steamvr_poll: Duration,
    /// This install as SteamVR starts it: the executable with the manifest the Windows package
    /// ships beside it ([`steamvr::this_install`]). `None` where there is none (the Linux
    /// packages, a development build): the VR page says SteamVR cannot start this build. Tests
    /// give a folder of their own.
    pub steamvr_install: Option<astarot_vr_overlay::registration::Install>,
}

/// Chat reading ([`super::ocr`]).
#[derive(Clone)]
pub struct OcrPorts {
    /// Chat reading's screen, VR runtime, ONNX Runtime and model files ([`ocr::RealOcr`]).
    pub platform: Arc<dyn ocr::OcrPlatform>,
    /// Where chat lines read by OCR go: the message pipeline ([`ocr::OcrDelivery`]).
    pub delivery: ocr::OcrDelivery,
}

/// Talk AI's screen and cloud service ([`super::talk_ai`]).
#[derive(Clone)]
pub struct TalkAiPorts {
    /// Opens the source selected for a Talk AI session on a screen worker.
    pub screen: talk_ai::ScreenFactory,
    /// OpenAI Realtime endpoint. Tests replace it with a loopback service.
    pub cloud_url: &'static str,
    /// Gemini Live's endpoint (#1504). Tests replace it with a loopback service.
    pub gemini_url: &'static str,
    /// The OpenAI base proxy conversation's cloud engine posts to (#1563). Tests replace it with a
    /// loopback service.
    pub proxy_url: &'static str,
}

/// The captures of speech recognition for the settings' environment.
pub type TranscriptionCapture =
    Arc<dyn Fn(&crate::config::Environment) -> Arc<dyn astarot_transcription::capture::CapturePlatform> + Send + Sync>;

fn caption_worker() -> std::io::Result<std::process::Command> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    astarot_app_identity::appimage::restore_host_environment(&mut command);
    Ok(command)
}

/// This computer's devices: WASAPI on Windows, the PipeWire capture of `astarot-audio-routing` on
/// Linux (the `vrct-asr-capture` helper of 0.5.x is gone; decision 2 of #733).
fn default_transcription_capture(_env: &crate::config::Environment) -> Arc<dyn astarot_transcription::capture::CapturePlatform> {
    Arc::new(astarot_transcription::capture::NativeCapture::new())
}

impl Services {
    /// These services with `change` made to them, for a test or a host that replaces a few:
    /// `Services::default().with(|s| s.ops.telemetry_forced_off = Arc::new(|| true))`.
    pub fn with(mut self, change: impl FnOnce(&mut Self)) -> Self {
        change(&mut self);
        self
    }
}

impl Default for Services {
    fn default() -> Self {
        // OpenVR has one connection per process: the overlays and the clipboard share it.
        let vr: Arc<dyn astarot_vr_overlay::runtime::Vr> = Arc::new(astarot_vr_overlay::shared::SharedVr::new(Arc::new(
            astarot_vr_overlay::openvr::OpenVr::new(),
        )));
        Self {
            speech_server_launch: Arc::new(speech::bundled_launch),
            ops: OpsPorts {
                model_downloads: Arc::new(downloads::default_downloads),
                speech_binary: Arc::new(downloads::default_speech_binary),
                model_target_idle: Arc::new(|_| true),
                telemetry: Arc::new(astarot_ops::telemetry::Telemetry::default),
                telemetry_forced_off: Arc::new(telemetry::forced_off_from_environment),
            },
            translation: TranslationPorts {
                weight_available: Arc::new(|_| false),
                retire_legacy_weights: false,
                transport: astarot_translation::http::system_proxy(),
                endpoints: astarot_translation::providers::Endpoints::default(),
                local: Arc::new(translation::default_local_translation),
                local_stop_wait: translation::LOCAL_STOP_WAIT,
            },
            transcription: TranscriptionPorts {
                caption_plan: true,
                caption_worker,
                capture: Arc::new(default_transcription_capture),
                transport: astarot_translation::http::system_proxy(),
                endpoints: astarot_transcription::providers::Endpoints::default(),
                vad: None,
                realtime_limits: RealtimeLimits::default(),
                recorder_stop_wait: astarot_transcription::recorder::STOP_WAIT,
            },
            adapters: AdapterPorts { osc: Arc::new(adapters::open_osc), mic_mute: adapters::MicMuteHooks::none() },
            messages: MessagePorts {
                transliteration: Arc::new(messages::shipped_readings),
                clipboard: clipboard::steamvr_clipboard(Arc::clone(&vr), Arc::new(astarot_adapters::clipboard::system_desktop)),
            },
            audio: Arc::new(astarot_audio_routing::platform::NativePlatform),
            vr: VrPorts {
                runtime: vr,
                panel_surface: None,
                fonts: Arc::new(overlay::default_fonts),
                steamvr_poll: Duration::from_secs(10),
                steamvr_install: steamvr::this_install(),
            },
            ocr: OcrPorts { platform: ocr::real_platform(), delivery: Arc::new(ocr::pipeline_delivery) },
            talk_ai: TalkAiPorts {
                screen: Arc::new(talk_ai::open_native_screen),
                cloud_url: talk_ai::OPENAI_URL,
                gemini_url: astarot_talk_ai::gemini::URL,
                proxy_url: talk_ai::PROXY_OPENAI_BASE,
            },
            voice: Arc::new(voice::NativeVoice),
            software_updates: Arc::new(updates::Disabled),
            secret_store: Arc::new(crate::config::secrets::default_store),
            gpu_memory: crate::gpu_memory::native_reader(),
            process_usage: crate::process_usage::native_reader(),
            resource_usage_refresh: super::gpu_memory::REFRESH,
            machine_memory: Arc::new(super::resource_budget::native_machine),
        }
    }
}
