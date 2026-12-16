//! Terminal adapter for the experimental file-only plan operations.
use astarot_core::controller::messages::plan::graph::{self, Edit, Library, PlanError, Request, Response, Summary};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const HELP: &str = r#"astarot-graph [--config-dir DIR] [--json] [--dry-run] [--expected-rev N]
  plan list | show PLAN | validate PLAN_OR_FILE
  plan save PLAN (--name NAME | --preset FILE.json)
  plan apply --preset FILE.json [--name NAME]
  graph json PLAN [--raw] | validate PLAN_OR_STDIN
  graph add PLAN file.FORMAT [--id out.file.SOURCE.FORMAT] [--set source=SOURCE]
  graph rm PLAN out.file.SOURCE.FORMAT
  graph connect|disconnect PLAN FROM:PORT TO:PORT
  graph set PLAN KEY=VALUE ...
PLAN is default, an ID or a unique name. Resolve conflicts with id:2, name:2,
id:0 (the default) or name:default. Use file:PATH to validate a file explicitly.
Use - for graph JSON on stdin. Before applying a saved plan, match the
translation engine on its selected tab to the same tab in the app.
FORMAT is txt, srt, translated_srt or wav. SOURCE defaults to mic.
Example: graph set 1 translate.tab=2 route.mic_chatbox.translate=false
Experimental file mode only. No plan is activated.
Exit codes: 0 success, 2 usage, 3 invalid input or plan, 4 conflict,
5 live mode unavailable, 6 lock timeout or I/O error."#;

#[derive(Debug)]
enum Error {
    Usage,
    Plan(PlanError),
}
use Error::Usage;
type Result<T> = std::result::Result<T, Error>;
impl From<PlanError> for Error {
    fn from(e: PlanError) -> Self {
        Self::Plan(e)
    }
}

impl Error {
    fn report(self, json_mode: bool) -> ExitCode {
        use PlanError::*;
        let (status, code, message) = match &self {
            Usage => (2, "Usage", "Invalid arguments. Run astarot-graph --help."),
            Error::Plan(e) => match e {
                NotFound => (3, "NotFound", "No such plan."),
                RevisionConflict => (4, "RevisionConflict", "The plan or its name changed. Check plan list before retrying."),
                OutputExists => (4, "OutputExists", "Choose a new preset file."),
                UnresolvedNodes => (3, "UnresolvedNodes", "Unknown or invalid plan. The original is read-only."),
                ValidationFailed(_) => (3, "ValidationFailed", "Validation failed."),
                UnsupportedInSchema => (
                    3,
                    "UnsupportedInSchema",
                    "Unsupported node, parameter or connection in schema 1 or 2.",
                ),
                SizeLimitExceeded => (3, "SizeLimitExceeded", "The document exceeds 64 KiB."),
                PolicyDenied => (3, "PolicyDenied", "First run plan save default --name <name>."),
                LiveUnavailable => (
                    5,
                    "LiveUnavailable",
                    "Live selection is unavailable. Use plan apply --preset FILE to import a copy.",
                ),
                LockTimeout => (6, "LockTimeout", "Timed out waiting for the settings lock. Retry the save."),
                Io => (6, "Io", "Cannot read or write the requested file."),
            },
        };
        let details = match self {
            Error::Plan(ValidationFailed(issues)) => json!(issues),
            Error::Plan(UnsupportedInSchema) => json!({"schema":2}),
            _ => Value::Null,
        };
        if json_mode {
            let _ = writeln!(
                io::stdout(),
                "{}",
                json!({"ok":false,"error":{"code":code,"message":message,"details":details}})
            );
        } else {
            eprintln!("{code}: {message}");
            if let Some(issues) = details.as_array() {
                for issue in issues {
                    eprintln!("{issue}");
                }
            }
        }
        ExitCode::from(status)
    }
}

#[derive(Default)]
struct Args {
    words: Vec<String>,
    dir: Option<PathBuf>,
    rev: Option<u64>,
    help: bool,
    dry: bool,
    raw: bool,
    name: Option<String>,
    preset: Option<PathBuf>,
    id: Option<String>,
    sets: Vec<String>,
}

fn once<T>(slot: &mut Option<T>, v: T) -> Result<()> {
    if slot.replace(v).is_some() { Err(Usage) } else { Ok(()) }
}

impl Args {
    fn parse(args: Vec<String>) -> Result<Self> {
        let mut a = Self::default();
        let mut iter = args.into_iter();
        let mut mode = None;
        while let Some(arg) = iter.next() {
            let mut value = || iter.next().filter(|v| !v.is_empty() && !v.starts_with("--")).ok_or(Usage);
            match arg.as_str() {
                "--config-dir" => once(&mut a.dir, value()?.into())?,
                "--expected-rev" => once(&mut a.rev, value()?.parse().map_err(|_| Usage)?)?,
                "--name" => once(&mut a.name, value()?)?,
                "--preset" => once(&mut a.preset, value()?.into())?,
                "--id" => once(&mut a.id, value()?)?,
                "--set" => a.sets.push(value()?),
                "--help" | "-h" => a.help = true,
                "--raw" => a.raw = true,
                "--dry-run" => a.dry = true,
                "--json" => (),
                "--mode" => once(&mut mode, value()?)?,
                "-" => a.words.push(arg),
                s if s.starts_with('-') => return Err(Usage),
                _ => a.words.push(arg),
            }
        }
        match mode.as_deref() {
            None | Some("file") => Ok(a),
            Some("live") => Err(PlanError::LiveUnavailable.into()),
            _ => Err(Usage),
        }
    }

    fn request(&self, library: &Library, observed: &mut Option<u64>) -> Result<Request> {
        use Request::*;
        let args: Vec<_> = self.words.iter().map(String::as_str).collect();
        let [axis, action, rest @ ..] = args.as_slice() else {
            return Err(Usage);
        };
        let operation = (*axis, *action);
        if (self.raw && operation != ("graph", "json"))
            || ((self.id.is_some() || !self.sets.is_empty()) && operation != ("graph", "add"))
            || ((self.name.is_some() || self.preset.is_some()) && !matches!(operation, ("plan", "save" | "apply")))
            || (self.rev.is_some() && operation == ("plan", "apply"))
        {
            return Err(Usage);
        }
        let mut resolve = |s: &str| resolve(library, s, observed);
        Ok(match (operation, rest) {
            (("plan", "list"), []) => ListPlans,
            (("plan", "show"), [s]) => GetPlan(resolve(s)?),
            (("plan", "validate"), [s]) => {
                let file = |path: &str| -> Result<Request> {
                    Ok(ValidateDocument {
                        bytes: graph::read_document(Path::new(path))?,
                        graph: false,
                    })
                };
                if let Some(path) = s.strip_prefix("file:") {
                    file(path)?
                } else {
                    match resolve(s) {
                        Ok(id) => ValidatePlan(id),
                        Err(Error::Plan(PlanError::NotFound))
                            if !s.starts_with("name:")
                                && (Path::new(s).is_file() || s.ends_with(".json") || s.contains(std::path::is_separator)) =>
                        {
                            file(s)?
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
            (("graph", "validate"), ["-"]) => {
                let mut bytes = Vec::new();
                io::stdin().take(65537).read_to_end(&mut bytes).map_err(|_| PlanError::Io)?;
                ValidateDocument { bytes, graph: true }
            }
            (("graph", "validate"), [s]) => ValidatePlan(resolve(s)?),
            (("plan", "save"), [s]) => match (&self.name, &self.preset) {
                (Some(name), None) => SavePlan {
                    id: resolve(s)?,
                    name: name.clone(),
                },
                (None, Some(_)) => ExportPreset(resolve(s)?),
                _ => return Err(Usage),
            },
            (("plan", "apply"), []) => ImportPreset {
                bytes: graph::read_document(self.preset.as_deref().ok_or(Usage)?)?,
                name: self.name.clone().unwrap_or_else(|| "Imported".into()),
            },
            (("plan", "apply"), [_]) if self.preset.is_none() && self.name.is_none() => {
                return Err(PlanError::LiveUnavailable.into());
            }
            (("graph", "json"), [s]) => GetGraph {
                id: resolve(s)?,
                raw: self.raw,
            },
            (("graph", action), [s, params @ ..]) => {
                let ops = match (action, params) {
                    ("set", [_, ..]) => params
                        .iter()
                        .map(|pair| {
                            let (key, value) = pair.split_once('=').ok_or(Usage)?;
                            Ok(Edit::Set {
                                key: key.into(),
                                value: value.into(),
                            })
                        })
                        .collect::<Result<_>>()?,
                    ("add", [kind]) => {
                        let mut source = None;
                        for param in &self.sets {
                            once(&mut source, param.strip_prefix("source=").ok_or(Usage)?.into())?;
                        }
                        vec![Edit::Add {
                            kind: (*kind).into(),
                            id: self.id.clone(),
                            source,
                        }]
                    }
                    ("rm", [node]) => vec![Edit::Remove { id: (*node).into() }],
                    ("connect" | "disconnect", [from, to]) => vec![Edit::Connect {
                        from: (*from).into(),
                        to: (*to).into(),
                        on: action == "connect",
                    }],
                    _ => return Err(Usage),
                };
                MutateGraph { id: resolve(s)?, ops }
            }
            _ => return Err(Usage),
        })
    }
}

fn resolve(library: &Library, s: &str, observed: &mut Option<u64>) -> Result<u64> {
    if let Some(id) = s.strip_prefix("id:") {
        return id.parse().map_err(|_| Usage);
    }
    let explicit_name = s.strip_prefix("name:");
    let name = explicit_name.unwrap_or(s);
    let id = match (explicit_name, s) {
        (Some(_), _) => None,
        (_, "default") => Some(0),
        _ => s.parse::<u64>().ok(),
    };
    let Response::Plans(plans) = library.execute(Request::ListPlans, None, false)? else {
        unreachable!()
    };
    resolve_candidates(library, &plans, id, name, observed)
}

fn resolve_candidates(
    library: &Library,
    plans: &[Summary],
    id: Option<u64>,
    name: &str,
    observed: &mut Option<u64>,
) -> Result<u64> {
    let mut matches = plans.iter().filter(|p| p.id != 0 && p.name.as_deref() == Some(name));
    let named = matches.next();
    let numbered = match id {
        Some(id) if library.contains_id(id)? => Some(id),
        _ => None,
    };
    if matches.next().is_some() || matches!((numbered, named), (Some(id), Some(plan)) if id != plan.id) {
        return Err(PlanError::ValidationFailed(vec!["ambiguous plan, use id:NUMBER or name:NAME".into()]).into());
    }
    let selected = numbered.or_else(|| named.map(|p| p.id)).ok_or(PlanError::NotFound)?;
    // A concurrent rename after the listing must not redirect this edit.
    *observed = plans.iter().find(|p| p.id == selected).and_then(|p| p.revision);
    Ok(selected)
}

#[cfg(unix)]
fn running(dir: &Path) -> bool {
    let path = dir.join(format!(".{}.instance.lock", astarot_app_identity::APP_ID.current()));
    path.is_file()
        && std::fs::File::open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
}

#[cfg(windows)]
fn running(_: &Path) -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
    };
    let name: Vec<_> = format!("{}-sim\0", astarot_app_identity::APP_ID.current())
        .encode_utf16()
        .collect();
    // SAFETY: name is NUL-terminated and the handle is closed once without acquiring it.
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            return false;
        }
        CloseHandle(handle);
        true
    }
}

fn execute(library: &Library, a: &Args, request: Request, observed: Option<u64>) -> Result<Response> {
    let source = match &request {
        Request::SavePlan { id, .. } | Request::MutateGraph { id, .. } => Some(*id),
        _ => None,
    };
    Ok(library.execute_checked(request, a.rev.or(observed), a.dry, || {
        let Some(id) = source else { return Ok(()) };
        let selector = a.words.get(2).ok_or(PlanError::RevisionConflict)?;
        if selector.starts_with("id:") {
            return Ok(());
        }
        let mut revision = None;
        match resolve(library, selector, &mut revision) {
            Ok(current) if id == current && observed == revision => Ok(()),
            Err(Error::Plan(PlanError::Io)) => Err(PlanError::Io),
            _ => Err(PlanError::RevisionConflict),
        }
    })?)
}

fn preset_warning(location: Option<&Path>, json_mode: bool) -> Value {
    let message = match location {
        Some(path) => format!("Preset published at {}. The destination changed.", path.display()),
        None => "Preset published. Its current location could not be verified.".into(),
    };
    if !json_mode {
        eprintln!("{message}");
    }
    json!({"code":"PresetPublished","message":message,"path":location.and_then(Path::to_str)})
}

fn run(args: Vec<String>, json_mode: bool) -> Result<()> {
    let a = Args::parse(args)?;
    if a.help {
        println!("{HELP}");
        return Ok(());
    }
    let directory = match a
        .dir
        .clone()
        .or_else(|| astarot_app_identity::env::CONFIG_DIR.value_os().map(PathBuf::from))
    {
        Some(path) => path,
        None => env::current_exe()
            .map_err(|_| PlanError::Io)?
            .parent()
            .ok_or(PlanError::Io)?
            .to_owned(),
    };
    let library = Library { directory: &directory };
    let mut observed = None;
    let request = a.request(&library, &mut observed)?;
    let export = matches!(request, Request::ExportPreset(_));
    let update = matches!(
        request,
        Request::MutateGraph { .. } | Request::SavePlan { .. } | Request::ImportPreset { .. }
    );
    if a.rev.is_some() && !update && !export {
        return Err(Usage);
    }
    if let (Some(expected), Some(actual)) = (a.rev, observed)
        && expected != actual
    {
        return Err(PlanError::RevisionConflict.into());
    }
    let response = execute(&library, &a, request, observed)?;
    let mut warning = None;
    if export
        && let Response::Document(data) = &response
        && let graph::PresetLocation::Changed(location) = graph::write_preset(a.preset.as_deref().ok_or(Usage)?, data, a.dry)?
    {
        warning = Some(preset_warning(location.as_deref(), json_mode));
    }
    if update && !a.dry {
        if let Response::Document(data) = &response
            && library.saved_provider_matches(data) == Some(false)
        {
            eprintln!(
                "Saved. The translation engine differs. Match it on the selected tab in ASTAROT before applying this plan."
            );
        }
        if running(&directory) {
            eprintln!(
                "ASTAROT is running. Reopen the plan list, match the selected tab's translation engine and reapply the plan."
            );
        } else {
            eprintln!("If ASTAROT is running, reopen the plan list and reapply the plan.");
        }
    }
    let text = if json_mode {
        let mut result = json!({"ok":true,"schema":"graph-cli-exp-1","data":response});
        if let Some(warning) = warning {
            result["warning"] = warning;
        }
        result.to_string()
    } else if let Response::Plans(rows) = response {
        let mut text = String::from("ID\tREV\tSCHEMA\tSTATUS\tNAME");
        for row in rows {
            let status = if row.broken {
                "broken"
            } else if row.unresolved {
                "unresolved"
            } else {
                "ok"
            };
            text.push_str(&format!(
                "\n{}\t{}\t{}\t{}\t{}",
                row.id,
                row.revision.unwrap_or_default(),
                row.schema.unwrap_or_default(),
                status,
                row.name.unwrap_or_default()
            ));
        }
        text
    } else {
        serde_json::to_string_pretty(&response).map_err(|_| PlanError::Io)?
    };
    writeln!(io::stdout(), "{text}").map_err(|_| PlanError::Io)?;
    Ok(())
}

fn main() -> ExitCode {
    let Ok(args) = env::args_os()
        .skip(1)
        .map(|v| v.into_string())
        .collect::<std::result::Result<Vec<_>, _>>()
    else {
        return Usage.report(false);
    };
    let json_mode = args.iter().any(|s| s == "--json");
    match run(args, json_mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => error.report(json_mode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_openable_id_missing_from_the_listing_still_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        for name in ["one", "1"] {
            library
                .execute(
                    Request::SavePlan {
                        id: 0,
                        name: name.into(),
                    },
                    None,
                    false,
                )
                .unwrap();
        }
        let Response::Plans(mut plans) = library.execute(Request::ListPlans, None, false).unwrap() else {
            unreachable!()
        };
        plans.retain(|plan| plan.id != 1);
        let mut observed = None;
        assert!(matches!(
            resolve_candidates(&library, &plans, Some(1), "1", &mut observed),
            Err(Error::Plan(PlanError::ValidationFailed(_)))
        ));
        assert_eq!(resolve_candidates(&library, &plans, Some(1), "01", &mut observed).unwrap(), 1);
        assert_eq!(resolve_candidates(&library, &plans, None, "1", &mut observed).unwrap(), 2);
        assert_eq!(observed, Some(1));
    }

    #[test]
    fn another_plan_claiming_the_name_blocks_the_pending_edit() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library { directory: dir.path() };
        for name in ["other", "target", "target"] {
            library.execute(Request::SavePlan { id: 0, name: name.into() }, None, false).unwrap();
        }
        let list = || {
            let Response::Plans(rows) = library.execute(Request::ListPlans, None, false).unwrap() else { unreachable!() };
            rows
        };
        // Read row 1 before the renames and the rest afterwards. At every
        // instant at least two rows have the name, but this list shows one.
        let mut rows = list();
        let rename = |id, name: &str| Request::MutateGraph { id, ops: vec![Edit::Set { key: "plan.name".into(), value: name.into() }] };
        library.execute(rename(1, "target"), None, false).unwrap();
        library.execute(rename(3, "other"), None, false).unwrap();
        rows.truncate(2);
        rows.extend(list().into_iter().skip(2));
        let args = Args::parse(["graph", "set", "name:target", "plan.name=changed"].map(String::from).to_vec()).unwrap();
        let mut observed = None;
        let selected = resolve_candidates(&library, &rows, None, "target", &mut observed).unwrap();
        let request = rename(selected, "changed");
        let result = execute(&library, &args, request, observed);
        assert!(matches!(result, Err(Error::Plan(PlanError::RevisionConflict))), "{result:?}");
        let Response::Document(plan) = library.execute(Request::GetPlan(2), None, false).unwrap() else { panic!() };
        assert_eq!(plan["name"], "target");
        assert_eq!(plan["revision"], 1);
        let explicit = Args::parse(["graph", "set", "id:2", "plan.name=changed"].map(String::from).to_vec()).unwrap();
        let request = explicit.request(&library, &mut None).unwrap();
        execute(&library, &explicit, request, None).unwrap();
    }

    #[test]
    fn published_warning_only_reports_a_verified_path() {
        let warning = preset_warning(Some(Path::new("moved/demo.json")), true);
        assert_eq!(warning["code"], "PresetPublished");
        assert_eq!(warning["path"], "moved/demo.json");
        assert_eq!(preset_warning(None, true)["path"], Value::Null);
    }
}
