//! The model downloads against a running core: the catalog is read, nothing starts without the
//! consent, and the core refuses a consent given for a catalog that has changed since.
//!
//! Speech downloads use an in-memory fixture. The core runs in-process with stand-ins.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
use astarot_ui::core_link::{CoreLink, Hooks};
use astarot_ui::model_downloads::{ModelDownloads, RESTRICTIONS, can_start};
use astarot_ui::runtime_setup::RuntimeSetup;
use serde_json::{Value, json};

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

struct Run {
    link: Arc<CoreLink>,
    dir: Arc<tempfile::TempDir>,
}

impl Drop for Run {
    fn drop(&mut self) {
        if self.link.exit_code().is_none() {
            let _ = self.link.shutdown(Duration::from_secs(5));
        }
    }
}

#[test]
fn dropping_a_run_before_explicit_shutdown_stops_its_workers() {
    let run = Run::start();
    let link = Arc::clone(&run.link);
    drop(run);
    assert!(link.exit_code().is_some());
}

impl Run {
    fn start() -> Self {
        Self::with_services(services(), false)
    }

    fn with_services(services: Services, bundled: bool) -> Self {
        Self::with_hooks(services, bundled, Hooks::default())
    }

    fn with_hooks(services: Services, bundled: bool, hooks: Hooks) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut settings = json!({ "OSC_QUERY": false, "SELECTED_TRANSCRIPTION_ENGINE": null, "CHECK_SOFTWARE_UPDATES": false });
        if bundled { settings["REALTIME_ASR_SETTINGS"] = json!({"server":"bundled"}); }
        std::fs::write(dir.path().join("config.json"), settings.to_string()).expect("write config.json");
        Self::open(Arc::new(dir), services, hooks)
    }

    fn open(dir: Arc<tempfile::TempDir>, services: Services, hooks: Hooks) -> Self {
        let mut options = Options::new(Environment {
            version: "0.8.0-cpui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Windows,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        });
        options.watchdog = None;
        options.services = services;
        let link = CoreLink::start(options, hooks);
        let run = Self { link, dir };
        assert!(run.link.backend().wait_ready(Duration::from_secs(60)), "the core did not finish its start-up");
        eventually("the link hears that the core is ready", || run.link.is_ready());
        run
    }

    /// The request lines the core was handed, by endpoint, from its log.
    fn received(&self) -> Vec<String> {
        assert!(self.link.backend().dispatcher().wait_idle(TIMEOUT));
        assert!(self.link.backend().core().log().flush(TIMEOUT), "the log was not written");
        // A log that cannot be read is no proof that nothing was sent: the test fails on it.
        let log = std::fs::read_to_string(self.dir.path().join("logs").join("process.log")).expect("the core's log is read");
        let received: Vec<String> = log
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(&line[line.find('{')?..]).ok())
            .filter(|record| record["data"].get("receive_data").is_some())
            .map(|record| record["log"].as_str().unwrap_or("?").to_owned())
            .collect();
        // The catalog's read is always there, so an empty list would mean the log is not the one.
        assert!(received.iter().any(|endpoint| endpoint.contains("_catalog")), "the log shows no read of a catalog: {received:?}");
        received
    }
}

fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "{what} did not happen within {TIMEOUT:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_catalog(run: &Run) -> ModelDownloads {
    let mut downloads = ModelDownloads::new();
    eventually("the catalog is read", || {
        downloads.poll(&run.link, Instant::now());
        !downloads.models().is_empty()
    });
    downloads
}

#[test]
fn showing_the_list_reads_the_catalog_and_starts_no_download() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    // As frames go on, the list only reads.
    for _ in 0..20 {
        downloads.poll(&run.link, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(downloads.models().iter().all(|model| !model.license.is_empty()), "every model names its license");
    assert!(downloads.models().iter().all(|model| model.total_bytes > 0), "every model names its size");
    assert!(downloads.models().iter().all(|model| downloads.job(&model.id).is_none()), "nothing runs");
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_model_download")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn reopening_the_kanaria_review_requires_fresh_consent() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    let id = "kanaria-v10-q8";
    let model = downloads.models().iter().find(|model| model.id == id).expect("Kanaria Q8_0");
    assert!(model.restrictions.is_empty());
    assert!(can_start(model, true, &BTreeSet::new()));
    downloads.review_for_test(id, None);
    downloads.tick_for_test(true, &[]);
    downloads.review_for_test(id, None);
    assert!(!downloads.start_reviewed(&run.link, Instant::now()));
    assert!(!run.received().iter().any(|endpoint| endpoint.contains("start_model_download")));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_review_without_the_consent_sends_nothing() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    let id = downloads.models()[0].id.clone();
    downloads.review_for_test(&id, None);
    assert!(!downloads.start_reviewed(&run.link, Instant::now()), "nothing is ticked");
    // Every restriction ticked, and still no consent.
    let kinds: Vec<&str> = RESTRICTIONS.to_vec();
    downloads.tick_for_test(false, &kinds);
    assert!(!downloads.start_reviewed(&run.link, Instant::now()));
    assert!(!downloads.is_busy());
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_model_download")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_consent_given_for_another_catalog_is_refused_by_the_core_and_nothing_is_downloaded() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    // A model whose restrictions this screen can all show.
    let model = downloads
        .models()
        .iter()
        .find(|model| model.restrictions.iter().all(|kind| RESTRICTIONS.contains(&kind.as_str())))
        .expect("a model this screen can review")
        .clone();
    let all: BTreeSet<String> = model.restrictions.iter().cloned().collect();
    assert!(can_start(&model, true, &all));

    // The review was opened with a catalog the core has replaced since.
    downloads.review_for_test(&model.id, Some("a-catalog-of-before"));
    let kinds: Vec<&str> = model.restrictions.iter().map(String::as_str).collect();
    downloads.tick_for_test(true, &kinds);
    assert!(downloads.start_reviewed(&run.link, Instant::now()), "the start is sent with the consent");
    eventually("the core answers the start", || {
        downloads.poll(&run.link, Instant::now());
        downloads.refusal().is_some()
    });
    let _language = astarot_i18n::testing::use_language("en");
    assert_eq!(
        downloads.refusal(),
        Some(astarot_i18n::keys::model_downloads::errors::CATALOG_CHANGED.to_string()),
        "the core says the catalog changed, and the screen says it in words"
    );
    assert!(downloads.job(&model.id).is_none(), "no download was started");
    assert!(!downloads.is_downloaded(&model.id));
    assert!(!run.dir.path().join("downloaded_models").exists(), "nothing was written");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the runtimes

#[test]
fn the_settings_top_bar_polls_runtimes_outside_advanced_without_starting_setup() {
    use astarot_ui::settings_frame::PageId;

    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut app = astarot_ui::SettingsApp::new(
        Arc::clone(run.link.backend().core().config()),
        astarot_platform::Platform::noop("0.8.0-cpui-test", true),
        segal_cpui::FontConfig::default(),
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled()
    .with_core_link(Arc::clone(&run.link));
    app.settings_frame_mut().open_page(PageId::Appearance);
    let mut ctx = cpui::Context::new(app.theme().to_cpui_theme());
    let mut target = cpui::Offscreen::new(900.0, 800.0, 1.0).expect("offscreen");
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(app.settings_frame().page(), PageId::Appearance);
    let received = run.received();
    // The first poll asks for both catalog and state. The core omits state reads from its log.
    assert!(received.iter().any(|endpoint| endpoint.contains("vc_runtime_catalog")), "{received:?}");
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_vc_runtime_setup")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

fn read_runtimes(run: &Run) -> RuntimeSetup {
    let mut runtimes = RuntimeSetup::new();
    eventually("the runtimes' catalog is read", || {
        runtimes.poll(&run.link, Instant::now());
        !runtimes.runtimes().is_empty()
    });
    runtimes
}

#[test]
fn showing_the_runtimes_reads_the_catalog_and_starts_no_setup() {
    let run = Run::start();
    let mut runtimes = read_runtimes(&run);
    for _ in 0..20 {
        runtimes.poll(&run.link, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(runtimes.runtimes().iter().all(|runtime| !runtime.license.is_empty()), "every runtime names its license");
    assert!(runtimes.runtimes().iter().all(|runtime| runtime.download_bytes > 0 && runtime.disk_bytes > 0), "every runtime names its sizes");
    assert!(runtimes.runtimes().iter().all(|runtime| !runtime.destination.is_empty()), "every runtime names where it is saved");
    assert!(runtimes.runtimes().iter().all(|runtime| runtimes.job(&runtime.id).is_none()), "nothing runs");
    // The search finds each runtime by the name its row shows.
    for runtime in runtimes.runtimes() {
        assert!(astarot_ui::settings_frame::search::RUNTIME_NAMES.contains(&runtime.name.as_str()), "the search does not know {:?}", runtime.name);
    }
    // A review without the consent sends nothing either.
    let id = runtimes.runtimes()[0].id.clone();
    runtimes.review_for_test(&id, None, false);
    assert!(!runtimes.start_reviewed(&run.link, Instant::now()));
    assert!(!runtimes.is_busy());
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_vc_runtime_setup")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_consent_given_for_another_version_of_a_runtime_is_refused_and_nothing_is_fetched() {
    let run = Run::start();
    let mut runtimes = read_runtimes(&run);
    let id = runtimes.runtimes()[0].id.clone();
    // The review was opened with contents the core has replaced since.
    runtimes.review_for_test(&id, Some("a-version-of-before"), true);
    assert!(runtimes.start_reviewed(&run.link, Instant::now()), "the start is sent with the consent");
    eventually("the core answers the start", || {
        runtimes.poll(&run.link, Instant::now());
        runtimes.refusal().is_some()
    });
    let _language = astarot_i18n::testing::use_language("en");
    assert_eq!(runtimes.refusal().as_deref(), Some("The download contents were updated. Review them again."));
    assert!(runtimes.job(&id).is_none(), "no setup was started");
    assert!(!runtimes.is_installed(&id));
    assert!(!run.dir.path().join("vc_runtimes").exists(), "nothing was written");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the hardware warning

#[test]
fn showing_the_list_asks_the_hardware_probe_once_and_warns_of_nothing_it_did_not_measure() {
    let run = Run::start();
    let mut downloads = read_catalog(&run);
    // The probe that never ran is asked for once, as the shipping list does. Here no speech.cpp
    // is there to list the devices, so it ends without a measure.
    eventually("the probe ends", || {
        downloads.poll(&run.link, Instant::now());
        ["failed", "ready"].contains(&downloads.hardware().phase.as_str())
    });
    for _ in 0..20 {
        downloads.poll(&run.link, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(downloads.hardware().devices.is_empty(), "{:?}", downloads.hardware());
    assert!(downloads.models().iter().all(|model| downloads.warning_of(model).is_none()), "a PC not measured is never too weak");
    let received = run.received();
    let probes = received.iter().filter(|endpoint| endpoint.contains("refresh_model_download_hardware")).count();
    assert_eq!(probes, 1, "{received:?}");
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_model_download")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}

// ------------------------------------------------------------------------- the models of one's own

#[test]
fn a_model_of_ones_own_is_registered_used_and_removed_and_its_file_stays() {
    use astarot_ui::user_models::{Status, UserModels, expected_of, status_of};

    let run = Run::start();
    let downloads = read_catalog(&run);
    let uses = downloads.uses().to_vec();
    assert!(uses.iter().any(|model_use| model_use.target == "japanese"), "{uses:?}");
    let file = run.dir.path().join("my voice.gguf");
    std::fs::write(&file, b"GGUF").expect("write the model file");
    let path = file.to_string_lossy().into_owned();
    let config = run.link.backend().core().config();
    let mut models = UserModels::new();
    let dialogs = astarot_platform::QueuedDialogs::new();
    let settle = |models: &mut UserModels| {
        eventually("the core answers", || {
            models.poll(&run.link, &dialogs, Instant::now());
            !models.is_busy()
        });
    };
    // Showing the list only reads the registrations.
    settle(&mut models);
    assert!(models.models().is_empty());

    // A file of another kind is not sent; one of its kind is registered under the name.
    models.fill_for_test("japanese", "My voice", &[("model", "C:\\voice.onnx")]);
    assert!(!models.register(&run.link, &uses, Instant::now()));
    assert_eq!(models.problem(), Some("model_kind"));
    models.fill_for_test("japanese", " My voice ", &[("model", &path)]);
    assert!(models.register(&run.link, &uses, Instant::now()));
    settle(&mut models);
    assert_eq!(models.models().len(), 1);
    let model = models.models()[0].clone();
    assert_eq!((model.name.as_str(), model.status.as_str()), ("My voice", "ok"));
    assert_eq!(models.name(), "", "the form is cleared once the model is listed");

    // The same name again is refused by the core, in the registrations' words.
    models.fill_for_test("japanese", "My voice", &[("model", &path)]);
    assert!(models.register(&run.link, &uses, Instant::now()));
    settle(&mut models);
    assert_eq!(models.refusal(), Some("user_model_exists"));
    assert_eq!(models.name(), "My voice", "a refused registration keeps the form");

    // Using it writes its path where the settings keep the Japanese model.
    let expected = expected_of(config, "japanese").expect("the settings hold the Japanese model");
    assert_eq!(status_of(&model, Some(&expected)), Status::Registered);
    assert!(models.apply(&run.link, &model.id, &expected, Instant::now()));
    settle(&mut models);
    assert_eq!(models.refusal(), None);
    let now = expected_of(config, "japanese").expect("still held");
    assert_eq!(now["model"], serde_json::json!(path));
    assert_eq!(status_of(&models.models()[0], Some(&now)), Status::InUse);

    // Removing forgets the registration only: the file and the setting stay.
    assert!(models.remove(&run.link, &model.id, Instant::now()));
    settle(&mut models);
    assert!(models.models().is_empty());
    assert!(file.exists(), "the file is not deleted");
    assert_eq!(expected_of(config, "japanese").expect("still held")["model"], serde_json::json!(path));
    let received = run.received();
    assert!(!received.iter().any(|endpoint| endpoint.contains("start_model_download")), "{received:?}");
    assert!(run.link.shutdown(TIMEOUT));
}
/// The real download manager verifies a 64-byte fixture. No model or network is needed.
fn speech_run() -> Run {
    Run::with_services(speech_services(), true)
}

fn speech_services() -> Services {
    use astarot_ops::downloads::catalog::{Artifact, Model};
    use astarot_ops::downloads::transport::{Body, Transport};
    use astarot_ops::downloads::{Downloads, Options};
    let mut services = services();
    services.ops.model_downloads = Arc::new(|root| {
        let entries = ["asr", "vad", "diarization", "japanese", "multilingual"].map(|target| Model {
            id: format!("test-{target}"),
            target: target.into(),
            name: format!("Test {target}"),
            provider: "Test".into(),
            repo: "test/models".into(),
            revision: "0123456789abcdef0123456789abcdef01234567".into(),
            license: "MIT".into(),
            licenses: vec!["https://example.invalid/LICENSE".into()],
            notice: if target == "vad" { "silero" } else { "test" }.into(),
            artifacts: vec![Artifact {
                filename: format!("{target}.gguf"),
                size: 64,
                sha256: "b5b15e9ef45baba45ea245a6986c481a123459e7d328ec8723b1f555d3584bbe".into(),
                role: "model".into(),
                remote: None,
            }],
        });
        let transport: Arc<dyn Transport> = Arc::new(|_: &str| {
            let bytes = [b"GGUF".as_slice(), &[b'x'; 60]].concat();
            Ok(Box::new(std::io::Cursor::new(bytes)) as Box<dyn Body>)
        });
        Downloads::with(root, entries.to_vec(), transport, Options { reserve_bytes: 0, free_space: Arc::new(|_| Ok(1 << 40)) })
    });
    services
}

#[test]
fn choosing_downloaded_speech_models_updates_the_saved_profiles_and_unblocks_both_inputs() {
    use astarot_ui::model_downloads::ModelStatus;
    use astarot_ui::transcription_page::TranscriptionPage;
    let run = speech_run();
    let core = run.link.backend().core();
    let config = core.config();
    let mut catalog = read_catalog(&run);
    for id in ["test-asr", "test-vad", "test-diarization", "test-japanese", "test-multilingual"] {
        catalog.review_for_test(id, None);
        catalog.tick_for_test(true, &[]);
        assert!(catalog.start_reviewed(&run.link, Instant::now()));
        eventually("the download is verified", || {
            catalog.poll(&run.link, Instant::now());
            !catalog.is_busy()
        });
        assert_eq!(catalog.job(id).unwrap().phase, "ready");
    }
    let mut page = TranscriptionPage::new();
    let poll = |page: &mut TranscriptionPage| {
        page.poll(&run.link, config, Instant::now());
        !page.downloads_mut().is_busy()
    };
    eventually("the page knows the files", || poll(&mut page) && !page.downloads_mut().downloaded_models("asr").is_empty());
    for (id, speaker) in [("test-asr", false), ("test-vad", false), ("test-diarization", false), ("test-asr", true), ("test-japanese", false), ("test-multilingual", false)] {
        assert!(page.downloads_mut().use_model(&run.link, id, speaker, config, Instant::now()));
        eventually("the model is applied", || poll(&mut page));
        let downloads = page.downloads_mut();
        let model = downloads.models().iter().find(|m| m.id == id).unwrap();
        assert!(downloads.status_of(model, Some(config)).is_in_use(), "{id} {:?}", downloads.refusal());
        if id == "test-asr" && !speaker {
            eventually("speech.cpp was selected", || config.transcription().engine.as_deref() == Some("SpeechCpp"));
            assert_eq!(core.feature_readiness()["transcription_send"]["reason"], "asr_models");
        }
    }
    config.save_now();
    let saved: Value = serde_json::from_slice(&std::fs::read(run.dir.path().join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["SELECTED_TRANSCRIPTION_ENGINE"], "SpeechCpp");
    let profiles = &saved["SPEECH_SERVER_SETTINGS"]["profiles"];
    assert_eq!(profiles, &config.get("SPEECH_SERVER_SETTINGS")["profiles"]);
    for (profile, field, file) in [("asr", "model", "asr"), ("asr", "listening_model", "asr"), ("asr", "vad_model", "vad"), ("asr", "diarization_model", "diarization"), ("japanese", "model", "japanese"), ("multilingual", "model", "multilingual")] {
        assert!(profiles[profile][field].as_str().unwrap().ends_with(&format!("{file}.gguf")));
    }
    for input in ["transcription_send", "transcription_receive"] {
        assert_eq!(core.feature_readiness()[input]["ready"], true);
    }
    let downloads = page.downloads_mut();
    assert_eq!(downloads.status_of(downloads.downloaded_models("asr")[0], Some(config)), ModelStatus::InUseBoth);
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = json!(format!(" {} ", profiles["asr"]["model"].as_str().unwrap()));
        next["profiles"]["asr"]["listening_model"] = json!("");
        next
    });
    assert!(!downloads.status_of(downloads.downloaded_models("asr")[0], Some(config)).is_in_use());
    let received = run.received();
    assert_eq!(received.iter().filter(|line| line.contains("start_model_download")).count(), 5);
    assert!(received.iter().any(|line| line.contains("check_model_download")));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn the_first_recognition_review_covers_vad_and_finishes_after_leaving_the_page() {
    check_background_vad("");
}

#[test]
fn the_companion_vad_compares_the_exact_blank_path() {
    check_background_vad("  ");
}

fn check_background_vad(saved_path: &str) {
    use astarot_ui::transcription_page::TranscriptionPage;
    let run = speech_run();
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = json!(saved_path);
        next["profiles"]["asr"]["vad_model"] = json!(saved_path);
        next
    });
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], saved_path);
    let mut page = TranscriptionPage::new();
    eventually("the page has a catalog", || {
        page.poll(&run.link, config, Instant::now());
        !page.downloads_mut().models().is_empty()
    });
    let downloads = page.downloads_mut();
    assert!(downloads.prepare_review("test-asr", Some(config)));
    assert!(!downloads.start_reviewed(&run.link, Instant::now()));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    page.left(config, Some(&run.link));
    eventually("both jobs apply in the background", || {
        page.poll_background(&run.link, config, Instant::now());
        !page.downloads_mut().has_workflow()
    });
    for id in ["test-asr", "test-vad"] {
        assert_eq!(page.downloads_mut().job(id).unwrap().phase, "applied");
    }
    let mic = page.downloads_mut().downloaded_path("test-asr", "model").unwrap();
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["model"], mic);
    let path = page.downloads_mut().downloaded_path("test-vad", "model").unwrap();
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], path);
    assert_eq!(config.transcription().engine.as_deref(), Some("SpeechCpp"));
    assert_eq!(run.received().iter().filter(|line| line.contains("start_model_download")).count(), 2);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn checking_a_downloaded_voice_does_not_replace_a_choice_made_while_it_was_checked() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    let id = "test-japanese";
    downloads.review_for_test(id, None);
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    let settle = |downloads: &mut ModelDownloads| {
        eventually("the voice request ends", || {
            downloads.poll_with(&run.link, Some(config), Instant::now());
            !downloads.is_busy()
        });
    };
    settle(&mut downloads);
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    settle(&mut downloads);
    assert_eq!(downloads.job(id).unwrap().phase, "applied");
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["japanese"]["model"] = json!("another.gguf");
        next
    });
    settle(&mut downloads);
    assert!(downloads.refusal().is_some());
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["japanese"]["model"], "another.gguf");
    let model = downloads.downloaded_models("japanese")[0];
    assert!(!downloads.status_of(model, Some(config)).is_in_use());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn same_size_damage_at_apply_offers_a_fresh_review_and_recovers_after_consent() {
    use astarot_ui::model_downloads::ModelStatus;
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    let id = "test-japanese";
    let settle = |downloads: &mut ModelDownloads| {
        eventually("the core answers", || {
            downloads.poll_with(&run.link, Some(config), Instant::now());
            !downloads.is_busy()
        });
    };
    let obtain = |downloads: &mut ModelDownloads| {
        assert!(downloads.prepare_review(id, None));
        assert!(!downloads.start_reviewed(&run.link, Instant::now()));
        downloads.tick_for_test(true, &[]);
        assert!(downloads.start_reviewed(&run.link, Instant::now()));
        settle(downloads);
    };
    obtain(&mut downloads);
    let model = downloads.downloaded_models("japanese")[0].clone();
    std::fs::write(downloads.downloaded_path(id, "model").unwrap(), [0; 64]).unwrap();
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    settle(&mut downloads);
    assert_eq!(downloads.status_of(&model, Some(config)), ModelStatus::Unreadable);
    assert!(downloads.downloaded_models("japanese").is_empty());
    assert!(!downloads.use_model(&run.link, id, false, config, Instant::now()));
    // A new list has no local record of the failed apply. The core's
    // size-only inventory still contains the file.
    downloads = read_catalog(&run);
    eventually("the fresh list sees the published file", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        downloads.downloaded_path(id, "model").is_some()
    });
    assert!(downloads.downloaded_models("japanese").is_empty());
    assert_eq!(downloads.status_of(&model, Some(config)), ModelStatus::Unreadable);
    obtain(&mut downloads);
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    settle(&mut downloads);
    assert_eq!(downloads.status_of(&model, Some(config)), ModelStatus::InUse);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_voice_checked_in_the_background_is_applied_without_drawing_the_tts_page() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut page = astarot_ui::tts_page::TtsPage::new();
    let id = "test-japanese";
    eventually("the catalog is available", || {
        page.poll(&run.link, config, Instant::now());
        !page.downloads_mut().models().is_empty()
    });
    let settle = |page: &mut astarot_ui::tts_page::TtsPage| {
        eventually("the background update settles", || {
            page.poll_background(&run.link, config, Instant::now());
            !page.downloads_mut().has_workflow()
        });
    };
    page.downloads_mut().review_for_test(id, None);
    page.downloads_mut().tick_for_test(true, &[]);
    assert!(page.downloads_mut().start_reviewed(&run.link, Instant::now()));
    settle(&mut page);
    assert!(page.downloads_mut().use_model(&run.link, id, false, config, Instant::now()));
    settle(&mut page);
    let initial = page.downloads_mut().job(id).unwrap().job_id.clone();
    assert!(page.downloads_mut().use_model(&run.link, id, false, config, Instant::now()));
    page.left(config, Some(&run.link));
    settle(&mut page);
    let job = page.downloads_mut().job(id).unwrap();
    assert_ne!(job.job_id, initial);
    assert_eq!(job.phase, "applied");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_changed_recognizer_keeps_the_cloud_engine_and_still_gets_the_reviewed_vad() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    assert!(downloads.prepare_review("test-asr", Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    config.set("SELECTED_TRANSCRIPTION_ENGINE", json!("OpenAI_Whisper")).unwrap();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = json!("other.gguf");
        next
    });
    eventually("the consented VAD is applied independently", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        downloads.job("test-vad").is_some_and(|job| job.phase == "applied")
    });
    assert_eq!(downloads.job("test-asr").unwrap().phase, "ready");
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["model"], "other.gguf");
    assert_eq!(config.transcription().engine.as_deref(), Some("OpenAI_Whisper"));
    assert_eq!(run.received().iter().filter(|line| line.contains("start_model_download")).count(), 2);
    assert!(run.link.shutdown(TIMEOUT));
}

fn pause_point() -> (impl Fn() + Send + Sync, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    use std::sync::{Mutex, mpsc};
    let (notify, held) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let wait = Mutex::new(wait);
    let pause = move || {
        let _ = notify.send(());
        let _ = wait.lock().unwrap().recv_timeout(TIMEOUT);
    };
    (pause, held, release)
}

fn hold_reply(endpoint: &'static str, occurrence: usize) -> (Run, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let count = AtomicUsize::new(0);
    let (pause, held, release) = pause_point();
    let run = Run::with_hooks(speech_services(), true, Hooks {
        line: Some(Arc::new(move |line| {
            if line.contains(endpoint) && count.fetch_add(1, Ordering::SeqCst) + 1 == occurrence {
                pause();
            }
        })),
        ..Hooks::default()
    });
    (run, held, release)
}

fn check_voice_again(run: &Run, elapsed: Duration) -> ModelDownloads {
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(run);
    let id = "test-japanese";
    downloads.review_for_test(id, None);
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    eventually("the voice is downloaded", || {
        downloads.poll(&run.link, Instant::now());
        !downloads.is_busy()
    });
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    eventually("the first apply finishes", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        !downloads.is_applying(id) && !downloads.is_busy() && downloads.job(id).is_some_and(|job| job.phase == "applied")
    });
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now() - elapsed));
    downloads
}

#[test]
fn a_standalone_voice_check_after_timeout_refreshes_the_job_without_applying() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (pause_check, held, release) = pause_point();
    let (pause_state, refreshing, resume) = pause_point();
    let checked = AtomicBool::new(false);
    let run = Run::with_hooks(speech_services(), true, Hooks {
        line: Some(Arc::new(move |line| {
            if line.contains("/run/check_model_download") {
                checked.store(true, Ordering::SeqCst);
                pause_check();
            } else if line.contains("model_download_state") && checked.swap(false, Ordering::SeqCst) {
                pause_state();
            }
        })),
        ..Hooks::default()
    });
    let config = run.link.backend().core().config();
    let mut downloads = check_voice_again(&run, Duration::ZERO);
    held.recv_timeout(TIMEOUT).unwrap();
    let original = downloads.job("test-japanese").unwrap().job_id.clone();
    downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
    release.send(()).unwrap();
    // Lines arrive in order. The check is queued, but the timeout's refresh is not.
    refreshing.recv_timeout(TIMEOUT).unwrap();
    downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
    let check = downloads.job("test-japanese").unwrap();
    assert_eq!(check.action, "check");
    assert_ne!(check.job_id, original);
    let checked_id = check.job_id.clone();
    resume.send(()).unwrap();
    eventually("the same check finishes without applying", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        !downloads.is_busy() && downloads.job("test-japanese").is_some_and(|job| job.job_id == checked_id && job.phase == "ready")
    });
    let message = astarot_ui::model_downloads::error_words("model_check_timeout");
    assert_ne!(message, "model_check_timeout");
    assert_eq!(downloads.refusal(), Some(message));
    assert_eq!(run.received().iter().filter(|line| line.contains("apply_model_download")).count(), 1);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_check_received_after_the_deadline_but_before_the_next_frame_needs_reselection() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = check_voice_again(&run, Duration::from_secs(11));
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    eventually("the late check finishes", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        !downloads.is_busy() && downloads.job("test-japanese").is_some_and(|job| job.action == "check" && !job.is_active())
    });
    assert_eq!(downloads.job("test-japanese").unwrap().phase, "ready");
    assert_eq!(downloads.refusal(), Some(astarot_ui::model_downloads::error_words("model_check_timeout")));
    assert_eq!(run.received().iter().filter(|line| line.contains("apply_model_download")).count(), 1);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_queued_check_reply_still_applies_the_voice_when_the_next_frame_is_late() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let id = "test-japanese";
    let mut downloads = check_voice_again(&run, Duration::ZERO);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    eventually("the queued reply authorizes a second apply", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        !downloads.is_busy() && downloads.job(id).is_some_and(|job| job.phase == "applied")
    });
    assert!(downloads.refusal().is_none());
    assert_eq!(run.received().iter().filter(|line| line.contains("apply_model_download")).count(), 2);
    assert!(run.link.shutdown(TIMEOUT));
}

fn committed_asr_before_reply(run: &Run) -> ModelDownloads {
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(run);
    assert!(downloads.prepare_review("test-asr", Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    // A state read can show ready before the start reply authorizes the apply.
    // Stop polling as soon as the UI sends it, leaving its reply unread.
    eventually("the UI sent the ASR apply", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        downloads.is_applying("test-asr")
    });
    eventually("ASR is saved before the UI reads its reply", || {
        config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["model"].as_str().is_some_and(|path| path.ends_with("asr.gguf"))
    });
    downloads
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MicCheck { Accepted, Refused, Late }

#[test]
fn applying_the_same_job_to_listening_rechecks_the_paused_mic_choice_and_keeps_vad() {
    shared_job_with_mic_check(MicCheck::Accepted);
}

#[test]
fn a_refused_mic_recheck_keeps_the_vad_reviewed_for_the_shared_model() {
    shared_job_with_mic_check(MicCheck::Refused);
}

#[test]
fn a_late_mic_recheck_keeps_the_vad_without_saving_the_mic_model() {
    shared_job_with_mic_check(MicCheck::Late);
}

fn shared_job_with_mic_check(check: MicCheck) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (pause, held, release) = pause_point();
    let (pause_check, checking, release_check) = pause_point();
    let armed = Arc::new(AtomicBool::new(false));
    let hold_next = armed.clone();
    let run = Run::with_hooks(speech_services(), true, Hooks {
        line: Some(Arc::new(move |line| {
            if line.contains("model_download_state") && hold_next.swap(false, Ordering::SeqCst) {
                pause();
            } else if check == MicCheck::Late && line.contains("/run/check_model_download") {
                pause_check();
            }
        })),
        ..Hooks::default()
    });
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    let id = "test-asr";
    let request = |endpoint| {
        let key = run.link.request(endpoint, None);
        assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
        run.link.take_reply(key).unwrap().outcome.unwrap()
    };
    let catalog = request("/get/data/model_download_catalog");
    assert!(downloads.prepare_review(id, Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    // A newer snapshot shows a different page's job holding up the mic apply.
    eventually("the mic job is ready", || {
        let mut state = request("/get/data/model_download_state");
        if state["jobs"][id]["phase"] != "ready" { return false; }
        state["jobs"]["other"] = json!({"job_id":"busy","phase":"downloading"});
        downloads.set_for_test(&catalog, &state);
        true
    });
    let original = downloads.job(id).unwrap().job_id.clone();
    armed.store(true, Ordering::SeqCst);
    let now = Instant::now() + Duration::from_secs(2);
    downloads.poll_with(&run.link, Some(config), now);
    held.recv_timeout(TIMEOUT).unwrap();
    downloads.poll_with(&run.link, Some(config), now + Duration::from_secs(11));
    let later = now + Duration::from_secs(22);
    downloads.poll_with(&run.link, Some(config), later);
    let sent = downloads.use_model(&run.link, id, true, config, later);
    release.send(()).unwrap();
    assert!(sent);
    if check == MicCheck::Refused {
        // Only the mic recheck sees the stale catalog. VAD keeps its reviewed version.
        let mut stale = catalog.clone();
        stale["catalog_version"] = json!("old");
        downloads.set_for_test(&stale, &json!({}));
    }
    let mut offset = Duration::from_secs(24);
    if check == MicCheck::Late {
        eventually("the mic recheck reply is held", || {
            downloads.poll_with(&run.link, Some(config), Instant::now() + offset);
            checking.try_recv().is_ok()
        });
        offset += Duration::from_secs(11);
        downloads.poll_with(&run.link, Some(config), Instant::now() + offset);
        release_check.send(()).unwrap();
    }
    eventually("the mic recheck and reviewed VAD settle", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + offset);
        !downloads.has_workflow()
    });
    assert!(downloads.job("test-vad").is_some_and(|job| job.phase == "applied"));
    let saved = config.get("SPEECH_SERVER_SETTINGS");
    let asr = &saved["profiles"]["asr"];
    let path = downloads.downloaded_path(id, "model").unwrap();
    assert_eq!(asr["listening_model"], path);
    assert_eq!(asr["model"], if check == MicCheck::Accepted { path } else { "" });
    assert_eq!(asr["vad_model"], downloads.downloaded_path("test-vad", "model").unwrap());
    assert_eq!(downloads.job(id).unwrap().job_id == original, check == MicCheck::Refused);
    let received = run.received();
    assert_eq!(received.iter().filter(|line| line.contains("check_model_download")).count(), 1);
    assert_eq!(received.iter().filter(|line| line.contains("start_model_download")).count(), 2);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_cancel_that_arrives_after_the_asr_commit_keeps_the_reviewed_vad() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = committed_asr_before_reply(&run);
    let job = downloads.job("test-asr").unwrap().job_id.clone();
    downloads.set_for_test(&json!({}), &json!({
        "jobs":{"test-asr":{"job_id":job,"phase":"verifying"}}
    }));
    assert!(downloads.cancel(&run.link, "test-asr", Instant::now()));
    eventually("the confirmed apply starts the reviewed VAD despite the late cancel", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        downloads.job("test-vad").is_some_and(|job| job.phase == "applied")
    });
    assert_eq!(downloads.job("test-asr").unwrap().phase, "applied");
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_newer_catalog_job_does_not_cancel_vad_after_the_original_asr_commit() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = committed_asr_before_reply(&run);
    let original = downloads.job("test-asr").unwrap().job_id.clone();
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    // A second screen checks the same model before the first reads its apply reply.
    let request = |endpoint: &str, data: Option<&Value>| {
        let id = run.link.request(endpoint, data);
        assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
        run.link.take_reply(id).unwrap().outcome.unwrap()
    };
    let catalog = request("/get/data/model_download_catalog", None);
    let check = request("/run/check_model_download", Some(&json!({
        "id":"test-asr", "catalog_version":catalog["catalog_version"]
    })));
    let replacement = check["jobs"]["test-asr"]["job_id"].as_str().unwrap();
    assert_ne!(replacement, original);
    eventually("the second check finishes", || {
        let state = request("/get/data/model_download_state", None);
        downloads.set_for_test(&catalog, &state);
        state["jobs"]["test-asr"]["phase"] == "ready"
    });
    eventually("the original consent applies VAD without replacing the newer ASR job", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        assert_eq!(downloads.job("test-asr").unwrap().job_id, replacement);
        downloads.job("test-vad").is_some_and(|job| job.phase == "applied") && !downloads.is_applying("test-vad")
    });
    let vad = downloads.downloaded_path("test-vad", "model").unwrap();
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], vad);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn each_recognition_input_keeps_its_catalog_choice_after_restart() {
    use astarot_ui::model_downloads::ModelStatus;
    use astarot_ui::transcription_page::TranscriptionPage;
    use std::sync::atomic::{AtomicUsize, Ordering};

    for speaker in [false, true] {
        let (pause, comparing, resume) = pause_point();
        let attempts = AtomicUsize::new(0);
        let mut services = speech_services();
        // The core checks availability just before reading the saved path.
        services.ops.model_target_idle = Arc::new(move |target| {
            if target != "asr" { return true; }
            match attempts.fetch_add(1, Ordering::SeqCst) {
                0 => false,
                1 => { pause(); true }
                _ => true,
            }
        });
        let run = Run::with_services(services, true);
        let config = run.link.backend().core().config();
        let mut catalog = read_catalog(&run);
        catalog.review_for_test("test-asr", None);
        catalog.tick_for_test(true, &[]);
        assert!(catalog.start_reviewed(&run.link, Instant::now()));
        eventually("the fake download is ready", || {
            catalog.poll(&run.link, Instant::now());
            catalog.job("test-asr").is_some_and(|job| job.phase == "ready")
        });

        let mut page = TranscriptionPage::new();
        let poll = |page: &mut TranscriptionPage| {
            page.poll(&run.link, config, Instant::now());
            !page.downloads_mut().has_workflow()
        };
        eventually("the recognition page finds the download", || poll(&mut page) && !page.downloads_mut().downloaded_models("asr").is_empty());
        let before = config.get("SPEECH_SERVER_SETTINGS");
        assert!(page.downloads_mut().use_model(&run.link, "test-asr", speaker, config, Instant::now()));
        eventually("the busy target refuses the choice", || poll(&mut page) && page.downloads_mut().refusal().is_some());
        assert_eq!(page.downloads_mut().refusal(), Some(astarot_ui::model_downloads::error_words("model_target_busy")));
        assert_eq!(config.get("SPEECH_SERVER_SETTINGS"), before);

        let (field, other, status) = if speaker {
            ("listening_model", "model", ModelStatus::InUseSpeaker)
        } else {
            ("model", "listening_model", ModelStatus::InUseMic)
        };
        // Even a ready job can apply directly. Hold it until the edit is saved.
        let mut page = TranscriptionPage::new();
        eventually("the catalog is refreshed", || poll(&mut page) && !page.downloads_mut().downloaded_models("asr").is_empty());
        assert!(page.downloads_mut().use_model(&run.link, "test-asr", speaker, config, Instant::now()));
        eventually("the second apply reaches the settings check", || {
            poll(&mut page);
            comparing.try_recv().is_ok()
        });
        config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["asr"][field] = json!("edited.gguf");
            next["profiles"]["asr"][other] = json!("untouched.gguf");
            next
        });
        let edited = config.get("SPEECH_SERVER_SETTINGS");
        resume.send(()).unwrap();
        eventually("the stale choice is refused", || poll(&mut page) && page.downloads_mut().refusal().is_some());
        assert_eq!(page.downloads_mut().refusal(), Some(astarot_ui::model_downloads::error_words("settings_changed")));
        assert_eq!(config.get("SPEECH_SERVER_SETTINGS"), edited);
        assert!(page.downloads_mut().use_model(&run.link, "test-asr", speaker, config, Instant::now()));
        eventually("the new choice is applied", || poll(&mut page));
        let applied = config.get("SPEECH_SERVER_SETTINGS");
        let path = applied["profiles"]["asr"][field].as_str().unwrap();
        assert!(path.ends_with("asr.gguf") && std::path::Path::new(path).is_file(), "{path}");
        let mut expected = edited;
        expected["profiles"]["asr"][field] = json!(path);
        assert_eq!(applied, expected);
        assert!(run.link.shutdown(TIMEOUT));
        let dir = Arc::clone(&run.dir);
        drop(run);

        let reopened = Run::open(dir, speech_services(), Hooks::default());
        let saved = reopened.link.backend().core().config();
        assert_eq!(saved.get("SPEECH_SERVER_SETTINGS"), expected);
        let mut catalog = read_catalog(&reopened);
        eventually("the reopened core reports the downloaded ASR path", || {
            catalog.poll(&reopened.link, Instant::now());
            catalog.is_downloaded("test-asr")
        });
        assert_eq!(catalog.downloaded_path("test-asr", "model"), Some(path));
        let model = catalog.models().iter().find(|m| m.id == "test-asr").unwrap();
        assert_eq!(catalog.status_of(model, Some(saved)), status);
        assert!(reopened.link.shutdown(TIMEOUT));
    }
}

#[test]
fn a_late_companion_recheck_applies_only_the_reviewed_local_vad() {
    late_companion_recheck(VadCheck::Delayed);
}

#[test]
fn a_late_companion_recheck_queued_before_the_next_frame_still_applies() {
    late_companion_recheck(VadCheck::Queued);
}

#[test]
fn a_late_companion_recheck_never_applies_over_an_edit() {
    late_companion_recheck(VadCheck::Edited);
}

#[test]
fn a_late_companion_recheck_does_not_authorize_a_replacement_job() {
    late_companion_recheck(VadCheck::Replaced);
}

#[test]
fn a_late_companion_recheck_waits_for_other_downloads() {
    late_companion_recheck(VadCheck::Busy);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VadCheck { Delayed, Queued, Edited, Replaced, Busy }

fn late_companion_recheck(case: VadCheck) {
    let (run, held, release) = hold_reply("/run/check_model_download", 1);
    let config = run.link.backend().core().config();
    // Install the file without selecting it. The ASR review covers only a local check.
    let mut downloads = read_catalog(&run);
    downloads.review_for_test("test-vad", None);
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    eventually("the VAD file is available", || {
        downloads.poll(&run.link, Instant::now());
        !downloads.is_busy() && downloads.is_downloaded("test-vad")
    });
    let original = downloads.job("test-vad").unwrap().job_id.clone();
    let mut downloads = committed_asr_before_reply(&run);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    let sent = Instant::now() - Duration::from_secs(11);
    downloads.poll_with(&run.link, Some(config), sent);
    held.recv_timeout(TIMEOUT).unwrap();
    if case != VadCheck::Queued {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        assert!(downloads.refusal().is_some());
    }
    if case == VadCheck::Edited {
        config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["asr"]["vad_model"] = json!("edited.onnx");
            next
        });
    }
    release.send(()).unwrap();
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    if matches!(case, VadCheck::Replaced | VadCheck::Busy) {
        // Another page observed a newer snapshot before this page read its reply.
        let mut state = Value::Null;
        eventually("the core finished checking the file", || {
            let id = run.link.request("/get/data/model_download_state", None);
            assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
            state = run.link.take_reply(id).unwrap().outcome.unwrap();
            state["jobs"]["test-vad"]["phase"] == "ready"
        });
        if case == VadCheck::Replaced {
            state["jobs"]["test-vad"]["job_id"] = json!("replacement");
        } else {
            state["jobs"]["other"] = json!({"job_id":"other", "phase":"downloading"});
        }
        downloads.set_for_test(&json!({}), &state);
        downloads.poll_with(&run.link, Some(config), Instant::now());
        assert!(!downloads.is_applying("test-vad"));
        if case == VadCheck::Replaced {
            assert_eq!(downloads.job("test-vad").unwrap().job_id, "replacement");
            assert!(downloads.refusal().is_some());
            assert!(!downloads.has_workflow());
            assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], "");
            assert!(run.link.shutdown(TIMEOUT));
            return;
        }
        state["jobs"]["other"]["phase"] = json!("ready");
        downloads.set_for_test(&json!({}), &state);
    }
    eventually("the checked VAD settles", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        !downloads.has_workflow() && downloads.job("test-vad").is_some_and(|job| {
            job.action == "check" && job.job_id != original && !job.is_active()
        })
    });
    let vad = downloads.downloaded_path("test-vad", "model").unwrap();
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], if case == VadCheck::Edited { "edited.onnx" } else { vad });
    assert_eq!(downloads.job("test-vad").unwrap().phase, if case == VadCheck::Edited { "ready" } else { "applied" });
    assert!(downloads.refusal().is_none());
    assert!(downloads.companion_error().is_none());
    let lines = run.received();
    assert_eq!(lines.iter().filter(|line| line.contains("start_model_download")).count(), 2);
    assert_eq!(lines.iter().filter(|line| line.contains("apply_model_download")).count(), if case == VadCheck::Edited { 1 } else { 2 });
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_late_companion_start_follows_its_own_reviewed_vad_job() {
    let (run, held, release) = hold_reply("/run/start_model_download", 2);
    let config = run.link.backend().core().config();
    let mut downloads = committed_asr_before_reply(&run);
    eventually("the VAD reply is held", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        held.try_recv().is_ok()
    });
    downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
    release.send(()).unwrap();
    assert!(downloads.refusal().is_some());
    eventually("the original VAD request reaches applied", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        downloads.job("test-vad").is_some_and(|job| job.phase == "applied")
    });
    assert!(downloads.refusal().is_none());
    assert_eq!(run.received().iter().filter(|line| line.contains("start_model_download")).count(), 2);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_late_first_download_still_applies_the_reviewed_asr_and_vad_pair() {
    check_late_first_download(false);
}

#[test]
fn a_refused_second_download_keeps_the_first_asr_and_its_vad_consent() {
    check_late_first_download(true);
}

fn check_late_first_download(reject_second: bool) {
    let (run, held, release) = hold_reply("/run/start_model_download", 1);
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    assert!(downloads.prepare_review("test-asr", Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    held.recv_timeout(TIMEOUT).unwrap();
    downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
    if reject_second {
        // An obsolete catalog makes the core refuse the next request without creating a job.
        downloads.review_for_test("test-vad", Some("old"));
        downloads.tick_for_test(true, &[]);
        assert!(downloads.start_reviewed(&run.link, Instant::now() + Duration::from_secs(11)));
    }
    release.send(()).unwrap();
    assert!(downloads.refusal().is_some());
    eventually("the accepted ASR start keeps its VAD consent", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        !downloads.has_workflow() && ["test-asr", "test-vad"].iter().all(|id| downloads.job(id).is_some_and(|job| job.phase == "applied"))
    });
    let expected_error = reject_second.then(|| astarot_i18n::keys::model_downloads::errors::CATALOG_CHANGED.to_string());
    assert_eq!(downloads.refusal(), expected_error);
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], downloads.downloaded_path("test-vad", "model").unwrap());
    assert_eq!(run.received().iter().filter(|line| line.contains("start_model_download")).count(), 2 + usize::from(reject_second));
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_refused_engine_choice_reports_the_remaining_step_after_saving_the_model() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    config.put("SELECTABLE_TRANSCRIPTION_ENGINE_LIST", json!(["Deepgram"]));
    assert!(downloads.prepare_review("test-vad", Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    eventually("the path is committed and the engine failure is visible", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        !downloads.is_busy() && downloads.refusal().is_some()
    });
    assert_eq!(downloads.job("test-vad").unwrap().phase, "applied");
    assert_eq!(config.transcription().engine, None);
    assert_eq!(downloads.refusal(), Some(astarot_i18n::keys::model_downloads::errors::ENGINE_SELECTION_FAILED.to_string()));
    let path = downloads.downloaded_path("test-vad", "model").unwrap();
    assert!(path.ends_with("vad.gguf") && std::path::Path::new(path).is_file());
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], path);
    config.save_now();
    let saved: Value = serde_json::from_slice(&std::fs::read(run.dir.path().join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["SPEECH_SERVER_SETTINGS"]["profiles"]["asr"]["vad_model"], path);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_late_download_with_a_mic_choice_still_applies_the_reviewed_vad() {
    let (run, held, release) = hold_reply("/run/start_model_download", 1);
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = json!("prior.gguf");
        next
    });
    let mut downloads = read_catalog(&run);
    assert!(downloads.prepare_review("test-asr", Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    held.recv_timeout(TIMEOUT).unwrap();
    downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
    release.send(()).unwrap();
    assert!(downloads.refusal().is_some());
    eventually("the accepted ASR start keeps its VAD consent", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        !downloads.has_workflow() && downloads.job("test-vad").is_some_and(|job| job.phase == "applied")
    });
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["model"], "prior.gguf");
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], downloads.downloaded_path("test-vad", "model").unwrap());
    assert_eq!(run.received().iter().filter(|line| line.contains("start_model_download")).count(), 2);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_reviewed_voice_is_used_until_a_file_check_finds_damage() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    let id = "test-japanese";
    assert!(downloads.prepare_review(id, Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    let settle = |downloads: &mut ModelDownloads| {
        eventually("the voice request ends", || {
            downloads.poll_with(&run.link, Some(config), Instant::now());
            !downloads.is_busy()
        });
    };
    settle(&mut downloads);
    assert_eq!(downloads.job(id).unwrap().phase, "applied");
    let path = downloads.downloaded_path(id, "model").unwrap();
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["japanese"]["model"], path);
    std::fs::write(path, [0; 64]).unwrap();
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    settle(&mut downloads);
    assert_eq!(downloads.job(id).unwrap().phase, "failed");
    assert!(downloads.downloaded_models("japanese").is_empty());
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_refused_second_download_does_not_drop_a_late_vad_reply() {
    let (run, held, release) = hold_reply("/run/start_model_download", 2);
    let config = run.link.backend().core().config();
    let mut downloads = committed_asr_before_reply(&run);
    eventually("the VAD reply is held", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        held.try_recv().is_ok()
    });
    downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
    downloads.review_for_test("test-asr", Some("old"));
    downloads.tick_for_test(true, &[]);
    let sent = downloads.start_reviewed(&run.link, Instant::now() + Duration::from_secs(11));
    release.send(()).unwrap();
    assert!(sent);
    assert!(downloads.refusal().is_some());
    eventually("the original VAD request reaches applied", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        !downloads.has_workflow() && downloads.job("test-vad").is_some_and(|job| job.phase == "applied")
    });
    assert_eq!(downloads.refusal(), Some(astarot_i18n::keys::model_downloads::errors::CATALOG_CHANGED.to_string()));
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["vad_model"], downloads.downloaded_path("test-vad", "model").unwrap());
    assert_eq!(run.received().iter().filter(|line| line.contains("start_model_download")).count(), 3);
    assert!(run.link.shutdown(TIMEOUT));
}

#[test]
fn a_ready_voice_waits_for_an_unrelated_cancel_reply_before_applying() {
    let (run, held, release) = hold_reply("/run/cancel_model_download", 1);
    let mut downloads = check_voice_again(&run, Duration::ZERO);
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    // A different job was still active when the user pressed Cancel.
    downloads.set_for_test(&json!({}), &json!({
        "jobs":{"test-asr":{"job_id":"other","phase":"downloading"}}
    }));
    assert!(downloads.cancel(&run.link, "test-asr", Instant::now()));
    held.recv_timeout(TIMEOUT).unwrap();
    downloads.poll(&run.link, Instant::now());
    let id = "test-japanese";
    let job = downloads.job(id).unwrap().job_id.clone();
    // Progress reaches ready before the cancellation has answered.
    downloads.set_for_test(&json!({}), &json!({
        "jobs":{(id):{"job_id":job,"phase":"ready"}}
    }));
    downloads.poll(&run.link, Instant::now());
    assert!(!downloads.is_applying(id));
    release.send(()).unwrap();
    eventually("the checked voice is applied after the cancel reply", || {
        downloads.poll(&run.link, Instant::now());
        !downloads.is_busy() && downloads.job(id).is_some_and(|job| job.phase == "applied")
    });
}

#[test]
fn a_late_download_without_an_apply_clears_its_own_notice() {
    let (run, held, release) = hold_reply("/run/start_model_download", 1);
    let config = run.link.backend().core().config();
    config.update("SPEECH_SERVER_SETTINGS", |saved| {
        let mut next = saved.clone();
        next["profiles"]["asr"]["model"] = json!("prior.gguf");
        next["profiles"]["asr"]["vad_model"] = json!("prior-vad.gguf");
        next
    });
    let mut downloads = read_catalog(&run);
    assert!(downloads.prepare_review("test-asr", Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    held.recv_timeout(TIMEOUT).unwrap();
    let now = Instant::now() + Duration::from_secs(11);
    downloads.poll_with(&run.link, Some(config), now);
    assert!(downloads.refusal().is_some());
    release.send(()).unwrap();
    eventually("the late reply clears the warning without applying", || {
        downloads.poll_with(&run.link, Some(config), Instant::now() + Duration::from_secs(11));
        downloads.refusal().is_none() && downloads.job("test-asr").is_some_and(|job| job.phase == "ready")
    });
    let received = run.received();
    assert!(received.iter().any(|line| line.contains("start_model_download")));
    assert!(!received.iter().any(|line| line.contains("apply_model_download")), "{received:?}");
    assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["model"], "prior.gguf");
}

#[test]
fn a_reviewed_diarization_model_applies_only_if_its_setting_is_unchanged() {
    for changed in [false, true] {
        let run = speech_run();
        let config = run.link.backend().core().config();
        let mut downloads = read_catalog(&run);
        let id = "test-diarization";
        assert!(downloads.prepare_review(id, Some(config)));
        downloads.tick_for_test(true, &[]);
        let set_path = |path: &str| config.update("SPEECH_SERVER_SETTINGS", |saved| {
            let mut next = saved.clone();
            next["profiles"]["asr"]["diarization_model"] = json!(path);
            next
        });
        if changed { set_path("other.gguf"); }
        assert!(downloads.start_reviewed(&run.link, Instant::now()));
        eventually("the diarization apply settles", || {
            downloads.poll_with(&run.link, Some(config), Instant::now());
            !downloads.is_busy()
        });
        let saved = config.get("SPEECH_SERVER_SETTINGS");
        let field = &saved["profiles"]["asr"]["diarization_model"];
        if changed {
            assert_eq!(field, "other.gguf");
            assert_eq!(downloads.refusal(), Some(astarot_ui::model_downloads::error_words("settings_changed")));
            continue;
        }
        assert_eq!(downloads.job(id).unwrap().phase, "applied");
        let path = std::path::Path::new(downloads.downloaded_path(id, "model").unwrap());
        assert_eq!(field, path.to_str().unwrap());
        let alias = path.parent().unwrap().join("..").join(path.parent().unwrap().file_name().unwrap()).join(path.file_name().unwrap());
        let alias = alias.to_str().unwrap();
        set_path(alias);
        let model = downloads.find_by_path("diarization", alias).unwrap();
        assert_eq!(model.id, id);
        assert!(downloads.status_of(model, Some(config)).is_in_use());
        assert_eq!(config.get("SPEECH_SERVER_SETTINGS")["profiles"]["asr"]["diarization_model"], alias);
    }
}

#[test]
fn a_missing_voice_is_removed_from_the_choices_after_the_check_is_refused() {
    let run = speech_run();
    let config = run.link.backend().core().config();
    let mut downloads = read_catalog(&run);
    let id = "test-japanese";
    assert!(downloads.prepare_review(id, Some(config)));
    downloads.tick_for_test(true, &[]);
    assert!(downloads.start_reviewed(&run.link, Instant::now()));
    eventually("the voice has been applied", || {
        downloads.poll_with(&run.link, Some(config), Instant::now());
        !downloads.is_busy() && downloads.job(id).is_some_and(|job| job.phase == "applied")
    });
    let model = downloads.downloaded_models("japanese")[0].clone();
    std::fs::remove_file(downloads.downloaded_path(id, "model").unwrap()).unwrap();
    assert!(downloads.use_model(&run.link, id, false, config, Instant::now()));
    // Consume the rejection before another periodic progress read is due.
    assert!(run.link.backend().dispatcher().wait_idle(TIMEOUT));
    let now = Instant::now();
    eventually("the refusal refreshes the inventory without reopening the page", || {
        downloads.poll_with(&run.link, Some(config), now);
        downloads.refusal().is_some() && downloads.downloaded_models("japanese").is_empty()
    });
    assert_eq!(downloads.status_of(&model, Some(config)), astarot_ui::model_downloads::ModelStatus::NotDownloaded);
}
