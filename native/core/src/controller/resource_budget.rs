//! Safe mode's resource gate (#1971): while safe mode is on, a main switch that is off cannot be
//! turned on when the memory it is predicted to use, added to what the switches already on are
//! predicted to use, would pass the budget line. The switch is greyed out through
//! `/get/data/feature_readiness` ([`super::readiness`]) with the predicted total and the line.
//!
//! - **The line** (#1925) is the memory's size less a fixed deduction for VRChat and the rest of
//!   the PC: `RESOURCE_BUDGET_DEDUCTION_GIB`, 4 GiB by default. It is drawn for the GPU memory
//!   (VRAM) of the separate GPU with the most memory, the one the bundled servers choose for
//!   `auto`, and for the main memory (RAM). The sizes are read once per run, on a thread of its
//!   own, from the OS ([`native_machine`]); no speech.cpp is started for them.
//! - **The predictions** are the steady maxima measured on 2026-12-06 for each model, after the
//!   first speech and the warm-up ([`Load`]): RAM and VRAM add up within a few percent, so the
//!   switches' loads are summed. A load that is not measured counts as nothing, so the total is
//!   a lower bound: what is not known never greys a switch out.
//! - **Only the turning on is held.** A switch that is on stays on whatever the total, and a
//!   switch adds to the check only the memory it would use itself: one that uses no VRAM is
//!   never held for the VRAM. Turning safe mode off lifts the hold at once.
//! - **A process a stop left running** (#2136) counts where it computes until it ends, whatever
//!   the switches say ([`left_running`]): a process of in-app VOICEVOX's worker whose end its stop
//!   could not confirm still holds its voice model.
//! - **The same predictions are shown** before a switch is turned on, whether safe mode is on or
//!   not ([`Outlook`], `/get/data/resource_forecast`, #1925), with whether each was measured and
//!   how hard the switch works the processor ([`CpuLoad`]).

use super::Core;
use crate::config::keys;
use crate::gpu_memory::{Gpu, largest_separate};
use crate::voice_settings::{DirectMode, DirectSettings, RealtimeAsrSettings};
use astarot_speech_server::Profile;
use astarot_speech_server::settings::Settings as SpeechServerSettings;
use astarot_tts::settings::VoiceSettings;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use super::audio_devices::Source;
use super::readiness::Feature;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// Memory a feature is predicted to use, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    pub vram: u64,
    pub ram: u64,
}

impl Load {
    const fn mib(vram: u64, ram: u64) -> Self {
        Self { vram: vram * MIB, ram: ram * MIB }
    }

    fn add(self, other: Load) -> Self {
        Self { vram: self.vram.saturating_add(other.vram), ram: self.ram.saturating_add(other.ram) }
    }

    /// The load where its VRAM is not on the GPU of the line: run on the CPU or an integrated
    /// GPU, which works in the main memory, the model is held there.
    fn in_ram(self) -> Self {
        Self { vram: 0, ram: self.vram.saturating_add(self.ram) }
    }
}

// The measurements of 2026-12-06 (0.8.0, Windows 11, RTX 3060 Ti 8 GiB, speech.cpp Vulkan) and
// of the RVC worker: the increase over the app with every feature off, at its steady maximum
// after the first speech or the warm-up (#1925). Measured on one PC: guidance, not a guarantee.

/// Speech recognition on the bundled speech.cpp server, by the catalog id of its model, with its
/// voice activity model. Mic input and Listening share the one server.
const ASR_LOADS: [(&str, Load); 2] = [("qwen3-asr-06b-q8", Load::mib(1007, 168)), ("reazonspeech-v2-q8", Load::mib(715, 127))];
/// Text to speech on the bundled speech.cpp server, by the catalog id of its model: Irodori-TTS
/// v4.1 F16 at the end of its low-latency standby (3,055 MiB; 2,211 MiB without the standby
/// before the first speech).
///
/// Irodori-TTS v5 Small and v5 Small MF (Q8_0) were measured on 2026-12-11 on the same PC with
/// speech.cpp 0.16.0, the bundled server started as the app starts it, by the same counters, at
/// the highest steady value seen with and without the standby and after sentences of up to 290
/// characters. Their VRAM depends on what was read before: v5 2,005 MiB with the standby after
/// short sentences, 2,888 MiB after long ones without it; MF 1,984 MiB, and 3,019 MiB after long
/// sentences once the standby had failed. The RAM is the speech process's alone, without the
/// rest of the app (about 8 MiB less than the whole app's increase on 2026-12-06).
const TTS_LOADS: [(&str, Load); 3] =
    [("irodori-v41-f16", Load::mib(3055, 190)), ("irodori-v5-q8", Load::mib(2888, 219)), ("irodori-v5-mf-q8", Load::mib(3019, 204))];
/// The in-app VOICEVOX after its first speech (DirectML).
const VOICEVOX_IN_APP: Load = Load::mib(162, 142);
/// The RVC worker, by its execution provider. Automatic is counted as DirectML, the smaller.
const RVC_DIRECTML: Load = Load::mib(1033, 285);
const RVC_CUDA: Load = Load::mib(1341, 1019);
/// The local translation on the CPU, by the model's weight name in the settings.
const TRANSLATION_LOADS: [(&str, Load); 2] =
    [("nllb-200-distilled-600M-ct2-int8", Load::mib(0, 853)), ("m2m100_418M-ct2-int8", Load::mib(0, 674))];
/// Chat reading with the PP-OCRv6 small models, on the CPU.
const CHAT_READING: Load = Load::mib(0, 56);

/// How hard a switch works the processor (#1925). The CPU is not added up as the memories are: two
/// features together can use much more than the two apart (chat reading's screen capture with
/// others, up to 85% more on the PC of the measurements), so it is a level, not a figure.
///
/// Provisional, as no feature's CPU use is measured on its own yet: the level follows where the
/// model runs and how steadily it works. Light: no model of the app's own, or its model on the
/// GPU. Medium: a small model on the CPU that works now and then (a message to translate, a capture
/// to read, a sentence for VOICEVOX), or the voice changer on the GPU, which still prepares every
/// block on the CPU (73% of one logical core in the Windows voice report). Heavy: speech
/// recognition, speech.cpp's text to speech or the voice changer on the CPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuLoad {
    #[default]
    Light,
    Medium,
    Heavy,
}

/// What a switch is predicted to use: the memory of the models that are measured, whether every
/// model it would load is ([`Load`] alone counts the others as nothing), and its CPU level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prediction {
    pub load: Load,
    pub measured: bool,
    pub cpu: CpuLoad,
}

impl Default for Prediction {
    /// Nothing to load: nothing used, and nothing left unmeasured.
    fn default() -> Self {
        Self { load: Load::default(), measured: true, cpu: CpuLoad::Light }
    }
}

impl Prediction {
    fn of(load: Option<Load>, cpu: CpuLoad) -> Self {
        Self { load: load.unwrap_or_default(), measured: load.is_some(), cpu }
    }

    /// Two models of one switch together.
    fn and(self, other: Prediction) -> Self {
        Self { load: self.load.add(other.load), measured: self.measured && other.measured, cpu: self.cpu.max(other.cpu) }
    }
}

/// The level of a model that never rests, by where it runs: speech recognition, speech.cpp's text
/// to speech.
fn steady(placement: Placement) -> CpuLoad {
    match placement {
        Placement::Gpu => CpuLoad::Light,
        Placement::Ram => CpuLoad::Heavy,
    }
}

/// The memory a held switch would pass the line of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Vram,
    Ram,
}

/// Why a switch is held: the memory, the predicted total with the switch on, and the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OverBudget {
    pub resource: Resource,
    pub predicted_bytes: u64,
    pub limit_bytes: u64,
}

/// The sizes of this PC's memories; `None` where they are not known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    /// The VRAM of the separate GPU with the most memory; `None` without one.
    pub gpu: Option<u64>,
    pub ram: Option<u64>,
}

impl Machine {
    /// From the GPUs and the main memory's size: the line's GPU is the separate one with the most
    /// memory ([`largest_separate`]). An integrated GPU works in the main memory, and the bundled
    /// servers never choose it for `auto`, whatever memory the firmware gives it.
    pub fn from_gpus(gpus: &[Gpu], ram: Option<u64>) -> Self {
        Self { gpu: largest_separate(gpus).and_then(|gpu| gpu.total), ram: ram.filter(|size| *size > 0) }
    }
}

/// This PC's sizes: the GPUs' from the reading the flow panel makes (DXGI and DXCore on Windows;
/// the drivers on Linux), the main memory's from the OS. What cannot be read is `None`.
pub fn native_machine() -> Machine {
    let gpus = (crate::gpu_memory::native_reader())().unwrap_or_default();
    Machine::from_gpus(&gpus, total_ram())
}

#[cfg(windows)]
fn total_ram() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a MEMORYSTATUSEX with its length set, as the call requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys)
}

#[cfg(target_os = "linux")]
fn total_ram() -> Option<u64> {
    meminfo_total(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn total_ram() -> Option<u64> {
    None
}

/// `MemTotal` of `/proc/meminfo`, which is in KiB.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn meminfo_total(text: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let mut words = line.split_whitespace().skip(1);
    let kib: u64 = words.next()?.parse().ok()?;
    (words.next() == Some("kB")).then_some(kib.checked_mul(1024)?)
}

/// Where a feature's model runs, as the line sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// On the GPU of the line.
    Gpu,
    /// On the CPU: the main memory.
    Ram,
}

/// What the gate reads: the line, and for each switch whether it is on and what it would use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    /// The VRAM line; `None` without a separate GPU or a known size.
    pub vram_limit: Option<u64>,
    /// The RAM line; `None` without a known size.
    pub ram_limit: Option<u64>,
    /// Each switch of [`Feature::ALL`], in its order.
    pub switches: [Switch; 6],
    /// Mic input and Listening share no recognition server: Listening has a model of its own
    /// (#1242), on a server of its own, or only one of them uses the bundled server (a cloud
    /// engine with the VAD of one recorder on). They share one, counted once, otherwise.
    pub recognition_apart: bool,
    /// What the processes a stop left running hold ([`left_running`]): in use whatever the
    /// switches say.
    pub left_running: Load,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    pub load: Load,
}

impl Budget {
    /// The line from the sizes and the deduction: each size less the deduction, nothing below 0.
    pub fn limits(machine: Machine, deduction_gib: i64) -> (Option<u64>, Option<u64>) {
        let deduction = u64::try_from(deduction_gib).unwrap_or(0).saturating_mul(GIB);
        (machine.gpu.map(|size| size.saturating_sub(deduction)), machine.ram.map(|size| size.saturating_sub(deduction)))
    }

    fn index(feature: Feature) -> usize {
        Feature::ALL.iter().position(|each| *each == feature).expect("every feature is listed")
    }

    fn switch(&self, feature: Feature) -> Switch {
        self.switches[Self::index(feature)]
    }

    /// Whether `feature` shares the recognition server with the other recognition switch.
    fn shares(&self, feature: Feature) -> bool {
        !self.recognition_apart && shares_recognition(feature)
    }

    /// What the switches on use, and what the processes a stop left running hold: Mic input and
    /// Listening share one server, counted once, unless Listening has its own.
    pub fn in_use(&self) -> Load {
        let mut total = self.left_running;
        let mut recognition = false;
        for feature in Feature::ALL {
            let switch = self.switch(feature);
            if !switch.on {
                continue;
            }
            if self.shares(feature) {
                if recognition {
                    continue;
                }
                recognition = true;
            }
            total = total.add(switch.load);
        }
        total
    }

    /// What turning `feature` on adds: nothing when the server it shares is already on.
    pub(crate) fn added(&self, feature: Feature) -> Load {
        if self.shares(feature) && Feature::ALL.iter().any(|other| *other != feature && self.shares(*other) && self.switch(*other).on) {
            return Load::default();
        }
        self.switch(feature).load
    }
}

fn shares_recognition(feature: Feature) -> bool {
    matches!(feature, Feature::TranscriptionSend | Feature::TranscriptionReceive)
}

/// The rule: each switch that is off and would pass a line, with the first line it passes (VRAM
/// before RAM). A switch passes a line only with memory of its own of that kind.
pub fn over_budget(budget: &Budget) -> BTreeMap<Feature, OverBudget> {
    let in_use = budget.in_use();
    let mut held = BTreeMap::new();
    for feature in Feature::ALL {
        if budget.switch(feature).on {
            continue;
        }
        let added = budget.added(feature);
        let checks = [(Resource::Vram, added.vram, in_use.vram, budget.vram_limit), (Resource::Ram, added.ram, in_use.ram, budget.ram_limit)];
        for (resource, own, used, limit) in checks {
            let Some(limit) = limit else { continue };
            let predicted = used.saturating_add(own);
            if own > 0 && predicted > limit {
                held.insert(feature, OverBudget { resource, predicted_bytes: predicted, limit_bytes: limit });
                break;
            }
        }
    }
    held
}

fn realtime_index(source: Source) -> usize {
    match source {
        Source::Mic => 0,
        Source::Speaker => 1,
    }
}

/// The folder the downloads put each model in, beside the settings (`downloads.rs`).
const DOWNLOADED_MODELS: &str = "downloaded_models";

/// The catalog id of a downloaded model's file: the folder it is in under the app's own
/// download folder, written as any of `roots` (`<root>/<id>/<revision>/<file>`), when it is one of
/// `known`. A file anywhere else is not one the table measured, whatever its folders are named.
fn catalog_id<'a>(path: &str, roots: &[&Path], known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let rest = roots.iter().find_map(|root| Path::new(path).strip_prefix(root).ok())?;
    let components: Vec<String> = rest.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    let [id, _revision, _file] = components.as_slice() else { return None };
    known.into_iter().find(|known| known == id)
}

/// `folder` as the OS resolves it (`fs::canonicalize`), when that is written otherwise: on Windows
/// with the `\\?\` prefix, and elsewhere through the links in its path. A speech.cpp start keeps
/// its model's resolved path (#1971), and the saved settings keep the path the download wrote.
fn resolved(folder: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(folder).ok().filter(|resolved| resolved != folder)
}

fn load_of(path: &str, roots: &[&Path], table: &[(&'static str, Load)]) -> Option<Load> {
    let id = catalog_id(path, roots, table.iter().map(|(id, _)| *id))?;
    table.iter().find(|(each, _)| *each == id).map(|(_, load)| *load)
}

/// Where a speech.cpp profile runs: on the CPU when its device says so, else on the separate
/// GPU when there is one (`auto` and `gpu` choose it; a named device is taken to be it, since
/// the OS and speech.cpp name the GPUs differently), else on the CPU.
pub fn speech_placement(device: &str, gpu_present: bool) -> Placement {
    if device == "cpu" || !gpu_present { Placement::Ram } else { Placement::Gpu }
}

/// Where a start of a speech.cpp profile not running yet would run: [`speech_placement`], except
/// that `auto` runs on the CPU when the latest `auto` start of this run did
/// ([`Running::auto_on_cpu`]). Before any `auto` start, `auto` with a separate GPU is taken to
/// choose it, as it does wherever the Vulkan build computes.
fn start_placement(device: &str, gpu_present: bool, auto_on_cpu: bool) -> Placement {
    if device == "auto" && auto_on_cpu { Placement::Ram } else { speech_placement(device, gpu_present) }
}

/// Where a speech.cpp server that runs computes: where its start placed it.
fn run_placement(server: &RunningServer, gpu_present: bool) -> Placement {
    if server.on_cpu || !gpu_present { Placement::Ram } else { Placement::Gpu }
}

fn placed(load: Load, placement: Placement) -> Load {
    match placement {
        Placement::Gpu => load,
        Placement::Ram => load.in_ram(),
    }
}

/// A bundled speech.cpp server that runs now, as its start placed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningServer {
    /// The model file its start loaded.
    pub model: String,
    /// It computes on the CPU: its start chose the CPU build or the device `cpu`.
    pub on_cpu: bool,
}

/// What runs now, as the starts placed it: a model that runs counts where it runs and as the
/// model it is, whatever the settings saved since say (#1971).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    /// The bundled speech.cpp servers that run (preparing, ready or stopping), by profile.
    pub servers: Vec<(Profile, RunningServer)>,
    /// The latest start of this run that asked for `auto` computes on the CPU, as the next one
    /// would ([`astarot_speech_server::SpeechServers::auto_on_cpu`]).
    pub auto_on_cpu: bool,
    /// In-app VOICEVOX's worker, starting or ready.
    pub voicevox: Option<VoicevoxWorker>,
    /// The processes of in-app VOICEVOX's worker that a stop left running, until they end.
    pub voicevox_left: Vec<VoicevoxLeft>,
}

/// In-app VOICEVOX's worker, starting or ready (`InAppVoicevox::placement`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoicevoxWorker {
    /// It computes on the GPU.
    pub on_gpu: bool,
    /// Its start asked for the GPU: a message read on the other device replaces it.
    pub asked_gpu: bool,
}

/// A process of in-app VOICEVOX's worker that a stop left running (#2136,
/// `InAppVoicevox::left_running`): its end could not be confirmed, and it holds its voice model
/// until it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoicevoxLeft {
    /// It computes on the GPU.
    pub on_gpu: bool,
}

/// What a read asks in-app VOICEVOX for ([`Settings::voicevox_asked`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoicevoxRead {
    /// It asks for the GPU rather than the CPU.
    pub gpu: bool,
    /// It reads a voice of another voice model than the worker's that runs, which it starts again
    /// for it (`InAppVoicevox::model_of`). False while no worker runs, and for a voice whose
    /// files are missing: that read starts nothing.
    pub other_model: bool,
}

impl Running {
    fn server(&self, profile: Profile) -> Option<&RunningServer> {
        self.servers.iter().find(|(each, _)| *each == profile).map(|(_, server)| server)
    }
}

/// A conversion as the voice changer runs it: whether it is RVC, and on which device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub rvc: bool,
    /// The device of its options (`auto` when they name none).
    pub device: String,
}

/// What each switch is predicted to use with the saved settings, and what runs.
pub struct Settings<'a> {
    /// The app's own download folder: a model is known only there.
    pub models_root: &'a Path,
    /// The same folder as the OS resolves it, where that is written otherwise (`resolved`): a
    /// start loads its model by the resolved path.
    pub models_root_resolved: Option<&'a Path>,
    pub transcription_engine: &'a Value,
    /// Whether the VAD of Mic input's and of Listening's recorder is on (`MIC_ENABLE_VAD`,
    /// `SPEAKER_ENABLE_VAD`): under a cloud engine it runs on the bundled recognition server.
    pub vad: (bool, bool),
    /// Whether a realtime session of Mic input, and of Listening, is on, or a start of one is
    /// under way: it listens through the realtime settings' server, whatever the transcription
    /// engine (a session started from Settings, #1971).
    pub realtime_sessions: (bool, bool),
    /// The bundled server Listening's realtime session listens through, while one is on: a save of
    /// the settings does not move it, so it counts whatever they say since. None while no session
    /// listens through one, when the saved settings say where a start listens.
    pub listening_server: Option<Profile>,
    pub realtime: &'a RealtimeAsrSettings,
    pub speech_servers: &'a SpeechServerSettings,
    pub running: &'a Running,
    pub voice: &'a VoiceSettings,
    /// The roles a start of text to speech reads in (`japanese`, `multilingual`), as it chooses
    /// them from the modes and the languages: a server of a role it does not read is not started.
    /// None while it is on and no start is under way: a change of tab starts no server.
    pub tts_roles: &'a [&'static str],
    /// The roles a message read now is read in, while text to speech is on, Japanese also while a
    /// proxy session may answer in it: in-app VOICEVOX starts its worker for the next message
    /// (`InAppVoicevox::synthesize`), where a speech.cpp server is started only by a start of
    /// text to speech.
    pub spoken_roles: &'a [&'static str],
    /// Text to speech is on, or a start of it is under way: the servers and the worker that run
    /// count until they are released, whatever engine or server the settings name now.
    pub tts_on: bool,
    /// In-app VOICEVOX is saved to run on the GPU (DirectML, Windows) rather than the CPU: where
    /// a worker not started yet runs, and where a start or the next message read in Japanese
    /// moves one asked for the other device.
    pub voicevox_on_gpu: bool,
    /// The saved voice is of another voice model than in-app VOICEVOX's worker that runs: a start
    /// or the next message read in Japanese starts the worker again ([`VoicevoxRead::other_model`]).
    pub voicevox_other_model: bool,
    /// What in-app VOICEVOX is asked for by the messages queued or speaking and by speech made
    /// apart from the queue, each as it was accepted (`VoiceEventBus::voicevox_asks`): a change
    /// of tab leaves them, and one asked for another device than the worker's start, or for a
    /// voice of another voice model, replaces the worker. Counted while text to speech is on.
    pub voicevox_asked: &'a [VoicevoxRead],
    pub direct: &'a DirectSettings,
    /// The conversion that runs, with the options its start took; None while none runs, when the
    /// saved settings say what a start converts.
    pub conversion: Option<&'a Conversion>,
    /// The local translation's model on the CPU: the one loaded while translation is on, else
    /// the one the selected tab would load.
    pub local_translation_weight: Option<&'a str>,
    /// The local translation's model runs, or would run, on a GPU, where it is not measured.
    pub local_translation_off_cpu: bool,
}

/// Listening runs on a recognition server of its own (#1242): the one its realtime session listens
/// through, or as the saved settings start it, with a model of its own.
fn listening_apart(settings: &Settings<'_>) -> bool {
    settings.listening_server.map_or_else(|| settings.speech_servers.profile(Profile::Asr).listening_apart(), |profile| profile == Profile::AsrListening)
}

/// The predicted load of every switch, in the order of [`Feature::ALL`], with or without a
/// separate GPU. A model that is not measured counts as nothing.
pub fn loads(settings: &Settings<'_>, gpu_present: bool) -> [Load; 6] {
    predictions(settings, gpu_present).map(|prediction| prediction.load)
}

/// What every switch is predicted to use, in the order of [`Feature::ALL`], with or without a
/// separate GPU: [`loads`] with whether each was measured and its CPU level.
pub fn predictions(settings: &Settings<'_>, gpu_present: bool) -> [Prediction; 6] {
    let running = settings.running;
    let roots = [settings.models_root, settings.models_root_resolved.unwrap_or(settings.models_root)];
    // A server that runs counts as its start placed it, with the model it loaded; one that does
    // not, as a start would place it with the saved settings.
    let speech = |profile: Profile, model: &str, device: &str, table: &[(&'static str, Load)]| {
        let (model, placement) = match running.server(profile) {
            Some(server) => (server.model.as_str(), run_placement(server, gpu_present)),
            None => (model, start_placement(device, gpu_present, running.auto_on_cpu)),
        };
        Prediction::of(load_of(model, &roots, table).map(|load| placed(load, placement)), steady(placement))
    };
    // A source uses the bundled recognition server when the local engine listens through it, and
    // also under a cloud engine while its recorder's VAD (Silero on that server) is on, or its
    // realtime session (started from Settings) listens through it.
    let local_engine = settings.transcription_engine.as_str() == Some(crate::languages::LOCAL_SPEECH_ENGINE);
    let uses_server = |vad: bool, session: bool| settings.realtime.bundled() && (local_engine || vad || session);
    let asr = settings.speech_servers.profile(Profile::Asr);
    let recognition = if uses_server(settings.vad.0, settings.realtime_sessions.0) { speech(Profile::Asr, &asr.model, &asr.device, &ASR_LOADS) } else { Prediction::default() };
    // Listening with a model of its own runs it on a server of its own, on the `asr` profile's
    // device (#1242).
    let listening = if !uses_server(settings.vad.1, settings.realtime_sessions.1) {
        Prediction::default()
    } else if listening_apart(settings) {
        speech(Profile::AsrListening, &asr.listening_model, &asr.device, &ASR_LOADS)
    } else {
        speech(Profile::Asr, &asr.model, &asr.device, &ASR_LOADS)
    };
    let voice = settings.voice;
    let reads = |role: &str| settings.tts_roles.contains(&role);
    // What a start would load for the roles it reads in, and while text to speech is on or
    // starting also what it holds: a server or a worker that runs counts until it is released.
    let japanese_server = reads("japanese") && voice.japanese_engine == astarot_tts::settings::SPEECHCPP && voice.japanese_server == "bundled";
    // In-app VOICEVOX also while text to speech is on and a message read now is in Japanese: the
    // message starts its worker, as the engine may have been chosen since the start.
    let in_app = voice.japanese_engine == astarot_tts::settings::VOICEVOX_CORE
        && (reads("japanese") || (settings.tts_on && settings.spoken_roles.contains(&"japanese")));
    let multilingual_server = reads("multilingual") && voice.multilingual_server == "bundled";
    let mut tts = Prediction::default();
    for (started, profile) in [(japanese_server, Profile::Japanese), (multilingual_server, Profile::Multilingual)] {
        if started || (settings.tts_on && running.server(profile).is_some()) {
            let saved = settings.speech_servers.profile(profile);
            tts = tts.and(speech(profile, &saved.model, &saved.device, &TTS_LOADS));
        }
    }
    let on_separate_gpu = |on_gpu: bool| on_gpu && gpu_present;
    let voicevox = |on_gpu: bool| voicevox_worker(on_gpu, gpu_present);
    // The devices the next reads ask for: the saved one for a start or a message read now in
    // Japanese, and while text to speech is on, the one each message queued or speaking, or
    // speech made apart from the queue, was accepted with, which a change of tab leaves. Turned
    // off, by its switch or as a server it reads with ends, it empties the queue, stops a saved
    // phrase being recorded and ends the worker, one still starting included (`stop_with_tts`):
    // a worker that runs while it is off and no start is under way is one that is ending, and it
    // counts as nothing, as a switch that is off does. A process whose end its stop could not
    // confirm counts apart, until it ends ([`left_running`]).
    let messages = if settings.tts_on { settings.voicevox_asked } else { &[] };
    let saved = VoicevoxRead { gpu: settings.voicevox_on_gpu, other_model: settings.voicevox_other_model };
    let asked: Vec<VoicevoxRead> = in_app.then_some(saved).into_iter().chain(messages.iter().copied()).collect();
    match running.voicevox {
        Some(worker) if settings.tts_on || in_app => {
            tts = tts.and(voicevox(worker.on_gpu));
            // A read asked for another device than the worker's start, or for a voice of another
            // voice model, replaces the worker once it has ended it: the device it asks for counts
            // too where it is another memory, so that nothing else takes that memory meanwhile.
            let replaces = |read: &VoicevoxRead| {
                (read.gpu != worker.asked_gpu || read.other_model) && on_separate_gpu(read.gpu) != on_separate_gpu(worker.on_gpu)
            };
            if let Some(read) = asked.iter().find(|read| replaces(read)) {
                tts = tts.and(voicevox(read.gpu));
            }
        }
        Some(_) => {}
        // Without a worker, the next read starts one where it asks: each memory once.
        None => {
            for separate in [true, false] {
                if let Some(read) = asked.iter().find(|read| on_separate_gpu(read.gpu) == separate) {
                    tts = tts.and(voicevox(read.gpu));
                }
            }
        }
    }
    let direct = settings.direct;
    // The switch starts only a conversion saved as converted, with RVC (useVoiceControls.ts): with
    // another mode it loads nothing. One that runs counts by the options its start took.
    let saved = Conversion { rvc: direct.mode == DirectMode::Converted && direct.engine == "rvc", device: direct.rvc_device.clone() };
    let conversion = settings.conversion.unwrap_or(&saved);
    let rvc = if conversion.rvc {
        match (gpu_present, conversion.device.as_str()) {
            // Automatic takes CUDA where it can (the worker's `auto`): counted as CUDA, the
            // larger, so that it is never under the use.
            (true, "cuda" | "auto" | "") => Prediction::of(Some(RVC_CUDA), CpuLoad::Medium),
            (true, "directml") => Prediction::of(Some(RVC_DIRECTML), CpuLoad::Medium),
            // DirectML asked for without a separate GPU runs on the integrated one, in the main
            // memory (the worker leaves an integrated GPU for the CPU only under Automatic).
            (false, "directml") => Prediction::of(Some(RVC_DIRECTML.in_ram()), CpuLoad::Medium),
            // On the CPU, which runs it only when it is fast enough, or without a separate GPU:
            // not measured.
            (_, "cpu") | (false, "cuda" | "auto" | "") => Prediction::of(None, CpuLoad::Heavy),
            _ => Prediction::of(None, CpuLoad::Medium),
        }
    } else {
        Prediction::default()
    };
    let translation = match settings.local_translation_weight {
        Some(weight) => Prediction::of(translation_load(weight), CpuLoad::Medium),
        None if settings.local_translation_off_cpu => Prediction::of(None, CpuLoad::Light),
        None => Prediction::default(),
    };
    let chat_reading = Prediction::of(Some(CHAT_READING), CpuLoad::Medium);
    // In the order of Feature::ALL: translation, mic input, listening, chat reading, TTS, RVC.
    [translation, recognition, listening, chat_reading, tts, rvc]
}

/// A process of in-app VOICEVOX's worker where it computes: on the separate GPU, else in the main
/// memory, as on the CPU or an integrated GPU.
fn voicevox_worker(on_gpu: bool, gpu_present: bool) -> Prediction {
    let (placement, cpu) = if on_gpu && gpu_present { (Placement::Gpu, CpuLoad::Light) } else { (Placement::Ram, CpuLoad::Medium) };
    Prediction::of(Some(placed(VOICEVOX_IN_APP, placement)), cpu)
}

/// What the processes a stop left running hold (#2136), each where it computes, with or without a
/// separate GPU: in-app VOICEVOX's worker processes whose ends could not be confirmed, until they
/// end. No switch runs them, so they count whatever the switches say: in the memory in use, never
/// in what a switch adds.
pub fn left_running(running: &Running, gpu_present: bool) -> Load {
    running.voicevox_left.iter().fold(Load::default(), |total, left| total.add(voicevox_worker(left.on_gpu, gpu_present).load))
}

/// The sizes of this PC's memories, read once per run off the request thread.
#[derive(Default)]
pub(crate) struct Capacity {
    machine: OnceLock<Machine>,
    started: AtomicBool,
}

/// The starts of the main switches under way, one count per switch of [`Feature::ALL`]: a switch
/// counts as on from the moment its enable request is taken, not only once its model has loaded,
/// so that the switches' answer sent meanwhile counts it. Text to speech counts its own
/// ([`Core::voice_budget`]). Apart, the starts of a realtime session of Mic input and of
/// Listening, which listen through the bundled server whatever the transcription engine.
#[derive(Default)]
pub(crate) struct Starts {
    features: [AtomicUsize; 6],
    realtime: [AtomicUsize; 2],
}

/// A start of a main switch under way ([`Core::budget_start`]), or of a realtime session
/// ([`Core::budget_realtime_start`]); dropped, it ends.
pub(crate) struct StartUnderWay<'a> {
    _admission: super::messages::plan::FeatureStart<'a>,
    core: &'a Core,
    index: usize,
    realtime: Option<usize>,
}

impl Drop for StartUnderWay<'_> {
    fn drop(&mut self) {
        let starts = &self.core.budget_starts;
        starts.features[self.index].fetch_sub(1, Ordering::SeqCst);
        if let Some(realtime) = self.realtime {
            starts.realtime[realtime].fetch_sub(1, Ordering::SeqCst);
        }
        // Started or not, the switches' answer follows now.
        self.core.readiness_watch().poke();
    }
}

impl Core {
    /// Counts a start of `feature` as on until the guard it returns is dropped, at the end of the
    /// start, and has the switches' answer worked out again now, not only at the next line the
    /// core sends.
    pub(crate) fn budget_start(&self, feature: Feature) -> StartUnderWay<'_> {
        self.start_under_way(feature, None)
    }

    /// [`Core::budget_start`] of `source`'s switch for a start of its realtime session, which
    /// also counts the bundled server it listens through whatever the transcription engine.
    pub(crate) fn budget_realtime_start(&self, source: Source) -> StartUnderWay<'_> {
        self.start_under_way(Feature::transcription(source), Some(realtime_index(source)))
    }

    fn start_under_way(&self, feature: Feature, realtime: Option<usize>) -> StartUnderWay<'_> {
        let admission = self.delivery.begin_start();
        let index = Budget::index(feature);
        self.budget_starts.features[index].fetch_add(1, Ordering::SeqCst);
        if let Some(realtime) = realtime {
            self.budget_starts.realtime[realtime].fetch_add(1, Ordering::SeqCst);
        }
        self.readiness_watch().poke();
        StartUnderWay { _admission: admission, core: self, index, realtime }
    }

    /// Whether a start of `feature` is under way ([`Core::budget_start`]).
    fn starting(&self, feature: Feature) -> bool {
        self.budget_starts.features[Budget::index(feature)].load(Ordering::SeqCst) > 0
    }

    /// Whether `source`'s realtime session is on or a start of it is under way
    /// ([`Core::budget_realtime_start`]): it listens through the realtime settings' server.
    pub(crate) fn realtime_session_counted(&self, source: Source) -> bool {
        self.realtime_session_on(source) || self.budget_starts.realtime[realtime_index(source)].load(Ordering::SeqCst) > 0
    }

    /// Starts reading the memories' sizes at the end of the start-up, whether safe mode is on or
    /// not, so that they are known before a switch can be pressed or safe mode is turned on.
    pub(crate) fn start_reading_machine(&self) {
        let _ = self.machine();
    }

    /// The sizes already read for safe mode. The settings page can show the limits without
    /// starting a measurement or computing the loads of all the features.
    pub fn cached_memory_sizes(&self) -> Option<Machine> {
        self.capacity.machine.get().copied()
    }

    /// The memories' sizes, read on a thread of its own the first time they are asked for; the
    /// switches' answer is sent again once they are there. `None` until then.
    fn machine(&self) -> Option<Machine> {
        let capacity = &self.capacity;
        if capacity.machine.get().is_none() && !capacity.started.swap(true, Ordering::SeqCst) {
            let read = Arc::clone(&self.services().machine_memory);
            let watch = Arc::clone(self.readiness_watch());
            let cell = Arc::clone(capacity);
            let started = std::thread::Builder::new().name("resource_capacity".into()).spawn(move || {
                let machine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read())).unwrap_or_default();
                let _ = cell.machine.set(machine);
                watch.poke();
            });
            if started.is_err() {
                // No thread: no line this run, and nothing is held.
                let _ = capacity.machine.set(Machine::default());
            }
        }
        capacity.machine.get().copied()
    }

    /// What the gate reads, or `None` while safe mode is off or the sizes are not known yet:
    /// then nothing is held for the memory.
    pub(crate) fn resource_budget(&self) -> Option<Budget> {
        if !self.config().read(keys::SAFE_MODE) {
            return None;
        }
        let outlook = self.resource_outlook()?;
        if outlook.vram_limit.is_none() && outlook.ram_limit.is_none() {
            return None;
        }
        Some(outlook.budget())
    }

    /// Stop and VR must see starts even while the memory sizes are unknown.
    pub fn active_features(&self) -> [bool; 6] {
        let voice = self.voice_budget();
        self.switch_states(self.config().read(keys::ENABLE_TRANSLATION), voice.tts_on, voice.rvc_on)
    }

    fn switch_states(&self, translation_on: bool, tts_on: bool, rvc_on: bool) -> [bool; 6] {
        let config = self.config();
        // A switch is on as it shows: its setting, or its realtime session (whose start turns the
        // recorder's setting off) until it ends or fails, or a start of it under way.
        [
            translation_on || self.starting(Feature::Translation),
            config.read(keys::ENABLE_TRANSCRIPTION_SEND) || self.realtime_session_on(Source::Mic) || self.starting(Feature::TranscriptionSend),
            config.read(keys::ENABLE_TRANSCRIPTION_RECEIVE) || self.realtime_session_on(Source::Speaker) || self.starting(Feature::TranscriptionReceive),
            config.read(keys::ENABLE_OCR_CAPTURE) || self.starting(Feature::Ocr),
            tts_on,
            rvc_on || self.starting(Feature::Rvc),
        ]
    }

    /// What the switches are predicted to use with the saved settings, whatever safe mode says,
    /// or `None` while the sizes are not known yet.
    pub fn resource_outlook(&self) -> Option<Outlook> {
        let config = self.config();
        let machine = self.machine()?;
        let (vram_limit, ram_limit) = Budget::limits(machine, config.read(keys::RESOURCE_BUDGET_DEDUCTION_GIB));
        let speech_servers = config.read(keys::SPEECH_SERVER_SETTINGS);
        let translation_on = config.read(keys::ENABLE_TRANSLATION);
        let retained = self.local_translation_on_cpu();
        let (weight, local_translation_off_cpu) = if translation_on {
            // What is loaded counts, whichever translator the selected tab uses now.
            let weight = retained.clone();
            let off_cpu = weight.is_none() && self.local_translation_off_cpu();
            (weight, off_cpu)
        } else if self.translation_loads_local() {
            // What turning it on loads: the local model, also beside a cloud translator while
            // the local model can be used (`enable_translation`).
            // On the CPU also when the start falls back to a CPU variant for want of a GPU one.
            if self.local_translation_starts_on_cpu() { (Some(config.read(keys::CTRANSLATE2_WEIGHT_TYPE)), false) } else { (None, true) }
        } else {
            (None, false)
        };
        let voice = self.voice_budget();
        let hub = self.speech_servers().hub();
        let running = Running {
            servers: Profile::ALL
                .into_iter()
                .filter_map(|profile| hub.placed(profile).map(|run| (profile, RunningServer { on_cpu: run.on_cpu(), model: run.model })))
                .collect(),
            auto_on_cpu: hub.auto_on_cpu(),
            voicevox: voice.voicevox_running,
            voicevox_left: voice.voicevox_left.clone(),
        };
        let models_root = config.environment().state_dir.join(DOWNLOADED_MODELS);
        let models_root_resolved = resolved(&models_root);
        // A realtime session listens through the bundled server whatever the engine: also one
        // started from Settings while the main switch shows off.
        let sessions = (self.realtime_session_counted(Source::Mic), self.realtime_session_counted(Source::Speaker));
        let settings = Settings {
            models_root: &models_root,
            models_root_resolved: models_root_resolved.as_deref(),
            transcription_engine: &config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE),
            vad: (config.read(keys::MIC_ENABLE_VAD), config.read(keys::SPEAKER_ENABLE_VAD)),
            realtime_sessions: sessions,
            listening_server: self.realtime_server(Source::Speaker),
            realtime: &config.read(keys::REALTIME_ASR_SETTINGS),
            speech_servers: &speech_servers,
            running: &running,
            voice: &config.read(keys::VOICE_SETTINGS),
            tts_roles: &voice.tts_roles,
            spoken_roles: &voice.spoken_roles,
            tts_on: voice.tts_on,
            voicevox_on_gpu: voice.voicevox_on_gpu,
            voicevox_other_model: voice.voicevox_other_model,
            voicevox_asked: &voice.voicevox_asked,
            direct: &config.read(keys::DIRECT_VOICE_SETTINGS),
            conversion: voice.conversion.as_ref(),
            local_translation_weight: weight.as_deref(),
            local_translation_off_cpu,
        };
        let predictions = predictions(&settings, machine.gpu.is_some());
        let on = self.switch_states(translation_on, voice.tts_on, voice.rvc_on);
        // Both sources use the one bundled server only with the local engine, or under a cloud
        // engine with the VAD of each recorder on or its realtime session, and Listening without a
        // model of its own.
        let local_engine = config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE).as_str() == Some(crate::languages::LOCAL_SPEECH_ENGINE);
        let uses = |vad: bool, session: bool| local_engine || vad || session;
        let both_use_server = uses(config.read(keys::MIC_ENABLE_VAD), sessions.0) && uses(config.read(keys::SPEAKER_ENABLE_VAD), sessions.1);
        let recognition_apart = listening_apart(&settings) || !both_use_server;
        let left_running = left_running(&running, machine.gpu.is_some());
        // Disabling translation keeps the loaded model for reuse. The next start
        // may use different settings, so count the actual weight here.
        let after_stop = left_running.add(retained.as_deref().and_then(translation_load).unwrap_or_default());
        Some(Outlook { machine, vram_limit, ram_limit, predictions, on, recognition_apart, left_running, after_stop })
    }
}

/// What the switches are predicted to use now, whatever safe mode says (#1925): the memories'
/// sizes and lines, and each switch's prediction and whether it is on, in the order of
/// [`Feature::ALL`], beside what the processes a stop left running hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outlook {
    pub machine: Machine,
    pub vram_limit: Option<u64>,
    pub ram_limit: Option<u64>,
    pub predictions: [Prediction; 6],
    pub on: [bool; 6],
    pub recognition_apart: bool,
    /// [`left_running`].
    pub left_running: Load,
    pub after_stop: Load,
}

fn translation_load(weight: &str) -> Option<Load> {
    TRANSLATION_LOADS.iter().find(|(name, _)| *name == weight).map(|(_, load)| *load)
}

impl Outlook {
    /// What the gate reads of it.
    pub fn budget(&self) -> Budget {
        let switches = std::array::from_fn(|index| Switch { on: self.on[index], load: self.predictions[index].load });
        Budget { vram_limit: self.vram_limit, ram_limit: self.ram_limit, switches, recognition_apart: self.recognition_apart, left_running: self.left_running }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SettingValue;
    use serde_json::json;

    fn gpu(total: Option<u64>, integrated: bool) -> Gpu {
        Gpu { name: "GPU".into(), total, used: None, app: crate::gpu_memory::AppUsage::default(), app_shared: None, integrated }
    }

    /// An 8 GiB separate GPU beside an integrated one with 128 MiB of its own, and 32 GiB of RAM.
    fn machine() -> Machine {
        Machine::from_gpus(&[gpu(Some(128 * MIB), true), gpu(Some(8 * GIB), false), gpu(None, false)], Some(32 * GIB))
    }

    fn budget(on: [bool; 6], loads: [Load; 6]) -> Budget {
        let (vram_limit, ram_limit) = Budget::limits(machine(), 3);
        Budget { vram_limit, ram_limit, switches: std::array::from_fn(|i| Switch { on: on[i], load: loads[i] }), recognition_apart: false, left_running: Load::default() }
    }

    const ASR: Load = Load::mib(1007, 168);
    const TTS: Load = Load::mib(3055, 190);

    #[test]
    fn the_line_is_each_memory_less_the_deduction() {
        assert_eq!(machine(), Machine { gpu: Some(8 * GIB), ram: Some(32 * GIB) }, "the separate GPU, not the integrated one");
        assert_eq!(Budget::limits(machine(), 3), (Some(5 * GIB), Some(29 * GIB)));
        assert_eq!(Budget::limits(machine(), 0), (Some(8 * GIB), Some(32 * GIB)));
        // The default leaves 4 GiB, as the model warnings keep for VRChat (decided 2026-12-10).
        assert_eq!(crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB, 4);
        assert_eq!(Budget::limits(machine(), crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB), (Some(4 * GIB), Some(28 * GIB)));
        assert_eq!(Budget::limits(Machine { gpu: Some(2 * GIB), ram: None }, 3), (Some(0), None), "never below 0");
        assert_eq!(Machine::from_gpus(&[gpu(Some(128 * MIB), true), gpu(None, false)], Some(0)), Machine::default(), "no separate GPU and no RAM size: no line");
        assert_eq!(Machine::from_gpus(&[gpu(Some(6 * GIB), false), gpu(Some(12 * GIB), false)], None).gpu, Some(12 * GIB), "the GPU with the most memory");
    }

    #[test]
    fn an_integrated_gpu_has_no_line_whatever_memory_the_firmware_gives_it() {
        // An APU given 2 GiB of the main memory as its own: no line of 0 for it, and the models
        // count in the main memory.
        let apu = Machine::from_gpus(&[gpu(Some(2 * GIB), true)], Some(32 * GIB));
        assert_eq!(apu.gpu, None);
        assert_eq!(Budget::limits(apu, crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB), (None, Some(28 * GIB)));
        // Beside a separate GPU, the line is the separate GPU's even when the APU holds more.
        assert_eq!(Machine::from_gpus(&[gpu(Some(16 * GIB), true), gpu(Some(8 * GIB), false)], None).gpu, Some(8 * GIB));
        // A small separate GPU keeps its line, at 0 below the deduction.
        let small = Machine::from_gpus(&[gpu(Some(2 * GIB), false)], None);
        assert_eq!(Budget::limits(small, crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB), (Some(0), None));
        // A separate GPU under 1 GiB has no line either, so the models count in the main memory
        // rather than being held by a line of 0, as when the size alone told GPUs apart.
        let tiny = Machine::from_gpus(&[gpu(Some(512 << 20), false)], Some(32 * GIB));
        assert_eq!(Budget::limits(tiny, crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB), (None, Some(28 * GIB)));
    }

    #[test]
    fn the_main_memory_is_read_from_meminfo() {
        assert_eq!(meminfo_total("MemTotal:       32622180 kB\nMemFree:  1 kB\n"), Some(32_622_180 * 1024));
        assert_eq!(meminfo_total("MemFree: 1 kB\n"), None);
        assert_eq!(meminfo_total("MemTotal: lots kB\n"), None);
    }

    #[test]
    fn a_switch_that_would_pass_the_vram_line_is_held_with_the_total_and_the_line() {
        // Recognition and Irodori-TTS on: 4,062 MiB of the 5 GiB line. The voice changer's 1,341
        // MiB (CUDA) passes it; its 1,033 MiB (DirectML) does not.
        let on = [false, true, false, false, true, false];
        let held = over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_CUDA]));
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [Feature::Rvc]);
        assert_eq!(held[&Feature::Rvc], OverBudget { resource: Resource::Vram, predicted_bytes: (1007 + 3055 + 1341) * MIB, limit_bytes: 5 * GIB });
        assert!(over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_DIRECTML])).is_empty());
    }

    #[test]
    fn a_switch_on_is_never_held_and_one_without_vram_is_not_held_for_it() {
        // Everything heavy is on and already over the line: the switches on stay as they are,
        // and chat reading, which uses no VRAM, can still be turned on.
        let on = [false, true, false, false, true, true];
        let held = over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_CUDA]));
        assert!(held.is_empty(), "{held:?}");
    }

    #[test]
    fn mic_input_and_listening_share_their_server() {
        // Over the line with Mic input on: Listening adds nothing and is not held.
        let heavy = Load::mib(4500, 0);
        let on = [false, true, false, false, false, false];
        let held = over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, heavy, Load::default()]));
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [Feature::Tts]);
        // Off together, each adds the server once.
        let held = over_budget(&budget([false, false, false, false, true, false], [Load::default(), ASR, ASR, CHAT_READING, heavy, Load::default()]));
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [Feature::TranscriptionSend, Feature::TranscriptionReceive]);
        // Listening with a model of its own has a server of its own: it adds its model, and its
        // memory counts while it is on.
        // (Mic input on with 1,007 MiB; Listening's own model of 4,200 MiB passes the 5 GiB line.)
        let apart = Budget { recognition_apart: true, ..budget(on, [Load::default(), ASR, Load::mib(4200, 0), CHAT_READING, heavy, Load::default()]) };
        assert_eq!(over_budget(&apart).keys().copied().collect::<Vec<_>>(), [Feature::TranscriptionReceive, Feature::Tts]);
        let both = Budget { recognition_apart: true, ..budget([false, true, true, false, false, false], [Load::default(), ASR, Load::mib(715, 127), CHAT_READING, Load::mib(3500, 0), Load::default()]) };
        assert_eq!(over_budget(&both)[&Feature::Tts].predicted_bytes, (1007 + 715 + 3500) * MIB, "both servers count");
        // Only Listening uses the server (a cloud engine, the VAD of Listening's recorder on):
        // Mic input's zero is not taken for the server, and Listening's model counts.
        let one = Budget { recognition_apart: true, ..budget([false, true, false, false, true, false], [Load::default(), Load::default(), ASR, CHAT_READING, Load::mib(4200, 0), Load::default()]) };
        assert_eq!(over_budget(&one).keys().copied().collect::<Vec<_>>(), [Feature::TranscriptionReceive], "Listening adds its server");
        let on = Budget { recognition_apart: true, ..budget([false, true, true, false, false, false], [Load::default(), Load::default(), ASR, CHAT_READING, Load::mib(4200, 0), Load::default()]) };
        assert_eq!(over_budget(&on)[&Feature::Tts].predicted_bytes, (1007 + 4200) * MIB);
    }

    #[test]
    fn the_ram_line_holds_a_switch_with_main_memory_only() {
        let (vram_limit, _) = Budget::limits(machine(), 3);
        let small = Budget { vram_limit, ram_limit: Some(MIB * 1000), switches: std::array::from_fn(|i| Switch { on: i == 4, load: [Load::mib(0, 853), ASR, ASR, CHAT_READING, TTS, Load::default()][i] }), recognition_apart: false, left_running: Load::default() };
        let held = over_budget(&small);
        assert_eq!(held[&Feature::Translation], OverBudget { resource: Resource::Ram, predicted_bytes: (190 + 853) * MIB, limit_bytes: 1000 * MIB });
        assert_eq!(held.get(&Feature::Ocr), None, "190 + 56 MiB fits");
    }

    #[test]
    fn a_model_runs_where_its_device_says() {
        for device in ["auto", "gpu", "Vulkan1", ""] {
            assert_eq!(speech_placement(device, true), Placement::Gpu, "{device}");
            assert_eq!(speech_placement(device, false), Placement::Ram, "{device}: without a separate GPU, the CPU");
        }
        assert_eq!(speech_placement("cpu", true), Placement::Ram);
    }

    fn speech_servers(profiles: Value) -> SpeechServerSettings {
        astarot_speech_server::settings::normalize_settings(&json!({ "profiles": profiles })).unwrap()
    }

    #[test]
    fn the_loads_follow_the_saved_models_engines_and_devices() {
        let root = if cfg!(windows) { r"C:\Users\u\AppData\Local\ASTAROT\downloaded_models" } else { "/home/u/.local/share/astarot/downloaded_models" };
        let model = |id: &str, file: &str| Path::new(root).join(id).join("9db7da1").join(file).to_string_lossy().into_owned();
        let servers = speech_servers(json!({
            "japanese": { "model": model("irodori-v41-f16", "Irodori-TTS-866M-MF-v4.1-F16.gguf"), "device": "Vulkan1" },
            "asr": { "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf"), "device": "auto" },
        }));
        let realtime = RealtimeAsrSettings::from_stored(&json!({ "server": "bundled" }));
        let voice = VoiceSettings::read_fields(&json!({ "japanese_engine": "speechcpp", "japanese_server": "bundled", "multilingual_server": "external" })).unwrap();
        let direct = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "cuda" }));
        let engine = json!("SpeechCpp");
        let none = Running::default();
        let settings = Settings {
            models_root: Path::new(root),
            models_root_resolved: None,
            transcription_engine: &engine,
            vad: (false, false),
            realtime_sessions: (false, false),
            listening_server: None,
            realtime: &realtime,
            speech_servers: &servers,
            running: &none,
            voice: &voice,
            tts_roles: &["japanese"],
            spoken_roles: &[],
            tts_on: false,
            voicevox_on_gpu: true,
            voicevox_other_model: false,
            voicevox_asked: &[],
            direct: &direct,
            conversion: None,
            local_translation_weight: Some("nllb-200-distilled-600M-ct2-int8"),
            local_translation_off_cpu: false,
        };
        assert_eq!(loads(&settings, true), [Load::mib(0, 853), ASR, ASR, CHAT_READING, TTS, RVC_CUDA]);
        // Irodori-TTS v5 Small and v5 Small MF are measured too (2026-12-11).
        for (id, file, load) in [
            ("irodori-v5-q8", "Irodori-TTS-1.3B-v5-Q8_0.gguf", Load::mib(2888, 219)),
            ("irodori-v5-mf-q8", "Irodori-TTS-1.3B-MF-v5-Q8_0.gguf", Load::mib(3019, 204)),
        ] {
            let v5 = speech_servers(json!({ "japanese": { "model": model(id, file), "device": "Vulkan1" } }));
            assert_eq!(loads(&Settings { speech_servers: &v5, ..settings }, true)[4], load, "{id}");
        }
        // Without a separate GPU the speech models are held in the main memory, and the voice
        // changer, refused on the CPU, is not known.
        let cpu_only = loads(&settings, false);
        assert_eq!((cpu_only[1], cpu_only[4], cpu_only[5]), (ASR.in_ram(), TTS.in_ram(), Load::default()));
        // A model that is not measured, a cloud engine and the external servers count as nothing.
        let unmeasured = speech_servers(json!({ "japanese": { "model": model("irodori-v41-q8", "x.gguf") }, "asr": { "model": "/elsewhere/own.gguf" } }));
        let cloud = json!("Deepgram");
        let quiet = loads(&Settings { speech_servers: &unmeasured, transcription_engine: &cloud, local_translation_weight: None, ..settings }, true);
        assert_eq!(quiet[..2], [Load::default(), Load::default()]);
        // Under a cloud engine, a recorder whose VAD is on uses the bundled server and its model.
        let vad = loads(&Settings { transcription_engine: &cloud, vad: (true, false), ..settings }, true);
        assert_eq!(vad[1..3], [ASR, Load::default()]);
        // So does a source whose realtime session, started from Settings, listens through it.
        let session = loads(&Settings { transcription_engine: &cloud, realtime_sessions: (false, true), ..settings }, true);
        assert_eq!(session[1..3], [Load::default(), ASR]);
        let external = RealtimeAsrSettings::from_stored(&json!({ "server": "external" }));
        let session_elsewhere = loads(&Settings { transcription_engine: &cloud, realtime_sessions: (true, true), realtime: &external, ..settings }, true);
        assert_eq!(session_elsewhere[1..3], [Load::default(), Load::default()], "a session on an external server");
        assert_eq!(quiet[4], Load::default());
        let voicevox = VoiceSettings::read_fields(&json!({ "japanese_engine": "voicevox_core", "multilingual_server": "external" })).unwrap();
        assert_eq!(loads(&Settings { voice: &voicevox, ..settings }, true)[4], VOICEVOX_IN_APP);
        // In-app VOICEVOX set to the CPU (or on Linux) is held in the main memory.
        assert_eq!(loads(&Settings { voice: &voicevox, voicevox_on_gpu: false, ..settings }, true)[4], VOICEVOX_IN_APP.in_ram());
        // Text to speech that reads no Japanese starts no Japanese server, and counts none.
        assert_eq!(loads(&Settings { tts_roles: &["multilingual"], ..settings }, true)[4], Load::default());
        assert_eq!(loads(&Settings { tts_roles: &[], ..settings }, true)[4], Load::default());
        // Listening with a model of its own counts that model; one without shares Mic input's.
        let apart = speech_servers(json!({ "asr": {
            "model": model("qwen3-asr-06b-q8", "q.gguf"), "listening_model": model("reazonspeech-v2-q8", "r.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } }));
        assert_eq!(loads(&Settings { speech_servers: &apart, ..settings }, true)[1..3], [ASR, Load::mib(715, 127)]);
        let same = speech_servers(json!({ "asr": { "model": model("qwen3-asr-06b-q8", "q.gguf"), "listening_model": model("qwen3-asr-06b-q8", "q.gguf") } }));
        assert_eq!(loads(&Settings { speech_servers: &same, ..settings }, true)[1..3], [ASR, ASR]);
        // Listening's realtime session counts the server it listens through: a save of the
        // settings since does not move it. Its own model, taken away since, still runs on the GPU.
        let own = Running { servers: vec![(Profile::AsrListening, RunningServer { model: model("reazonspeech-v2-q8", "r.gguf"), on_cpu: false })], ..Running::default() };
        let taken_away = speech_servers(json!({ "asr": { "model": model("qwen3-asr-06b-q8", "q.gguf"), "device": "cpu" } }));
        let session = Settings { transcription_engine: &cloud, realtime_sessions: (false, true), speech_servers: &taken_away, running: &own, ..settings };
        assert_eq!(loads(&Settings { listening_server: Some(Profile::AsrListening), ..session }, true)[1..3], [Load::default(), Load::mib(715, 127)]);
        assert_eq!(loads(&session, true)[1..3], [Load::default(), ASR.in_ram()], "no session: as a start would run with the saved settings");
        // One on Mic input's server keeps it, though a model of its own is saved since.
        assert_eq!(loads(&Settings { speech_servers: &apart, listening_server: Some(Profile::Asr), ..settings }, true)[1..3], [ASR, ASR]);
        // The voice changer on Automatic is counted as CUDA, the larger; DirectML as itself.
        let automatic = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "auto" }));
        assert_eq!(loads(&Settings { direct: &automatic, ..settings }, true)[5], RVC_CUDA);
        let directml = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "directml" }));
        assert_eq!(loads(&Settings { direct: &directml, ..settings }, true)[5], RVC_DIRECTML);
    }

    /// The predictions shown before a switch is turned on (#1925) say what is not measured, so
    /// that a model counted as nothing is not shown as using nothing, and how hard each switch
    /// works the processor.
    #[test]
    fn a_prediction_says_whether_it_was_measured_and_how_hard_it_works_the_cpu() {
        let root = Path::new("downloaded_models");
        let model = |id: &str| root.join(id).join("rev").join("m.gguf").to_string_lossy().into_owned();
        let servers = speech_servers(json!({
            "japanese": { "model": model("irodori-v41-f16"), "device": "auto" },
            "multilingual": { "model": model("qwen3-tts-06b-q8"), "device": "auto" },
            "asr": { "model": model("qwen3-asr-06b-q8"), "device": "auto" },
        }));
        let realtime = RealtimeAsrSettings::from_stored(&json!({ "server": "bundled" }));
        let voice = VoiceSettings::read_fields(&json!({ "japanese_engine": "speechcpp", "japanese_server": "bundled", "multilingual_server": "bundled" })).unwrap();
        let rvc = |device: &str| DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": device }));
        let cuda = rvc("cuda");
        let engine = json!("SpeechCpp");
        let none = Running::default();
        let settings = Settings {
            models_root: Path::new(root),
            models_root_resolved: None,
            transcription_engine: &engine,
            vad: (false, false),
            realtime_sessions: (false, false),
            listening_server: None,
            realtime: &realtime,
            speech_servers: &servers,
            running: &none,
            voice: &voice,
            tts_roles: &["japanese"],
            spoken_roles: &[],
            tts_on: false,
            voicevox_on_gpu: true,
            voicevox_other_model: false,
            voicevox_asked: &[],
            direct: &cuda,
            conversion: None,
            local_translation_weight: Some("m2m100_418M-ct2-int8"),
            local_translation_off_cpu: false,
        };
        let measured = |load: Load, cpu: CpuLoad| Prediction { load, measured: true, cpu };
        let unmeasured = |load: Load, cpu: CpuLoad| Prediction { load, measured: false, cpu };
        assert_eq!(predictions(&settings, true), [
            measured(Load::mib(0, 674), CpuLoad::Medium),
            measured(ASR, CpuLoad::Light),
            measured(ASR, CpuLoad::Light),
            measured(CHAT_READING, CpuLoad::Medium),
            measured(TTS, CpuLoad::Light),
            measured(RVC_CUDA, CpuLoad::Medium),
        ]);
        // Without a separate GPU the speech models work on the CPU, and the voice changer's use
        // there is not measured.
        let cpu_only = predictions(&settings, false);
        assert_eq!((cpu_only[1], cpu_only[4], cpu_only[5]),
            (measured(ASR.in_ram(), CpuLoad::Heavy), measured(TTS.in_ram(), CpuLoad::Heavy), unmeasured(Load::default(), CpuLoad::Heavy)));
        // A second voice whose model is not measured keeps the first one's memory, as the gate
        // counts it, and says that it is not all.
        assert_eq!(predictions(&Settings { tts_roles: &["japanese", "multilingual"], ..settings }, true)[4], unmeasured(TTS, CpuLoad::Light));
        // The local translation on a GPU, or a weight that is not measured, is not measured; a
        // cloud translator loads nothing.
        assert_eq!(predictions(&Settings { local_translation_weight: None, local_translation_off_cpu: true, ..settings }, true)[0], unmeasured(Load::default(), CpuLoad::Light));
        assert_eq!(predictions(&Settings { local_translation_weight: Some("other-int8"), ..settings }, true)[0], unmeasured(Load::default(), CpuLoad::Medium));
        assert_eq!(predictions(&Settings { local_translation_weight: None, ..settings }, true)[0], Prediction::default());
        // The voice changer on the CPU, or a device it does not know, is not measured; one saved
        // as passthrough is refused by the switch and loads nothing.
        let on_cpu = rvc("cpu");
        assert_eq!(predictions(&Settings { direct: &on_cpu, ..settings }, true)[5], unmeasured(Load::default(), CpuLoad::Heavy));
        let passthrough = DirectSettings::from_stored(&json!({ "mode": "passthrough", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "cuda" }));
        assert_eq!(predictions(&Settings { direct: &passthrough, ..settings }, true)[5], Prediction::default());
        // In-app VOICEVOX on the CPU reads a sentence now and then.
        let voicevox = VoiceSettings::read_fields(&json!({ "japanese_engine": "voicevox_core", "multilingual_server": "external" })).unwrap();
        assert_eq!(predictions(&Settings { voice: &voicevox, voicevox_on_gpu: false, ..settings }, true)[4], measured(VOICEVOX_IN_APP.in_ram(), CpuLoad::Medium));
        // A cloud engine without the VAD leaves the recognition server off.
        let cloud = json!("Deepgram");
        assert_eq!(predictions(&Settings { transcription_engine: &cloud, ..settings }, true)[1..3], [Prediction::default(), Prediction::default()]);
        // The gate's loads are the predictions' memory, measured or not.
        assert_eq!(loads(&settings, false), cpu_only.map(|prediction| prediction.load));
    }

    #[test]
    fn a_model_is_found_by_the_folder_it_was_downloaded_to() {
        let path = |parts: &[&str]| parts.iter().collect::<std::path::PathBuf>().to_string_lossy().into_owned();
        let root = Path::new("state").join("downloaded_models");
        let downloaded = path(&["state", "downloaded_models", "qwen3-asr-06b-q8", "rev", "Qwen3-ASR-0.6B-Q8_0.gguf"]);
        let roots = [root.as_path()];
        assert_eq!(load_of(&downloaded, &roots, &ASR_LOADS), Some(ASR));
        assert_eq!(load_of("qwen3-asr-06b-q8.gguf", &roots, &ASR_LOADS), None, "a file name alone is not the folder");
        assert_eq!(load_of("", &roots, &ASR_LOADS), None);
        // A model of the user's own in a folder named as a measured one is not that model: it is
        // measured only in the folder its download made, the app's own.
        for elsewhere in [
            path(&["models", "qwen3-asr-06b-q8", "custom.gguf"]),
            path(&["state", "dl", "qwen3-asr-06b-q8", "rev", "Qwen3-ASR-0.6B-Q8_0.gguf"]),
            path(&["other", "downloaded_models", "qwen3-asr-06b-q8", "rev", "custom.gguf"]),
            path(&["downloaded_models", "qwen3-asr-06b-q8", "rev", "custom.gguf"]),
            path(&["state", "downloaded_models", "qwen3-asr-06b-q8", "custom.gguf"]),
            path(&["state", "downloaded_models", "qwen3-asr-06b-q8", "rev", "sub", "custom.gguf"]),
            path(&["state", "downloaded_models", "other", "qwen3-asr-06b-q8", "custom.gguf"]),
        ] {
            assert_eq!(load_of(&elsewhere, &roots, &ASR_LOADS), None, "{elsewhere}");
        }
    }

    /// A model that a start loaded by its resolved path is the model it was before the start
    /// (#1971): on Windows the resolved path has the `\\?\` prefix, and elsewhere it goes
    /// through no link, so the download folder is also matched as the OS resolves it.
    #[test]
    fn a_model_is_found_by_its_resolved_path_too() {
        let state = tempfile::tempdir().unwrap();
        let place = |state: &Path| {
            let folder = state.join(DOWNLOADED_MODELS).join("qwen3-asr-06b-q8").join("rev");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("Qwen3-ASR-0.6B-Q8_0.gguf"), b"GGUF").unwrap();
            folder.join("Qwen3-ASR-0.6B-Q8_0.gguf")
        };
        let found = |state: &Path, file: &Path| {
            let root = state.join(DOWNLOADED_MODELS);
            let resolved = resolved(&root);
            let roots = [root.as_path(), resolved.as_deref().unwrap_or(&root)];
            let written = load_of(&file.to_string_lossy(), &roots, &ASR_LOADS);
            let loaded = load_of(&std::fs::canonicalize(file).unwrap().to_string_lossy(), &roots, &ASR_LOADS);
            (written, loaded)
        };
        let file = place(state.path());
        assert_eq!(found(state.path(), &file), (Some(ASR), Some(ASR)));
        // A state folder reached through a link, as a home folder that is one.
        #[cfg(unix)]
        {
            let link = state.path().join("link");
            std::os::unix::fs::symlink(state.path(), &link).unwrap();
            let file = link.join(DOWNLOADED_MODELS).join("qwen3-asr-06b-q8").join("rev").join("Qwen3-ASR-0.6B-Q8_0.gguf");
            assert_ne!(std::fs::canonicalize(&file).unwrap(), file);
            assert_eq!(found(&link, &file), (Some(ASR), Some(ASR)));
            let root = link.join(DOWNLOADED_MODELS);
            let loaded = std::fs::canonicalize(&file).unwrap().to_string_lossy().into_owned();
            assert_eq!(load_of(&loaded, &[root.as_path()], &ASR_LOADS), None, "the written folder alone misses it");
        }
        assert_eq!(resolved(&state.path().join("missing")), None, "a folder not made yet is written as it is");
    }

    /// The settings of the tests below: Irodori-TTS read by the bundled server, speech
    /// recognition, the voice changer with CUDA, every model downloaded and measured.
    struct Saved {
        servers: SpeechServerSettings,
        realtime: RealtimeAsrSettings,
        voice: VoiceSettings,
        direct: DirectSettings,
        engine: Value,
    }

    fn downloaded(id: &str) -> String {
        Path::new("downloaded_models").join(id).join("rev").join("m.gguf").to_string_lossy().into_owned()
    }

    impl Saved {
        fn new() -> Self {
            Self {
                servers: speech_servers(json!({
                    "japanese": { "model": downloaded("irodori-v41-f16"), "device": "auto" },
                    "multilingual": { "model": downloaded("irodori-v41-f16"), "device": "auto" },
                    "asr": { "model": downloaded("qwen3-asr-06b-q8"), "vad_model": downloaded("silero-vad-v62"), "device": "auto" },
                })),
                realtime: RealtimeAsrSettings::from_stored(&json!({ "server": "bundled" })),
                voice: VoiceSettings::read_fields(&json!({ "japanese_engine": "speechcpp", "japanese_server": "bundled", "multilingual_server": "external" })).unwrap(),
                direct: DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "cuda" })),
                engine: json!("SpeechCpp"),
            }
        }

        fn settings<'a>(&'a self, running: &'a Running) -> Settings<'a> {
            Settings {
                models_root: Path::new(DOWNLOADED_MODELS),
                models_root_resolved: None,
                transcription_engine: &self.engine,
                vad: (false, false),
                realtime_sessions: (false, false),
                listening_server: None,
                realtime: &self.realtime,
                speech_servers: &self.servers,
                running,
                voice: &self.voice,
                tts_roles: &["japanese"],
                spoken_roles: &[],
                tts_on: false,
                voicevox_on_gpu: false,
                voicevox_other_model: false,
                voicevox_asked: &[],
                direct: &self.direct,
                conversion: None,
                local_translation_weight: None,
                local_translation_off_cpu: false,
            }
        }
    }

    fn server(id: &str, on_cpu: bool) -> RunningServer {
        RunningServer { model: downloaded(id), on_cpu }
    }

    /// A server that runs counts where its start placed it (#1971): one that fell back to the CPU
    /// is in the main memory, whatever its device says. A start not made yet is placed by the
    /// saved device, and `auto` on the CPU when the latest `auto` start of this run went there.
    #[test]
    fn a_server_that_runs_counts_where_its_start_placed_it() {
        let saved = Saved::new();
        let none = Running::default();
        assert_eq!(loads(&saved.settings(&none), true)[4], TTS, "auto with a separate GPU: on it");
        let fell_back = Running { servers: vec![(Profile::Japanese, server("irodori-v41-f16", true))], ..Running::default() };
        assert_eq!(predictions(&saved.settings(&fell_back), true)[4], Prediction { load: TTS.in_ram(), measured: true, cpu: CpuLoad::Heavy });
        let on_gpu = Running { servers: vec![(Profile::Japanese, server("irodori-v41-f16", false))], ..Running::default() };
        assert_eq!(loads(&saved.settings(&on_gpu), true)[4], TTS);
        assert_eq!(loads(&saved.settings(&on_gpu), false)[4], TTS.in_ram(), "without a separate GPU, the main memory");
        // The recognition server too, and Listening's own.
        let asr = Running { servers: vec![(Profile::Asr, server("qwen3-asr-06b-q8", true))], ..Running::default() };
        assert_eq!(loads(&saved.settings(&asr), true)[1..3], [ASR.in_ram(), ASR.in_ram()]);
        // Not started yet: `auto` goes to the CPU when the latest `auto` start of this run did.
        let known = Running { auto_on_cpu: true, ..Running::default() };
        assert_eq!(loads(&saved.settings(&known), true)[4], TTS.in_ram());
        let named = speech_servers(json!({ "japanese": { "model": downloaded("irodori-v41-f16"), "device": "Vulkan0" } }));
        assert_eq!(loads(&Settings { speech_servers: &named, ..saved.settings(&known) }, true)[4], TTS, "a GPU by name is not `auto`");
    }

    /// A server that runs counts with the model its start loaded by the resolved path, under the
    /// download folder as the OS resolves it (#1971).
    #[test]
    fn a_server_that_runs_counts_its_model_by_the_resolved_folder() {
        let saved = Saved::new();
        let resolved = Path::new("resolved").join(DOWNLOADED_MODELS);
        let model = resolved.join("irodori-v41-f16").join("rev").join("m.gguf").to_string_lossy().into_owned();
        let running = Running { servers: vec![(Profile::Japanese, RunningServer { model, on_cpu: false })], ..Running::default() };
        assert_eq!(loads(&Settings { models_root_resolved: Some(&resolved), ..saved.settings(&running) }, true)[4], TTS);
        assert_eq!(loads(&saved.settings(&running), true)[4], Load::default(), "outside the folder as written");
    }

    /// A server that runs counts with the model its start loaded, not the one saved since.
    #[test]
    fn a_server_that_runs_counts_the_model_it_loaded() {
        let saved = Saved::new();
        let other = Running { servers: vec![(Profile::Japanese, server("irodori-v41-q8", false))], ..Running::default() };
        assert_eq!(predictions(&saved.settings(&other), true)[4], Prediction { load: Load::default(), measured: false, cpu: CpuLoad::Light });
    }

    /// Text to speech that is on counts what it holds until it is released (#1971): the
    /// settings saved since (another server, another engine) and the tab (no role) do not take it
    /// away, and what does not run is not counted. While it is off, what a start would read in.
    #[test]
    fn text_to_speech_that_is_on_counts_what_runs() {
        let saved = Saved::new();
        let irodori = Running { servers: vec![(Profile::Japanese, server("irodori-v41-f16", false))], ..Running::default() };
        // On, with the Japanese server running: counted, whatever the settings say now.
        let external = VoiceSettings::read_fields(&json!({ "japanese_engine": "speechcpp", "japanese_server": "external", "multilingual_server": "external" })).unwrap();
        let voicevox = VoiceSettings::read_fields(&json!({ "japanese_engine": "voicevox_core", "multilingual_server": "external" })).unwrap();
        for voice in [&saved.voice, &external, &voicevox] {
            let held = Settings { voice, tts_roles: &[], tts_on: true, ..saved.settings(&irodori) };
            assert_eq!(loads(&held, true)[4], TTS, "{voice:?}");
        }
        // On, with nothing running (a tab changed to Japanese): nothing to count.
        let none = Running::default();
        assert_eq!(loads(&Settings { tts_roles: &[], tts_on: true, ..saved.settings(&none) }, true)[4], Load::default());
        // Off, the same server running: counted only for a role its start reads in.
        assert_eq!(loads(&saved.settings(&irodori), true)[4], TTS);
        assert_eq!(loads(&Settings { tts_roles: &["multilingual"], ..saved.settings(&irodori) }, true)[4], Load::default());
        assert_eq!(loads(&Settings { voice: &external, ..saved.settings(&irodori) }, true)[4], Load::default(), "a start reads Japanese from the external server");
        // Starting: the roles its start reads in, and what runs besides.
        let multilingual = Running { servers: vec![(Profile::Multilingual, server("irodori-v41-f16", false))], ..Running::default() };
        assert_eq!(loads(&Settings { tts_on: true, ..saved.settings(&multilingual) }, true)[4], Load::mib(2 * 3055, 2 * 190));
    }

    /// In-app VOICEVOX counts where its worker runs while it runs, and where it is saved to run
    /// before (#1971): the worker is replaced only at the next message, or a start, which then
    /// counts on the saved device too.
    #[test]
    fn in_app_voicevox_counts_where_its_worker_runs() {
        let saved = Saved::new();
        let voicevox = VoiceSettings::read_fields(&json!({ "japanese_engine": "voicevox_core", "multilingual_server": "external" })).unwrap();
        let none = Running::default();
        let read = |running: &Running, on_gpu: bool, tts_on: bool, roles: &'static [&'static str]| {
            loads(&Settings { voice: &voicevox, voicevox_on_gpu: on_gpu, tts_on, tts_roles: roles, ..saved.settings(running) }, true)[4]
        };
        let spoken = |running: &Running, on_gpu: bool, roles: &'static [&'static str]| {
            loads(&Settings { voice: &voicevox, voicevox_on_gpu: on_gpu, tts_on: true, tts_roles: &[], spoken_roles: roles, ..saved.settings(running) }, true)[4]
        };
        assert_eq!(read(&none, false, false, &["japanese"]), VOICEVOX_IN_APP.in_ram(), "not started: as saved");
        assert_eq!(read(&none, true, false, &["japanese"]), VOICEVOX_IN_APP);
        let worker = |on_gpu: bool, asked_gpu: bool| Running { voicevox: Some(VoicevoxWorker { on_gpu, asked_gpu }), ..Running::default() };
        let (on_gpu, on_cpu) = (worker(true, true), worker(false, false));
        assert_eq!(read(&on_gpu, false, true, &[]), VOICEVOX_IN_APP, "saved to the CPU since: still on the GPU");
        assert_eq!(read(&on_cpu, true, true, &[]), VOICEVOX_IN_APP.in_ram());
        // Off, a worker that runs (one a start under way has started) counts for a start that
        // reads Japanese with it, and the start replaces one saved to another device since.
        assert_eq!(read(&on_gpu, true, false, &["japanese"]), VOICEVOX_IN_APP);
        assert_eq!(read(&on_gpu, false, false, &["japanese"]), VOICEVOX_IN_APP.add(VOICEVOX_IN_APP.in_ram()));
        assert_eq!(read(&on_gpu, false, false, &["multilingual"]), Load::default());
        // On, with no worker yet (the engine chosen since the start): the next message read in
        // Japanese starts it on the saved device, so it counts there; one read in another language
        // starts nothing.
        assert_eq!(spoken(&none, true, &["japanese"]), VOICEVOX_IN_APP);
        assert_eq!(spoken(&none, false, &["japanese"]), VOICEVOX_IN_APP.in_ram());
        assert_eq!(spoken(&none, true, &["multilingual"]), Load::default());
        // On, with a worker on the CPU and the GPU saved since: the worker that runs, and the GPU
        // the next message read in Japanese moves it to.
        assert_eq!(spoken(&on_cpu, false, &["japanese"]), VOICEVOX_IN_APP.in_ram());
        assert_eq!(spoken(&on_cpu, true, &["japanese"]), VOICEVOX_IN_APP.in_ram().add(VOICEVOX_IN_APP), "the worker that runs, and where the next message moves it");
        assert_eq!(spoken(&on_cpu, true, &["multilingual"]), VOICEVOX_IN_APP.in_ram(), "a message in another language replaces nothing");
        // A worker asked for the GPU that runs on the CPU is kept by a message on the GPU, unless
        // the message reads a voice of another voice model: it starts the worker again on the GPU.
        assert_eq!(spoken(&worker(false, true), true, &["japanese"]), VOICEVOX_IN_APP.in_ram());
        let other_voice = |running: &Running, tts_on: bool, roles: &'static [&'static str]| {
            let (tts_roles, spoken_roles) = if tts_on { (&[][..], roles) } else { (roles, &[][..]) };
            let settings = Settings { voice: &voicevox, voicevox_on_gpu: true, voicevox_other_model: true, tts_on, tts_roles, spoken_roles, ..saved.settings(running) };
            loads(&settings, true)[4]
        };
        assert_eq!(other_voice(&worker(false, true), true, &["japanese"]), VOICEVOX_IN_APP.in_ram().add(VOICEVOX_IN_APP));
        assert_eq!(other_voice(&worker(false, true), false, &["japanese"]), VOICEVOX_IN_APP.in_ram().add(VOICEVOX_IN_APP), "a start too");
        assert_eq!(other_voice(&on_gpu, true, &["japanese"]), VOICEVOX_IN_APP, "the same memory: the worker is ended before");
        assert_eq!(other_voice(&worker(false, true), true, &["multilingual"]), VOICEVOX_IN_APP.in_ram(), "no message read in Japanese");
        // Without a separate GPU both devices are the main memory: the worker counts once.
        let without_gpu = loads(&Settings { voice: &voicevox, voicevox_on_gpu: true, tts_on: true, tts_roles: &[], spoken_roles: &["japanese"], ..saved.settings(&on_cpu) }, false)[4];
        assert_eq!(without_gpu, VOICEVOX_IN_APP.in_ram());
        // On, after a change to a tab that does not read Japanese: chat accepted in Japanese
        // before still asks for the device it was accepted with, and replaces a worker asked for
        // another one, or starts one.
        let queued_reads = |running: &Running, asked: &[VoicevoxRead], gpu_present: bool| {
            let settings = Settings { voice: &voicevox, voicevox_on_gpu: true, tts_on: true, tts_roles: &[], spoken_roles: &["multilingual"], voicevox_asked: asked, ..saved.settings(running) };
            loads(&settings, gpu_present)[4]
        };
        let queued = |running: &Running, asked: &[bool], gpu_present: bool| {
            let reads: Vec<VoicevoxRead> = asked.iter().map(|&gpu| VoicevoxRead { gpu, other_model: false }).collect();
            queued_reads(running, &reads, gpu_present)
        };
        assert_eq!(queued(&on_cpu, &[], true), VOICEVOX_IN_APP.in_ram(), "nothing in Japanese to read: the worker only");
        assert_eq!(queued(&on_cpu, &[true], true), VOICEVOX_IN_APP.in_ram().add(VOICEVOX_IN_APP), "the worker, and the GPU a queued message moves it to");
        assert_eq!(queued(&on_cpu, &[false], true), VOICEVOX_IN_APP.in_ram());
        assert_eq!(queued(&worker(false, true), &[true], true), VOICEVOX_IN_APP.in_ram(), "kept by a message on the device it asked for");
        assert_eq!(queued(&none, &[true], true), VOICEVOX_IN_APP, "no worker: the queued message starts one");
        assert_eq!(queued(&none, &[true, false], true), VOICEVOX_IN_APP.add(VOICEVOX_IN_APP.in_ram()), "each memory once");
        assert_eq!(queued(&on_cpu, &[true], false), VOICEVOX_IN_APP.in_ram(), "without a separate GPU: once");
        // A queued message that reads a voice of another voice model starts the worker again.
        let other_model = VoicevoxRead { gpu: true, other_model: true };
        assert_eq!(queued_reads(&worker(false, true), &[other_model], true), VOICEVOX_IN_APP.in_ram().add(VOICEVOX_IN_APP), "the GPU it asks for again");
        assert_eq!(queued_reads(&on_gpu, &[other_model], true), VOICEVOX_IN_APP, "the same memory: once");
        assert_eq!(queued_reads(&worker(false, true), &[other_model], false), VOICEVOX_IN_APP.in_ram(), "without a separate GPU: once");
        // Off: turning it off empties the queue and ends the worker that runs; what a message
        // still reads meanwhile counts as nothing, as a switch that is off does.
        let off = Settings { voice: &voicevox, tts_roles: &[], voicevox_asked: &[VoicevoxRead { gpu: true, other_model: true }], ..saved.settings(&on_cpu) };
        assert_eq!(loads(&off, true)[4], Load::default());
        assert_eq!(loads(&Settings { running: &none, ..off }, true)[4], Load::default(), "no worker: nothing to start");
    }

    /// A process of in-app VOICEVOX's worker that a stop left running (#2136) holds its voice
    /// model where it computes until it ends: it is in use whatever the switches say, so a switch
    /// that would pass a line beside it is held, and it adds to no switch.
    #[test]
    fn a_process_a_stop_left_running_counts_whatever_the_switches_say() {
        let left = |on_gpu: &[bool]| Running { voicevox_left: on_gpu.iter().map(|&on_gpu| VoicevoxLeft { on_gpu }).collect(), ..Running::default() };
        assert_eq!(left_running(&Running::default(), true), Load::default());
        assert_eq!(left_running(&left(&[true]), true), VOICEVOX_IN_APP, "on the separate GPU");
        assert_eq!(left_running(&left(&[true]), false), VOICEVOX_IN_APP.in_ram(), "without one, in the main memory");
        assert_eq!(left_running(&left(&[false]), true), VOICEVOX_IN_APP.in_ram());
        assert_eq!(left_running(&left(&[true, false, true]), true), VOICEVOX_IN_APP.add(VOICEVOX_IN_APP.in_ram()).add(VOICEVOX_IN_APP), "each process");
        // Every switch off, text to speech with 5,000 MiB: it fits the 5 GiB line alone, and not
        // beside a process left running on the GPU.
        let heavy = Load::mib(5000, 0);
        let off = budget([false; 6], [Load::default(), ASR, ASR, CHAT_READING, heavy, RVC_DIRECTML]);
        assert!(over_budget(&off).is_empty());
        let beside = Budget { left_running: left_running(&left(&[true]), true), ..off };
        assert_eq!(beside.in_use(), VOICEVOX_IN_APP);
        assert_eq!(over_budget(&beside).keys().copied().collect::<Vec<_>>(), [Feature::Tts]);
        assert_eq!(over_budget(&beside)[&Feature::Tts], OverBudget { resource: Resource::Vram, predicted_bytes: (162 + 5000) * MIB, limit_bytes: 5 * GIB });
        assert_eq!(beside.added(Feature::Tts), heavy, "it adds to no switch");
        // One left running in the main memory holds nothing for the VRAM.
        assert!(over_budget(&Budget { left_running: left_running(&left(&[false]), true), ..off }).is_empty());
        // Beside the switches on.
        let tts_on = budget([false, false, false, false, true, false], [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_DIRECTML]);
        assert_eq!(Budget { left_running: VOICEVOX_IN_APP, ..tts_on }.in_use(), TTS.add(VOICEVOX_IN_APP));
    }

    /// The voice changer counts a conversion that runs by the device its start took, and one not
    /// started by the saved one (#1971). DirectML asked for without a separate GPU runs on the
    /// integrated one, in the main memory.
    #[test]
    fn the_voice_changer_counts_the_device_its_start_took() {
        let saved = Saved::new();
        let none = Running::default();
        assert_eq!(loads(&saved.settings(&none), true)[5], RVC_CUDA);
        let directml = Conversion { rvc: true, device: "directml".into() };
        assert_eq!(loads(&Settings { conversion: Some(&directml), ..saved.settings(&none) }, true)[5], RVC_DIRECTML);
        assert_eq!(predictions(&Settings { conversion: Some(&directml), ..saved.settings(&none) }, false)[5], Prediction { load: RVC_DIRECTML.in_ram(), measured: true, cpu: CpuLoad::Medium });
        let other = Conversion { rvc: false, device: "cuda".into() };
        assert_eq!(predictions(&Settings { conversion: Some(&other), ..saved.settings(&none) }, true)[5], Prediction::default(), "not RVC: nothing it loads");
        // Not started: the saved device, DirectML without a separate GPU in the main memory too.
        let saved_directml = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "directml" }));
        assert_eq!(loads(&Settings { direct: &saved_directml, ..saved.settings(&none) }, false)[5], RVC_DIRECTML.in_ram());
        let automatic = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "auto" }));
        assert_eq!(predictions(&Settings { direct: &automatic, ..saved.settings(&none) }, false)[5].measured, false, "Automatic leaves an integrated GPU for the CPU");
    }

    /// A switch counts as on from the moment its start is taken (#1971), not only once its model
    /// has loaded, until the start ends: another switch pressed meanwhile is judged with it.
    #[test]
    fn a_start_under_way_counts_as_its_switch_on() {
        let dir = tempfile::tempdir().unwrap();
        let core = super::super::test_support::core_on(dir.path(), machine());
        let on = || super::super::test_support::resource_outlook(&core).on;
        assert_eq!(on(), [false; 6]);
        let first = core.budget_start(Feature::Rvc);
        let second = core.budget_start(Feature::Rvc);
        assert_eq!(on()[5], true);
        drop(first);
        assert_eq!(on()[5], true, "one start is still under way");
        drop(second);
        assert_eq!(on()[5], false);
        for (index, feature) in Feature::ALL.into_iter().enumerate().filter(|(_, feature)| *feature != Feature::Tts) {
            let _start = core.budget_start(feature);
            assert_eq!(on().map(|on| on as u8), std::array::from_fn(|each| u8::from(each == index)), "{feature:?}");
        }
        // A start of a realtime session counts its switch on, and the session as listening
        // through the bundled server whatever the engine, until it ends.
        assert!(!core.realtime_session_counted(Source::Speaker));
        let realtime = core.budget_realtime_start(Source::Speaker);
        assert_eq!(on(), [false, false, true, false, false, false]);
        assert!(core.realtime_session_counted(Source::Speaker) && !core.realtime_session_counted(Source::Mic));
        let _switch = core.budget_start(Feature::TranscriptionReceive);
        drop(realtime);
        assert!(!core.realtime_session_counted(Source::Speaker), "a start of the switch alone is not a session");
        assert_eq!(on()[2], true);
    }
}
