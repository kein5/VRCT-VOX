//! The CPUI screens' link to a running core (`astarot_ui::core_link`): the core's numbered state
//! reaches a screen as the slices that changed, and any endpoint's answer comes back to the
//! request that asked.
//!
//! The core runs in-process with stand-ins: no audio device is listed, no SteamVR runs, the API
//! keys stay in memory and the providers are not on any network.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use astarot_app::start_realtime_controller;
use astarot_audio_routing::graph::OutputOption;
use astarot_audio_routing::identity::Device;
use astarot_audio_routing::manager::{DeviceBackend, Topology, Watch as DeviceWatch};
use astarot_audio_routing::platform::AudioPlatform;
use astarot_audio_routing::report::Reporter;
use astarot_audio_routing::snapshot::{DefaultMic, RawLists};
use astarot_audio_routing::tracker::{Flow, MeterFactory, MeterSource};
use astarot_audio_routing::virtual_mic::CableDevices;
use astarot_core::Options;
use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Environment, Platform as CorePlatform};
use astarot_core::controller::Services;
use astarot_core::errors::UiErrorCode;
use astarot_core::ui_snapshot::{Changed, UiChange};
use astarot_overlay::OverlayError;
use astarot_platform::Platform;
use astarot_ui::core_link::{CoreError, CoreLink, Hooks, RequestSlot, Watch, endpoint};
use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
use astarot_ui::{RealtimeController, RealtimePhase, SettingsApp};
use cpui::{App, Context, Key, Offscreen, Ui, Waker, Window};
use segal_cpui::{FontConfig, SegalTheme};
use serde_json::{Value, json};

/// How long a wait may take on a busy machine before the test says what it saw.
const TIMEOUT: Duration = Duration::from_secs(20);

// ------------------------------------------------------------------------- stand-ins

struct NoMeters;
impl MeterFactory for NoMeters {
    fn available(&self) -> bool {
        false
    }
    fn open(&self, _: Flow) -> Option<Box<dyn MeterSource>> {
        None
    }
}

struct NoWatch;
impl DeviceWatch for NoWatch {}

/// A PC with no audio device.
#[derive(Clone)]
struct NoAudio;

impl DeviceBackend for NoAudio {
    fn enumerate(&self) -> RawLists {
        RawLists {
            default_mic_device: DefaultMic::none(),
            default_speaker_device: Device::no_device(),
            mic_devices: Vec::new(),
            speaker_devices: Vec::new(),
        }
    }
    fn endpoint_ids(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }
    fn watch(&self, _: Arc<dyn Fn(Topology) + Send + Sync>) -> Option<Box<dyn DeviceWatch>> {
        Some(Box::new(NoWatch))
    }
    fn meters(&self) -> Arc<dyn MeterFactory> {
        Arc::new(NoMeters)
    }
}

impl AudioPlatform for NoAudio {
    fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
        Arc::new(self.clone())
    }
    fn outputs(&self, _: &[String]) -> astarot_audio_routing::Result<Vec<OutputOption>> {
        Ok(Vec::new())
    }
    fn cables(&self) -> Option<Arc<dyn CableDevices>> {
        None
    }
}

fn services() -> Services {
    let mut services = Services {
        secret_store: Arc::new(|_| MemoryStore::new()),
        audio: Arc::new(NoAudio),
        ..Services::default()
    };
    services.translation.transport = astarot_translation::http::loopback_only();
    services.transcription.transport = astarot_translation::http::loopback_only();
    services.translation.endpoints =
        astarot_translation::providers::Endpoints::all_at("http://provider.invalid");
    services.transcription.endpoints =
        astarot_transcription::providers::Endpoints::all_at("http://provider.invalid");
    services.vr.runtime = Arc::new(astarot_core::vr_overlay::runtime::fake::FakeVr::default());
    services.ops.telemetry_forced_off = Arc::new(|| true);
    services
}

fn environment(dir: &std::path::Path) -> Environment {
    Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::Windows,
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: None,
    }
}

fn save(dir: &std::path::Path, mut settings: Value) {
    let saved = settings.as_object_mut().expect("an object of settings");
    saved.insert("OSC_QUERY".into(), json!(false));
    saved.insert("SELECTED_TRANSCRIPTION_ENGINE".into(), Value::Null);
    std::fs::write(dir.join("config.json"), settings.to_string()).expect("write config.json");
}

/// Holds the core's thread at the line of one endpoint, as a worker that is busy.
#[derive(Default)]
struct Gate {
    held: Mutex<Option<&'static str>>,
    released: Condvar,
}

impl Gate {
    fn hold(&self, endpoint: &'static str) {
        *self.held.lock().unwrap() = Some(endpoint);
    }

    fn release(&self) {
        *self.held.lock().unwrap() = None;
        self.released.notify_all();
    }

    /// Called with each line: waits while its endpoint is held, for [`TIMEOUT`] at most.
    fn pass(&self, endpoint: &str) {
        let held = self.held.lock().unwrap();
        let _ = self
            .released
            .wait_timeout_while(held, TIMEOUT, |held| *held == Some(endpoint))
            .unwrap();
    }
}

fn saved(dir: &std::path::Path) -> Value {
    let text = std::fs::read(dir.join("config.json")).expect("read config.json");
    serde_json::from_slice(&text).expect("config.json is JSON")
}

/// A core started through a link alone, with every line and every wake kept.
struct Run {
    link: Arc<CoreLink>,
    lines: Arc<Mutex<Vec<Value>>>,
    wakes: Arc<AtomicUsize>,
    gate: Arc<Gate>,
    dir: tempfile::TempDir,
}

impl Run {
    fn start(settings: Value) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        save(dir.path(), settings);
        let mut options = Options::new(environment(dir.path()));
        options.watchdog = None;
        options.services = services();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&lines);
        let gate = Arc::new(Gate::default());
        let passed = Arc::clone(&gate);
        let hooks = Hooks {
            line: Some(Arc::new(move |raw: &str| {
                let line: Value = serde_json::from_str(raw).expect("every line is JSON");
                let endpoint = line["endpoint"].as_str().unwrap_or_default().to_owned();
                kept.lock().unwrap().push(line);
                passed.pass(&endpoint);
            })),
            exit: None,
        };
        let link = CoreLink::start(options, hooks);
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&wakes);
        link.set_waker(Waker::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        }));
        Self {
            link,
            lines,
            wakes,
            gate,
            dir,
        }
    }

    /// `config.json` as it is on the disk now.
    fn saved(&self) -> Value {
        saved(self.dir.path())
    }

    /// Waits until the start-up has ended and everything it queued has been answered.
    fn ready(&self) {
        assert!(
            self.link.backend().wait_ready(Duration::from_secs(60)),
            "the core did not finish its start-up; lines: {:?}",
            self.endpoints()
        );
        eventually("the link hears that the core is ready", || self.link.is_ready(), || {
            format!("generation {}", self.link.generation())
        });
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
    }

    fn endpoints(&self) -> Vec<String> {
        let lines = self.lines.lock().unwrap();
        lines
            .iter()
            .map(|line| line["endpoint"].as_str().unwrap_or("?").to_string())
            .collect()
    }

    fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }

    /// The endpoints of the request lines the core was handed, in the order they arrived. The core
    /// writes each to `process.log` as it arrives, with what it carried, whether or not the line
    /// names itself; what the core's own start-up runs is not handed to it as a line. The polls the
    /// log leaves out (`astarot_core::log::is_quiet_poll`) are not counted.
    fn received(&self) -> Vec<String> {
        assert!(self.link.backend().core().log().flush(TIMEOUT), "the log was not written");
        let log = std::fs::read_to_string(self.dir.path().join("logs").join("process.log")).expect("read process.log");
        log.lines()
            .filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok())
            .filter(|record| record["data"].get("receive_data").is_some())
            .map(|record| record["log"].as_str().unwrap_or("?").to_owned())
            .collect()
    }

    /// The answer to `id`, waited for.
    fn reply(&self, id: astarot_ui::RequestId) -> astarot_ui::Reply {
        let mut reply = None;
        eventually(
            "the request is answered",
            || {
                reply = self.link.take_reply(id);
                reply.is_some()
            },
            || format!("{id} pending: {}; lines: {:?}", self.link.is_pending(id), self.endpoints()),
        );
        reply.expect("answered")
    }
}

/// Waits for `condition`, and says what the state was when it did not come.
fn eventually(what: &str, mut condition: impl FnMut() -> bool, explain: impl FnOnce() -> String) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        if Instant::now() >= deadline {
            panic!("{what} did not happen within {TIMEOUT:?}; {}", explain());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ------------------------------------------------------------------------- the state

#[test]
fn talk_ai_shares_the_cores_refusal_without_requesting_media() {
    use astarot_ui::core_link::talk_ai::{Consent, Phase, Snapshot};

    let run = Run::start(json!({"EXPERIMENTAL_FEATURES": {"talk_ai_conversation": true}}));
    run.ready();
    let other = Arc::clone(&run.link);
    assert_eq!(other.talk_ai(), Snapshot::default());
    assert!(run.link.start_talk_ai(Consent::Audio {
        provider: "openai",
        destination: "https://different.invalid",
    }));
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(other.talk_ai().phase, Phase::Starting);
    assert!(!run.received().iter().any(|name| name == "/set/enable/talk_ai"));
    let mut app = SettingsApp::new(Arc::clone(run.link.backend().core().config()), Platform::noop("test", true), FontConfig::default())
        .with_core_link(Arc::clone(&run.link)).with_bench_disabled().with_close_config_on_exit(false);
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let mut target = Offscreen::new(900., 700., 1.).unwrap();
    let _ = ctx.frame(&mut target, &mut app);
    app.sync_talk_band(true);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    let view = other.talk_ai();
    assert_eq!(view.phase, Phase::Failed);
    assert_eq!(view.error.as_deref(), Some(UiErrorCode::TalkConsentRequired.as_str()));
    let requests: Vec<_> = run.received().into_iter().filter(|name| name.contains("talk_ai")).collect();
    assert_eq!(requests, ["/set/enable/talk_ai"]);
    assert!(run.link.shutdown(TIMEOUT));
    assert_eq!(other.talk_ai(), Snapshot::default());
}

// CT-13 (docs/spec/contracts.md): migrate only when the saved hotkeys can be read and updated.
#[test]
fn cpui_defers_quick_chat_while_preserving_newer_hotkeys() {
    let original = json!({"open_quick_chat": null, "future_action": ["Ctrl", "Shift", "Q"]});
    let mut settings = json!({"NEWEST_SAVING_VERSION": "9.0.0", "HOTKEYS": original});
    for _ in 0..2 {
        let run = Run::start(settings);
        run.ready();
        let live = run.link.backend().core().config().hotkeys();
        assert_eq!(live.hotkeys.get("open_quick_chat"), Some(&Value::Null));
        assert!(!live.quick_chat_hotkey_migrated);
        assert!(run.link.shutdown(TIMEOUT));
        settings = run.saved();
        assert_eq!(settings["HOTKEYS"], original);
        assert_eq!(settings["QUICK_CHAT_HOTKEY_MIGRATED"], false);
    }

    // A newer version can save a compatible table without changing its version stamp.
    settings["HOTKEYS"] = json!({"open_quick_chat": null});
    let run = Run::start(settings);
    run.ready();
    let saved = run.saved();
    assert_eq!(saved["HOTKEYS"]["open_quick_chat"], json!(["Ctrl", "Shift", "Q"]));
    assert_eq!(saved["QUICK_CHAT_HOTKEY_MIGRATED"], true);
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): a newer migration marker must survive without a partial migration.
#[test]
fn cpui_defers_quick_chat_while_preserving_a_newer_marker() {
    let marker = json!({"version": 2});
    let mut settings = json!({
        "NEWEST_SAVING_VERSION": "9.0.0",
        "HOTKEYS": {"open_quick_chat": null, "stop_voice": ["F7"]},
        "QUICK_CHAT_HOTKEY_MIGRATED": marker,
    });
    for _ in 0..2 {
        let run = Run::start(settings);
        run.ready();
        let live = run.link.backend().core().config().hotkeys();
        assert_eq!(live.hotkeys["open_quick_chat"], Value::Null);
        assert!(!live.quick_chat_hotkey_migrated);
        assert!(run.link.shutdown(TIMEOUT));
        settings = run.saved();
        assert_eq!(settings["QUICK_CHAT_HOTKEY_MIGRATED"], marker);
        assert_eq!(settings["HOTKEYS"]["stop_voice"], json!(["F7"]));
        assert_eq!(settings["HOTKEYS"].get("open_quick_chat"), Some(&Value::Null));
    }
}

// CT-13 (docs/spec/contracts.md): a user edit settles a deferred migration before the next start.
#[test]
fn cpui_keeps_quick_chat_cleared_after_editing_a_newer_hotkey_table() {
    let original = json!({"open_quick_chat": null, "future_action": ["F8"]});
    let run = Run::start(json!({"NEWEST_SAVING_VERSION": "9.0.0", "HOTKEYS": original}));
    run.ready();
    assert_eq!(run.saved()["HOTKEYS"], original);
    assert_eq!(run.saved()["QUICK_CHAT_HOTKEY_MIGRATED"], false);

    for chord in [json!(["Alt", "Q"]), Value::Null] {
        let id = run.link.request(&endpoint::set_data("hotkeys"), Some(&json!({"open_quick_chat": chord})));
        assert!(run.reply(id).outcome.is_ok());
        let saved = run.saved();
        assert_eq!(saved["HOTKEYS"].get("open_quick_chat"), Some(&chord));
        assert_eq!(saved["QUICK_CHAT_HOTKEY_MIGRATED"], true);
    }
    assert!(run.link.shutdown(TIMEOUT));
    let again = Run::start(run.saved());
    again.ready();
    assert_eq!(again.link.backend().core().config().hotkeys().hotkeys["open_quick_chat"], Value::Null);
    assert!(again.link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): another action's edit neither completes nor cancels the deferral.
#[test]
fn cpui_waits_for_a_quick_chat_edit_after_another_hotkey_changes() {
    let run = Run::start(json!({"NEWEST_SAVING_VERSION": "9.0.0", "HOTKEYS": {"future_action": null}}));
    run.ready();
    let other = run.link.request(&endpoint::set_data("hotkeys"), Some(&json!({"stop_voice": ["F7"]})));
    assert!(run.reply(other).outcome.is_ok());
    assert_eq!(run.saved()["QUICK_CHAT_HOTKEY_MIGRATED"], false);
    let shortcut = run.link.request(&endpoint::set_data("hotkeys"), Some(&json!({"open_quick_chat": ["Alt", "Q"]})));
    assert!(run.reply(shortcut).outcome.is_ok());
    assert_eq!(run.saved()["QUICK_CHAT_HOTKEY_MIGRATED"], true);
    assert!(run.link.shutdown(TIMEOUT));
}

// CT-13 (docs/spec/contracts.md): a shortcut cleared after migration stays unassigned.
#[test]
fn cpui_assigns_quick_chat_once_and_keeps_a_later_clear() {
    for settings in [json!({}), json!({"HOTKEYS": {}}), json!({"HOTKEYS": {"open_quick_chat": null}})] {
        let run = Run::start(settings);
        run.ready();
        let first = run.saved();
        assert_eq!(first["QUICK_CHAT_HOTKEY_MIGRATED"], true);
        assert_eq!(first["HOTKEYS"]["open_quick_chat"], json!(["Ctrl", "Shift", "Q"]));
        assert!(first["HOTKEYS"].as_object().unwrap().iter().all(|(action, keys)| action == "open_quick_chat" || keys.is_null()));
        let clear = run.link.request(&endpoint::set_data("hotkeys"), Some(&json!({"open_quick_chat": null})));
        assert!(run.reply(clear).outcome.is_ok());
        assert!(run.link.shutdown(TIMEOUT));
        let again = Run::start(run.saved());
        again.ready();
        assert_eq!(again.saved()["HOTKEYS"].get("open_quick_chat"), Some(&Value::Null));
        assert!(again.link.shutdown(TIMEOUT));
    }
}

// CT-13 (docs/spec/contracts.md): existing bindings take priority over the Quick Chat default.
#[test]
fn cpui_keeps_custom_shortcuts_and_never_takes_another_actions_chord() {
    for keys in [
        json!({"open_quick_chat": ["Alt", "Q"]}),
        json!({"toggle_translation": ["Ctrl", "Shift", "Q"]}),
        json!({"open_quick_chat": null, "talk_ai_resume": ["Shift", "Control", "q"]}),
        json!({"saved_phrase_8": ["Shift", "Ctrl", "Q"]}),
    ] {
        let run = Run::start(json!({"HOTKEYS": keys}));
        run.ready();
        let saved = run.saved();
        assert_eq!(saved["QUICK_CHAT_HOTKEY_MIGRATED"], true);
        assert_eq!(saved["HOTKEYS"].get("open_quick_chat"), Some(&keys["open_quick_chat"]), "{keys}");
        for (action, chord) in keys.as_object().unwrap() {
            assert_eq!(saved["HOTKEYS"][action], *chord);
        }
        // Freeing the chord later does not give CPUI another chance to take it.
        let clear = run.link.request(&endpoint::set_data("hotkeys"), Some(&json!({
            "open_quick_chat": null, "toggle_translation": null, "talk_ai_resume": null, "saved_phrase_8": null
        })));
        assert!(run.reply(clear).outcome.is_ok());
        assert!(run.link.shutdown(TIMEOUT));
        let again = Run::start(run.saved());
        again.ready();
        assert_eq!(again.saved()["HOTKEYS"].get("open_quick_chat"), Some(&Value::Null));
        assert!(again.link.shutdown(TIMEOUT));
    }
}

#[test]
fn a_setting_written_reaches_a_screen_as_a_numbered_change_of_its_slice() {
    let run = Run::start(json!({ "UI_LANGUAGE": "ja", "UI_SCALING": 110 }));
    let link = &run.link;
    // Before the start-up ends, the slices are the saved settings.
    link.with_slices(|slices| {
        assert_eq!(slices.appearance.language, "ja");
        assert_eq!(slices.appearance.ui_scaling, 110);
    });
    let mut watch = Watch::new();
    assert!(watch.poll(link).contains(Changed::APPEARANCE | Changed::STATUS), "a screen reads everything once");

    run.ready();
    assert!(link.changed_since(0).contains(Changed::STATUS), "the start-up's end is a change of the status");
    watch.poll(link);
    assert!(run.endpoints().iter().any(|endpoint| endpoint == "/run/initialization_complete"));
    // The start-up may have ended before the test's waker was set, so only the generation tells
    // of it here.
    let before = link.generation();
    let woken = run.wakes();
    assert!(before > 0);

    let id = link.request(&endpoint::set_data("ui_scaling"), Some(&json!(130)));
    let reply = run.reply(id);
    assert_eq!(reply.outcome, Ok(json!(130)));
    assert_eq!(reply.endpoint, "/set/data/ui_scaling");
    assert!(reply.generation > before, "{} after {before}", reply.generation);
    assert!(link.generation() >= reply.generation);
    assert_eq!(link.slices().appearance.ui_scaling, 130);
    // The wake comes after the answer is kept, with the link's lock released.
    eventually("the change wakes the screen", || run.wakes() > woken, String::new);
    // The change is the answer's own line, and it names the slice the setting is in.
    assert!(link.changed_since(reply.generation - 1).contains(Changed::APPEARANCE | Changed::SETTINGS));
    assert!(!link.changed_since(reply.generation).touches(Changed::APPEARANCE));
    let changed = watch.poll(link);
    assert!(changed.contains(Changed::APPEARANCE | Changed::SETTINGS), "{changed:?}");
    assert!(!changed.touches(Changed::COMPANION | Changed::QUICK_CHAT | Changed::WINDOWS | Changed::STATUS), "{changed:?}");

    // A read is answered at a later generation and changes no slice.
    let read = run.reply(link.request(&endpoint::get_data("ui_scaling"), None));
    assert_eq!(read.outcome, Ok(json!(130)));
    assert!(read.generation > reply.generation);
    assert!(!watch.poll(link).touches(Changed::APPEARANCE));

    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_watch_taken_to_another_link_reads_everything_there_once() {
    // With the check for updates on, its answer (`/run/software_update_info`) comes from a thread
    // of its own, whenever it is done: a change of the settings that `ready` does not wait for.
    // With the check off, the start-up says "no update" itself, before it ends.
    let first = Run::start(json!({ "UI_LANGUAGE": "ja", "CHECK_SOFTWARE_UPDATES": false }));
    let second = Run::start(json!({ "UI_LANGUAGE": "en", "CHECK_SOFTWARE_UPDATES": false }));
    first.ready();
    second.ready();
    // The first link is ahead of the second in its numbers: every answer is a generation.
    while first.link.generation() <= second.link.generation() + 3 {
        first.reply(first.link.request(&endpoint::get_data("ui_language"), None));
    }
    let everything = Watch::new().poll(&second.link);

    let mut watch = Watch::new();
    assert_eq!(watch.poll(&first.link), everything);
    assert!(watch.poll(&first.link).is_empty());
    assert_eq!(first.link.slices().appearance.language, "ja");
    // Nothing changes on the second link from here on, and its settings are not the first's.
    assert!(second.link.generation() < first.link.generation());
    assert_eq!(watch.poll(&second.link), everything, "the screen reads the other link's settings");
    assert_eq!(second.link.slices().appearance.language, "en");
    assert!(watch.poll(&second.link).is_empty(), "once");

    // On the link it is at, only what changed.
    let reply = second.reply(second.link.request(&endpoint::set_data("ui_scaling"), Some(&json!(130))));
    assert_eq!(reply.outcome, Ok(json!(130)));
    let changed = watch.poll(&second.link);
    assert!(changed.contains(Changed::APPEARANCE | Changed::SETTINGS), "{changed:?}");
    assert!(!changed.touches(Changed::QUICK_CHAT | Changed::STATUS), "{changed:?}");

    assert_eq!(watch.poll(&first.link), everything, "and everything again back at the first");
    assert!(first.link.shutdown(TIMEOUT));
    assert!(second.link.shutdown(TIMEOUT));
}

#[test]
fn a_screen_may_call_the_link_while_it_reads_the_slices() {
    let run = Run::start(json!({ "UI_SCALING": 110 }));
    run.ready();
    let link = &run.link;
    // An endpoint the core answers at once is heard by the link on this thread, inside the read.
    let (scaling, stopped, generation) = link.with_slices(|slices| {
        let stopped = link.request(&endpoint::run("stop_voice"), None);
        (slices.appearance.ui_scaling, stopped, link.generation())
    });
    assert_eq!(scaling, 110);
    assert!(generation > 0);
    assert!(!link.is_pending(stopped));
    assert!(run.reply(stopped).outcome.is_ok());
    assert!(link.shutdown(TIMEOUT));
}

/// A settings page as the module's example draws it, one frame at a time.
struct Page {
    watch: Watch,
    scaling: RequestSlot,
    shown: Value,
    error: Option<String>,
}

fn frame(page: &mut Page, link: &CoreLink, chosen: Option<Value>) {
    let changed = page.watch.poll(link);
    if let Some(size) = chosen {
        page.scaling.send(link, &endpoint::set_data("ui_scaling"), Some(&size));
        page.shown = size;
    }
    if let Some(reply) = page.scaling.poll(link) {
        page.error = reply.outcome.err().map(|error| error.to_string());
    }
    if page.scaling.reads_again(changed.touches(Changed::APPEARANCE)) {
        page.shown = json!(link.with_slices(|slices| slices.appearance.ui_scaling));
    }
}

#[test]
fn a_control_ends_on_the_cores_value_after_a_change_it_passed_over_while_pending() {
    let run = Run::start(json!({ "UI_SCALING": 100 }));
    run.ready();
    let link = &run.link;
    let mut page = Page { watch: Watch::new(), scaling: RequestSlot::new(), shown: Value::Null, error: None };
    frame(&mut page, link, None);
    assert_eq!(page.shown, json!(100), "the first frame reads what the page shows");

    // Another writer changes the setting, and in the frame that hears of it the user chooses a
    // size the core refuses: the frame keeps the choice and passes over the change.
    assert_eq!(run.reply(link.request(&endpoint::set_data("ui_scaling"), Some(&json!(150)))).outcome, Ok(json!(150)));
    frame(&mut page, link, Some(json!("large")));
    eventually(
        "the choice is answered",
        || {
            frame(&mut page, link, None);
            !page.scaling.is_pending()
        },
        || format!("lines: {:?}", run.endpoints()),
    );
    let refusal = format!("{}: UI scaling must be a number", UiErrorCode::GeneralException.as_str());
    assert_eq!(page.error.as_deref(), Some(refusal.as_str()));
    assert_eq!(page.shown, json!(150), "the other writer's value, not the choice the core refused");

    // A choice the core takes, and another writer's value right after it.
    frame(&mut page, link, Some(json!(120)));
    let other = link.request(&endpoint::set_data("ui_scaling"), Some(&json!(160)));
    eventually(
        "both are answered",
        || {
            frame(&mut page, link, None);
            !page.scaling.is_pending() && !link.is_pending(other)
        },
        || format!("lines: {:?}", run.endpoints()),
    );
    frame(&mut page, link, None);
    assert_eq!(page.error, None);
    assert_eq!(page.shown, json!(160));
    assert_eq!(link.slices().appearance.ui_scaling, 160);
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_page_taken_to_another_link_shows_that_links_value_and_not_the_choice_left_behind() {
    let first = Run::start(json!({ "UI_SCALING": 100 }));
    let second = Run::start(json!({ "UI_SCALING": 120 }));
    first.ready();
    second.ready();
    let mut page = Page { watch: Watch::new(), scaling: RequestSlot::new(), shown: Value::Null, error: None };
    frame(&mut page, &first.link, None);
    assert_eq!(page.shown, json!(100));

    // The user chooses a size, and the answer is held up: the choice stays pending.
    first.gate.hold("/set/data/ui_scaling");
    frame(&mut page, &first.link, Some(json!(150)));
    frame(&mut page, &first.link, None);
    assert!(page.scaling.is_pending());
    assert_eq!(page.shown, json!(150), "the choice, while its answer is on its way");

    // The page is drawn with the other link: its control shows that link's size from the first
    // frame on, and waits for nothing.
    frame(&mut page, &second.link, None);
    assert_eq!(page.shown, json!(120));
    assert!(!page.scaling.is_pending());
    assert_eq!(page.error, None);

    // The answer on the first link comes to nobody, and the second link stays as it was.
    first.gate.release();
    assert!(first.link.backend().dispatcher().wait_idle(TIMEOUT));
    frame(&mut page, &second.link, None);
    assert_eq!(page.shown, json!(120));
    assert_eq!(second.link.slices().appearance.ui_scaling, 120);

    // A choice made at the second link is sent and answered there.
    frame(&mut page, &second.link, Some(json!(130)));
    eventually(
        "the choice is answered",
        || {
            frame(&mut page, &second.link, None);
            !page.scaling.is_pending()
        },
        || format!("lines: {:?}", second.endpoints()),
    );
    assert_eq!(page.shown, json!(130));
    assert_eq!(second.link.slices().appearance.ui_scaling, 130);
    assert!(first.link.shutdown(TIMEOUT));
    assert!(second.link.shutdown(TIMEOUT));
}

#[test]
fn starting_a_link_sends_nothing_and_turns_nothing_on() {
    let run = Run::start(json!({}));
    run.ready();
    // The core was handed no request line during the start: none with an id, and none without.
    assert_eq!(run.received(), Vec::<String>::new(), "the start sent a request");
    let lines = run.lines.lock().unwrap().clone();
    assert!(!lines.is_empty(), "the core's own start-up still tells of itself");
    for line in &lines {
        assert!(line.get("request_id").is_none(), "a line answers a request nobody sent: {}", line["endpoint"]);
    }
    let config = run.link.backend().core().config();
    assert_eq!(config.get("ENABLE_TRANSCRIPTION_SEND"), json!(false), "the microphone stays off");
    assert_eq!(config.get("ENABLE_TRANSCRIPTION_RECEIVE"), json!(false));
    // The snapshot a screen may open with reads the settings; it sends and starts nothing either.
    let snapshot = run.link.snapshot(true);
    assert!(snapshot.settings.is_some_and(|reads| reads.contains_key("/get/data/ui_language")));
    assert_eq!(config.get("ENABLE_TRANSCRIPTION_SEND"), json!(false));
    assert_eq!(run.received(), Vec::<String>::new(), "the snapshot sent a request");

    // The same record hears a request once a caller sends one, also one that carries no id.
    run.link.send(&endpoint::get_data("ui_language"), None);
    let named = run.link.request(&endpoint::get_data("ui_scaling"), None);
    assert!(run.reply(named).outcome.is_ok());
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(run.received(), ["/get/data/ui_language", "/get/data/ui_scaling"]);
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the endpoints

#[test]
fn routing_preserves_speech_settings_and_reports_a_refusal_on_its_row() {
    use astarot_ui::core_link::voice_settings::Routing;
    use astarot_ui::setting_rows::Writes;

    let run = Run::start(json!({ "VOICE_SETTINGS": { "monitor_volume": "35" } }));
    run.ready();
    let link = &run.link;
    let settings = || link.backend().core().config().get("VOICE_SETTINGS");
    assert_eq!(settings()["monitor_volume"], "35");
    let mut writes = Writes::new();
    // This stand-in runs the Windows route. Only the external choice is available.
    for route in [Routing::Managed, Routing::External] {
        assert!(route.write(link, &mut writes, "route"));
        assert!(!route.write(link, &mut writes, "route"));
        eventually("the route was answered", || writes.poll(link), || format!("{:?}", run.endpoints()));
        assert_eq!(writes.refusal("route").is_some(), route == Routing::Managed);
        assert_eq!(settings()["monitor_volume"], "35");
        assert_eq!(settings()["routing"], "external");
    }
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn any_endpoints_result_or_error_comes_back_to_the_request_that_asked() {
    let run = Run::start(json!({ "UI_LANGUAGE": "ja" }));
    run.ready();
    let link = &run.link;

    // All at once, each under its own id.
    let read = link.request(&endpoint::get_data("ui_language"), None);
    let refused = link.request(&endpoint::set_data("ui_scaling"), Some(&json!("large")));
    let unknown = link.request("/get/data/no_such_setting", None);
    let switched = link.request(&endpoint::set_enabled("auto_clear_message_box", false), None);
    // An endpoint the core answers at once does so before the call returns.
    let stopped = link.request(&endpoint::run("stop_voice"), None);
    assert!(!link.is_pending(stopped));

    assert_eq!(run.reply(read).outcome, Ok(json!("ja")));

    let error = run.reply(refused).outcome.expect_err("a size that is no number is refused");
    assert_eq!(error.status(), Some(400));
    assert_eq!(error.error_code(), Some(UiErrorCode::GeneralException.as_str()));
    let CoreError::Refused { message, result, .. } = &error else {
        panic!("not a refusal: {error:?}");
    };
    assert_eq!(message.as_deref(), Some("UI scaling must be a number"));
    assert_eq!(result["error_code"], UiErrorCode::GeneralException.as_str());

    let missing = run.reply(unknown);
    assert_eq!(missing.endpoint, "/get/data/no_such_setting");
    let error = missing.outcome.expect_err("an endpoint the core does not have");
    assert_eq!((error.status(), error.error_code()), (Some(404), None));
    assert_eq!(error.to_string(), "Invalid endpoint");

    assert_eq!(run.reply(switched).outcome, Ok(json!(false)));
    assert!(!link.with_slices(|slices| slices.quick_chat.clear_on_send));
    assert!(run.reply(stopped).outcome.is_ok());

    // Each answer is given once.
    for id in [read, refused, unknown, switched, stopped] {
        assert!(!link.is_pending(id));
        assert_eq!(link.take_reply(id), None);
    }
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn speech_stop_can_answer_inside_a_slice_reader_without_waiting_for_a_frame() {
    let run = Run::start(json!({}));
    run.ready();
    let mut controls = astarot_ui::VoiceControls::new();
    let now = Instant::now();
    run.link.with_slices(|_| {
        assert!(!controls.press_stop(&run.link, now));
        assert!(controls.press_stop_unseen(&run.link, now));
        assert_eq!(controls.state().stops(), 1);
    });
    controls.poll(&run.link, now);
    assert_eq!(controls.state().stops(), 1);
    assert_eq!(run.received().iter().filter(|path| *path == "/run/stop_voice").count(), 1);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_answer_to_an_earlier_choice_does_not_come_after_a_later_one() {
    let run = Run::start(json!({ "UI_SCALING": 100 }));
    run.ready();
    let link = &run.link;
    let mut watch = Watch::new();
    watch.poll(link);
    let mut scaling = RequestSlot::new();
    assert!(!scaling.is_pending());

    // The user drags a control: each step is sent, and only the last one is waited for.
    let steps = [110, 120, 130, 140, 150];
    let sent: Vec<_> = steps
        .iter()
        .map(|percent| scaling.send(link, &endpoint::set_data("ui_scaling"), Some(&json!(percent))))
        .collect();
    assert!(scaling.is_pending());
    let mut reply = None;
    eventually(
        "the last choice is answered",
        || {
            reply = scaling.poll(link);
            reply.is_some()
        },
        || format!("lines: {:?}", run.endpoints()),
    );
    let reply = reply.expect("answered");
    assert_eq!(reply.id, *sent.last().unwrap());
    assert_eq!(reply.outcome, Ok(json!(150)));
    assert!(!scaling.is_pending());
    assert_eq!(scaling.poll(link), None);

    // The core answered the steps in the order they were sent, so the earlier answers have all
    // passed: none of them is kept, and none can arrive later.
    assert!(link.backend().dispatcher().wait_idle(TIMEOUT));
    for earlier in &sent[..sent.len() - 1] {
        assert!(!link.is_pending(*earlier));
        assert_eq!(link.take_reply(*earlier), None);
    }
    assert_eq!(run.endpoints().iter().filter(|endpoint| *endpoint == "/set/data/ui_scaling").count(), steps.len());
    // The state is the last choice, at the generation of its answer or later.
    assert_eq!(link.slices().appearance.ui_scaling, 150);
    assert!(link.generation() >= reply.generation);
    assert!(watch.poll(link).contains(Changed::APPEARANCE));
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_slot_is_answered_only_by_the_link_its_request_was_sent_to() {
    let first = Run::start(json!({ "UI_LANGUAGE": "ja" }));
    let second = Run::start(json!({}));
    first.ready();
    second.ready();
    let mut slot = RequestSlot::new();
    let sent = slot.send(&first.link, &endpoint::get_data("ui_language"), None);
    let other = second.link.request(&endpoint::get_data("ui_language"), None);
    assert_eq!(sent, other, "each link numbers its requests from one");
    eventually(
        "both are answered",
        || !first.link.is_pending(sent) && !second.link.is_pending(other),
        String::new,
    );

    // On the link it was sent to, the slot's request is answered.
    assert!(slot.is_pending());
    assert_eq!(slot.poll(&first.link).map(|reply| reply.outcome), Some(Ok(json!("ja"))));
    assert!(!slot.is_pending());
    assert!(slot.reads_again(false));

    // The other link holds an answer under the same number: it is not the slot's. Asked there,
    // the slot leaves its own request behind on the link it went to.
    let sent = slot.send(&first.link, &endpoint::get_data("ui_language"), None);
    eventually("the slot's request is answered", || !first.link.is_pending(sent), String::new);
    assert!(slot.is_pending(), "the answer is not taken yet");
    assert_eq!(slot.poll(&second.link), None);
    assert!(!slot.is_pending());
    assert_eq!(first.link.take_reply(sent), None, "given up on the link it was sent to");
    assert_eq!(second.link.take_reply(other).map(|reply| reply.outcome), Some(Ok(json!("en"))));
    assert!(slot.reads_again(false), "the control reads the value of the link it is at");
    assert!(!slot.reads_again(false), "once");

    // A slot that goes on to another link gives up its request on the link it was sent to.
    let left = slot.send(&first.link, &endpoint::get_data("ui_scaling"), None);
    let kept = second.link.request(&endpoint::get_data("ui_scaling"), None);
    let moved = slot.send(&second.link, &endpoint::get_data("ui_scaling"), None);
    assert!(!first.link.is_pending(left));
    assert!(first.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(first.link.take_reply(left), None);
    let mut reply = None;
    eventually(
        "the slot's request is answered",
        || {
            reply = slot.poll(&second.link);
            reply.is_some()
        },
        String::new,
    );
    assert_eq!(reply.expect("answered").id, moved);
    assert!(second.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(second.link.take_reply(kept).is_some(), "the link's other requests are left alone");
    assert!(first.link.shutdown(TIMEOUT));
    assert!(second.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the end

#[test]
fn stopping_holds_the_caller_no_longer_than_its_limit_and_loses_no_setting() {
    let run = Run::start(json!({ "UI_SCALING": 100 }));
    run.ready();
    let link = &run.link;
    // A setting written a moment ago: its save is still to come.
    link.backend().core().config().set("UI_SCALING", json!(170)).expect("a size the settings allow");
    // A worker of the core is busy with a request and does not come back.
    let answers = || run.endpoints().iter().filter(|endpoint| *endpoint == "/get/data/ui_language").count();
    let before = answers();
    run.gate.hold("/get/data/ui_language");
    let busy = link.request(&endpoint::get_data("ui_language"), None);
    eventually("the worker is busy", || answers() > before, String::new);

    let limit = Duration::from_millis(300);
    let began = Instant::now();
    assert!(!link.shutdown(limit), "the core cannot have stopped while its worker is held");
    let took = began.elapsed();
    // The core waits two seconds for its workers before it goes on.
    assert!(took < Duration::from_millis(1500), "the caller was held for {took:?}");
    assert_eq!(link.exit_code(), None, "the stop goes on");
    assert_eq!(run.saved()["UI_SCALING"], json!(170), "saved before the caller was let go");

    run.gate.release();
    eventually("the link hears the end", || link.exit_code().is_some(), String::new);
    assert!(link.take_reply(busy).is_some());
    assert!(link.shutdown(TIMEOUT));
    assert!(!link.is_ready());
}

#[test]
fn stops_asked_at_once_save_once_and_each_waits_for_the_one_stop() {
    let run = Run::start(json!({ "UI_SCALING": 100 }));
    run.ready();
    let link = &run.link;
    // A setting written a moment ago: its save is still to come.
    link.backend().core().config().set("UI_SCALING", json!(170)).expect("a size the settings allow");
    let stopped: Vec<bool> = std::thread::scope(|scope| {
        let calls: Vec<_> = (0..4).map(|_| scope.spawn(|| link.shutdown(TIMEOUT))).collect();
        calls.into_iter().map(|call| call.join().expect("a stop panicked")).collect()
    });
    assert_eq!(stopped, [true; 4], "each call saw the core stop");
    assert!(link.exit_code().is_some());
    assert_eq!(run.saved()["UI_SCALING"], json!(170));

    // A stop asked after the end saves nothing: the file may be another run's by then.
    save(run.dir.path(), json!({ "UI_SCALING": 120 }));
    assert!(link.shutdown(TIMEOUT));
    assert_eq!(run.saved()["UI_SCALING"], json!(120), "the ended run's settings were written over the file");
}

#[test]
fn closing_a_screen_attached_by_its_link_alone_saves_the_settings_it_edits() {
    let run = Run::start(json!({}));
    run.ready();
    // The screen edits the settings the link's core holds: one `Config` for the file.
    let config = Arc::clone(run.link.backend().core().config());
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_core_link(Arc::clone(&run.link))
        .with_bench_disabled();
    assert!(app.core_link().is_some_and(|link| Arc::ptr_eq(link, &run.link)));
    // A setting written a moment ago: its save is still to come.
    config.set("UI_SCALING", json!(140)).expect("a size the settings allow");
    assert!(app.close_requested(Window::MAIN), "no tray: closing quits");
    assert_eq!(run.saved()["UI_SCALING"], json!(140));
    eventually("the link hears the end", || run.link.exit_code().is_some(), String::new);
}

#[test]
fn a_link_whose_core_holds_other_settings_than_the_screen_is_not_attached() {
    let run = Run::start(json!({ "UI_SCALING": 100 }));
    run.ready();
    // A second `Config` on the file the link's core saves. Each writes every setting it holds, so
    // whichever saves last would take the other's changes back.
    let screen = astarot_app::open_config(environment(run.dir.path()), true);
    assert!(!Arc::ptr_eq(&screen, run.link.backend().core().config()));
    let mut app = SettingsApp::new(Arc::clone(&screen), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_core_link(Arc::clone(&run.link))
        .with_bench_disabled();
    assert!(app.core_link().is_none(), "the link is refused");
    screen.set("UI_SCALING", json!(140)).expect("a size the settings allow");
    assert!(app.close_requested(Window::MAIN), "no tray: closing quits");
    // The screen saved what it edited, and no save of the link's core came after it.
    assert_eq!(run.saved()["UI_SCALING"], json!(140));
    assert_eq!(run.link.exit_code(), None, "the screen does not stop a core it is not attached to");
    run.link.shutdown(TIMEOUT);
}

#[test]
fn a_setting_changed_after_the_core_ended_is_saved_when_the_screen_closes() {
    let run = Run::start(json!({ "UI_SCALING": 100 }));
    run.ready();
    let config = Arc::clone(run.link.backend().core().config());
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_core_link(Arc::clone(&run.link))
        .with_bench_disabled();
    // The core ends before the screen and closes the settings they share.
    assert!(run.link.shutdown(TIMEOUT));
    eventually("the link hears the end", || run.link.exit_code().is_some(), String::new);
    assert_eq!(run.saved()["UI_SCALING"], json!(100));
    // The settings still take the change, but no save of it is to come.
    config.set("UI_SCALING", json!(140)).expect("a size the settings allow");
    assert!(app.close_requested(Window::MAIN), "no tray: closing quits");
    assert_eq!(run.saved()["UI_SCALING"], json!(140));
}

#[test]
fn the_runs_end_answers_every_request_and_leaves_nothing_waiting() {
    let run = Run::start(json!({}));
    run.ready();
    let link = &run.link;
    let woken = run.wakes();

    // Sent right before the end: each is answered by the core or by the end, never left.
    let sent: Vec<_> = (0..40)
        .map(|_| link.request(&endpoint::get_data("ui_language"), None))
        .collect();
    let began = Instant::now();
    assert!(link.shutdown(TIMEOUT), "the core did not stop in time");
    assert!(began.elapsed() < TIMEOUT);
    eventually("the link hears the end", || link.exit_code().is_some(), String::new);
    assert_eq!(link.exit_code(), Some(-1));
    assert!(!link.is_ready(), "a run that ended is not ready");
    eventually("the end wakes the screen", || run.wakes() > woken, String::new);

    for id in sent {
        assert!(!link.is_pending(id));
        let reply = link.take_reply(id).expect("answered, by the core or by the end");
        match reply.outcome {
            Ok(value) => assert_eq!(value, json!("en")),
            Err(error) => assert_eq!(error, CoreError::RunEnded { exit_code: -1 }),
        }
    }

    // After the end a request is answered at once, and a slot does not stay pending.
    let woken = run.wakes();
    let late = link.request(&endpoint::set_data("ui_scaling"), Some(&json!(150)));
    assert!(!link.is_pending(late));
    assert_eq!(link.take_reply(late).map(|reply| reply.outcome), Some(Err(CoreError::RunEnded { exit_code: -1 })));
    assert!(run.wakes() > woken);
    let mut slot = RequestSlot::new();
    slot.send(link, &endpoint::run("stop_voice"), None);
    assert!(slot.poll(link).is_some_and(|reply| reply.outcome.is_err()));
    assert!(!slot.is_pending());
    // Stopping again does not wait.
    assert!(link.shutdown(TIMEOUT));
}

#[test]
fn a_run_stopped_during_its_start_up_still_answers_what_was_sent() {
    let run = Run::start(json!({}));
    let link = &run.link;
    let sent = [
        link.request(&endpoint::get_data("ui_language"), None),
        link.request(&endpoint::set_enabled("translation", true), None),
    ];
    link.shutdown(TIMEOUT);
    eventually("the link hears the end", || link.exit_code().is_some(), String::new);
    for id in sent {
        assert!(link.take_reply(id).is_some(), "{id} was left without an answer");
    }
}

// ------------------------------------------------------------------------- with the voice pipeline

#[test]
fn the_voice_pipeline_and_the_screens_share_one_link() {
    let dir = tempfile::tempdir().expect("tempdir");
    save(dir.path(), json!({ "UI_LANGUAGE": "ja" }));
    let realtime = start_realtime_controller(
        environment(dir.path()),
        true,
        Some(services()),
        Err(OverlayError::Unsupported("headless test")),
    );
    let app = SettingsApp::new(realtime.config(), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let link = Arc::clone(app.core_link().expect("the controller's link is attached with it"));
    assert!(Arc::ptr_eq(&link, realtime.link()));
    // A screen with a controller keeps the controller's link: its end stops that one. Another
    // link is not taken in its place.
    let other = Run::start(json!({}));
    let app = app.with_core_link(Arc::clone(&other.link));
    assert!(app.core_link().is_some_and(|attached| Arc::ptr_eq(attached, realtime.link())));
    // A screen that shows the other core's settings does not take the controller: its core is
    // the one that holds them, and that core's link is attached.
    let mixed = SettingsApp::new(
        Arc::clone(other.link.backend().core().config()),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_realtime(Arc::clone(&realtime))
    .with_close_config_on_exit(false)
    .with_bench_disabled();
    assert!(mixed.realtime().is_none(), "the controller is refused");
    assert!(mixed.core_link().is_none(), "and its link with it");
    let mixed = mixed.with_core_link(Arc::clone(&other.link));
    assert!(mixed.core_link().is_some_and(|attached| Arc::ptr_eq(attached, &other.link)));
    drop(mixed);
    assert!(other.link.shutdown(TIMEOUT));
    assert!(realtime.wait_ready(Duration::from_secs(60)));
    eventually("both hear that the core is ready", || link.is_ready() && realtime.snapshot().ready, || {
        format!("{:?}", realtime.snapshot())
    });
    assert_eq!(realtime.snapshot().phase, RealtimePhase::Idle);

    // The controller's own requests and a screen's go out side by side, and each hears its own.
    let mut language = RequestSlot::new();
    language.send(&link, &endpoint::get_data("ui_language"), None);
    realtime.set_send_to_chatbox(true);
    realtime.stop_mic_pipeline();
    let mut reply = None;
    eventually(
        "the screen's request is answered",
        || {
            reply = reply.take().or_else(|| language.poll(&link));
            reply.is_some() && realtime.snapshot().phase == RealtimePhase::Stopped && realtime.snapshot().send_to_chatbox
        },
        || format!("{:?}", realtime.snapshot()),
    );
    assert_eq!(reply.expect("answered").outcome, Ok(json!("ja")));
    assert!(!realtime.snapshot().mic_active);

    // The controller's end is the link's end.
    let pending = link.request(&endpoint::get_data("ui_scaling"), None);
    realtime.shutdown();
    eventually("the link hears the end", || link.exit_code().is_some(), String::new);
    assert!(link.take_reply(pending).is_some());
    assert_eq!(realtime.snapshot().backend_exit_code, link.exit_code());
}

#[test]
fn a_controller_whose_core_holds_other_settings_than_the_screen_is_not_attached() {
    let dir = tempfile::tempdir().expect("tempdir");
    save(dir.path(), json!({ "UI_SCALING": 100 }));
    let realtime = start_realtime_controller(
        environment(dir.path()),
        true,
        Some(services()),
        Err(OverlayError::Unsupported("headless test")),
    );
    assert!(realtime.wait_ready(Duration::from_secs(60)));
    // A second `Config` on the file the controller's core saves. Each writes every setting it
    // holds, so whichever saves last would take the other's changes back.
    let screen = astarot_app::open_config(environment(dir.path()), true);
    assert!(!Arc::ptr_eq(&screen, &realtime.config()));
    let mut app = SettingsApp::new(Arc::clone(&screen), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    assert!(app.realtime().is_none(), "the controller is refused");
    assert!(app.core_link().is_none(), "and its link with it");
    screen.set("UI_SCALING", json!(140)).expect("a size the settings allow");
    assert!(app.close_requested(Window::MAIN), "no tray: closing quits");
    // The screen saved what it edited, and no save of the controller's core came after it.
    assert_eq!(saved(dir.path())["UI_SCALING"], json!(140));
    assert_eq!(realtime.link().exit_code(), None, "the screen does not stop a core it is not attached to");
    realtime.shutdown();
}

/// A tray that keeps what it was last told of the voice and Mic input.
#[derive(Default)]
struct TellingTray(Mutex<Option<astarot_platform::TrayVoice>>);

impl astarot_platform::TrayService for TellingTray {
    fn is_available(&self) -> bool {
        true
    }
    fn set_state(&self, _: astarot_platform::TrayState) {}
    fn set_tooltip(&self, _: &str) {}
    fn set_visible(&self, _: bool) {}
    fn set_voice(&self, voice: Option<astarot_platform::TrayVoice>) {
        *self.0.lock().unwrap() = voice;
    }
}

#[test]
fn the_tray_menu_is_told_whether_mic_input_is_on_once_the_core_is_ready() {
    let dir = tempfile::tempdir().expect("tempdir");
    save(dir.path(), json!({}));
    let mut options = Options::new(environment(dir.path()));
    options.watchdog = None;
    options.services = services();
    let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
    assert!(realtime.wait_ready(Duration::from_secs(60)));
    let link = Arc::clone(realtime.link());
    eventually("the link hears that the core is ready", || link.is_ready(), String::new);
    let tray = Arc::new(TellingTray::default());
    let mut platform = Platform::noop("0.8.0-cpui-test", true);
    platform.tray = tray.clone();
    let commands = Arc::clone(&platform.commands);
    let mut app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    app.sync_voice();
    let told = tray.0.lock().unwrap().expect("the tray was told");
    assert_eq!(told.mic_input, Some(false), "off, and pressable");
    // What the core says Mic input misses on this PC, read as the panel reads it.
    let mut switches = astarot_ui::FeatureSwitches::new();
    let none = astarot_ui::SwitchInputs { realtime: None, muted: false };
    eventually("the core's answers are read", || {
        switches.poll(&link, Instant::now(), &none);
        switches.is_known()
    }, String::new);
    let blocked = switches.view(astarot_ui::Feature::MicInput, &none, Instant::now()).block.is_some();
    // Nothing has asked the microphone to start yet.
    let before = realtime.snapshot();
    assert!(!before.mic_active && !before.mic_request_pending && before.phase != astarot_ui::RealtimePhase::Starting);
    assert_eq!(before.last_error, None, "no start has failed yet");
    // Pressed once from the tray, before the screen has read the switches: the press waits for
    // the core's answers, and is carried out once they are in, with no other press.
    let first = app.apply_command(astarot_platform::AppCommand::ToggleMicInput);
    let mut opened = first == astarot_ui::settings::CommandEffect::OpenControlPanel;
    // A start that was sent shows as asked, starting or on; one the core refused (no audio device
    // on a test machine) shows as an error. A press that was lost shows as none of these.
    let start_asked = |snap: &astarot_ui::RealtimeSnapshot| {
        snap.mic_request_pending || snap.mic_active || snap.phase == astarot_ui::RealtimePhase::Starting || snap.last_error.is_some()
    };
    eventually("the press is carried out", || {
        app.sync_voice();
        opened |= commands.drain().contains(&astarot_platform::AppCommand::OpenControlPanel);
        opened || start_asked(&realtime.snapshot())
    }, || format!("{:?}", realtime.snapshot().phase));
    if blocked {
        // Nothing starts, and the control panel opens with why, as nothing else would show it.
        assert!(opened, "the panel opens for the one press");
        // Pressed again, the reason stays shown: the panel is opened again, not closed.
        assert_eq!(app.apply_command(astarot_platform::AppCommand::ToggleMicInput), astarot_ui::settings::CommandEffect::OpenControlPanel);
        assert!(!realtime.snapshot().mic_active);
    } else {
        // The switch's own press, which asks for no window, and the start was asked of the core.
        assert!(!opened);
        assert!(start_asked(&realtime.snapshot()), "the start was sent");
    }
    realtime.shutdown();
}

#[test]
fn a_second_tray_press_while_the_core_answers_takes_the_first_back() {
    let dir = tempfile::tempdir().expect("tempdir");
    save(dir.path(), json!({}));
    let mut options = Options::new(environment(dir.path()));
    options.watchdog = None;
    options.services = services();
    let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
    assert!(realtime.wait_ready(Duration::from_secs(60)));
    let link = Arc::clone(realtime.link());
    eventually("the link hears that the core is ready", || link.is_ready(), String::new);
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let commands = Arc::clone(&platform.commands);
    let mut app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    // Pressed twice from the tray before the switches are read: the second press takes the
    // first back, so nothing is asked of the core and no window opens once the answers are in.
    let first = app.apply_command(astarot_platform::AppCommand::ToggleMicInput);
    let second = app.apply_command(astarot_platform::AppCommand::ToggleMicInput);
    assert_eq!(first, astarot_ui::settings::CommandEffect::None);
    assert_eq!(second, astarot_ui::settings::CommandEffect::None);
    let mut switches = astarot_ui::FeatureSwitches::new();
    let none = astarot_ui::SwitchInputs { realtime: None, muted: false };
    eventually("the core's answers are read", || {
        switches.poll(&link, Instant::now(), &none);
        app.sync_voice();
        switches.is_known()
    }, String::new);
    for _ in 0..20 {
        app.sync_voice();
        std::thread::sleep(Duration::from_millis(25));
    }
    let snap = realtime.snapshot();
    assert!(!snap.mic_active && !snap.mic_request_pending && snap.phase != astarot_ui::RealtimePhase::Starting);
    assert_eq!(snap.last_error, None, "no start was asked");
    assert!(!commands.drain().contains(&astarot_platform::AppCommand::OpenControlPanel));

    // The same with the core's answers in between the two presses: a screen that has not read
    // the switches yet waits on the first press, and the second, which reads the answers, still
    // takes it back.
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let commands = Arc::clone(&platform.commands);
    let mut app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    assert_eq!(app.apply_command(astarot_platform::AppCommand::ToggleMicInput), astarot_ui::settings::CommandEffect::None);
    // The core answers the first press's read; another reader's answers say when it has.
    let mut switches = astarot_ui::FeatureSwitches::new();
    eventually("the core's answers are read", || {
        switches.poll(&link, Instant::now(), &none);
        switches.is_known()
    }, String::new);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(app.apply_command(astarot_platform::AppCommand::ToggleMicInput), astarot_ui::settings::CommandEffect::None);
    for _ in 0..20 {
        app.sync_voice();
        std::thread::sleep(Duration::from_millis(25));
    }
    let snap = realtime.snapshot();
    assert!(!snap.mic_active && !snap.mic_request_pending && snap.phase != astarot_ui::RealtimePhase::Starting);
    assert_eq!(snap.last_error, None, "no start was asked");
    assert!(!commands.drain().contains(&astarot_platform::AppCommand::OpenControlPanel));

    // The tray, then the switch's hotkey: the same switch, so the second press takes the first
    // back, whichever way each came.
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let commands = Arc::clone(&platform.commands);
    let mut app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    assert_eq!(app.apply_command(astarot_platform::AppCommand::ToggleMicInput), astarot_ui::settings::CommandEffect::None);
    let hotkey = astarot_platform::AppCommand::Hotkey(astarot_platform::HotkeyId("toggle_transcription_send".to_owned()));
    assert_eq!(app.apply_command(hotkey), astarot_ui::settings::CommandEffect::None);
    for _ in 0..20 {
        app.sync_voice();
        std::thread::sleep(Duration::from_millis(25));
    }
    let snap = realtime.snapshot();
    assert!(!snap.mic_active && !snap.mic_request_pending && snap.phase != astarot_ui::RealtimePhase::Starting);
    assert_eq!(snap.last_error, None, "no start was asked");
    assert!(!commands.drain().contains(&astarot_platform::AppCommand::OpenControlPanel));

    // The answers came while the tray's start waited, and the inbox holds Mute, then the tray
    // again: Mute reads the voice and makes no press, and the tray's second press takes the
    // start back before anything is sent.
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let mut app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    assert_eq!(app.apply_command(astarot_platform::AppCommand::ToggleMicInput), astarot_ui::settings::CommandEffect::None);
    std::thread::sleep(Duration::from_millis(200));
    app.apply_command(astarot_platform::AppCommand::ToggleMute);
    let snap = realtime.snapshot();
    assert!(!snap.mic_active && !snap.mic_request_pending && snap.phase != astarot_ui::RealtimePhase::Starting, "Mute made no press");
    assert_eq!(app.apply_command(astarot_platform::AppCommand::ToggleMicInput), astarot_ui::settings::CommandEffect::None);
    for _ in 0..20 {
        app.sync_voice();
        std::thread::sleep(Duration::from_millis(25));
    }
    let snap = realtime.snapshot();
    assert!(!snap.mic_active && !snap.mic_request_pending && snap.phase != astarot_ui::RealtimePhase::Starting);
    assert_eq!(snap.last_error, None, "no start was asked");
    // Stop all from the VR log also retires starts that are still waiting
    // for readiness on a hidden desktop panel.
    for command in [astarot_platform::AppCommand::ToggleMicInput,
        astarot_platform::AppCommand::Hotkey(astarot_platform::HotkeyId("toggle_transcription_send".into()))] {
        let platform = Platform::noop("0.8.0-cpui-test", true);
        let commands = Arc::clone(&platform.commands);
        let mut app = SettingsApp::new(realtime.config(), platform, FontConfig::default())
            .with_realtime(Arc::clone(&realtime)).with_bench_disabled();
        app.apply_command(command);
        let mut flow = astarot_ui::io_flow::IoFlow::new();
        let core = realtime.backend().core();
        let before = core.delivery_epoch();
        flow.switch(&realtime, astarot_ui::io_flow::ProjectAction::StopAll);
        assert_ne!(core.delivery_epoch(), before);
        eventually("project stop acknowledged", || {
            app.sync_voice();
            !flow.finish_switch(&realtime) && realtime.snapshot().phase == astarot_ui::RealtimePhase::Stopped
        }, String::new);
        assert_eq!(flow.stop_notice(), None);
        assert!(!commands.drain().contains(&astarot_platform::AppCommand::OpenControlPanel));
        assert!(!realtime.snapshot().mic_request_pending);
    }
    realtime.shutdown();
}

#[test]
fn a_setting_changed_while_the_core_ends_is_saved_when_the_screen_closes() {
    let dir = tempfile::tempdir().expect("tempdir");
    save(dir.path(), json!({ "UI_SCALING": 100 }));
    let mut options = Options::new(environment(dir.path()));
    options.watchdog = None;
    options.services = services();
    // Holds the run's end where the core has closed the settings and the link has not heard of
    // the end yet: the core says "not ready" between the two.
    let gate = Arc::new(Gate::default());
    let passed = Arc::clone(&gate);
    let ending = Arc::new(AtomicUsize::new(0));
    let reached = Arc::clone(&ending);
    options.ui_observer = Some(Arc::new(move |change: &UiChange| {
        if change.line.is_none() && !change.slices.status.ready {
            reached.fetch_add(1, Ordering::SeqCst);
            passed.pass("the end");
        }
    }));
    let realtime = RealtimeController::start(options, Err(OverlayError::Unsupported("headless test")));
    assert!(realtime.wait_ready(Duration::from_secs(60)));
    let link = Arc::clone(realtime.link());
    eventually("the link hears that the core is ready", || link.is_ready(), String::new);
    let config = realtime.config();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_realtime(Arc::clone(&realtime))
        .with_bench_disabled();
    assert!(app.realtime().is_some());

    // The core ends by itself, and is held before it tells of its end.
    let before = ending.load(Ordering::SeqCst);
    gate.hold("the end");
    realtime.backend().close_input();
    eventually("the core closes the settings", || ending.load(Ordering::SeqCst) > before, String::new);
    assert_eq!(link.exit_code(), None, "the link has not heard the end");
    // The settings still take the change, but no save of it is to come.
    config.set("UI_SCALING", json!(140)).expect("a size the settings allow");
    assert_eq!(saved(dir.path())["UI_SCALING"], json!(100));
    // The screen's stop finds a core that has stopped already and saves nothing; the screen does.
    assert!(app.close_requested(Window::MAIN), "no tray: closing quits");
    assert_eq!(saved(dir.path())["UI_SCALING"], json!(140));

    gate.release();
    eventually("the link hears the end", || link.exit_code().is_some(), String::new);
}

// ------------------------------------------------------------------------- the settings frame

/// A window that hosts the settings frame with a link, and a page that reads the core's state.
struct FramedPage {
    frame: SettingsFrame,
    link: Arc<CoreLink>,
    theme: SegalTheme,
    /// What each frame's page was given: the page, and the slices that changed.
    given: Vec<(PageId, Changed)>,
    /// The UI size the page read from the link, when the appearance changed.
    scaling: Option<i64>,
}

impl App for FramedPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let link = Arc::clone(&self.link);
        let config = Arc::clone(link.backend().core().config());
        let (width, _) = ui.window_size();
        let cx = FrameContext {
            theme: &theme,
            config: &config,
            core: Some(&link),
            width,
            in_scroll: false,
            absent_sections: &[],
            kept_pages: &[],
        };
        let mut frame = std::mem::take(&mut self.frame);
        ui.column().fill().children(|ui| {
            frame.show(ui, &cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| {
                self.given.push((page.id(), page.changed()));
                // Read again only what changed. Reading sends nothing.
                if let Some(link) = page.core().filter(|_| page.changed().touches(Changed::APPEARANCE)) {
                    self.scaling = Some(link.with_slices(|slices| slices.appearance.ui_scaling));
                }
                page.pending(ui);
            });
        });
        self.frame = frame;
    }
}

#[test]
fn the_settings_frame_gives_its_pages_the_link_and_asks_nothing_of_the_core() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start(json!({ "UI_SCALING": 120, "CHECK_SOFTWARE_UPDATES": false }));
    run.ready();
    assert!(run.received().is_empty(), "start-up sent no requests: {:?}", run.received());

    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let mut app = FramedPage { frame: SettingsFrame::new(), link: Arc::clone(&run.link), theme, given: Vec::new(), scaling: None };
    let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(theme.to_cpui_theme());
    ctx.set_window_focused(true);
    let mut draw = |ctx: &mut Context, app: &mut FramedPage| {
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, app);
        }
    };

    // The first frame is given every slice, so the page reads all it shows once.
    draw(&mut ctx, &mut app);
    assert_eq!(app.given[0].0, PageId::Translation);
    assert!(app.given[0].1.touches(Changed::APPEARANCE) && app.given[0].1.touches(Changed::SETTINGS));
    assert_eq!(app.scaling, Some(120));
    // Nothing changed since: the frames after it are given nothing to read again.
    assert!(app.given.last().is_some_and(|(_, changed)| changed.is_empty()), "{:?}", app.given);

    // Moving through the menu, searching and opening the uses is drawn from the settings alone.
    for page in [PageId::Appearance, PageId::Device, PageId::AboutVrct] {
        app.frame.open_page(page);
        draw(&mut ctx, &mut app);
        assert_eq!(app.given.last().map(|(page, _)| *page), Some(page));
    }
    // Tab reaches the search; words in it list results.
    ctx.input.keys.push(Key::Tab);
    draw(&mut ctx, &mut app);
    ctx.input.text.push_str("font");
    draw(&mut ctx, &mut app);
    assert_eq!(app.frame.query(), "font");
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert!(run.received().is_empty(), "the frame sent a request: {:?}", run.received());
    let config = run.link.backend().core().config();
    assert_eq!(config.get("ENABLE_TRANSCRIPTION_SEND"), json!(false), "the microphone stays off");
    assert_eq!(config.get("ENABLE_TRANSCRIPTION_RECEIVE"), json!(false));

    // A change made through the core reaches the page as a change of its slice.
    app.given.clear();
    let sent = run.link.request(&endpoint::set_data("ui_scaling"), Some(&json!(150)));
    assert!(run.reply(sent).outcome.is_ok());
    draw(&mut ctx, &mut app);
    assert!(app.given.iter().any(|(_, changed)| changed.touches(Changed::APPEARANCE)), "{:?}", app.given);
    assert_eq!(app.scaling, Some(150));

    // Switching to another page after a change was consumed on an earlier page still hands
    // every slice on the new page's first frame, so it reads the latest value.
    app.given.clear();
    app.scaling = None;
    app.frame.open_page(PageId::Appearance);
    draw(&mut ctx, &mut app);
    assert_eq!(app.given[0].0, PageId::Appearance);
    assert!(app.given[0].1.touches(Changed::APPEARANCE), "{:?}", app.given);
    assert_eq!(app.scaling, Some(150));
    assert!(app.given.last().is_some_and(|(_, changed)| changed.is_empty()), "{:?}", app.given);

    // Switching pages inside the same frame (e.g. pressing Enter on a search result) must also
    // hand every slice on that very first frame of the newly opened page, not a frame later.
    app.frame.open_page(PageId::Translation);
    draw(&mut ctx, &mut app);
    assert!(app.given.last().is_some_and(|(page, changed)| *page == PageId::Translation && changed.is_empty()));
    app.given.clear();
    app.scaling = None;
    // Focus search field (from Translation, Tab goes straight to search in FramedPage).
    for _ in 0..20 {
        ctx.input.keys.push(Key::Tab);
        let _ = ctx.frame(&mut target, &mut app);
        let tree = ctx.accessibility();
        if tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.role() == cpui::accesskit::Role::TextInput) {
            break;
        }
    }
    // "font family" and not "font": the font of the captions, on another page, comes first for that.
    ctx.input.text.push_str("font family");
    let _ = ctx.frame(&mut target, &mut app);
    app.given.clear();
    ctx.input.keys.push(Key::Enter);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(app.given.first().map(|(page, _)| *page), Some(PageId::Appearance), "{:?}", app.given);
    assert!(app.given[0].1.touches(Changed::APPEARANCE), "first frame of Appearance must receive all slices: {:?}", app.given);
    assert_eq!(app.scaling, Some(150));

    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    assert_eq!(run.received(), ["/set/data/ui_scaling"], "only the request the test sent");
    assert!(run.link.shutdown(TIMEOUT));
}