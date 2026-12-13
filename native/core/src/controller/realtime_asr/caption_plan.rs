//! A test-only plan for one microphone session. The real session owns capture and ASR
//! together. The plan must never start a second recorder for a second consumer.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Weak, mpsc};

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
    // Local test capabilities only. Nothing here is serialized or negotiated.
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

// Capture the exact subscriptions at admission. Reopening a branch cannot revive
// a ticket held by a previous utterance.
#[derive(Default)]
pub(super) enum Route {
    #[default]
    Existing,
    Planned(BTreeMap<Node, Arc<Subscription>>),
}

pub(super) struct Subscription {
    active: std::sync::atomic::AtomicBool,
    finals: Option<mpsc::Sender<String>>,
}

pub(super) struct Ticket(Vec<Weak<Subscription>>);

impl Route {
    pub(super) fn ticket(&self) -> Option<Ticket> {
        match self {
            Self::Existing => None,
            Self::Planned(active) => Some(Ticket(active.values().map(Arc::downgrade).collect())),
        }
    }
}

impl Ticket {
    pub(super) fn publish(&self, row: &Value) -> bool {
        let mut caption = false;
        for target in self.0.iter().filter_map(Weak::upgrade) {
            if !target.active.load(Ordering::Acquire) {
                continue;
            }
            if let Some(tx) = &target.finals {
                if row["state"] == "final" {
                    let _ = tx.send(row["text"].as_str().unwrap().to_owned());
                }
            } else {
                caption = true;
            }
        }
        caption
    }
}

#[derive(Default)]
struct Runtime {
    plan: Plan,
    leases: BTreeMap<Node, Vec<Resource>>,
    users: BTreeMap<Resource, usize>,
}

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
        self.leases.insert(sink, acquired);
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
        if let Some(acquired) = self.leases.remove(&sink) {
            self.release(acquired, close);
        }
    }
}

// Only the Mic connection crosses into the existing session lifecycle. No route
// lock may be held when starting or joining the delivery threads.
fn enable(core: &Arc<Core>) -> Result<(), Failure> {
    let request = TranscriptionOn { settings_resume: false, generation: RealtimeGeneration::Unstamped, mute_sync_losses: None };
    let reply = core.set_enable_transcription(Source::Mic, request);
    if reply.result == true { Ok(()) } else { Err(Failure::Start(Mic)) }
}

fn disconnect(core: &Arc<Core>, resource: Resource) {
    match resource {
        Connect(Mic) => {
            core.stop_realtime(Some(RealtimeSource(Source::Mic)));
            assert!(core.drain_realtime(Source::Mic));
        }
        Connect(node @ (Captions | FinalText)) => {
            let mut route = core.realtime().route.lock().unwrap();
            let Route::Planned(active) = &mut *route else { unreachable!() };
            active.remove(&node).unwrap().active.store(false, Ordering::Release);
        }
        _ => {}
    }
}

impl Runtime {
    fn attach(&mut self, core: &Arc<Core>, finals: Option<mpsc::Sender<String>>) -> Result<(), Failure> {
        let sink = if finals.is_some() { FinalText } else { Captions };
        self.start(
            sink,
            |resource| {
                match resource {
                    Connect(Mic) => return enable(core),
                    Connect(node @ (Captions | FinalText)) => {
                        let mut route = core.realtime().route.lock().unwrap();
                        let Route::Planned(active) = &mut *route else { return Err(Failure::Busy) };
                        active.insert(node, Arc::new(Subscription { active: true.into(), finals: finals.clone() }));
                    }
                    _ => {}
                }
                Ok(())
            },
            |resource| disconnect(core, resource),
        )
    }

    // Remove the registration first. Only consumers of that exact provider lose
    // their leases. An unrelated branch keeps its original input.
    fn revoke(&mut self, core: &Arc<Core>, plugin: Plugin) {
        self.plan.dependencies.remove(&plugin);
        let affected: Vec<_> =
            self.leases.iter().filter_map(|(&sink, held)| held.contains(&Prepare(plugin)).then_some(sink)).collect();
        for sink in affected {
            self.detach(core, sink);
        }
    }

    fn detach(&mut self, core: &Arc<Core>, sink: Node) {
        self.stop(sink, |resource| disconnect(core, resource));
    }
}

mod tests;
