//! The endpoints the core answers are those of the specification
//! (`docs/spec/reference/ipc-endpoints.md`, written from the core by `tests/spec_catalog.rs` and
//! `tools/spec_catalog.py`): none is missing or left over, each waits for start-up exactly when
//! the specification says so, and the immediate ones skip the queue. The endpoints retired with
//! the Python backend are listed in `docs/internals/core-integration.md`; none of them is wired.

mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use serde_json::{Value, json};
use astarot_core::controller::{Core, Services};
use astarot_core::dispatch::{Dispatcher, IMMEDIATE_ENDPOINTS, Output, Routes, canonical_lock_key};
use astarot_core::protocol::{Reply, encode_data};

struct Spec {
    endpoint: String,
    waits: bool,
    immediate: bool,
}

fn spec() -> Vec<Spec> {
    let text = include_str!("../../../docs/spec/reference/ipc-endpoints.md");
    // The requests of the English version, which comes first.
    let requests = text.split("## Requests").nth(1).unwrap().split("\n## ").next().unwrap();
    requests
        .lines()
        .filter(|line| line.starts_with("| `/"))
        .map(|line| {
            let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
            Spec {
                endpoint: cells[0].trim_matches('`').to_string(),
                waits: cells[2] == "waits",
                immediate: cells[4].contains("immediate"),
            }
        })
        .collect()
}

fn routes() -> Routes {
    let dir = tempfile::tempdir().unwrap();
    // Only the routes are listed; the keys stay in memory, never in the PC's credential store.
    let config = astarot_core::config::Config::open_with(
        common::environment(dir.path(), astarot_core::config::Platform::current()),
        astarot_core::config::secrets::MemoryStore::new(),
    );
    struct Quiet;
    impl astarot_core::dispatch::Output for Quiet {
        fn answer(&self, _: u16, _: Option<&str>, _: &serde_json::Value) {}
        fn received(&self, _: &str, _: &serde_json::Value) {}
        fn note(&self, _: &str) {}
    }
    let core = Core::new(config, std::sync::Arc::new(astarot_core::log::Log::disabled()), std::sync::Arc::new(Quiet), Services::default());
    astarot_core::controller::routes(&core)
}

/// The endpoints listed between `<!-- {name}:begin -->` and `<!-- {name}:end -->` in the
/// migration document: those still to wire, and those retired with the Python backend.
fn listed(name: &str) -> BTreeSet<String> {
    let text = include_str!("../../../docs/internals/core-integration.md");
    let section = text.split(&format!("<!-- {name}:begin -->")).nth(1).unwrap().split(&format!("<!-- {name}:end -->")).next().unwrap();
    section
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|item| item.starts_with('/'))
        .map(str::to_string)
        .collect()
}

#[test]
fn every_endpoint_is_specified_and_waits_as_specified() {
    let spec = spec();
    assert!(spec.len() > 400, "the specification lists the requests");
    let routes = routes();
    for endpoint in routes.endpoints() {
        let entry = spec.iter().find(|s| s.endpoint == endpoint).unwrap_or_else(|| panic!("{endpoint} is not in the specification"));
        assert_eq!(routes.get(endpoint).unwrap().wait_for_init, entry.waits, "{endpoint}: waiting for start-up");
        assert_eq!(IMMEDIATE_ENDPOINTS.contains(&endpoint), entry.immediate, "{endpoint}: skipping the queue");
    }
    for entry in spec.iter().filter(|s| s.immediate) {
        assert!(IMMEDIATE_ENDPOINTS.contains(&entry.endpoint.as_str()), "{} skips the queue", entry.endpoint);
    }
}

/// What start-up checks or starts is written only after it (RV-14 in `docs/spec/atomicity.md`,
/// #2056). Start-up checks the translation and recognition engines with the keys, URLs and models
/// it read first and starts the WebSocket and OBS servers with their settings, without the lock
/// keys of those requests, and keeps what it found as it comes: a key, a URL, a model or a server
/// setting saved meanwhile was overwritten. So every request that writes under a service's lock
/// key (`/lock/credential/<service>`) or the servers' (`/lock/obs_websocket_lifecycle`) waits for
/// start-up to end. The reads keep the wait each had.
#[test]
fn the_writes_of_what_start_up_checks_wait_for_it_to_end() {
    let routes = routes();
    let mut writers = Vec::new();
    for endpoint in routes.endpoints() {
        let lock = canonical_lock_key(endpoint);
        if endpoint.starts_with("/get/") || !(lock.starts_with("/lock/credential/") || lock == "/lock/obs_websocket_lifecycle") {
            continue;
        }
        assert!(routes.get(endpoint).unwrap().wait_for_init, "{endpoint} runs during start-up");
        writers.push(endpoint);
    }
    assert!(writers.len() > 40, "the writers are found by their lock keys: {writers:?}");
}

/// The reviewed relay allowlist, also checked against the browser's live routes.
fn ui_vr_panel_list() -> BTreeSet<String> {
    let contract: serde_json::Value = serde_json::from_str(include_str!("../../../tests/contracts/ui.json")).unwrap();
    serde_json::from_value(contract["relay"].clone()).unwrap()
}

#[test]
fn the_vr_panel_list_is_the_uis_and_every_entry_is_wired() {
    let ui = ui_vr_panel_list();
    assert!(ui.len() > 60, "the UI's list was not read: {ui:?}");
    let core: BTreeSet<String> = astarot_core::dispatch::vr_panel_endpoints().into_iter().collect();
    assert_eq!(core, ui, "native/core/src/dispatch.rs and tests/contracts/ui.json list the same requests");
    let routes = routes();
    for endpoint in &core {
        assert!(routes.contains(endpoint), "{endpoint} is relayed for the VR panel but not wired");
    }
}

/// The answers a dispatcher gives, with the endpoint each one names.
#[derive(Default)]
struct Answers(Mutex<Vec<(u16, Option<String>, Value)>>);

impl Output for Answers {
    fn answer(&self, status: u16, endpoint: Option<&str>, result: &Value) {
        self.0.lock().unwrap().push((status, endpoint.map(str::to_string), result.clone()));
    }
    fn received(&self, _: &str, _: &Value) {}
    fn note(&self, _: &str) {}
}

// CT-31 (docs/spec/contracts.md): the core, not only the UI's list, refuses the VR panel's
// requests for API keys, tokens, model downloads, opening files, quitting and updating. Each kind
// is found among the endpoints the core answers, none of them is on the core's list for the VR
// panel, and each one sent with the VR panel's origin is refused before its handler runs. The
// handlers stand in for the real ones, so that a request let through would not quit or update.
#[test]
fn the_core_refuses_the_vr_panel_keys_tokens_downloads_files_quitting_and_updating() {
    let kinds: [(&str, fn(&str) -> bool, usize); 6] = [
        ("API keys", |e| e.contains("auth_key"), 30),
        ("tokens", |e| e.contains("token"), 3),
        ("model downloads", |e| e.contains("download"), 8),
        ("opening files", |e| e.starts_with("/run/open_") || e.contains("path_") || e.contains("import_"), 4),
        ("quitting", |e| e == "/run/shutdown", 1),
        ("updating", |e| e.contains("update_software") || e.contains("software_updates"), 3),
    ];
    let wired: Vec<String> = routes().endpoints().map(str::to_string).collect();
    let relayed = astarot_core::dispatch::vr_panel_endpoints();
    let mut refused = BTreeSet::new();
    for (kind, belongs, least) in kinds {
        let found: Vec<&String> = wired.iter().filter(|endpoint| belongs(endpoint)).collect();
        assert!(found.len() >= least, "only {} requests for {kind} were found: {found:?}", found.len());
        for endpoint in found {
            assert!(!relayed.contains(endpoint), "{endpoint} ({kind}) is on the VR panel's list in native/core/src/dispatch.rs");
            refused.insert(endpoint.clone());
        }
    }

    let ran = Arc::new(AtomicUsize::new(0));
    let mut stand_ins = Routes::new();
    for endpoint in &refused {
        let ran = ran.clone();
        stand_ins.add(endpoint, false, move |data| {
            ran.fetch_add(1, Ordering::SeqCst);
            Reply::ok(data.clone())
        });
    }
    let answers = Arc::new(Answers::default());
    let dispatcher = Dispatcher::new(stand_ins, answers.clone(), None);
    dispatcher.start(3);
    for endpoint in &refused {
        dispatcher.receive_line(&format!(r#"{{"endpoint": "{endpoint}", "data": "{}", "origin": "vr_panel"}}"#, encode_data(&json!("x"))));
    }
    let deadline = Instant::now() + Duration::from_secs(40);
    let lines = loop {
        let lines = answers.0.lock().unwrap().clone();
        if lines.len() >= refused.len() || Instant::now() > deadline {
            break lines;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    dispatcher.stop(Duration::from_secs(1));
    let answered: BTreeSet<String> = lines.iter().filter_map(|line| line.1.clone()).collect();
    assert_eq!(lines.len(), refused.len(), "each request was answered once: {lines:?}");
    assert_eq!(answered, refused);
    for (status, endpoint, result) in &lines {
        assert_eq!((*status, result), (403, &json!({ "error_code": "vr_panel_request_refused" })), "{endpoint:?} was not refused");
    }
    assert_eq!(ran.load(Ordering::SeqCst), 0, "a handler ran for the VR panel");
}

/// The browser checks its live receivers against this compatibility contract.
fn ui_received_endpoints() -> BTreeSet<String> {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../../../tests/contracts/route_manifest.json")).unwrap();
    manifest["routes"].as_object().expect("the manifest lists its routes").keys().cloned().collect()
}

/// The voice endpoints (speech settings and status, the managed route, mute, direct voice, the
/// voice audition): the UI hands the answer of each one the core serves to the voice hooks, and
/// receives none the core does not serve. Until 0.6.0 tests/voice/test_headless_and_ui_contract.py
/// held the UI to the Python backend's list.
#[test]
fn the_ui_receives_the_answer_of_every_voice_endpoint_the_core_serves() {
    let voice = |endpoint: &str| endpoint.contains("voice");
    let ui: BTreeSet<String> = ui_received_endpoints().into_iter().filter(|e| voice(e)).collect();
    assert!(ui.len() > 10, "the UI's routes were not read: {ui:?}");
    let core: BTreeSet<String> = routes().endpoints().filter(|e| voice(e)).map(str::to_string).collect();
    assert_eq!(
        core.difference(&ui).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "the core serves these voice endpoints, but the UI's routes (tests/contracts/route_manifest.json) drop their answers"
    );
    assert_eq!(
        ui.difference(&core).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "the UI's routes (tests/contracts/route_manifest.json) wait for these voice endpoints, but the core does not serve them"
    );
}

#[test]
fn the_specification_lists_what_is_wired_and_none_of_the_retired() {
    let spec: BTreeSet<String> = spec().into_iter().map(|s| s.endpoint).collect();
    let wired: BTreeSet<String> = routes().endpoints().map(str::to_string).collect();
    assert_eq!(
        spec.symmetric_difference(&wired).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "docs/spec/reference/ipc-endpoints.md is not the core's; write it again (tests/spec_catalog.rs)"
    );
    let retired = listed("retired-endpoints");
    assert!(!retired.is_empty(), "the retired endpoints were not read");
    assert!(retired.is_disjoint(&wired), "a retired endpoint is wired: {:?}", retired.intersection(&wired).collect::<Vec<_>>());
    assert_eq!(listed("remaining-endpoints"), BTreeSet::new(), "docs/internals/core-integration.md lists endpoints left to wire");
}
