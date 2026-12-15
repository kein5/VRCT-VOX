//! Inputs and outputs: where the user's voice and chat go with the current settings, how long
//! each step of the latest message took, and how much GPU memory the app holds.
//!
//! The rules are the shipping app's (`ioFlow.ts`, `flowText.ts`, `gpuMemory.ts`):
//!
//! - The route map comes from `/get/data/io_flow`, read every second while the section is open:
//!   two lanes (the user's voice, typed chat), each output on or off, and why when off.
//! - Each of the user's own messages arrives as a trace on `/run/io_trace`, a line the core sends
//!   by itself: the ms from a named origin to each stage and output. Speech that starts later
//!   sends the same id again, which replaces the earlier copy. The last 20 are kept.
//! - The GPUs' memory comes from `/get/data/gpu_memory`, read every 2 seconds and only while the
//!   section is open: the core measures it only when asked.
//!
//! The project editor shares these readings. Only Apply and Stop interrupt a running project.

use astarot_core::controller::messages::plan::{Project, files};
use astarot_core::controller::resource_budget::{CpuLoad, Outlook};
use crate::realtime::RealtimeController;
use std::time::{Duration, Instant};

use astarot_i18n::keys::io_flow as text;
use astarot_i18n::{errors, tr};
use serde_json::Value;

use crate::core_link::project::{ProjectStop, StopProgress};
use crate::core_link::{CoreLink, RequestSlot, endpoint};

/// How often the route map is read while the section is open.
pub const FLOW_EVERY: Duration = Duration::from_millis(1000);
/// How often the GPUs' memory is read while the section is open.
pub const GPU_EVERY: Duration = Duration::from_millis(2000);
/// How many traces are kept, newest last.
pub const TRACE_KEEP: usize = 20;
/// A reading of the GPUs' memory older than this was taken before the section was opened again.
const STALE_MS: u64 = 5000;
/// A GPU with less memory of its own than this counts as integrated, working in system memory,
/// in an answer that does not say whether it is (the core says, from what the driver reports).
const INTEGRATED_BELOW: u64 = 1024 * 1024 * 1024;
/// The stages before any output, in the order they happen.
const STAGES: [&str; 4] = ["recognition", "wait", "translate", "deliver"];
/// The parts of the app's GPU memory, in the order they are said.
const PARTS: [&str; 3] = ["speech", "conversion", "other"];
/// The states of an output a message did not reach.
const NOT_REACHED: [&str; 5] = ["off", "superseded", "failed", "not_spoken", "queued"];
const ENDPOINT_TRACE: &str = "/run/io_trace";

/// One of the two inputs the flow follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Voice,
    Chat,
}

impl Input {
    pub const ALL: [Self; 2] = [Self::Voice, Self::Chat];

    fn id(self) -> &'static str {
        match self {
            Self::Voice => "voice",
            Self::Chat => "chat",
        }
    }

    fn name(self) -> String {
        match self {
            Self::Voice => text::VOICE.to_string(),
            Self::Chat => text::CHAT.to_string(),
        }
    }
}

/// How a duration is written everywhere in the flow.
pub fn format_ms(ms: Option<u64>) -> String {
    // i18n-exempt: a unit, written the same in every language
    ms.map_or_else(|| "—".to_owned(), |ms| format!("{ms} ms"))
}

/// Sizes as people read them: GB with one decimal from 1 GB, else whole MB.
pub fn format_bytes(bytes: Option<u64>) -> String {
    match bytes {
        None => "—".to_owned(),
        // i18n-exempt: units, written the same in every language
        Some(bytes) if bytes >= INTEGRATED_BELOW => format!("{:.1} GB", bytes as f64 / INTEGRATED_BELOW as f64),
        Some(bytes) => format!("{} MB", (bytes as f64 / (1024.0 * 1024.0)).round()),
    }
}

/// The middle of the durations given, or none of none.
pub fn median(values: &[u64]) -> Option<u64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied()
}

/// What a trace says of one output.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Reached {
    state: String,
    at: Option<u64>,
    converted: bool,
    conversion: Option<u64>,
    synthesis: Option<u64>,
}

impl Reached {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let value = value?.as_object()?;
        let ms = |name: &str| value.get(name).and_then(Value::as_u64);
        Some(Self {
            state: value.get("state").and_then(Value::as_str).unwrap_or_default().to_owned(),
            at: ms("at_ms"),
            converted: value.get("converted").and_then(Value::as_bool) == Some(true),
            conversion: ms("conversion_ms"),
            synthesis: ms("synthesis_ms"),
        })
    }
}

/// One row of a trace's times: what was measured and how long it took, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRow {
    pub label: String,
    pub value: String,
}

/// One of the user's messages, with the ms from its origin to each stage and output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    id: String,
    input: Input,
    text: String,
    origin: Option<String>,
    stages: [Option<u64>; 4],
    chatbox: Option<Reached>,
    speech: Option<Reached>,
}

impl Trace {
    /// A trace as the core sends it, or none when it is not one.
    pub fn parse(value: &Value) -> Option<Self> {
        let input = match value.get("input").and_then(Value::as_str)? {
            "voice" => Input::Voice,
            "chat" => Input::Chat,
            _ => return None,
        };
        let stages = value.get("stages")?.as_object()?;
        let outputs = value.get("outputs")?.as_object()?;
        Some(Self {
            id: value.get("id")?.as_str()?.to_owned(),
            input,
            text: value.get("text").and_then(Value::as_str).unwrap_or_default().to_owned(),
            origin: value.get("origin").and_then(Value::as_str).map(str::to_owned),
            stages: STAGES.map(|stage| stages.get(stage).and_then(Value::as_u64)),
            chatbox: Reached::parse(outputs.get("chatbox")),
            speech: Reached::parse(outputs.get("speech")),
        })
    }

    /// The stages measured, as consecutive parts from the origin: which, its start, its length.
    fn segments(&self) -> Vec<(&'static str, u64, u64)> {
        let mut at = 0;
        let mut segments = Vec::new();
        for (stage, ms) in STAGES.into_iter().zip(self.stages) {
            if let Some(ms) = ms {
                segments.push((stage, at, ms));
                at += ms;
            }
        }
        segments
    }

    /// When the chatbox was reached.
    fn chatbox_at(&self) -> Option<u64> {
        self.chatbox.as_ref().filter(|chatbox| chatbox.state == "sent").and_then(|chatbox| chatbox.at)
    }

    /// When speech began: its first sound, how much of the way was the synthesis, and the voice
    /// changer's round trip where the speech went through it. The round trip is a guide: the
    /// recent median, not this message's own.
    fn speech_at(&self) -> Option<(u64, Option<u64>, Option<u64>)> {
        let speech = self.speech.as_ref().filter(|speech| speech.state == "playing")?;
        let at = speech.at?;
        Some((at, speech.synthesis.map(|ms| ms.min(at)), speech.conversion.filter(|_| speech.converted)))
    }

    /// The time until the last output was reached, or the stages' end when nothing went out.
    pub fn total(&self) -> Option<u64> {
        let stages = self.segments().last().map(|(_, start, ms)| start + ms);
        let speech = self.speech_at().map(|(at, _, conversion)| at + conversion.unwrap_or(0));
        [stages, self.chatbox_at(), speech].into_iter().flatten().max()
    }

    /// The times of the message: the stages one after another, then each output's arrival, then
    /// the outputs it did not reach, which say why.
    pub fn rows(&self) -> Vec<FlowRow> {
        let mut rows: Vec<FlowRow> = self
            .segments()
            .into_iter()
            .map(|(stage, _, ms)| FlowRow { label: word("io_flow.stage", stage), value: format_ms(Some(ms)) })
            .collect();
        if let Some(at) = self.chatbox_at() {
            rows.push(FlowRow { label: text::output_short::CHATBOX.to_string(), value: format_ms(Some(at)) });
        }
        if let Some((at, synthesis, conversion)) = self.speech_at() {
            if let Some(synthesis) = synthesis {
                rows.push(FlowRow { label: text::SYNTHESIS.to_string(), value: format_ms(Some(synthesis)) });
            }
            rows.push(FlowRow { label: text::output_short::SPEECH.to_string(), value: format_ms(Some(at)) });
            if let Some(conversion) = conversion {
                rows.push(FlowRow { label: text::CONVERSION_GUIDE.to_string(), value: format_ms(Some(conversion)) });
            }
        }
        for (label, output) in [(text::output_short::CHATBOX, &self.chatbox), (text::output_short::SPEECH, &self.speech)] {
            if let Some(state) = output.as_ref().map(|output| output.state.as_str()).filter(|state| NOT_REACHED.contains(state)) {
                rows.push(FlowRow { label: label.to_string(), value: word("io_flow.state", state) });
            }
        }
        rows
    }
}

/// Keeps a trace, newest last. One that comes again (its speech started) replaces its earlier
/// copy in place.
pub fn merge_trace(traces: &mut Vec<Trace>, trace: Trace) {
    match traces.iter_mut().find(|kept| kept.id == trace.id) {
        Some(kept) => *kept = trace,
        None => traces.push(trace),
    }
    if traces.len() > TRACE_KEEP {
        traces.drain(..traces.len() - TRACE_KEEP);
    }
}

/// An output of a lane that is in use: its name and what it carries now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedOutput {
    pub name: String,
    pub detail: String,
}

/// One input, as the section shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneView {
    pub name: String,
    /// Said in place of the outputs' use while the input itself is off.
    pub note: Option<String>,
    pub used: Vec<UsedOutput>,
    /// The outputs not in use, one line for each reason.
    pub unused: Vec<String>,
    /// The latest message of this input, and where its times are counted from.
    pub latest: Option<String>,
    pub origin: Option<String>,
    pub rows: Vec<FlowRow>,
    pub total: Option<String>,
    /// The median of the totals kept, when more than one message was measured.
    pub median: Option<String>,
}

/// The memory of one GPU, in words.
#[derive(Debug, Clone, PartialEq)]
pub struct GpuRow {
    pub name: String,
    /// What the app uses of it, and which of its parts uses how much.
    pub app: String,
    pub parts: Vec<String>,
    /// The whole GPU's use; none for an integrated GPU, which works in system memory.
    pub whole: Option<String>,
    /// The app's share of the GPU's own memory, 0 to 1.
    pub share: Option<f32>,
}

/// What the section shows of the GPUs' memory.
#[derive(Debug, Clone, PartialEq)]
pub enum GpuView {
    /// Not read, or nothing to show: said in words.
    Words(String),
    Rows(Vec<GpuRow>),
}

/// Everything the section shows.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowView {
    pub projects: Option<Projects>,
    /// Empty until the route map has been read.
    pub lanes: Vec<LaneView>,
    /// The voice changer's recent round trip, while it runs.
    pub round_trip: Option<String>,
    pub gpu: GpuView,
}

fn word(list: &str, name: &str) -> String {
    errors::key_in(list, name).filter(|key| key.variables().is_empty()).map_or_else(|| name.to_owned(), |key| key.to_string())
}

/// What an output of the route map does now.
fn output_detail(row: &Value) -> String {
    let named = |name: &str| row.get(name).and_then(Value::as_str).filter(|value| !value.is_empty());
    match row.get("id").and_then(Value::as_str) {
        Some("chatbox") => named("content").map_or_else(|| text::USED.to_string(), |content| word("io_flow.content", content)),
        Some("speech") => {
            let parts = [
                named("content").map(|content| word("io_flow.chat_speech", content)),
                named("language").map(|language| tr!(text::SPEECH_LANGUAGE, language = language).to_string()),
                named("path").map(|path| word("io_flow.speech_path", path)),
            ];
            parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
        Some("live_voice") => {
            let carried = match (named("carried"), named("engine")) {
                (Some("converted"), Some("rvc")) => tr!(text::live::CONVERTED, engine = "RVC").to_string(),
                (Some("converted"), Some("seed-vc")) => tr!(text::live::CONVERTED, engine = "Seed-VC").to_string(),
                (Some("converted"), _) => text::live::CONVERTED_UNKNOWN.to_string(),
                (Some(carried), _) => word("io_flow.live", carried),
                (None, _) => text::USED.to_string(),
            };
            match named("during_speech") {
                Some(during) => [carried, word("io_flow.during_speech", during)].join(" · "),
                None => carried,
            }
        }
        _ => text::USED.to_string(),
    }
}

fn lane_view(input: Input, lane: &Value, traces: &[Trace]) -> LaneView {
    let outputs = lane.get("outputs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let is_on = |row: &&Value| row.get("on").and_then(Value::as_bool) == Some(true);
    let name_of = |row: &Value| word("io_flow.output", row.get("id").and_then(Value::as_str).unwrap_or_default());
    let used = outputs.iter().filter(is_on).map(|row| UsedOutput { name: name_of(row), detail: output_detail(row) }).collect();
    // The outputs not in use, grouped by why, in the order the reasons first come.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for row in outputs.iter().filter(|row| !is_on(row)) {
        let reason = row.get("reason").and_then(Value::as_str).unwrap_or_default().to_owned();
        match groups.iter_mut().find(|(kept, _)| *kept == reason) {
            Some((_, names)) => names.push(name_of(row)),
            None => groups.push((reason, vec![name_of(row)])),
        }
    }
    let separator = text::LIST_SEPARATOR.to_string();
    let unused = groups
        .into_iter()
        .map(|(reason, names)| tr!(text::UNUSED, outputs = names.join(&separator), reason = word("io_flow.reason", &reason)).to_string())
        .collect();
    let own: Vec<&Trace> = traces.iter().filter(|trace| trace.input == input).collect();
    let latest = own.last().copied();
    let totals: Vec<u64> = own.iter().filter_map(|trace| trace.total()).collect();
    let lane_on = lane.get("on").and_then(Value::as_bool) != Some(false);
    LaneView {
        name: input.name(),
        note: (input == Input::Voice && !lane_on).then(|| text::MIC_OFF_LANE.to_string()),
        used,
        unused,
        latest: latest.filter(|trace| !trace.text.is_empty()).map(|trace| tr!(text::LATEST_TEXT, text = &trace.text).to_string()),
        origin: latest.and_then(|trace| trace.origin.as_deref()).and_then(|origin| errors::key_in("io_flow.origin", origin)).map(|key| key.to_string()),
        rows: latest.map(Trace::rows).unwrap_or_default(),
        total: latest.and_then(Trace::total).map(|total| format_ms(Some(total))),
        median: (totals.len() > 1).then(|| tr!(text::MEDIAN, count = totals.len(), value = format_ms(median(&totals))).to_string()),
    }
}

/// The GPUs' memory as the section shows it. An answer that is not one, and a reading left from
/// the last time the section was open, read as "measuring": the new one follows within a poll.
pub fn gpu_view(answer: Option<&Value>) -> GpuView {
    gpu_view_after(answer, Duration::ZERO)
}

/// [`gpu_view`] of an answer taken `since` ago: the reading has aged that much more.
pub fn gpu_view_after(answer: Option<&Value>, since: Duration) -> GpuView {
    let measuring = || GpuView::Words(text::gpu::state::MEASURING.to_string());
    let Some(answer) = answer else { return measuring() };
    let Some(gpus) = answer.get("gpus").and_then(Value::as_array) else { return measuring() };
    let waited = u64::try_from(since.as_millis()).unwrap_or(u64::MAX);
    if answer.get("age_ms").and_then(Value::as_u64).is_some_and(|age| age.saturating_add(waited) > STALE_MS) {
        return measuring();
    }
    match answer.get("state").and_then(Value::as_str) {
        Some("ready") => {}
        Some("unsupported") => return GpuView::Words(text::gpu::state::UNSUPPORTED.to_string()),
        Some("failed") => return GpuView::Words(text::gpu::state::FAILED.to_string()),
        _ => return measuring(),
    }
    let rows: Vec<GpuRow> = gpus.iter().filter_map(gpu_row).collect();
    if rows.is_empty() { GpuView::Words(text::gpu::NONE.to_string()) } else { GpuView::Rows(rows) }
}

/// One GPU's row; none for an integrated GPU the app does not work on, and for a reading that
/// does not say what the app uses.
fn gpu_row(gpu: &Value) -> Option<GpuRow> {
    let name: String = gpu.get("name")?.as_str()?.chars().take(128).collect();
    let app = gpu.get("app")?.as_object()?;
    let sizes = [app.get(PARTS[0])?.as_u64()?, app.get(PARTS[1])?.as_u64()?, app.get(PARTS[2])?.as_u64()?];
    let used_by_app: u64 = sizes.iter().sum();
    let total = gpu.get("total").and_then(Value::as_u64);
    let shared = gpu.get("app_shared").and_then(Value::as_u64).unwrap_or(0);
    let part_keys = [text::gpu::part::SPEECH, text::gpu::part::CONVERSION, text::gpu::part::OTHER];
    let parts = part_keys
        .into_iter()
        .zip(sizes)
        .filter(|(_, size)| *size > 0)
        .map(|(key, size)| key.message().arg("size", format_bytes(Some(size))).to_string())
        .collect();
    let integrated = gpu.get("integrated").and_then(Value::as_bool).unwrap_or_else(|| total.is_none_or(|total| total < INTEGRATED_BELOW));
    match total.filter(|_| !integrated) {
        Some(total) => Some(GpuRow {
            name,
            app: tr!(text::gpu::APP, size = format_bytes(Some(used_by_app))).to_string(),
            parts,
            whole: Some(tr!(text::gpu::WHOLE, used = format_bytes(gpu.get("used").and_then(Value::as_u64)), total = format_bytes(Some(total))).to_string()),
            share: Some((used_by_app as f64 / total as f64).clamp(0.0, 1.0) as f32),
        }),
        // What the app holds on an integrated GPU is in system memory, even the part the firmware
        // sets aside as the GPU's own.
        None if used_by_app > 0 || shared > 0 => Some(GpuRow {
            name,
            app: tr!(text::gpu::APP_SHARED, size = format_bytes(Some(shared + used_by_app))).to_string(),
            parts,
            whole: None,
            share: None,
        }),
        None => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Projects {
    pub default: Project,
    pub active: Option<Project>,
    pub saved: Vec<Project>,
    pub forecast: Vec<String>,
    pub recording: bool,
    pub saving: Option<u64>,
    pub file_updates: Vec<String>,
    pub warning_ids: Vec<u64>,
    pub incomplete: bool,
    pub epoch: u64,
    pub problems: Vec<String>,
    pub preview: Option<(Project, String)>,
    pub prepared: Option<(FileAction, String, u64)>,
    pub busy: bool,
    pub notice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAction {
    Acknowledge(Vec<u64>),
    Confirm(u64),
    CancelDestination,
    Preview(Box<Project>),
    Export(String),
    Import(String),
    Start(Box<Project>, String, u64),
    Stop(u64),
    Recover(String),
}

pub enum ProjectAction {
    Apply(Box<Project>),
    StopAll,
}

struct Switching {
    _hold: astarot_core::controller::messages::plan::files::FileStartHold,
    action: ProjectAction,
    stop: ProjectStop,
    deadline: Instant,
}

fn measured(usage: &Value) -> String {
    let total = |app: &Value| {
        if usage["state"] != "ready" || usage["age_ms"].as_u64()? > STALE_MS { return None; }
        PARTS.iter().try_fold(0u64, |total, key| total.checked_add(app[*key].as_u64()?))
    };
    tr!(text::MEASURED, ram = format_bytes(total(&usage["ram"]["app"])),
        vram = format_bytes(total(&usage["vram"]["memory"]["app"]))).to_string()
}

fn forecast(outlook: Option<Outlook>) -> Vec<String> {
    use astarot_i18n::keys::resource_forecast::cpu_level;
    let Some(outlook) = outlook else { return vec![text::UNKNOWN_LOAD.to_string()] };
    let during = outlook.budget().in_use();
    let after = outlook.after_stop;
    let cpu = outlook.predictions.iter().zip(outlook.on).filter_map(|(p,on)| on.then_some(p.cpu)).max();
    let level = match cpu {
        Some(CpuLoad::Heavy) => cpu_level::HEAVY,
        Some(CpuLoad::Medium) => cpu_level::MEDIUM,
        Some(CpuLoad::Light) => cpu_level::LIGHT,
        None => text::IDLE_CPU,
    };
    let size = |v| format_bytes((v != 0).then_some(v));
    vec![
        tr!(text::DURING, ram = size(during.ram), vram = size(during.vram), cpu = level.to_string()).to_string(),
        tr!(text::AFTER, ram = size(after.ram), vram = size(after.vram)).to_string(),
        tr!(text::LIMITS, ram = format_bytes(outlook.ram_limit), vram = format_bytes(outlook.vram_limit)).to_string(),
        text::UNKNOWN_LOAD.to_string(),
    ]
}

fn prepare_destination(action: FileAction) -> FileResult {
    let parent = match &action {
        FileAction::Start(_, path, _) => std::path::Path::new(path),
        FileAction::Export(path) => files::export_parent(path.as_ref()),
        _ => return FileResult::Prepared(None),
    };
    FileResult::Prepared(files::Destination::prepare(parent).ok().map(|folder| (action, folder)))
}

enum FileResult {
    Prepared(Option<(FileAction, files::Destination)>),
    Started(bool),
    Imported(Option<Box<Project>>),
    Exported(bool),
    Recovered(std::io::Result<files::Recovery>),
}

/// The flow over a [`CoreLink`]: reads the route map and the GPUs' memory while its section is
/// open, and keeps the traces the core sends.
#[derive(Default)]
pub struct IoFlow {
    library: Option<Vec<Project>>,
    preview: Option<(Project, String)>,
    problems: Vec<String>,
    recovery: Vec<String>,
    prepared: Option<(FileAction, files::Destination)>,
    confirmation: u64,
    file_job: Option<std::sync::mpsc::Receiver<FileResult>>,
    file_notice: Option<astarot_i18n::Key>,
    estimates: Vec<String>,
    switching: Option<Switching>,
    notice: Option<astarot_i18n::Key>,
    flow: Option<Value>,
    flow_read: RequestSlot,
    flow_asked: Option<Instant>,
    gpu: Option<Value>,
    gpu_read: RequestSlot,
    gpu_asked: Option<Instant>,
    /// When the reading of the GPUs' memory was taken: it ages on from then.
    gpu_taken: Option<Instant>,
    traces: Vec<Trace>,
    /// The last line of the core read ([`CoreLink::pushes_since`]).
    seq: u64,
}

impl IoFlow {
    pub fn new() -> Self {
        Self::default()
    }

    fn background(&mut self, work: impl FnOnce() -> FileResult + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.file_job = Some(rx);
        // A failed spawn or a panic disconnects the receiver.
        let _ = std::thread::Builder::new().name("plan-io".into()).spawn(move || {
            let _ = tx.send(work());
        });
    }

    pub(crate) fn files_pending(&self) -> bool {
        self.file_job.is_some()
    }

    pub(crate) fn poll_files(&mut self) -> Option<Project> {
        use std::sync::mpsc::TryRecvError;
        let result = self.file_job.as_ref()?.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return None;
        }
        self.file_job = None;
        self.file_notice = match result {
            Ok(FileResult::Prepared(Some(prepared))) => {
                self.confirmation += 1;
                self.prepared = Some(prepared);
                None
            }
            Ok(FileResult::Started(true)) => None,
            Ok(FileResult::Imported(project)) => {
                self.library = None;
                self.file_notice = Some(if project.is_some() { text::IMPORT_OK } else { text::IMPORT_FAILED });
                return project.map(|p| *p);
            }
            Ok(FileResult::Exported(ok)) => Some(if ok { text::SHARE_OK } else { text::SHARE_FAILED }),
            Ok(FileResult::Recovered(Ok(files::Recovery { names, incomplete }))) => {
                self.recovery = names.into_iter().map(|name| tr!(text::FILE_PART, name = name).to_string()).collect();
                if incomplete { Some(text::RECOVERY_FAILED) } else { self.recovery.is_empty().then_some(text::FILE_NONE) }
            }
            Ok(FileResult::Recovered(Err(_))) => Some(text::RECOVERY_FAILED),
            _ => Some(text::FILE_ERROR),
        };
        None
    }

    fn confirm_destination(&mut self, id: u64) -> Option<(FileAction, files::Destination)> {
        if id != self.confirmation { return None; }
        self.prepared.take()
    }

    pub fn files(&mut self, controller: &RealtimeController, action: FileAction) {
        let core = controller.backend().core().clone();
        if let FileAction::Acknowledge(ids) = &action {
            return core.acknowledge_file_warnings(ids);
        }
        if self.files_pending() && !matches!(action, FileAction::Stop(_)) {
            return;
        }
        self.file_notice = None;
        if !matches!(action, FileAction::Confirm(_)) {
            self.prepared = None;
        }
        match action {
            FileAction::CancelDestination | FileAction::Acknowledge(_) => {}
            FileAction::Import(path) => {
                let name = text::SHARE_NAME.to_string();
                self.preview = None;
                self.background(move || FileResult::Imported(core.import_plan(path.as_ref(), name).ok().map(Box::new)));
            }
            FileAction::Preview(p) => {
                self.preview = core.shared_plan(&p).ok().map(|json| (*p, json));
                if self.preview.is_none() {
                    self.file_notice = Some(text::SHARE_FAILED);
                }
            }
            FileAction::Export(_) | FileAction::Start(..) => {
                self.background(move || prepare_destination(action));
            }
            FileAction::Confirm(id) => match self.confirm_destination(id) {
                Some((FileAction::Export(path), folder)) => {
                    let preview = self.preview.take();
                    self.background(move || {
                        FileResult::Exported(preview.is_some_and(|(p, json)| {
                            core.export_plan_at(&p, &json, path.as_ref(), &folder).is_ok()
                        }))
                    });
                }
                Some((FileAction::Start(p, path, epoch), folder)) if !core.file_status().stopping => {
                    self.background(move || FileResult::Started(core.start_files_at(&p, path.as_ref(), epoch, &folder).is_ok()));
                }
                _ => self.file_notice = Some(text::FILE_ERROR),
            },
            FileAction::Stop(id) => core.stop_file_run(id),
            FileAction::Recover(path) => {
                self.recovery.clear();
                self.background(move || {
                    FileResult::Recovered(files::unfinished(path.as_ref()))
                });
            }
        }
    }

    pub fn save(&mut self, controller: &RealtimeController, project: Project) -> Option<Project> {
        let result = controller.backend().core().save_project(project);
        self.library = None;
        self.notice = Some(if result.is_ok() { text::SAVED } else { text::SAVE_FAILED });
        result.ok()
    }

    pub fn switch(&mut self, controller: &RealtimeController, action: ProjectAction) {
        if let ProjectAction::Apply(project) = &action
            && !controller.backend().core().can_select_project(project)
        {
            self.notice = Some(text::INVALID_PROJECT);
            self.library = None;
            return;
        }
        let hold = controller.backend().core().hold_file_starts();
        let stop = controller.stop_project();
        self.switching =
            Some(Switching { _hold: hold, action, stop, deadline: Instant::now() + ProjectStop::TIMEOUT });
        self.notice = Some(text::STOPPING);
    }

    /// A VR stop must not report idle before all its requests succeed.
    pub fn stop_notice(&self) -> Option<astarot_i18n::Key> {
        self.notice.filter(|key| *key == text::STOPPING || *key == text::STOP_FAILED)
    }

    pub fn finish_switch(&mut self, controller: &RealtimeController) -> bool {
        let Some(mut change) = self.switching.take() else { return false };
        let core = controller.backend().core();
        use crate::core_link::talk_ai::Phase;
        let talk = controller.link().talk_ai();
        let progress = change.stop.poll(controller.link(), change.deadline, &talk);
        self.notice = Some(match progress {
            StopProgress::Waiting => {
                self.switching = Some(change);
                return true;
            }
            StopProgress::Failed => text::STOP_FAILED,
            StopProgress::Confirmed(_) if !controller.mic_stopped() => {
                self.switching = Some(change);
                return true;
            }
            StopProgress::Confirmed(epoch) => {
                let stopped = matches!(talk.phase, Phase::Idle | Phase::Failed)
                    && !core.active_features().contains(&true) && !core.recording_phrase() && !core.talk_ai_active() && !core.saving_files();
                if !stopped {
                    text::STOP_FAILED
                } else if let ProjectAction::Apply(candidate) = change.action {
                    if core.select_project(*candidate, epoch) { text::APPLIED } else { text::INVALID_PROJECT }
                } else {
                    text::STOPPED
                }
            }
        });
        self.flow_asked = None;
        false
    }

    pub fn projects(&mut self, controller: &RealtimeController, open: bool, refresh: bool) -> Projects {
        let core = controller.backend().core();
        if open && (refresh || self.library.is_none()) {
            if self.library.is_none() { self.library = Some(core.saved_projects()); }
            use astarot_core::controller::audio_devices::Source;
            self.problems.clear();
            for (source, key) in [(Source::Mic, text::FILE_MISSING_MIC), (Source::Speaker, text::FILE_MISSING_SPEAKER)] {
                if core.audio_devices().selected(source).is_none() {
                    self.problems.push(key.to_string());
                }
            }
            for id in core.broken_plans() {
                self.problems.push(tr!(text::BROKEN_PLAN, id = id).to_string());
            }
            self.estimates = forecast(core.resource_outlook());
            self.estimates.insert(0, measured(&core.resource_usage()));
        }
        let mut problems = self.problems.clone();
        if let Some(notice) = self.file_notice {
            problems.push(notice.to_string());
        }
        problems.extend(self.recovery.iter().cloned());
        let status = core.file_status();
        let mut file_updates = Vec::new();
        for n in status.finalizing {
            file_updates.push(tr!(text::FILE_FINISHING, n = n).to_string());
        }
        if !status.relocated.is_empty() {
            file_updates.push(text::FILE_LOCATION_CHECK.to_string());
        }
        for (n, path) in status.relocated {
            let file = path.to_string_lossy().into_owned();
            problems.push(tr!(text::FILE_LOCATION, n = n, file = file).to_string());
        }
        for n in status.finished.into_iter().rev() {
            file_updates.push(tr!(text::FILE_FINISHED, n = n).to_string());
        }
        for file in status.cleanup {
            problems.push(tr!(text::FILE_CLEANUP, file = file).to_string());
        }
        let gaps = status.gaps;
        let incomplete = !gaps.is_empty();
        for (name, ms) in gaps {
            problems.push(tr!(text::FILE_GAP, file = name, ms = ms).to_string());
        }
        Projects {
            saving: status.active,
            file_updates,
            warning_ids: status.warning_ids,
            incomplete,
            epoch: core.delivery_epoch(),
            problems,
            preview: self.preview.clone(),
            prepared: self.prepared.as_ref().map(|(action, folder)| {
                (action.clone(), folder.resolved().display().to_string(), self.confirmation)
            }),
            default: core.default_project(),
            active: core.active_project(),
            saved: self.library.clone().unwrap_or_default(),
            forecast: self.estimates.clone(),
            recording: core.recording_phrase(),
            busy: status.stopping || self.switching.is_some() || self.files_pending(),
            notice: self.notice.map(|key| key.to_string()),
        }
    }

    pub fn refresh_due(&self, now: Instant) -> bool {
        self.flow_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= FLOW_EVERY)
    }

    /// Once a frame of the panel. Keeps the traces that came, whether the section is open or
    /// not, so that it has the latest message when it is opened. Asks the core for the route
    /// map and the GPUs' memory only while the section is open and the core is ready. Returns
    /// how long until the next read is due.
    pub fn poll(&mut self, link: &CoreLink, now: Instant, open: bool) -> Option<Duration> {
        for push in link.pushes_since(self.seq) {
            self.seq = push.seq;
            if push.endpoint == ENDPOINT_TRACE
                && push.status == 200
                && let Some(trace) = Trace::parse(&push.result)
            {
                merge_trace(&mut self.traces, trace);
            }
        }
        if let Some(reply) = self.flow_read.poll(link)
            && let Ok(flow) = reply.outcome
        {
            self.flow = Some(flow).filter(Value::is_object);
        }
        if let Some(reply) = self.gpu_read.poll(link)
            && let Ok(gpu) = reply.outcome
        {
            self.gpu = Some(gpu);
            self.gpu_taken = Some(now);
        }
        if !open || !link.is_ready() {
            self.forget();
            return None;
        }
        let due = |asked: Option<Instant>, every: Duration| asked.is_none_or(|asked| now.saturating_duration_since(asked) >= every);
        if due(self.flow_asked, FLOW_EVERY) {
            self.flow_asked = Some(now);
            if !self.flow_read.is_pending() {
                self.flow_read.send(link, &endpoint::get_data("io_flow"), None);
            }
        }
        if due(self.gpu_asked, GPU_EVERY) {
            self.gpu_asked = Some(now);
            if !self.gpu_read.is_pending() {
                self.gpu_read.send(link, &endpoint::get_data("gpu_memory"), None);
            }
        }
        let wait = |asked: Option<Instant>, every: Duration| asked.map_or(Duration::ZERO, |asked| (asked + every).saturating_duration_since(now));
        Some(wait(self.flow_asked, FLOW_EVERY).min(wait(self.gpu_asked, GPU_EVERY)))
    }

    /// Drops what was read of the routes and the GPUs' memory and the reads on their way, as
    /// when the section closes: nothing read before is shown as new later. The times of the
    /// messages are kept. Called also when the whole panel closes.
    pub fn forget(&mut self) {
        self.library = None;
        self.flow_read.cancel();
        self.gpu_read.cancel();
        self.flow = None;
        self.gpu = None;
        self.flow_asked = None;
        self.gpu_asked = None;
        self.gpu_taken = None;
    }

    /// What the section shows now.
    pub fn view(&self) -> FlowView {
        let lanes = self.flow.as_ref().map_or_else(Vec::new, |flow| {
            Input::ALL.into_iter().filter_map(|input| Some(lane_view(input, flow.get(input.id()).filter(|lane| lane.is_object())?, &self.traces))).collect()
        });
        let round_trip = self.flow.as_ref().and_then(|flow| flow.get("conversion_round_trip_ms")).and_then(Value::as_u64);
        FlowView { projects: None, lanes, round_trip: round_trip.map(|ms| tr!(text::CONVERSION_LIVE, ms = ms).to_string()), gpu: gpu_view_after(self.gpu.as_ref(), self.gpu_taken.map_or(Duration::ZERO, |taken| taken.elapsed())) }
    }

    /// The traces kept, newest last.
    pub fn traces(&self) -> &[Trace] {
        &self.traces
    }

    /// Takes the core's answers and a trace as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, flow: Option<Value>, gpu: Option<Value>, traces: &[Value]) {
        self.flow = flow;
        self.gpu = gpu;
        for trace in traces.iter().filter_map(Trace::parse) {
            merge_trace(&mut self.traces, trace);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn recovery_shows_no_unfinished_files_after_saving_in_a_write_only_folder() {
        use std::fs;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let _language = astarot_i18n::testing::use_language("ja");
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        let uid = path.metadata().unwrap().uid();
        fs::set_permissions(path, fs::Permissions::from_mode(0o300)).unwrap();
        // A completed save leaves its final file and an empty private directory.
        let parts = path.join(format!(".astarot-parts-{uid}"));
        fs::create_dir(&parts).unwrap();
        fs::set_permissions(&parts, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(path.join("astarot-test.txt"), b"done").unwrap();
        let result = files::unfinished(path);
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();

        let mut flow = IoFlow::new();
        let (tx, rx) = std::sync::mpsc::channel();
        flow.file_job = Some(rx);
        assert!(tx.send(FileResult::Recovered(result)).is_ok());
        flow.poll_files();
        assert!(flow.recovery.is_empty());
        assert_eq!(flow.file_notice.unwrap().to_string(), "検索した場所に未完了のファイルはありません。名前が変わったサブフォルダーは検索していません。");
    }

    #[test]
    fn destination_confirmation_is_single_use_and_cannot_authorize_a_later_check() {
        let mut flow = IoFlow::new();
        for name in ["first.json", "second.json"] {
            let (tx, rx) = std::sync::mpsc::channel();
            flow.file_job = Some(rx);
            assert!(tx.send(prepare_destination(FileAction::Export(name.into()))).is_ok());
            flow.poll_files();
        }
        assert!(flow.confirm_destination(1).is_none());
        let (action, _) = flow.confirm_destination(2).unwrap();
        assert_eq!(action, FileAction::Export("second.json".into()));
        assert!(flow.confirm_destination(2).is_none());
    }

    #[test]
    fn recovery_shows_legacy_candidates_alongside_a_private_folder_error() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut flow = IoFlow::new();
        let (tx, rx) = std::sync::mpsc::channel();
        flow.file_job = Some(rx);
        let recovery = files::Recovery { names: vec!["astarot-old.txt.part".into()], incomplete: true };
        assert!(tx.send(FileResult::Recovered(Ok(recovery))).is_ok());
        flow.poll_files();
        assert!(flow.file_notice == Some(text::RECOVERY_FAILED));
        assert!(flow.recovery[0].contains("astarot-old.txt.part"));
    }

    #[test]
    fn pending_io_never_waits_on_the_worker_or_replaces_stop_status() {
        let mut flow = IoFlow::new();
        flow.notice = Some(text::STOP_FAILED);
        let (release, wait) = std::sync::mpsc::channel();
        flow.background(move || {
            wait.recv().unwrap();
            FileResult::Exported(true)
        });
        assert!(flow.poll_files().is_none());
        assert!(flow.files_pending());
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while flow.files_pending() {
            flow.poll_files();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(flow.file_notice == Some(text::SHARE_OK));
        assert!(flow.stop_notice() == Some(text::STOP_FAILED));
    }

    #[test]
    fn project_measurements_distinguish_missing_and_stale_samples_from_zero() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut sample = json!({"state":"ready","age_ms":0,
            "ram":{"app":{"speech":1048576,"conversion":1048576,"other":0}}});
        let fresh = measured(&sample);
        assert!(fresh.contains("RAM 2 MB") && fresh.contains("VRAM —"), "{fresh}");
        sample["age_ms"] = json!(STALE_MS + 1);
        assert!(!measured(&sample).contains("2 MB"));
    }

    fn trace(id: &str, input: &str, stages: Value, outputs: Value) -> Trace {
        Trace::parse(&json!({ "id": id, "input": input, "text": "hello", "origin": "final", "stages": stages, "outputs": outputs })).expect("a trace")
    }

    #[test]
    fn only_a_trace_of_the_users_voice_or_chat_is_kept() {
        assert!(Trace::parse(&json!({ "id": "1", "input": "voice", "stages": {}, "outputs": {} })).is_some());
        assert!(Trace::parse(&json!({ "id": "1", "input": "speaker", "stages": {}, "outputs": {} })).is_none());
        assert!(Trace::parse(&json!({ "id": 1, "input": "voice", "stages": {}, "outputs": {} })).is_none());
        assert!(Trace::parse(&json!({ "id": "1", "input": "chat", "outputs": {} })).is_none());
        assert!(Trace::parse(&json!(null)).is_none());
    }

    #[test]
    fn a_trace_that_comes_again_replaces_its_copy_and_only_the_last_twenty_are_kept() {
        let mut traces = Vec::new();
        merge_trace(&mut traces, trace("a", "voice", json!({ "recognition": 100 }), json!({})));
        merge_trace(&mut traces, trace("b", "chat", json!({}), json!({})));
        merge_trace(&mut traces, trace("a", "voice", json!({ "recognition": 100 }), json!({ "speech": { "state": "playing", "at_ms": 900 } })));
        assert_eq!(traces.len(), 2);
        assert_eq!(traces[0].total(), Some(900), "in place, with what came later");
        for n in 0..30 {
            merge_trace(&mut traces, trace(&format!("n{n}"), "chat", json!({}), json!({})));
        }
        assert_eq!(traces.len(), TRACE_KEEP);
        assert_eq!(traces.last().map(|trace| trace.id.as_str()), Some("n29"));
    }

    #[test]
    fn the_total_is_the_last_output_reached_or_the_end_of_the_stages() {
        let stages = json!({ "recognition": 300, "translate": 200, "deliver": 10 });
        assert_eq!(trace("a", "voice", stages.clone(), json!({})).total(), Some(510));
        let sent = json!({ "chatbox": { "state": "sent", "at_ms": 520 } });
        assert_eq!(trace("a", "voice", stages.clone(), sent).total(), Some(520));
        // The voice changer's round trip is added to speech that went through it.
        let spoken = json!({ "speech": { "state": "playing", "at_ms": 900, "converted": true, "conversion_ms": 150 } });
        assert_eq!(trace("a", "voice", stages.clone(), spoken).total(), Some(1050));
        let plain = json!({ "speech": { "state": "playing", "at_ms": 900, "converted": false, "conversion_ms": 150 } });
        assert_eq!(trace("a", "voice", stages, plain).total(), Some(900));
        // An output not reached adds nothing, and a message with nothing measured has no total.
        assert_eq!(trace("a", "chat", json!({}), json!({ "speech": { "state": "queued" } })).total(), None);
    }

    #[test]
    fn the_times_are_said_stage_by_stage_then_output_by_output() {
        let _language = astarot_i18n::testing::use_language("en");
        let stages = json!({ "recognition": 300, "wait": 5, "translate": 200 });
        let outputs = json!({
            "chatbox": { "state": "sent", "at_ms": 520 },
            "speech": { "state": "playing", "at_ms": 900, "synthesis_ms": 250, "converted": true, "conversion_ms": 150 },
        });
        let said: Vec<(String, String)> = trace("a", "voice", stages, outputs).rows().into_iter().map(|row| (row.label, row.value)).collect();
        let expect = [
            ("Speech recognition", "300 ms"),
            ("Waiting", "5 ms"),
            ("Translation", "200 ms"),
            ("Chatbox", "520 ms"),
            ("Speech synthesis", "250 ms"),
            ("Speech", "900 ms"),
            ("Voice changer (guide)", "150 ms"),
        ];
        assert_eq!(said, expect.map(|(label, value)| (label.to_owned(), value.to_owned())));
        // An output the message did not reach says why, in place of a time.
        let outputs = json!({ "chatbox": { "state": "off" }, "speech": { "state": "superseded" } });
        let said: Vec<(String, String)> = trace("a", "chat", json!({}), outputs).rows().into_iter().map(|row| (row.label, row.value)).collect();
        assert_eq!(said, [("Chatbox".to_owned(), "Not sent".to_owned()), ("Speech".to_owned(), "Replaced by a newer message".to_owned())]);
    }

    #[test]
    fn durations_and_sizes_are_written_as_the_shipping_app_writes_them() {
        assert_eq!(format_ms(Some(0)), "0 ms");
        assert_eq!(format_ms(None), "—");
        assert_eq!(format_bytes(Some(512 * 1024 * 1024)), "512 MB");
        assert_eq!(format_bytes(Some(3 * 1024 * 1024 * 1024 / 2)), "1.5 GB");
        assert_eq!(format_bytes(None), "—");
        assert_eq!(median(&[900, 100, 500]), Some(500));
        assert_eq!(median(&[100, 900]), Some(900), "the upper one of two, as the shipping app takes it");
        assert_eq!(median(&[]), None);
    }

    fn flow() -> Value {
        json!({
            "voice": {
                "on": false,
                "translation": { "on": false, "source": "Japanese", "targets": [] },
                "outputs": [
                    { "id": "chatbox", "on": true, "reason": null, "content": "both" },
                    { "id": "speech", "on": false, "reason": "tts_off" },
                    { "id": "live_voice", "on": true, "reason": null, "carried": "converted", "engine": "rvc", "during_speech": "mix" },
                    { "id": "vr_log", "on": false, "reason": "setting_off" },
                    { "id": "clipboard", "on": false, "reason": "setting_off" },
                ],
            },
            "chat": {
                "on": true,
                "translation": { "on": false, "targets": [] },
                "outputs": [{ "id": "speech", "on": true, "reason": null, "content": "translated", "language": "English", "path": "device" }],
            },
            "conversion_round_trip_ms": 180,
        })
    }

    #[test]
    fn a_lane_says_what_each_output_carries_and_why_the_others_are_not_used() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut io = IoFlow::new();
        assert!(io.view().lanes.is_empty(), "nothing before the route map is read");
        let spoken = json!({ "id": "a", "input": "voice", "text": "hi", "origin": "final", "stages": { "recognition": 300 }, "outputs": {} });
        let again = json!({ "id": "b", "input": "voice", "text": "there", "origin": "final", "stages": { "recognition": 500 }, "outputs": {} });
        io.set_for_test(Some(flow()), None, &[spoken, again]);
        let view = io.view();
        let voice = &view.lanes[0];
        assert_eq!(voice.name, "Your voice");
        assert_eq!(voice.note.as_deref(), Some("The microphone is off. When it is on, your voice goes to the outputs below."));
        let used: Vec<(&str, &str)> = voice.used.iter().map(|output| (output.name.as_str(), output.detail.as_str())).collect();
        assert_eq!(
            used,
            [
                ("VRChat chatbox", "Original and translation"),
                ("Voice to the virtual microphone", "Converted with RVC · Speech and your microphone are mixed"),
            ]
        );
        assert_eq!(
            voice.unused,
            ["Not used: Text to speech (Text to speech (TTS) is off)", "Not used: Large VR log, Clipboard (Off in the settings)"]
        );
        assert_eq!(voice.latest.as_deref(), Some("Latest: “there”"));
        assert_eq!(voice.origin.as_deref(), Some("Counted from the final recognition result. The app does not know when you stopped speaking."));
        assert_eq!(voice.total.as_deref(), Some("500 ms"));
        assert_eq!(voice.median.as_deref(), Some("Median of the last 2: 500 ms"));

        let chat = &view.lanes[1];
        assert_eq!(chat.note, None);
        assert_eq!(chat.used[0].detail, "Speaks the translation · English voice · To the Text to speech (TTS) output device");
        assert_eq!((chat.latest.as_deref(), chat.total.as_deref(), chat.median.as_deref()), (None, None, None), "no chat was measured");
        assert!(chat.rows.is_empty());
        assert_eq!(view.round_trip.as_deref(), Some("Voice changer round trip 180 ms (recent median)"));
    }

    #[test]
    fn the_gpu_memory_is_said_for_each_gpu_the_app_can_work_on() {
        let _language = astarot_i18n::testing::use_language("en");
        const GB: u64 = 1024 * 1024 * 1024;
        let words = |view: GpuView| match view {
            GpuView::Words(words) => words,
            GpuView::Rows(rows) => panic!("rows: {rows:?}"),
        };
        assert_eq!(words(gpu_view(None)), "Reading the VRAM in use.");
        assert_eq!(words(gpu_view(Some(&json!({ "state": "unsupported", "gpus": [], "age_ms": null })))), "No GPU that reports its VRAM use was found.");
        assert_eq!(words(gpu_view(Some(&json!({ "state": "failed", "gpus": [], "age_ms": 10 })))), "Could not read the VRAM in use.");
        let discrete = json!({ "name": "GPU A", "total": 8 * GB, "used": 3 * GB, "app": { "speech": 2 * GB, "conversion": 0, "other": GB / 2 }, "app_shared": 0 });
        let integrated = json!({ "name": "GPU B", "total": 128 * 1024 * 1024, "used": 0, "app": { "speech": 0, "conversion": 0, "other": 0 }, "app_shared": 0 });
        // A reading left from before the section was opened again is not shown.
        assert_eq!(words(gpu_view(Some(&json!({ "state": "ready", "gpus": [discrete.clone()], "age_ms": 6000 })))), "Reading the VRAM in use.");
        // So is one that was fresh when it came and has waited here since.
        let fresh = json!({ "state": "ready", "gpus": [discrete.clone()], "age_ms": 200 });
        assert!(matches!(gpu_view_after(Some(&fresh), Duration::from_secs(4)), GpuView::Rows(_)));
        assert_eq!(words(gpu_view_after(Some(&fresh), Duration::from_secs(6))), "Reading the VRAM in use.");
        // An integrated GPU the app does not work on has no row.
        assert_eq!(words(gpu_view(Some(&json!({ "state": "ready", "gpus": [integrated.clone()], "age_ms": 100 })))), "No GPU with memory of its own was found.");

        let GpuView::Rows(rows) = gpu_view(Some(&json!({ "state": "ready", "gpus": [discrete, integrated], "age_ms": 100 }))) else { panic!("rows") };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "GPU A");
        assert_eq!(rows[0].app, "ASTAROT uses 2.5 GB");
        assert_eq!(rows[0].parts, ["Recognition and speech 2.0 GB", "Other 512 MB"]);
        assert_eq!(rows[0].whole.as_deref(), Some("Whole GPU 3.0 GB / 8.0 GB"));
        assert_eq!(rows[0].share, Some(0.3125));

        // An integrated GPU the app works on says what it holds in shared memory, with no whole.
        let working = json!({ "name": "GPU B", "total": 0, "used": 0, "app": { "speech": 0, "conversion": 0, "other": 0 }, "app_shared": 300 * 1024 * 1024 });
        let GpuView::Rows(rows) = gpu_view(Some(&json!({ "state": "ready", "gpus": [working], "age_ms": 100 }))) else { panic!("rows") };
        assert_eq!(rows[0].app, "ASTAROT uses 300 MB of shared memory");
        assert_eq!((rows[0].whole.as_deref(), rows[0].share), (None, None));

        // The core says which GPU is integrated, whatever its size: an APU given 2 GB of the main
        // memory as its own, and a separate GPU with 512 MB.
        let apu = json!({ "name": "Radeon 610M", "total": 2 * GB, "used": GB / 4, "app": { "speech": 0, "conversion": 0, "other": 163 * 1024 * 1024 }, "app_shared": null, "integrated": true });
        let small = json!({ "name": "GPU C", "total": GB / 2, "used": GB / 4, "app": { "speech": 0, "conversion": 0, "other": GB / 8 }, "app_shared": 0, "integrated": false });
        let GpuView::Rows(rows) = gpu_view(Some(&json!({ "state": "ready", "gpus": [apu, small], "age_ms": 100 }))) else { panic!("rows") };
        assert_eq!(rows[0].app, "ASTAROT uses 163 MB of shared memory");
        assert_eq!((rows[0].whole.as_deref(), rows[0].share), (None, None));
        assert_eq!(rows[1].whole.as_deref(), Some("Whole GPU 256 MB / 512 MB"));
        assert_eq!(rows[1].share, Some(0.25));
    }
}
