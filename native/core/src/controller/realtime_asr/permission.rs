//! Device-local consent. A project, preset or imported setting cannot supply a grant.
use super::*;
use crate::config::{Environment, project_file, write_project};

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

pub(super) fn load(env: &Environment) -> Option<Value> {
    match project_file::read(&env.state_dir.join(FILE)) {
        Ok(value) => Some(value),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(Value::Null),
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
            approved: available && self.grant.as_ref() == Some(&target(env, &self.settings)),
            selected: self.grant.as_ref().is_some_and(|g| g != false),
            available,
            generation: self.generation[index(Source::Mic)],
        }
    }

    pub(super) fn external(&self, env: &Environment, source: Source) -> Result<bool, String> {
        if source != Source::Mic || self.grant.as_ref().is_none_or(|g| g == false) {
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
            if (next.server == old.server
                && next.base_url == old.base_url
                && next.model == old.model)
                || state
                    .grant
                    .as_ref()
                    .is_none_or(|g| g == false || g.is_null())
            {
                return true;
            }
            state.grant.clone()
        };
        let path = self.config().environment().state_dir.join(FILE);
        if write_project(&path, expected.as_ref(), &Value::Null).is_err() {
            return false;
        }
        self.realtime().state().grant = Some(Value::Null);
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
        if write_project(&env.state_dir.join(FILE), expected.as_ref(), &next).is_err() {
            return false;
        }
        {
            let mut state = self.realtime().state();
            self.invalidate_locked(&mut state, Source::Mic);
            state.grant = Some(next);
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
            state.grant = Some(other);
            assert_eq!(state.external(env, Source::Mic), Err(REQUIRED.into()));
            assert_eq!(state.external(env, Source::Speaker), Ok(false));
        }
        drop(state);
        assert!(core.set_caption_permission(&core.caption_permission(), false));
        assert_eq!(load(env), Some(json!(false)));
    }

    #[test]
    fn unreadable_decisions_cannot_grant_access_or_fall_back_to_direct() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), b"{").unwrap();
        let core = core(dir.path(), Services::default());
        let shown = core.caption_permission();
        assert!(shown.selected && !shown.approved);
        assert_eq!(
            core.realtime()
                .state()
                .external(core.config().environment(), Source::Mic),
            Err(REQUIRED.into())
        );
    }
}
