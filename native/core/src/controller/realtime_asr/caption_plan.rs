//! A built-in plan for one microphone session. The real session owns capture and ASR
//! together. The plan must never start a second recorder for a second consumer.

use super::*;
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
    pub(super) fn launch(&mut self, session: &Session, delivery: &Delivery) -> bool {
        if self.plan.resolve(FinalText).is_err() {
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
        if self.start(Captions, open, close).is_err() {
            return false;
        }
        if self.start(FinalText, open, close).is_err() {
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
    /// microphone switch continues to own the ordinary final-message sink.
    pub fn stop_planned_mic_captions(self: &Arc<Self>) -> bool {
        let state = self.realtime().state();
        let Some(owner) = &state.owners[index(Source::Mic)] else { return false };
        let Some(plan) = &owner.plan else { return false };
        let mut runtime = plan.lock().unwrap_or_else(|e| e.into_inner());
        if !runtime.leases.contains_key(&Captions) {
            return false;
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

#[cfg(test)]
mod tests;
