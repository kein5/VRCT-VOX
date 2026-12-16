//! A built-in plan for one microphone session. The real session owns capture and ASR
//! together. The plan must never start a second recorder for a second consumer.

use super::*;
use super::super::microphone::TalkLease;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Weak;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Node {
    Mic,
    Recognize,
    Captions,
    FinalText,
}

use Node::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Port {
    Audio,
    Transcript,
}

impl Node {
    fn ports(self) -> (Option<Port>, Option<Port>) {
        match self {
            Mic => (None, Some(Port::Audio)),
            Recognize => (Some(Port::Audio), Some(Port::Transcript)),
            Captions | FinalText => (Some(Port::Transcript), None),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Plugin {
    SpeechCpp,
    Recognition,
    CaptionView,
    TextConsumer,
}

use Plugin::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Failure {
    Cycle,
    Missing,
    PortMismatch,
    Incompatible,
    Denied,
    Busy,
    Start(Node),
}

// Each built-in has at most one prerequisite in this slice. Traverse the service
// graph separately from the signal graph, before acquiring anything.
fn path<T: Copy + Ord>(root: T, graph: &BTreeMap<T, Option<T>>) -> Result<Vec<T>, Failure> {
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    let mut next = Some(root);
    while let Some(id) = next {
        if !seen.insert(id) {
            return Err(Failure::Cycle);
        }
        order.push(id);
        next = *graph.get(&id).ok_or(Failure::Missing)?;
    }
    Ok(order)
}

struct Plan {
    inputs: BTreeMap<Node, Option<Node>>,
    providers: BTreeMap<Node, Plugin>,
    dependencies: BTreeMap<Plugin, Option<Plugin>>,
    // Local capabilities only. Nothing here is serialized or negotiated.
    required_revision: u8,
    registered_revision: u8,
    mic_allowed: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            inputs: [(Mic, None), (Recognize, Some(Mic)), (Captions, Some(Recognize)), (FinalText, Some(Recognize))].into(),
            providers: [(Mic, Recognition), (Recognize, Recognition), (Captions, CaptionView), (FinalText, TextConsumer)].into(),
            dependencies: [(Recognition, Some(SpeechCpp)), (SpeechCpp, None), (CaptionView, None), (TextConsumer, None)].into(),
            required_revision: 1,
            registered_revision: 1,
            mic_allowed: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Resource {
    Prepare(Plugin),
    Connect(Node),
}

use Resource::*;

impl Plan {
    fn resolve(&self, sink: Node) -> Result<Vec<Resource>, Failure> {
        if !matches!(sink, Captions | FinalText) {
            return Err(Failure::PortMismatch);
        }
        let nodes = path(sink, &self.inputs)?;
        let mut resources = Vec::new();
        for &node in &nodes {
            let input = self.inputs[&node];
            if input.and_then(|n| n.ports().1) != node.ports().0 || (node == Mic && input.is_some()) {
                return Err(Failure::PortMismatch);
            }
            let provider = *self.providers.get(&node).ok_or(Failure::Missing)?;
            for plugin in path(provider, &self.dependencies)?.into_iter().rev() {
                if !resources.contains(&Prepare(plugin)) {
                    resources.push(Prepare(plugin));
                }
            }
        }
        if self.required_revision != self.registered_revision {
            return Err(Failure::Incompatible);
        }
        if !self.mic_allowed {
            return Err(Failure::Denied);
        }
        resources.extend(nodes.into_iter().map(Connect));
        Ok(resources)
    }
}

// A ticket belongs to one admission. Replacing a lease cannot revive old updates.
#[derive(Default)]
pub(super) struct Runtime {
    plan: Plan,
    leases: BTreeMap<Node, (Vec<Resource>, Arc<()>)>,
    users: BTreeMap<Resource, usize>,
}

pub(super) type Shared = Arc<Mutex<Runtime>>;

impl Runtime {
    fn start(
        &mut self,
        sink: Node,
        mut open: impl FnMut(Resource) -> Result<(), Failure>,
        mut close: impl FnMut(Resource),
    ) -> Result<(), Failure> {
        if self.leases.contains_key(&sink) {
            return Err(Failure::Busy);
        }
        let mut acquired = Vec::new();
        for resource in self.plan.resolve(sink)? {
            if !self.users.contains_key(&resource)
                && let Err(error) = open(resource)
            {
                self.release(acquired, &mut close);
                return Err(error);
            }
            *self.users.entry(resource).or_default() += 1;
            acquired.push(resource);
        }
        self.leases.insert(sink, (acquired, Arc::new(())));
        Ok(())
    }

    fn release(&mut self, acquired: Vec<Resource>, mut close: impl FnMut(Resource)) {
        for resource in acquired.into_iter().rev() {
            let count = self.users.get_mut(&resource).unwrap();
            *count -= 1;
            if *count == 0 {
                self.users.remove(&resource);
                close(resource);
            }
        }
    }

    fn stop(&mut self, sink: Node, close: impl FnMut(Resource)) {
        if let Some((acquired, _)) = self.leases.remove(&sink) {
            self.release(acquired, close);
        }
    }

    pub(super) fn ticket(&self, sink: Node) -> Weak<()> {
        self.leases.get(&sink).map(|(_, live)| Arc::downgrade(live)).unwrap_or_default()
    }

    // Called once per owner. Neither worker is joined here. Admission waits on
    // the runtime lock until both branches have been installed.
    pub(super) fn launch(&mut self, session: &Session, delivery: &Delivery, captions: bool) -> bool {
        let external = session.uses_caption_child();
        if (external && !captions) || (!external && self.plan.resolve(FinalText).is_err()) {
            return false;
        }
        let open = |resource| {
            // The session owns both recognition and capture. Only the final
            // input connection activates it, after the sinks are wired.
            if resource == Connect(Mic) {
                session.start().map_err(|_| Failure::Start(Mic))?;
                if delivery.start().is_err() {
                    delivery.request_stop();
                    return Err(Failure::Start(Recognize));
                }
            }
            Ok(())
        };
        let close = |resource| disconnect(delivery, resource);
        if captions && self.start(Captions, open, close).is_err() {
            return false;
        }
        if !external && self.start(FinalText, open, close).is_err() {
            self.stop(Captions, close);
            return false;
        }
        true
    }

    fn revoke(&mut self, plugin: Plugin, mut close: impl FnMut(Resource)) {
        self.plan.dependencies.remove(&plugin);
        for sink in [FinalText, Captions] {
            if self.leases.get(&sink).is_some_and(|(held, _)| held.contains(&Prepare(plugin))) {
                self.stop(sink, &mut close);
            }
        }
    }

    pub(super) fn end(&mut self, delivery: &Delivery) {
        // A stop can win between placing the owner and acquiring the input.
        if !self.users.contains_key(&Connect(Mic)) {
            delivery.request_stop();
        }
        self.revoke(SpeechCpp, |resource| disconnect(delivery, resource));
    }

    pub(super) fn ended(&mut self) {
        // The delivery worker has already stopped its session.
        self.revoke(SpeechCpp, |_| {});
    }
}

fn disconnect(delivery: &Delivery, resource: Resource) {
    if resource == Connect(Mic) {
        delivery.request_stop();
    }
}

impl Core {
    /// Withdraw the caption provider for this planned session only. The
    /// microphone stays on only when the final-message sink shares it.
    pub fn stop_planned_mic_captions(self: &Arc<Self>) -> bool {
        let mut state = self.realtime().state();
        let Some(owner) = &state.owners[index(Source::Mic)] else { return false };
        let Some(plan) = &owner.plan else { return false };
        let mut runtime = plan.lock().unwrap_or_else(|e| e.into_inner());
        if !runtime.leases.contains_key(&Captions) {
            return false;
        }
        if owner.session.uses_caption_child() {
            // The last sink is going away by request, not because the worker failed.
            drop(runtime);
            self.invalidate_locked(&mut state, Source::Mic);
            drop(state);
            self.publish_realtime_toggle(Source::Mic, None);
            return true;
        }
        runtime.revoke(CaptionView, |resource| disconnect(&owner.delivery, resource));
        drop(runtime);
        let namespace = owner.session.namespace();
        drop(state);
        if let Some(namespace) = namespace {
            let weak = Arc::downgrade(self);
            self.draw_after_captions(Box::new(move || {
                if let Some(core) = weak.upgrade() {
                    core.discard_overlay_captions(Source::Mic.as_str(), &namespace);
                }
            }));
        }
        true
    }
}

// The endpoint alone cannot tell that the user chose another microphone
// and then switched back while Talk AI held the lease.
#[derive(Clone, Copy)]
pub(super) struct ReturnGuard {
    pub(super) losses: u64,
    pub(super) mic_choice: u64,
}

impl ReturnGuard {
    pub(super) fn capture(core: &Core) -> Self {
        Self {
            mic_choice: core.audio_devices().mic_choice_revision(),
            losses: core.transcription().mute_sync_losses(),
        }
    }

    pub(super) fn current(self, core: &Core) -> bool {
        !core.shutdown_requested()
            && core.transcription().mute_sync_losses() == self.losses
            && core.audio_devices().mic_choice_revision() == self.mic_choice
    }
}

/// Only a live owner can create this one-shot request. The generation after
/// invalidation is the stop revision: even another OFF while idle supersedes it.
pub(super) struct Resume {
    owner: u64,
    generation: u64,
    pub(super) guard: ReturnGuard,
    starter: Starter,
    pub(super) endpoint: String,
    pub(super) bundled: Option<AsrSelection>,
    pub(super) captions: bool,
}

impl Resume {
    fn restore(self, core: &Arc<Core>) {
        let source = Source::Mic;
        let expected = self.generation;
        let owner = self.owner;
        let Ok(ticket) = core.microphone.recognition(source) else { return };
        if !self.guard.current(core) || !core.realtime_start_current(source, expected) {
            return;
        }
        if self.bundled.as_ref().is_some_and(|saved| core.asr_selection(source) != *saved) {
            return;
        }
        let _start = core.budget_realtime_start(source);
        core.realtime().toggle().starting += 1;
        let result = core.prepare_realtime(source, expected, self.starter, [false; 2])
            .and_then(|prepared| {
                if let Some(mut prepared) = prepared {
                    prepared.resume = Some(self);
                    core.start_realtime_session(source, expected, prepared, &ticket)?;
                }
                Ok(())
            });
        core.realtime().toggle().starting -= 1;
        core.finish_server_wait(source, expected);
        // The switch went off at handover. Its normal change notification
        // suppresses a second OFF, including its reason.
        if let Err(error) = result
            && error.code != UiErrorCode::RealtimeStaleStart.as_str()
            && ticket.current() && !core.shutdown_requested()
            && core.realtime().state().talk_owner == Some(owner)
        {
            core.notify_error("/set/enable/transcription_send", error.not_ready(source));
        }
        core.publish_realtime_toggle(source, None);
    }
}

/// Held until the audio worker has closed capture and playback. On an early
/// return the caller drops its last reference after releasing the session lock.
pub(crate) struct Handover {
    core: Weak<Core>,
    lease: Option<TalkLease>,
    resume: Option<Resume>,
}

impl Drop for Handover {
    fn drop(&mut self) {
        let (Some(core), Some(resume)) = (self.core.upgrade(), self.resume.take()) else { return };
        let owner = resume.owner;
        drop(self.lease.take());
        if core.realtime().state().talk_owner == Some(owner) {
            resume.restore(&core);
            let mut state = core.realtime().state();
            if state.talk_owner == Some(owner) {
                state.talk_owner = None;
            }
        }
        // Reconsider the reserved server after both success and cancellation,
        // including a refusal before preparation took a start hold.
        core.release_asr_server();
    }
}

impl Core {
    /// A page session can run independently of the Windows recorder switch.
    /// A loss during its return must stop this generation even on that path.
    pub(super) fn check_mic_return(&self, generation: u64, guard: ReturnGuard) -> bool {
        let mut state = self.realtime().state();
        let i = index(Source::Mic);
        if state.closed || state.generation[i] != generation || !state.requested[i] {
            return false;
        }
        if !guard.current(self) {
            self.invalidate_locked(&mut state, Source::Mic);
            return false;
        }
        true
    }

    pub(crate) fn pause_planned_mic(self: &Arc<Self>, lease: &mut Option<TalkLease>) -> Option<Arc<Handover>> {
        if !self.services().transcription.caption_plan {
            return None;
        }
        let i = index(Source::Mic);
        let mut state = self.realtime().state();
        let guard = ReturnGuard::capture(self);
        let owner = state.owners[i].as_ref()?;
        let plan = owner.plan.as_ref()?;
        if state.closed || !state.requested[i] || owner.session.state() != "ready" {
            return None;
        }
        if self.transcription().resume_declined(Source::Mic, true, guard.losses) {
            return None;
        }
        let runtime = plan.lock().unwrap_or_else(|e| e.into_inner());
        runtime.leases.get(&FinalText)?;
        let captions = runtime.leases.contains_key(&Captions);
        drop(runtime);
        let mut resume = Resume {
            owner: owner.id,
            generation: 0,
            guard,
            captions,
            starter: owner.starter,
            endpoint: owner.endpoint.clone(),
            bundled: owner.bundled.clone(),
        };
        self.transcription().revoke(Source::Mic);
        self.invalidate_locked(&mut state, Source::Mic);
        resume.generation = state.generation[i];
        state.talk_owner = Some(resume.owner);
        drop(state);
        self.publish_realtime_toggle(Source::Mic, None);
        Some(Arc::new(Handover { core: Arc::downgrade(self), lease: lease.take(), resume: Some(resume) }))
    }
}

#[cfg(test)]
mod tests;
