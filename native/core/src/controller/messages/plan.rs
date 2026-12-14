//! Built-in routes for final messages and session-scoped Talk AI answers.
//! Partials have no route past the caption view.
//! Resolve from the admission snapshot, without opening devices or reading settings
//! again. The executors still check revocation and live output switches at each sink.

pub mod conversation;
pub mod files;
pub mod graph;
mod share;

use super::{CHAT, MIC, OCR, REALTIME_MIC, REALTIME_SPEAKER, SPEAKER, Setting, Snapshot, Source, Spec};

#[derive(Clone, Copy, Debug)]
pub(super) enum Input {
    Recorder,
    Listening,
    RealtimeMic,
    RealtimeSpeaker,
    ChatReading,
    Typed,
}

impl Input {
    pub(super) fn recognized(source: Source) -> Self {
        match source {
            Source::Mic => Self::Recorder,
            Source::Speaker => Self::Listening,
            Source::Ocr => Self::ChatReading,
        }
    }

    pub(super) fn spec(self) -> Spec {
        match self {
            Self::Recorder => MIC,
            Self::Listening => SPEAKER,
            Self::RealtimeMic => REALTIME_MIC,
            Self::RealtimeSpeaker => REALTIME_SPEAKER,
            Self::ChatReading => OCR,
            Self::Typed => CHAT,
        }
    }

    pub(super) fn from_spec(spec: &Spec) -> Option<Self> {
        match (spec.kind, spec.realtime) {
            ("mic", false) => Some(Self::Recorder),
            ("speaker", false) => Some(Self::Listening),
            ("mic", true) => Some(Self::RealtimeMic),
            ("speaker", true) => Some(Self::RealtimeSpeaker),
            ("ocr", false) => Some(Self::ChatReading),
            ("chat", false) => Some(Self::Typed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Chatbox {
    Off,
    Original,
    WithTranslation,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub confirm: bool,
    pub history_source: &'static str,
    pub translate: bool,
    pub speech: bool,
    pub chatbox: Option<(Setting<bool>, Chatbox)>,
}

impl Plan {
    pub(super) fn resolve(spec: &Spec, snapshot: &Snapshot) -> Option<Self> {
        let input = Input::from_spec(spec)?;
        let chatbox = spec.chatbox.map(|gate| (gate, Chatbox::resolve(spec, snapshot)));
        Some(Self {
            confirm: matches!(input, Input::Recorder) && spec.push.is_some(),
            history_source: input.spec().kind,
            translate: snapshot.translation_enabled,
            speech: matches!(input, Input::Typed | Input::Recorder | Input::RealtimeMic),
            chatbox,
        })
    }
}

impl Chatbox {
    pub(super) fn resolve(spec: &Spec, snapshot: &Snapshot) -> Self {
        let route = spec.chatbox_route();
        if !snapshot.route_on(route) {
            Self::Off
        } else if snapshot.route_translates(route) {
            Self::WithTranslation
        } else {
            Self::Original
        }
    }
}

use crate::config::{RouteSwitches, SettingValue, TABS, TabEngines, TabSlots, TargetLanguages, YourLanguages};
use crate::controller::Core;
use serde_json::{Value, json};
use std::sync::{
    Mutex, RwLock,
    atomic::{AtomicU64, Ordering},
};

/// The editable edges target built-in text, speech and file outputs. No provider,
/// executable, permission or device is resolved from a project file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub id: u64,
    pub revision: u64,
    pub name: String,
    pub tab: String,
    pub routes: RouteSwitches,
    own: YourLanguages,
    targets: TargetLanguages,
    engines: TabEngines,
    /// Per source (mic, chat, speaker, OCR): original TXT, original SRT, synthesized WAV, translated SRT.
    pub files: [u8; 4],
    pub unresolved: Vec<String>,
}

impl Project {
    pub fn from_config(config: &crate::config::Config) -> Project {
        let (routes, tab, own, targets, engines) = config.delivery_settings();
        Project { id: 0, revision: 0, name: String::new(), routes, tab, own, targets, engines, files: [0; 4], unresolved: vec![] }
    }

    pub fn duplicate(&self, name: String) -> Self {
        Self { id: 0, revision: 0, name, ..self.clone() }
    }

    pub fn changed_presets(&self, other: &Self) -> Vec<&'static str> {
        TABS.into_iter()
            .filter(|tab| {
                self.own.tab(tab) != other.own.tab(tab)
                    || self.targets.tab(tab) != other.targets.tab(tab)
                    || self.engines.engine(tab) != other.engines.engine(tab)
                    || (self.tab == *tab) != (other.tab == *tab)
            })
            .collect()
    }

    pub fn provider_matches(&self, default: &Self) -> bool {
        self.engines.engine(&self.tab) == default.engines.engine(&self.tab)
    }

    pub fn languages(&self) -> String {
        let from = self.own.tab(&self.tab).first().map_or("", |v| v.language.as_str());
        let to = self.targets.tab(&self.tab).enabled().map(|(_, v)| v.language.as_str()).collect::<Vec<_>>();
        format!("{from} → {}", to.join(", "))
    }

    fn valid_name(&self) -> bool {
        !self.name.trim().is_empty() && self.name.chars().count() <= 64 && !self.name.chars().any(char::is_control)
    }

    pub fn has_files(&self) -> bool {
        self.files != [0; 4]
    }
    fn valid_files(&self) -> bool {
        let text = files::TXT | files::SRT | files::TRANSLATED;
        self.files.iter().zip([text | files::WAV, text | files::WAV, text, text]).all(|(bits, allowed)| bits & !allowed == 0)
    }

    fn encode(&self) -> Value {
        let mut data = json!({"schema":1, "projectId":self.id, "revision":self.revision, "name":self.name,
            "tab":self.tab, "routes":self.routes.to_stored(), "own":self.own.to_stored(),
            "targets":self.targets.to_stored(), "engines":self.engines.to_stored()});
        if self.has_files() {
            data["schema"] = json!(2);
            data["files"] = json!(self.files);
        }
        data
    }

    fn decode(data: &Value) -> Option<Self> {
        // A graph from another editor may have only nodes and edges. Keep the
        // original file untouched, even when its schema is newer than ours.
        if data.get("nodes").is_some() || !matches!(data["schema"].as_u64(), Some(1 | 2)) {
            let mut unresolved = data["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|node| node["kind"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            if unresolved.is_empty() {
                unresolved.push(data["schema"].to_string());
            }
            return Some(Self {
                id: data["projectId"].as_u64()?,
                revision: data["revision"].as_u64()?,
                name: data["name"].as_str()?.to_owned(),
                files: [0; 4],
                unresolved,
                routes: RouteSwitches::default(),
                tab: String::new(),
                own: Default::default(),
                targets: Default::default(),
                engines: Default::default(),
            });
        }
        let mut project = Self {
            id: data["projectId"].as_u64()?,
            revision: data["revision"].as_u64()?,
            name: data["name"].as_str()?.to_owned(),
            tab: data["tab"].as_str()?.to_owned(),
            routes: RouteSwitches::from_stored(&data["routes"]),
            own: YourLanguages::from_stored(&data["own"]),
            targets: TargetLanguages::from_stored(&data["targets"]),
            engines: TabEngines::from_stored(&data["engines"]),
            files: serde_json::from_value(data["files"].clone()).unwrap_or_default(),
            unresolved: Vec::new(),
        };
        if !project.valid_files() || !TABS.contains(&project.tab.as_str()) || project.encode() != *data || !project.valid_name() {
            project.unresolved.push(data["schema"].to_string());
        }
        Some(project)
    }
}

pub(crate) struct DeliveryInputs {
    pub epoch: u64,
    pub routes: RouteSwitches,
    pub tab: String,
    pub your: TabSlots,
    pub target: TabSlots,
    pub engine: String,
    pub available: bool,
}

#[derive(Default)]
pub(crate) struct Delivery {
    files: files::Recorder,
    selected: RwLock<Option<Project>>,
    epoch: AtomicU64,
    lifecycle: Mutex<Lifecycle>,
}

// Start admission and the plan commit take this lock last. No device, model,
// session or settings lock is taken while holding it.
#[derive(Default)]
struct Lifecycle {
    generation: u64,
    starting: usize,
}

pub(in crate::controller) struct FeatureStart<'a>(&'a Mutex<Lifecycle>);

impl Drop for FeatureStart<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().starting -= 1;
    }
}

impl Delivery {
    /// Count the attempt until its running state is visible or the start fails.
    /// Even a start that finishes during the stop check invalidates that check.
    pub(in crate::controller) fn begin_start(&self) -> FeatureStart<'_> {
        let mut state = self.lifecycle.lock().unwrap();
        state.generation = state.generation.wrapping_add(1);
        state.starting += 1;
        FeatureStart(&self.lifecycle)
    }

    pub(super) fn current(&self, epoch: u64) -> bool {
        self.epoch.load(Ordering::Acquire) == epoch
    }
}

impl Core {
    pub fn default_project(&self) -> Project {
        Project::from_config(self.config())
    }

    pub fn active_project_name(&self) -> Option<String> {
        self.delivery.selected.read().unwrap().as_ref().map(|p| p.name.clone())
    }

    pub fn active_project(&self) -> Option<Project> {
        self.delivery.selected.read().unwrap().clone()
    }

    pub fn revoke_delivery(&self) -> u64 {
        let epoch = self.delivery.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.stop_files();
        epoch
    }

    pub fn delivery_epoch(&self) -> u64 {
        self.delivery.epoch.load(Ordering::Acquire)
    }

    fn project_path(&self, id: u64) -> std::path::PathBuf {
        self.config().path().with_file_name(format!("{id}.astarot-graph.json"))
    }

    fn read_project(&self, id: u64) -> Option<Project> {
        let data = crate::config::project_file::read(&self.project_path(id)).ok()?;
        Project::decode(&data).filter(|item| item.id == id && id != 0 && item.revision > 0)
    }

    pub fn broken_plans(&self) -> Vec<u64> {
        std::fs::read_dir(&self.config().environment().state_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let id = name.to_str()?.strip_suffix(".astarot-graph.json")?.parse().ok()?;
                self.read_project(id).is_none().then_some(id)
            })
            .collect()
    }

    pub fn saved_projects(&self) -> Vec<Project> {
        let mut projects: Vec<_> = std::fs::read_dir(&self.config().environment().state_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let id = name.to_str()?.strip_suffix(".astarot-graph.json")?.parse().ok()?;
                self.read_project(id)
            })
            .collect();
        projects.sort_by_key(|item| item.id);
        projects
    }

    pub fn save_project(&self, mut draft: Project) -> std::io::Result<Project> {
        use std::io::ErrorKind;
        draft.name = draft.name.trim().to_owned();
        if !draft.valid_files() || !draft.valid_name() || !draft.unresolved.is_empty() || !TABS.contains(&draft.tab.as_str()) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let expected = if draft.revision == 0 {
            draft.id = self.saved_projects().last().map_or(0, |p| p.id).checked_add(1).ok_or(ErrorKind::InvalidData)?;
            while self.project_path(draft.id).try_exists()? {
                draft.id = draft.id.checked_add(1).ok_or(ErrorKind::InvalidData)?;
            }
            None
        } else {
            let saved = self.read_project(draft.id).ok_or(ErrorKind::InvalidData)?;
            if saved.revision != draft.revision || !saved.unresolved.is_empty() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            Some(saved.encode())
        };
        draft.revision = draft.revision.checked_add(1).ok_or(ErrorKind::InvalidData)?;
        let data = draft.encode();
        if crate::config::to_python_json(&data).len() as u64 > crate::config::project_file::LIMIT {
            return Err(ErrorKind::FileTooLarge.into());
        }
        crate::config::write_project(&self.project_path(draft.id), expected.as_ref(), &data)?;
        Ok(draft)
    }

    pub fn can_select_project(&self, candidate: &Project) -> bool {
        if candidate.id == 0 {
            return candidate == &self.default_project();
        }
        candidate.unresolved.is_empty()
            && TABS.contains(&candidate.tab.as_str())
            && candidate.provider_matches(&self.default_project())
            && self.read_project(candidate.id).as_ref() == Some(candidate)
    }

    /// Called after the existing controls have acknowledged the stops.
    /// A concurrent stop, edit or start invalidates the switch.
    pub fn select_project(&self, candidate: Project, epoch: u64) -> bool {
        let generation = {
            let state = self.delivery.lifecycle.lock().unwrap();
            if state.starting != 0 {
                return false;
            }
            state.generation
        };
        if self.shutdown_requested()
            || self.recording_phrase()
            || !self.can_select_project(&candidate)
            || self.active_features().contains(&true)
            || !self.voice_target_idle("rvc")
            || self.talk_ai_active()
        {
            return false;
        }
        let _languages = self.language_lock.lock().unwrap();
        let mut selected = self.delivery.selected.write().unwrap();
        let default = self.default_project();
        // A start admitted after this point can only read the newly selected plan.
        let state = self.delivery.lifecycle.lock().unwrap();
        if state.generation != generation
            || !candidate.provider_matches(&default)
            || (candidate.id == 0 && candidate != default)
            || self.delivery.epoch.compare_exchange(epoch, epoch.wrapping_add(1), Ordering::AcqRel, Ordering::Acquire).is_err()
        {
            return false;
        }
        self.stop_files();
        *selected = (candidate.id != 0).then_some(candidate);
        true
    }

    pub fn talk_ai_active(&self) -> bool {
        matches!(self.talk_ai_status()["phase"].as_str(), Some("connecting" | "ready"))
    }

    pub(crate) fn delivery_inputs(&self) -> DeliveryInputs {
        let selected = self.delivery.selected.read().unwrap();
        let epoch = self.delivery_epoch();
        let (mut routes, mut tab, mut own, mut targets, engines) = self.config().delivery_settings();
        if let Some(project) = selected.as_ref() {
            tab.clone_from(&project.tab);
            own.clone_from(&project.own);
            targets.clone_from(&project.targets);
            // A copy cannot override a live revocation on the device.
            routes.limit_to(&project.routes);
        }
        let engine = engines.engine(&tab).to_owned();
        let available = selected.as_ref().is_none_or(|p| p.engines.engine(&tab) == engine);
        DeliveryInputs { epoch, routes, your: own.tab(&tab).clone(), target: targets.tab(&tab).clone(), tab, engine, available }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};

    #[test]
    fn a_plan_waits_for_every_start_even_before_a_switch_reports_it() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let epoch = core.delivery_epoch();
        let first = core.delivery.begin_start();
        let second = core.delivery.begin_start();
        assert!(!core.active_features().contains(&true));
        assert!(!core.select_project(core.default_project(), epoch));
        drop(first);
        assert!(!core.select_project(core.default_project(), epoch));
        drop(second);
        assert!(core.select_project(core.default_project(), epoch));
    }

    #[test]
    fn duplicate_project_keys_are_broken_before_selection_or_save() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let saved = core.save_project(core.default_project().duplicate("Demo".into())).unwrap();
        let path = core.project_path(saved.id);
        let duplicate = saved.encode().to_string().replacen('{', r#"{"revision":1,"#, 1);
        std::fs::write(&path, &duplicate).unwrap();
        assert!(core.saved_projects().is_empty());
        assert_eq!(core.broken_plans(), [saved.id]);
        assert!(!core.can_select_project(&saved));
        assert_eq!(std::fs::read_to_string(path).unwrap(), duplicate);
    }

    #[test]
    fn a_saved_plan_only_changes_admission_after_apply_and_rejects_stale_writers() {
        for planned in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut services = Services::default();
            services.transcription.caption_plan = planned;
            let core = core(dir.path(), services);
            let original = core.default_project();
            let mut copy = original.duplicate("会話".into());
            copy.routes.get_mut("chat_chatbox").unwrap().on = false;
            copy.tab = "2".into();
            let saved = core.save_project(copy).unwrap();
            let previous = core.admit_message(&CHAT, None, true);
            assert!(previous.snapshot.route_on(Some("chat_chatbox")));
            assert_eq!(previous.plan.is_some(), planned);
            assert!(core.select_project(saved.clone(), core.delivery_epoch()));
            assert!(!core.delivery.current(previous.snapshot.delivery_epoch));
            let admitted = core.admit_message(&CHAT, None, true);
            assert!(!admitted.snapshot.route_on(Some("chat_chatbox")));
            assert_eq!(admitted.snapshot.tab, "2");
            assert!(core.admit_message(&MIC, None, true).snapshot.route_on(Some("mic_chatbox")));
            assert_eq!(core.default_project(), original);
            let mut targets = original.targets.clone();
            *targets.tab_mut("3").unwrap().get_mut("1").unwrap() = crate::config::LanguageChoice::new("French", "France", true);
            core.config().write(crate::config::keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
            assert_eq!(original.changed_presets(&core.default_project()), ["3"]);
            assert_eq!(saved.targets, original.targets);
            core.config().write(crate::config::keys::SELECTED_TARGET_LANGUAGES, original.targets.clone()).unwrap();
            let mut changed = saved.clone();
            changed.routes.get_mut("chat_chatbox").unwrap().on = true;
            let next = core.save_project(changed).unwrap();
            assert!(core.save_project(saved.clone()).is_err());
            assert!(!core.can_select_project(&saved));
            assert_eq!(core.active_project(), Some(saved));
            let old = core.delivery_epoch();
            core.revoke_delivery();
            assert!(!core.select_project(next.clone(), old));
            assert!(core.select_project(original, core.delivery_epoch()));
            assert_eq!(core.active_project(), None);
            assert_eq!(core.saved_projects(), [next]);
            assert!(core.admit_message(&CHAT, None, true).snapshot.route_on(Some("chat_chatbox")));
        }
    }

    #[test]
    fn third_party_declarations_are_visible_and_cannot_be_applied_or_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let saved = core.save_project(core.default_project().duplicate("Test".into())).unwrap();
        let mut document = saved.encode();
        document["nodes"] = json!([{"kind":"external.demo"}]);
        let path = core.project_path(saved.id);
        std::fs::write(&path, document.to_string()).unwrap();
        let copy = core.saved_projects().pop().unwrap();
        assert_eq!(copy.unresolved, ["external.demo"]);
        assert!(!core.can_select_project(&copy));
        assert!(core.save_project(copy).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), document.to_string());
    }
}
