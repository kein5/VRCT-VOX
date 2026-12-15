//! The renderer has no reference to CoreLink. Its only replies are process exit codes.
use super::*;
use crate::core_link::talk_ai::{Mode, Phase, Snapshot};
use astarot_i18n::keys::talk_ai::avatar::problem;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::Write,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
};

#[derive(Default)]
struct Pending(VecDeque<Value>);

impl Pending {
    fn push(&mut self, value: Value) {
        if value["state"] != "speaking" {
            // Each state is a complete snapshot. It supersedes all queued speech.
            self.0.clear();
        } else if self.0.len() == 32 {
            // Keep a stop at the front even when the next answer arrives in a burst.
            let index = usize::from(self.0[0]["state"] != "speaking");
            self.0.remove(index);
        }
        self.0.push_back(value);
    }
}

struct Worker {
    child: Child,
    pending: Arc<Mutex<Pending>>,
    wake: Option<mpsc::SyncSender<()>>,
}

impl Worker {
    fn start(executable: &Path, selection: &Value, resume: Option<Value>) -> std::io::Result<Self> {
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
        let (wake, rx) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let first = selection.clone();
        let worker = Self {
            child,
            pending: pending.clone(),
            wake: Some(wake),
        };
        std::thread::Builder::new()
            .name("avatar-cues".into())
            .spawn(move || {
                if writeln!(pipe, "{first}").is_err() {
                    return;
                }
                if let Some(state) = resume
                    && writeln!(pipe, "{state}").is_err()
                {
                    return;
                }
                for () in rx {
                    loop {
                        let value = pending.lock().unwrap().0.pop_front();
                        let Some(value) = value else { break };
                        if writeln!(pipe, "{value}").is_err() {
                            return;
                        }
                    }
                }
            })?;
        Ok(worker)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.pending.lock().unwrap().0.clear();
        self.wake.take();
        for _ in 0..100 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub(super) struct Avatar {
    executable: Option<PathBuf>,
    selection: Option<Value>,
    worker: Option<Worker>,
    retired: Option<std::thread::JoinHandle<()>>,
    latest: Option<Value>,
    speech_ended: Option<Instant>,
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

impl Drop for Avatar {
    fn drop(&mut self) {
        drop(self.worker.take());
        if let Some(task) = self.retired.take() {
            let _ = task.join();
        }
    }
}

impl Avatar {
    fn retire(&mut self) {
        if self.retired.as_ref().is_some_and(|task| task.is_finished()) {
            self.retired.take();
        }
        if let Some(worker) = self.worker.take()
            && let Ok(task) = std::thread::Builder::new()
                .name("avatar-exit".into())
                .spawn(move || drop(worker))
        {
            self.retired = Some(task);
        }
    }

    fn ready_to_replace(&mut self) -> bool {
        self.retire();
        self.selection = None;
        self.error = None;
        self.retired.is_none()
    }

    pub(super) fn running(&self) -> bool {
        self.worker.is_some()
            || self
                .retired
                .as_ref()
                .is_some_and(|task| !task.is_finished())
    }
    fn collect(&mut self, id: u64, pushes: impl IntoIterator<Item = crate::core_link::Push>) {
        for push in pushes {
            self.seq = push.seq;
            if !current_cue(&push, id) {
                continue;
            }
            let mut snapshot = push.result;
            let now = Instant::now();
            if snapshot["state"] == "speaking" {
                self.speech_ended = None;
            } else if let Some(ms) = snapshot["elapsed_since_speech_ms"].as_u64() {
                self.speech_ended = now.checked_sub(Duration::from_millis(ms));
            } else if self
                .latest
                .as_ref()
                .is_none_or(|old| old["session_id"] != id)
            {
                self.speech_ended = Some(now);
            } else {
                // A later notice can replace the initial snapshot in the pending queue.
                let ended = self.speech_ended.get_or_insert(now);
                snapshot["elapsed_since_speech_ms"] =
                    json!(now.saturating_duration_since(*ended).as_millis());
            }
            if let Some(worker) = &self.worker {
                worker.pending.lock().unwrap().push(snapshot.clone());
                // Only the wake-up coalesces. The writer drains the queue on each wake.
                let _ = worker.wake.as_ref().unwrap().try_send(());
            }
            snapshot["tone"] = Value::Null;
            self.latest = Some(snapshot);
        }
    }

    fn resume(&self, id: u64, now: Instant) -> Option<Value> {
        let mut state = self
            .latest
            .as_ref()
            .filter(|v| v["session_id"] == id)?
            .clone();
        if let Some(ended) = self.speech_ended {
            state["elapsed_since_speech_ms"] =
                json!(now.saturating_duration_since(ended).as_millis());
        }
        Some(state)
    }

    pub(super) fn sync(
        &mut self,
        link: &CoreLink,
        config: &Config,
        view: &Snapshot,
        areas: Option<Areas>,
        ended: bool,
    ) {
        let Some(id) = direct(view)
            .filter(|_| !ended && link.is_ready() && config.read(keys::TALK_AI_AVATAR_OVERLAY))
        else {
            self.retire();
            self.selection = None;
            self.error = None;
            self.latest = None;
            self.speech_ended = None;
            self.seq = link.push_seq();
            return;
        };
        let path = config.read(keys::TALK_AI_AVATAR_MODEL);
        let selection = json!({
            "session":id, "path":path, "size":config.read(keys::TALK_AI_AVATAR_SIZE),
            "left":config.read(keys::TALK_AI_AVATAR_CORNER)=="bottom_left",
            "area":areas.map(|a|a.logical), "physical":areas.map(|a|a.physical),
            "output":areas.map(|a|a.output)
        });
        if self.selection.as_ref() != Some(&selection) {
            if !self.ready_to_replace() {
                // No second window while the previous renderer drains or times out.
                self.collect(id, link.pushes_since(self.seq));
                return;
            }
            let Some(executable) = &self.executable else {
                return;
            };
            if path.is_empty() {
                self.error = Some(problem::AVATAR_OVERLAY_MODEL_MISSING);
            } else {
                match Worker::start(executable, &selection, self.resume(id, Instant::now())) {
                    Ok(worker) => self.worker = Some(worker),
                    Err(_) => self.error = Some(problem::AVATAR_MODEL_UNREADABLE),
                }
            }
            self.selection = Some(selection);
        }
        self.collect(id, link.pushes_since(self.seq));
        let Some(worker) = &mut self.worker else {
            return;
        };
        match worker.child.try_wait() {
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
                self.retire();
                return;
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

#[test]
fn saturation_never_drops_a_stop_even_when_another_answer_follows() {
    let mut pending = Pending::default();
    for _ in 0..32 {
        pending.push(json!({"state":"speaking"}));
    }
    pending.push(json!({"state":"listening"}));
    assert_eq!(pending.0.len(), 1);
    for _ in 0..64 {
        pending.push(json!({"state":"speaking"}));
    }
    assert_eq!(pending.0.len(), 32);
    assert_eq!(pending.0[0]["state"], "listening");
}

#[cfg(target_os = "linux")]
#[test]
fn leaving_waits_for_an_already_retired_renderer() {
    let mut avatar = Avatar::default();
    let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
    // Keep stdin open to simulate a writer stuck in the pipe until the deadline.
    let _open = child.stdin.take().unwrap();
    let worker = Worker {
        child,
        pending: Default::default(),
        wake: None,
    };
    let pid = worker.child.id();
    avatar.worker = Some(worker);
    assert!(!avatar.ready_to_replace());
    assert!(!avatar.ready_to_replace());
    assert!(avatar.running() && avatar.worker.is_none());
    drop(avatar);
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
}

#[derive(Clone, Copy)]
pub(super) struct Areas {
    logical: [f32; 4],
    physical: [f32; 4],
    output: [i32; 2],
}

impl Areas {
    pub(super) fn new(m: cpui::Monitor, screens: &[cpui::Monitor]) -> Self {
        let area = m.work_area;
        if m.primary || screens.iter().all(|s| s.scale == m.scale) {
            return Self::from_origin(
                m.bounds,
                area,
                m.scale,
                (m.bounds.x * m.scale, m.bounds.y * m.scale),
            );
        }
        let mut layout: Vec<_> = screens.iter().map(|s| (s.bounds, s.scale)).collect();
        if let Some(i) = screens.iter().position(|s| s.primary) {
            layout.swap(0, i);
        }
        let origin = physical_origin(&layout, m.bounds, m.scale);
        Self::from_origin(m.bounds, area, m.scale, origin)
    }

    fn from_origin(bounds: Rect, area: Rect, scale: f32, (x, y): (f32, f32)) -> Self {
        Self {
            logical: [area.x, area.y, area.w, area.h],
            // Layer-shell identifies the output by its logical origin, without work-area insets.
            output: [bounds.x.round() as i32, bounds.y.round() as i32],
            physical: [
                x + (area.x - bounds.x) * scale,
                y + (area.y - bounds.y) * scale,
                area.w * scale,
                area.h * scale,
            ]
            .map(f32::round),
        }
    }
}

// Reverse CPUI's edge placement from the primary screen. The displacement
// along a shared edge is in the parent's units. Only the inset and size of
// the work area use the selected monitor's scale.
fn physical_origin(screens: &[(Rect, f32)], target: Rect, scale: f32) -> (f32, f32) {
    let mut placed = vec![false; screens.len()];
    let mut stack = vec![];
    if let Some(&(r, s)) = screens.first() {
        placed[0] = true;
        stack.push((r, s, r.x * s, r.y * s));
    }
    while let Some((p, s, x, y)) = stack.pop() {
        if p == target {
            return (x, y);
        }
        for (i, &(c, t)) in screens.iter().enumerate() {
            if placed[i] {
                continue;
            }
            let (mut cx, mut cy) = (x + (c.x - p.x) * s, y + (c.y - p.y) * s);
            let (w, h) = (c.w * t, c.h * t);
            let same = |a: f32, b: f32| (a - b).abs() < 0.01;
            if (same(c.x, p.right()) || same(c.right(), p.x)) && cy < y + p.h * s && y < cy + h {
                cx = if same(c.x, p.right()) {
                    x + p.w * s
                } else {
                    x - w
                };
            } else if (same(c.y, p.bottom()) || same(c.bottom(), p.y))
                && cx < x + p.w * s
                && x < cx + w
            {
                cy = if same(c.y, p.bottom()) {
                    y + p.h * s
                } else {
                    y - h
                };
            } else {
                continue;
            }
            placed[i] = true;
            stack.push((c, t, cx, cy));
        }
    }
    (target.x * scale, target.y * scale)
}

#[test]
fn mixed_dpi_preserves_the_screen_origin_and_scales_local_insets() {
    let main = Rect::new(0., 0., 1920., 1080.);
    for (x, scale, expected) in [
        (1920., 1.5, 1920.),
        (1920., 2., 1920.),
        (-1280., 2., -2560.),
    ] {
        let other = Rect::new(x, 160., 1280., 720.);
        let origin = physical_origin(&[(main, 1.), (other, scale)], other, scale);
        let a = Areas::from_origin(other, Rect::new(x + 8., 180., 1272., 700.), scale, origin);
        assert_eq!(a.output, [x as i32, 160]);
        assert_eq!(
            a.physical,
            [
                expected + 8. * scale,
                160. + 20. * scale,
                1272. * scale,
                700. * scale
            ]
        );
    }
}

#[test]
fn switching_windows_preserves_only_the_current_sessions_state_and_feeling() {
    let mut avatar = Avatar::default();
    for (seq, state) in [(1, "thinking"), (2, "speaking")] {
        let push = crate::core_link::Push {
            seq,
            status: 200,
            endpoint: "/run/talk_ai_avatar".into(),
            result: json!({"session_id":7,"state":state,"emotion":"happy","tone":{"level":[1]}}),
        };
        avatar.collect(7, [push]);
        assert_eq!(avatar.seq, seq);
        let state_at_restart = avatar.resume(7, Instant::now()).unwrap();
        assert_eq!(state_at_restart["state"], state);
        assert_eq!(state_at_restart["emotion"], "happy");
        assert!(state_at_restart["tone"].is_null());
        assert!(avatar.resume(8, Instant::now()).is_none());
    }
    let listening = |seq| crate::core_link::Push {
        seq,
        status: 200,
        endpoint: "/run/talk_ai_avatar".into(),
        result: json!({"session_id":7,"state":"listening","emotion":"happy","emotion_weight":1}),
    };
    avatar.collect(7, [listening(3)]);
    let ended = avatar.speech_ended.unwrap();
    avatar.collect(7, [listening(4)]);
    let resumed = avatar.resume(7, ended + Duration::from_secs(6)).unwrap();
    assert_eq!(resumed["elapsed_since_speech_ms"], 6000);

    let mut enabled = Avatar::default();
    let mut snapshot = listening(5);
    snapshot.result["elapsed_since_speech_ms"] = json!(6000);
    let before = Instant::now();
    enabled.collect(7, [snapshot, listening(6)]);
    let resumed = enabled
        .resume(7, Instant::now() + Duration::from_secs(1))
        .unwrap();
    assert!(resumed["elapsed_since_speech_ms"].as_u64().unwrap() >= 7000);
    assert!(enabled.speech_ended.unwrap() >= before - Duration::from_secs(6));
    assert!(resumed["tone"].is_null());
}
