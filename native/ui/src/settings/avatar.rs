//! The renderer has no reference to CoreLink. Its only replies are process exit codes.
use super::*;
use crate::core_link::talk_ai::{Mode, Phase, Snapshot};
use astarot_i18n::keys::talk_ai::avatar::problem;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
    sync::mpsc,
};

struct Worker {
    child: Option<Child>,
    send: mpsc::SyncSender<Value>,
}

impl Worker {
    fn start(executable: &Path, selection: &Value) -> std::io::Result<Self> {
        let mut cmd = Command::new(executable);
        astarot_app_identity::appimage::restore_host_environment(&mut cmd);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .arg("--talk-avatar")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        let (send, rx) = mpsc::sync_channel::<Value>(32);
        let first = selection.clone();
        let worker = Self {
            child: Some(child),
            send,
        };
        std::thread::Builder::new()
            .name("avatar-cues".into())
            .spawn(move || {
                for value in std::iter::once(first).chain(rx) {
                    if writeln!(pipe, "{value}").is_err() {
                        break;
                    }
                }
            })?;
        Ok(worker)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Close stdin even during a load. Reap off the UI thread, with a deadline for a stuck GPU.
        let child = self.child.take();
        let _ = std::thread::Builder::new()
            .name("avatar-exit".into())
            .spawn(move || {
                let Some(mut child) = child else { return };
                for _ in 0..100 {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = child.kill();
                let _ = child.wait();
            });
    }
}

#[derive(Default)]
pub(super) struct Avatar {
    executable: Option<PathBuf>,
    selection: Option<Value>,
    worker: Option<Worker>,
    seq: u64,
    pub(super) error: Option<astarot_i18n::Key>,
}

fn direct(view: &Snapshot) -> Option<u64> {
    (view.mode == Some(Mode::Direct) && view.phase == Phase::Ready)
        .then_some(view.session_id)
        .flatten()
}

impl SettingsApp {
    /// Use the desktop executable's isolated renderer for direct conversations.
    #[must_use]
    pub fn with_avatar_renderer(mut self, executable: PathBuf) -> Self {
        self.avatar.executable = Some(executable);
        self
    }
}

impl Avatar {
    pub(super) fn running(&self) -> bool {
        self.worker.is_some()
    }
    pub(super) fn sync(
        &mut self,
        link: &CoreLink,
        config: &Config,
        view: &Snapshot,
        monitor: Option<cpui::Monitor>,
        ended: bool,
    ) {
        let Some(id) = direct(view)
            .filter(|_| !ended && link.is_ready() && config.read(keys::TALK_AI_AVATAR_OVERLAY))
        else {
            self.worker = None;
            self.selection = None;
            self.error = None;
            self.seq = link.push_seq();
            return;
        };
        let path = config.read(keys::TALK_AI_AVATAR_MODEL);
        let Some(executable) = &self.executable else {
            return;
        };
        let area = monitor.map(|m| {
            let a = m.work_area;
            [a.x, a.y, a.w, a.h, m.scale]
        });
        let selection = json!({"session":id,"path":path,"size":config.read(keys::TALK_AI_AVATAR_SIZE),
            "left":config.read(keys::TALK_AI_AVATAR_CORNER)=="bottom_left","area":area});
        if self.selection.as_ref() != Some(&selection) {
            self.worker = None;
            self.error = None;
            if path.is_empty() {
                self.error = Some(problem::AVATAR_OVERLAY_MODEL_MISSING);
            } else {
                match Worker::start(executable, &selection) {
                    Ok(worker) => self.worker = Some(worker),
                    Err(_) => self.error = Some(problem::AVATAR_MODEL_UNREADABLE),
                }
            }
            self.selection = Some(selection);
        }
        let Some(worker) = &mut self.worker else {
            return;
        };
        match worker.child.as_mut().unwrap().try_wait() {
            Ok(None) => {}
            status => {
                self.error = Some(match status.ok().flatten().and_then(|s| s.code()) {
                    Some(10) => problem::AVATAR_OVERLAY_MODEL_MISSING,
                    Some(11) => problem::AVATAR_OVERLAY_MODEL_TOO_LARGE,
                    Some(12) => problem::AVATAR_OVERLAY_MODEL_UNREADABLE,
                    Some(13) => problem::AVATAR_MODEL_NOT_VRM,
                    Some(14) => problem::AVATAR_MODEL_EXTERNAL_IMAGE,
                    Some(15) => problem::AVATAR_MODEL_IMAGES_TOO_LARGE,
                    _ => problem::AVATAR_MODEL_UNREADABLE,
                });
                self.worker = None;
                return;
            }
        }
        for push in link.pushes_since(self.seq) {
            self.seq = push.seq;
            if current_cue(&push, id) {
                let _ = worker.send.try_send(push.result);
            }
        }
    }
}

#[test]
fn only_a_ready_direct_session_owns_a_window() {
    let mut view = Snapshot {
        session_id: Some(7),
        mode: Some(Mode::Direct),
        phase: Phase::Ready,
        ..Default::default()
    };
    assert_eq!(direct(&view), Some(7));
    view.mode = Some(Mode::Proxy);
    assert_eq!(direct(&view), None);
    view.mode = Some(Mode::Direct);
    view.phase = Phase::Stopping;
    assert_eq!(direct(&view), None);
}

fn current_cue(push: &crate::core_link::Push, id: u64) -> bool {
    push.status == 200
        && push.endpoint == "/run/talk_ai_avatar"
        && push.result["session_id"].as_u64() == Some(id)
}

#[test]
fn a_previous_session_and_other_notifications_cannot_move_the_face() {
    let mut cue = crate::core_link::Push {
        seq: 1,
        status: 200,
        endpoint: "/run/talk_ai_avatar".into(),
        result: json!({"session_id":9}),
    };
    assert!(current_cue(&cue, 9));
    assert!(!current_cue(&cue, 10));
    cue.endpoint = "/run/talk_ai_status".into();
    assert!(!current_cue(&cue, 9));
}
