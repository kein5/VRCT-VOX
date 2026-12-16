//! Device-local consent. A project, preset or imported setting cannot supply a grant.
use super::*;
use crate::config::{Environment, project_file, repair_caption_permission, write_project};

const FILE: &str = "mic-caption-worker.json";
pub(super) const REQUIRED: &str = "mic_caption_permission_required";
pub(super) const FAILED: &str = "mic_caption_worker_failed";

/// Snapshot shown to the user. A click on a stale row cannot approve another target.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionPermission {
    pub address: String,
    pub model: String,
    pub approved: bool,
    pub selected: bool,
    pub available: bool,
    pub needs_repair: bool,
    generation: u64,
}

fn target(env: &Environment, settings: &RealtimeAsrSettings) -> Value {
    json!({
        "node": "mic.recognize.captions",
        "worker": "astarot-pcm-v1",
        "version": env.version,
        "address": settings.base_url,
        "model": settings.model,
    })
}

fn available(settings: &RealtimeAsrSettings) -> bool {
    !settings.bundled()
        && !settings.model.trim().is_empty()
        && astarot_transcription::realtime::session::caption_address(&settings.base_url)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Decision {
    Missing,
    Saved(Value),
    Corrupt(Vec<u8>),
    Unreadable,
}

pub(super) fn load(env: &Environment) -> Decision {
    match project_file::read_bytes(&env.state_dir.join(FILE)) {
        Ok(bytes) => match project_file::parse_json(&bytes) {
            Ok(value) => Decision::Saved(value),
            Err(_) => Decision::Corrupt(bytes),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Decision::Missing,
        Err(_) => Decision::Unreadable,
    }
}

impl State {
    pub(super) fn failure_reason(&self, i: usize) -> Option<String> {
        let owner = self.owners[i].as_ref();
        if owner.is_some_and(|o| o.session.uses_caption_child() && o.session.error().is_some()) {
            return Some(FAILED.into());
        }
        self.errors[i]
            .clone()
            .or_else(|| owner?.session.error().map(|code| code.to_string()))
    }

    fn permission(&self, env: &Environment) -> CaptionPermission {
        let available = available(&self.settings);
        CaptionPermission {
            address: self.settings.base_url.clone(),
            model: self.settings.model.clone(),
            approved: available && self.grant == Decision::Saved(target(env, &self.settings)),
            selected: matches!(&self.grant, Decision::Saved(g) if g != false),
            needs_repair: matches!(self.grant, Decision::Corrupt(_) | Decision::Unreadable),
            available,
            generation: self.generation[index(Source::Mic)],
        }
    }

    pub(super) fn external(&self, env: &Environment, source: Source) -> Result<bool, String> {
        if source != Source::Mic
            || matches!(
                self.grant,
                Decision::Missing | Decision::Saved(Value::Bool(false))
            )
        {
            return Ok(false);
        }
        self.permission(env)
            .approved
            .then_some(true)
            .ok_or_else(|| REQUIRED.into())
    }
}

impl Core {
    // Hold settings_lock across this and the setting change. Switching back to an
    // earlier address must not revive a grant, even across an app restart.
    pub(super) fn expire_caption_permission(&self, next: &RealtimeAsrSettings) -> bool {
        let expected = {
            let state = self.realtime().state();
            let old = &state.settings;
            let Decision::Saved(grant) = &state.grant else {
                return true;
            };
            if (next.server == old.server
                && next.base_url == old.base_url
                && next.model == old.model)
                || grant == false
                || grant.is_null()
            {
                return true;
            }
            grant.clone()
        };
        let path = self.config().environment().state_dir.join(FILE);
        if write_project(&path, Some(&expected), &Value::Null).is_err() {
            return false;
        }
        self.realtime().state().grant = Decision::Saved(Value::Null);
        true
    }

    pub fn caption_permission(&self) -> CaptionPermission {
        self.realtime()
            .state()
            .permission(self.config().environment())
    }

    /// Only the local screen can grant access. Never open a device as a side effect.
    pub fn set_caption_permission(&self, shown: &CaptionPermission, allow: bool) -> bool {
        let env = self.config().environment();
        let _settings = self
            .realtime()
            .settings_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (expected, next) = {
            let state = self.realtime().state();
            if state.closed || &state.permission(env) != shown || (allow && !shown.available) {
                return false;
            }
            (
                state.grant.clone(),
                if allow {
                    target(env, &state.settings)
                } else {
                    json!(false)
                },
            )
        };
        let path = env.state_dir.join(FILE);
        let saved = match expected {
            Decision::Missing => write_project(&path, None, &next),
            Decision::Saved(value) => write_project(&path, Some(&value), &next),
            Decision::Corrupt(bytes) => repair_caption_permission(&path, &bytes, &next),
            Decision::Unreadable => return false,
        };
        if saved.is_err() {
            return false;
        }
        {
            let mut state = self.realtime().state();
            self.invalidate_locked(&mut state, Source::Mic);
            state.grant = Decision::Saved(next);
            state.manual_mic_start = true;
        }
        drop(_settings);
        self.publish_realtime_toggle(Source::Mic, None);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};

    #[test]
    fn only_the_approved_node_version_and_destination_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let env = core.config().environment();
        let settings =
            RealtimeAsrSettings::from_stored(&json!({"server":"external","model":"test"}));
        core.realtime().state().settings = settings.clone();
        assert!(core.set_caption_permission(&core.caption_permission(), true));
        let restarted = Realtime::new(core.config());
        let mut state = restarted.state();
        state.settings = settings.clone();
        assert_eq!(state.external(env, Source::Mic), Ok(true));
        for key in ["node", "version", "worker", "address", "model"] {
            let mut other = target(env, &settings);
            other[key] = json!("changed");
            state.grant = Decision::Saved(other);
            assert_eq!(state.external(env, Source::Mic), Err(REQUIRED.into()));
            assert_eq!(state.external(env, Source::Speaker), Ok(false));
        }
        drop(state);
        assert!(core.set_caption_permission(&core.caption_permission(), false));
        assert_eq!(load(env), Decision::Saved(json!(false)));
    }

    #[test]
    fn unreadable_decisions_cannot_grant_access_or_fall_back_to_direct() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"{").unwrap();
        let core = core(dir.path(), Services::default());
        let shown = core.caption_permission();
        assert!(!shown.selected && !shown.approved && shown.needs_repair);
        assert_eq!(
            core.realtime()
                .state()
                .external(core.config().environment(), Source::Mic),
            Err(REQUIRED.into())
        );
    }

    fn recover_corrupt_decision(allow: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, b"{").unwrap();
        let core = core(dir.path(), Services::default());
        let env = core.config().environment();
        let settings =
            RealtimeAsrSettings::from_stored(&json!({"server":"external","model":"test"}));
        core.realtime().state().settings = settings.clone();
        let shown = core.caption_permission();
        assert_eq!(std::fs::read(&path).unwrap(), b"{");
        assert!(core.set_caption_permission(&shown, allow));
        let restarted = Realtime::new(core.config());
        let mut state = restarted.state();
        state.settings = settings;
        assert_eq!(state.external(env, Source::Mic), Ok(allow));
        assert_eq!(state.permission(env).selected, allow);
        assert!(
            std::fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("mic-caption-worker.json.unreadable-")
                        && std::fs::read(entry.path()).unwrap() == b"{"
                })
        );
    }

    #[test]
    fn allow_repairs_corrupt_decision() {
        recover_corrupt_decision(true);
    }

    #[test]
    fn revoke_repairs_corrupt_decision() {
        recover_corrupt_decision(false);
    }

    #[test]
    fn repair_does_not_overwrite_a_newer_decision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, b"{").unwrap();
        let core = core(dir.path(), Services::default());
        let shown = core.caption_permission();
        for newer in ["[", "null", "false"] {
            std::fs::write(&path, newer).unwrap();
            assert!(!core.set_caption_permission(&shown, false));
            assert_eq!(std::fs::read(&path).unwrap(), newer.as_bytes());
        }
    }

    #[test]
    fn unreadable_files_are_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::create_dir(&path).unwrap();
        let core = core(dir.path(), Services::default());
        let shown = core.caption_permission();
        assert!(!shown.selected && !shown.approved);
        assert_eq!(
            core.realtime()
                .state()
                .external(core.config().environment(), Source::Mic),
            Err(REQUIRED.into())
        );
        assert!(!core.set_caption_permission(&shown, false));
        assert!(path.is_dir());
    }
}
