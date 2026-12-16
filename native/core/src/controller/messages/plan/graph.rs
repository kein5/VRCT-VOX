//! Experimental offline operations. No Core, settings saver, device or key store is started.
mod projection;
use super::{Project, RouteSwitches, SettingValue, TABS, TabEngines, TargetLanguages, YourLanguages, files, share};
use crate::config::project_file;
use PlanError::*;
pub use files::PresetLocation;
pub use projection::{Edge, Graph};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, Deserialize)]
pub enum PlanError {
    NotFound,
    RevisionConflict,
    LockTimeout,
    OutputExists,
    UnresolvedNodes,
    ValidationFailed(Vec<String>),
    UnsupportedInSchema,
    SizeLimitExceeded,
    PolicyDenied,
    LiveUnavailable,
    Io,
}
pub type Result<T> = std::result::Result<T, PlanError>;

impl From<io::Error> for PlanError {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            io::ErrorKind::InvalidData => invalid("invalid document or non-regular file"),
            io::ErrorKind::AlreadyExists => RevisionConflict,
            io::ErrorKind::WouldBlock => LockTimeout,
            // Document limits are checked before writing. OS file limits are I/O failures.
            _ => Io,
        }
    }
}
fn invalid(reason: &str) -> PlanError {
    ValidationFailed(vec![reason.into()])
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Edit {
    Add {
        kind: String,
        id: Option<String>,
        source: Option<String>,
    },
    Remove {
        id: String,
    },
    Connect {
        from: String,
        to: String,
        on: bool,
    },
    Set {
        key: String,
        value: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    ListPlans,
    GetPlan(u64),
    GetGraph { id: u64, raw: bool },
    ValidatePlan(u64),
    ValidateDocument { bytes: Vec<u8>, graph: bool },
    MutateGraph { id: u64, ops: Vec<Edit> },
    SavePlan { id: u64, name: String },
    ExportPreset(u64),
    ImportPreset { bytes: Vec<u8>, name: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: u64,
    pub name: Option<String>,
    pub revision: Option<u64>,
    pub schema: Option<u64>,
    pub broken: bool,
    pub unresolved: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Response {
    Plans(Vec<Summary>),
    Graph(Graph),
    Valid { valid: bool },
    Document(Value),
}

fn engines() -> Value {
    json!(crate::languages::translation_engines())
}

impl Project {
    fn checked(self) -> Result<Self> {
        if !self.unresolved.is_empty() {
            return Err(UnresolvedNodes);
        }
        if self.id == 0 {
            if self.revision != 0 || !self.name.is_empty() || self.has_files() {
                return Err(invalid("invalid default plan"));
            }
        } else if self.revision == 0 || !self.valid_name() {
            return Err(invalid("invalid name or revision"));
        }
        if !self.portable(&engines()) {
            return Err(invalid("check the tab, languages, engines and file formats"));
        }
        Ok(self)
    }
}

fn parse(bytes: &[u8]) -> Result<Value> {
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(SizeLimitExceeded);
    }
    project_file::parse_json(bytes).map_err(|_| invalid("invalid JSON or duplicate key"))
}

fn check_document_path(path: &Path, export: bool) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(name.as_str(), "config.json" | "secrets.json") || (export && name.ends_with(".astarot-graph.json")) {
        return Err(invalid(
            "choose a separate preset file, outside the settings and saved plan names",
        ));
    }
    Ok(())
}

pub fn read_document(path: &Path) -> Result<Vec<u8>> {
    check_document_path(path, false)?;
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > project_file::LIMIT) {
        return Err(SizeLimitExceeded);
    }
    Ok(project_file::read_bytes(path)?)
}

pub fn write_preset(path: &Path, preset: &Value, dry_run: bool) -> Result<PresetLocation> {
    check_document_path(path, true)?;
    if path.extension().is_none_or(|ext| ext != "json") {
        return Err(invalid("use a .json file"));
    }
    if fs::symlink_metadata(path).is_ok() {
        return Err(OutputExists);
    }
    let bytes = serde_json::to_vec_pretty(preset).map_err(|_| Io)?;
    if bytes.len() as u64 > project_file::LIMIT {
        return Err(SizeLimitExceeded);
    }
    share::decode_preset(preset, String::new(), &engines())?;
    let destination = files::Destination::prepare(files::export_parent(path))?;
    if dry_run {
        return Ok(PresetLocation::Requested);
    }
    files::export_json(path, &destination, &bytes).map_err(
        |e| {
            if e.kind() == io::ErrorKind::AlreadyExists { OutputExists } else { e.into() }
        },
    )
}

// Deserialize only the five delivery settings. Opening Config would migrate
// the user's profile and consult the secret store even for a dry run.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "SCREAMING_SNAKE_CASE")]
struct Settings {
    route_switches: Option<Value>,
    selected_tab_no: Value,
    selected_your_languages: Option<Value>,
    selected_target_languages: Option<Value>,
    selected_translation_engines: Option<Value>,
}

fn setting<T: SettingValue + Default>(data: Option<Value>) -> T {
    data.as_ref().map(T::from_stored).unwrap_or_default()
}

pub struct Library<'a> {
    pub directory: &'a Path,
}

impl Library<'_> {
    fn path(&self, id: u64) -> PathBuf {
        self.directory.join(format!("{id}.astarot-graph.json"))
    }

    fn default_plan(&self) -> Result<Project> {
        let path = self.directory.join("config.json");
        let s: Settings = match project_file::open_regular(&path, u64::MAX) {
            Ok(file) => serde_json::from_reader(io::BufReader::new(file)).map_err(|_| invalid("invalid config.json"))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e.into()),
        };
        // Match the loading branch of translation_engines_check, without opening Config.
        let available = crate::languages::translation_engines();
        let mut engines = TabEngines::default();
        for (tab, engine) in setting::<TabEngines>(s.selected_translation_engines).iter() {
            if available.iter().any(|known| known == engine) {
                engines.set(tab, engine);
            }
        }
        Project {
            id: 0,
            revision: 0,
            name: String::new(),
            files: [0; 4],
            unresolved: vec![],
            tab: s
                .selected_tab_no
                .as_str()
                .filter(|tab| TABS.contains(tab))
                .unwrap_or(TABS[0])
                .into(),
            routes: setting(s.route_switches),
            own: setting(s.selected_your_languages),
            targets: setting(s.selected_target_languages),
            engines,
        }
        .checked()
    }

    fn listed_id(&self, name: &str) -> Result<Option<u64>> {
        let Some((number, suffix)) = name.split_once('.') else {
            return Ok(None);
        };
        let Ok(id) = number.parse::<u64>() else { return Ok(None) };
        if id == 0 || number != id.to_string() || !suffix.eq_ignore_ascii_case("astarot-graph.json") {
            return Ok(None);
        }
        // Only the canonical path is ever read. On a case-sensitive volume
        // a distinct mixed-case entry cannot contribute another plan.
        Ok((suffix == "astarot-graph.json" || self.contains_id(id)?).then_some(id))
    }

    fn ids(&self) -> Result<Vec<u64>> {
        let mut ids = vec![0];
        let entries = match fs::read_dir(self.directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(ids),
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let name = entry?.file_name();
            if let Some(name) = name.to_str()
                && let Some(id) = self.listed_id(name)?
            {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        Ok(ids)
    }

    /// Check the canonical path even if the directory listing is stale.
    pub fn contains_id(&self, id: u64) -> Result<bool> {
        if id == 0 {
            return Ok(true);
        }
        match fs::symlink_metadata(self.path(id)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn load(&self, id: u64) -> Result<(Project, Value)> {
        if id == 0 {
            let p = self.default_plan()?;
            let data = p.encode();
            return Ok((p, data));
        }
        if !self.contains_id(id)? {
            return Err(NotFound);
        }
        let data = parse(&read_document(&self.path(id))?)?;
        let p = Project::decode(&data)
            .filter(|p| p.id == id && p.revision > 0 && p.valid_name())
            .ok_or_else(|| invalid("invalid plan identity"))?;
        Ok((p, data))
    }

    fn summary(&self, id: u64) -> Summary {
        let mut summary = Summary {
            id,
            name: None,
            revision: None,
            schema: None,
            broken: true,
            unresolved: false,
        };
        if let Ok((p, data)) = self.load(id) {
            summary.name = Some(if id == 0 { "default".into() } else { p.name.clone() });
            summary.revision = Some(p.revision);
            summary.schema = data["schema"].as_u64();
            summary.unresolved = !p.unresolved.is_empty();
            summary.broken = !summary.unresolved && p.checked().is_err();
        }
        summary
    }

    fn next_id_after(&self, mut id: u64) -> Result<u64> {
        loop {
            id = id.checked_add(1).ok_or(RevisionConflict)?;
            // Broken plans and entries created since the listing still occupy their paths.
            // write_project still compares under the lock after this probe.
            if !self.contains_id(id)? {
                return Ok(id);
            }
        }
    }

    /// Compare the saved snapshot without another read of the numbered file.
    pub fn saved_provider_matches(&self, data: &Value) -> Option<bool> {
        let p = Project::decode(data)?;
        Some(p.provider_matches(&self.default_plan().ok()?))
    }

    fn save(&self, mut p: Project, previous: Option<Value>, dry_run: bool, check: impl FnOnce() -> Result<()>) -> Result<Response> {
        p.name = p.name.trim().into();
        if previous.is_none() {
            let last = self
                .ids()?
                .into_iter()
                .rev()
                .find(|&id| id != 0 && !self.summary(id).broken)
                .unwrap_or(0);
            p.id = self.next_id_after(last)?;
        }
        p.revision = p.revision.checked_add(1).ok_or(RevisionConflict)?;
        let path = self.path(p.id);
        let data = p.checked()?.encode();
        if crate::config::to_python_json(&data).len() as u64 > project_file::LIMIT {
            return Err(SizeLimitExceeded);
        }
        if !dry_run {
            fs::create_dir_all(self.directory)?;
            crate::config::write_project_checked(&path, previous.as_ref(), &data, check)?;
        }
        if dry_run {
            Ok(Response::Document(json!({"before":previous,"after":data,"valid":true})))
        } else {
            Ok(Response::Document(data))
        }
    }

    pub fn execute(&self, request: Request, expected_revision: Option<u64>, dry_run: bool) -> Result<Response> {
        self.execute_checked(request, expected_revision, dry_run, || Ok(()))
    }

    /// Recheck the caller's selector under the same lock as the compare and replace.
    /// The check must only read the library. It runs only for a real plan write.
    pub fn execute_checked(
        &self,
        request: Request,
        expected_revision: Option<u64>,
        dry_run: bool,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Response> {
        use Request::*;
        let read = |id| {
            let (p, data) = self.load(id)?;
            if expected_revision.is_some_and(|rev| rev != p.revision) {
                return Err(RevisionConflict);
            }
            Ok((p.checked()?, data))
        };
        match request {
            ListPlans => Ok(Response::Plans(self.ids()?.into_iter().map(|id| self.summary(id)).collect())),
            GetPlan(id) => {
                let (p, mut data) = self.load(id)?;
                if !p.unresolved.is_empty() {
                    return Ok(Response::Document(
                        json!({"projectId":id,"revision":p.revision,"name":p.name,"schema":data["schema"].as_u64(),"unresolved":true}),
                    ));
                }
                let p = p.checked()?;
                data["providerMatches"] = if id == 0 {
                    Value::Bool(true)
                } else {
                    json!(self.default_plan().ok().map(|default| p.provider_matches(&default)))
                };
                data["unresolved"] = json!(false);
                Ok(Response::Document(data))
            }
            GetGraph { id, raw } => {
                let (p, data) = read(id)?;
                Ok(if raw {
                    Response::Document(data)
                } else {
                    Response::Graph(p.graph())
                })
            }
            ValidatePlan(id) => {
                read(id)?.0.graph().validate()?;
                Ok(Response::Valid { valid: true })
            }
            ValidateDocument { bytes, graph } => {
                let data = parse(&bytes)?;
                if graph {
                    let view = serde_json::from_value::<Graph>(data.clone()).map_err(|_| invalid("invalid graph structure"))?;
                    if json!(view) != data {
                        return Err(invalid("unexpected graph fields or null parameters"));
                    }
                    view.validate()?;
                } else if data.get("format").is_some() {
                    share::decode_preset(&data, String::new(), &engines())?;
                } else {
                    Project::decode(&data)
                        .filter(|p| p.id != 0)
                        .ok_or_else(|| invalid("invalid saved plan"))?
                        .checked()?;
                }
                Ok(Response::Valid { valid: true })
            }
            MutateGraph { id, ops } => {
                if id == 0 {
                    return Err(PolicyDenied);
                }
                let (mut p, old) = read(id)?;
                for op in ops {
                    p.edit(op)?;
                }
                self.save(p, Some(old), dry_run, check)
            }
            SavePlan { id, name } => self.save(read(id)?.0.duplicate(name), None, dry_run, check),
            ExportPreset(id) => Ok(Response::Document(read(id)?.0.share())),
            ImportPreset { bytes, name } => self.save(share::decode_preset(&parse(&bytes)?, name, &engines())?, None, dry_run, check),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_file_limits_are_not_the_plan_size_limit() {
        let error = io::Error::from(io::ErrorKind::FileTooLarge);
        assert!(matches!(PlanError::from(error), Io));
        assert!(matches!(
            parse(&vec![0; project_file::LIMIT as usize + 1]),
            Err(SizeLimitExceeded)
        ));
    }

    #[test]
    fn mixed_case_listing_requires_an_addressable_canonical_path() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let alias = "1.ASTAROT-GRAPH.JSON";
        assert_eq!(library.listed_id(alias).unwrap(), None);
        fs::write(library.path(1), b"occupied").unwrap();
        assert_eq!(library.listed_id(alias).unwrap(), Some(1));
        fs::write(dir.path().join(alias), b"other").unwrap();
        assert_eq!(library.ids().unwrap(), [0, 1]);
    }

    #[test]
    fn allocation_skips_entries_missing_from_the_listing() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        let last_seen = *library.ids().unwrap().last().unwrap();
        for id in [1, 2] {
            fs::write(library.path(id), b"occupied").unwrap();
        }
        assert_eq!(library.next_id_after(last_seen).unwrap(), 3);
        assert!(matches!(library.next_id_after(u64::MAX), Err(RevisionConflict)));
    }
}
