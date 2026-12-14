//! A shared plan describes fixed, typed edges. Machine bindings and free text never cross this boundary.
use super::*;
use std::{
    fs,
    io::{self, ErrorKind::InvalidData, Read, Write},
    path::Path,
};

const LIMIT: u64 = 65536;

fn fields(value: &Value) -> usize {
    match value {
        Value::Object(map) => map.len() + map.values().map(fields).sum::<usize>(),
        Value::Array(list) => list.iter().map(fields).sum(),
        _ => 0,
    }
}

fn member_count(bytes: &[u8]) -> usize {
    let mut quoted = false;
    let mut count = 0;
    let mut iter = bytes.iter();
    while let Some(byte) = iter.next() {
        match *byte {
            b'"' => quoted = !quoted,
            b'\\' if quoted => {
                iter.next();
            }
            b':' if !quoted => count += 1,
            _ => {}
        }
    }
    count
}

impl Project {
    fn portable(&self, core: &Core) -> bool {
        let engines = core.config().get("SELECTABLE_TRANSLATION_ENGINE_LIST");
        self.unresolved.is_empty()
            && TABS.contains(&self.tab.as_str())
            && self.valid_files()
            && self.engines.iter().all(|(_, e)| engines.as_array().is_some_and(|list| list.iter().any(|v| v == e)))
            && [self.own.to_stored(), self.targets.to_stored()].iter().all(|tabs| {
                TABS.iter().all(|tab| {
                    tabs[*tab].as_object().is_some_and(|slots| {
                        slots.values().all(|slot| {
                            crate::languages::known_language(
                                slot["language"].as_str().unwrap_or_default(),
                                slot["country"].as_str().unwrap_or_default(),
                            )
                        })
                    })
                })
            })
    }

    fn share(&self) -> Value {
        json!({"format":"astarot-routes-1","tab":self.tab,"routes":self.routes.to_stored(),
               "own":self.own.to_stored(),"targets":self.targets.to_stored(),"engines":self.engines.to_stored(),"files":self.files})
    }
}

impl Core {
    pub fn shared_plan(&self, project: &Project) -> io::Result<String> {
        if !project.portable(self) {
            return Err(InvalidData.into());
        }
        Ok(serde_json::to_string_pretty(&project.share())?)
    }

    pub fn export_plan(&self, project: &Project, preview: &str, path: &Path) -> io::Result<()> {
        if self.shared_plan(project)? != preview || path.extension().is_none_or(|s| s != "json") {
            return Err(InvalidData.into());
        }
        let mut file = fs::File::create_new(path)?;
        if let Err(err) = file.write_all(preview.as_bytes()).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(err);
        }
        Ok(())
    }

    pub fn import_plan(&self, path: &Path, name: String) -> io::Result<Project> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() || meta.len() > LIMIT {
            return Err(InvalidData.into());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(InvalidData.into());
        }
        let data: Value = serde_json::from_slice(&bytes)?;
        // A fixed document cannot have two definitions for the same edge.
        // Every colon outside strings belongs to exactly one object member.
        if member_count(&bytes) != fields(&data) {
            return Err(InvalidData.into());
        }
        let project = Project {
            id: 0,
            revision: 0,
            name,
            tab: data["tab"].as_str().ok_or(InvalidData)?.into(),
            routes: RouteSwitches::from_stored(&data["routes"]),
            own: YourLanguages::from_stored(&data["own"]),
            targets: TargetLanguages::from_stored(&data["targets"]),
            engines: TabEngines::from_stored(&data["engines"]),
            files: serde_json::from_value(data["files"].clone())?,
            unresolved: vec![],
        };
        // Reconstruct every edge. No user-defined endpoints, loops or extra fields.
        if !project.portable(self) || project.share() != data {
            return Err(InvalidData.into());
        }
        self.save_project(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};
    #[test]
    fn failed_import_keeps_the_old_plan_and_the_incoming_file_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let old = core.save_project(core.default_project().duplicate("first".into())).unwrap();
        assert!(core.select_project(old.clone(), core.delivery_epoch()));
        let path = dir.path().join("incoming.json");
        let json = core.shared_plan(&old).unwrap();
        fs::write(&path, &json).unwrap();
        // No project number remains. An unrelated damaged file must survive recovery too.
        let damaged = core.project_path(2);
        fs::write(&damaged, b"{").unwrap();
        let mut last = old.clone();
        last.id = u64::MAX;
        let occupied = core.project_path(last.id);
        fs::write(&occupied, last.encode().to_string()).unwrap();
        assert!(core.import_plan(&path, "copy".into()).is_err());
        assert_eq!(core.active_project(), Some(old.clone()));
        assert_eq!(core.broken_plans(), [2]);
        assert_eq!(fs::read_to_string(&path).unwrap(), json);
        fs::remove_file(occupied).unwrap();
        let copy = core.import_plan(&path, "copy".into()).unwrap();
        assert_eq!(copy.id, 3);
        assert_eq!(fs::read_to_string(damaged).unwrap(), "{");
        assert_eq!(core.active_project(), Some(old));
    }

    #[test]
    fn sharing_keeps_edges_but_neither_free_text_nor_permission() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut copy = core.default_project().duplicate("test-secret-token".into());
        copy.files = [7, 3, 1, 0];
        copy.routes.get_mut("chat_chatbox").unwrap().on = false;
        let copy = core.save_project(copy).unwrap();
        let path = dir.path().join("copy.json");
        let preview = core.shared_plan(&copy).unwrap();
        assert!(!preview.contains("test-secret-token"));
        core.export_plan(&copy, &preview, &path).unwrap();
        assert!(core.export_plan(&copy, &preview, &path).is_err());
        let imported = core.import_plan(&path, "Imported".into()).unwrap();
        assert_ne!(copy.id, imported.id);
        assert_eq!(core.shared_plan(&imported).unwrap(), preview);
        assert!(core.active_project().is_none());
        assert!(!core.active_features().contains(&true));
        assert!(!core.saving_files());
        let mut bad = copy.clone();
        bad.engines.set("3", "test-secret-token");
        assert!(core.shared_plan(&bad).is_err());
        for bytes in [
            preview.replacen('{', "{\"tab\":\"1\",", 1),
            preview[..preview.len() / 2].to_owned(),
            " ".repeat(65537),
            preview.replace("}", ",\"path\":\"secret\"}"),
            preview.replace("astarot-routes-1", "unknown"),
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(core.import_plan(&path, "Bad".into()).is_err());
        }
        assert_eq!(core.saved_projects(), [copy, imported]);
        fs::write(&path, preview).unwrap();
        assert!(core.import_plan(&path, "Retry".into()).is_ok());
    }
}
