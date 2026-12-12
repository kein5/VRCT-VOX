//! The Python suites `tests/voice/test_model_downloads.py` and `test_model_download_http.py`,
//! case for case: no network, no model, the real file transaction.

use super::*;
use crate::downloads::catalog::{Artifact, Remote};
use crate::downloads::transport::{self, open_loopback, open_via, validate_url, Body, HOSTS};
use crate::testing::{answer, serve};
use serde_json::json;
use std::io::Cursor;
use std::sync::atomic::AtomicUsize;

const CONTENT: &[u8] = b"GGUFexample tensor bytesexample tensor bytesexample tensor bytesexample tensor bytes";

fn sha(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn entry() -> Model {
    Model {
        id: "test-model".into(),
        target: "japanese".into(),
        name: "Test".into(),
        provider: "Author".into(),
        repo: "author/model".into(),
        revision: "a".repeat(40),
        license: "MIT".into(),
        licenses: vec![format!("https://huggingface.co/author/model/blob/{}/LICENSE", "a".repeat(40))],
        notice: "irodori".into(),
        artifacts: vec![Artifact { filename: "model.gguf".into(), size: CONTENT.len() as u64, sha256: sha(CONTENT), role: "model".into(), remote: None }],
    }
}

fn body(data: &[u8]) -> Result<Box<dyn Body>, Error> {
    Ok(Box::new(Cursor::new(data.to_vec())))
}

struct Setup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    opened: Arc<Mutex<Vec<String>>>,
    manager: Downloads,
}

fn setup_with(entry: Model, free: Option<u64>) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("models");
    let opened = Arc::new(Mutex::new(Vec::new()));
    let seen = opened.clone();
    let transport = move |url: &str| {
        seen.lock().unwrap().push(url.to_string());
        body(CONTENT)
    };
    let mut options = Options { reserve_bytes: 0, ..Options::default() };
    if let Some(free) = free {
        options.free_space = Arc::new(move |_| Ok(free));
    }
    let manager = Downloads::with(&root, vec![entry], Arc::new(transport), options).unwrap();
    Setup { _dir: dir, root, opened, manager }
}

fn setup() -> Setup {
    setup_with(entry(), None)
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.manager.close(Duration::from_secs(2));
    }
}

fn start(m: &Downloads) -> Result<Json, Error> {
    m.start(&json!({"id": "test-model", "consent": true, "catalog_version": m.catalog_version()}))
}

fn job(m: &Downloads) -> Json {
    job_in(&m.state())
}

fn job_in(state: &Json) -> Json {
    state.get("jobs").and_then(|j| j.get("test-model")).cloned().unwrap_or(Json::Null)
}

fn phase(job: &Json) -> &str {
    job.get("phase").and_then(Json::as_str).unwrap_or("")
}

fn text<'a>(job: &'a Json, key: &str) -> &'a str {
    job.get(key).and_then(Json::as_str).unwrap_or("")
}

/// How long a test waits for a job to end ([`finish`]), or to reach a point the test waits for,
/// before it calls the job stuck. It is not how long a job may take: a job writes and flushes real
/// files before it reaches the network, and a flush can stall for seconds while the disk is busy (a
/// cold Windows runner right after the build, #1073), so the limit only catches a job that never
/// gets there.
const STUCK: Duration = Duration::from_secs(60);

/// Waits until the job is in a phase it stays in, and answers it.
fn finish(m: &Downloads) -> Json {
    let began = Instant::now();
    loop {
        // The limit is looked at before the job, so the look that calls a job stuck is taken
        // after the limit: a job that ends while this thread is not running is not reported.
        let late = began.elapsed() >= STUCK;
        let state = m.state();
        let job = job_in(&state);
        if ["ready", "verified", "failed", "cancelled", "applied"].contains(&phase(&job)) {
            return job;
        }
        if late {
            panic!("job did not finish within {STUCK:?}: {state:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn model_path(job: &Json) -> PathBuf {
    PathBuf::from(job.get("paths").and_then(|p| p.get("model")).and_then(Json::as_str).unwrap())
}

fn files_named(root: &Path, name: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, name: &str, out: &mut Vec<PathBuf>) {
        let Ok(items) = fs::read_dir(dir) else { return };
        for item in items.flatten() {
            let path = item.path();
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                walk(&path, name, out);
            } else if path.file_name().is_some_and(|n| n.to_string_lossy().ends_with(name)) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, name, &mut out);
    out
}

fn partials(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root).map(|items| items.flatten().map(|i| i.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(".partial-")).collect()).unwrap_or_default()
}

fn code(error: Error) -> &'static str {
    error.code().unwrap_or("other")
}

// CT-10 (docs/spec/contracts.md): nothing is fetched without consent.
#[test]
fn explicit_consent_before_any_files_or_network() {
    let s = setup();
    assert_eq!(s.manager.state().get("jobs"), Some(&Json::Object(Object::new())));
    assert!(!s.manager.catalog().get("models").unwrap().as_array().unwrap().is_empty());
    for consent in [json!(false), json!(1), json!("yes"), json!(null)] {
        let request = json!({"id": "test-model", "consent": consent, "catalog_version": CATALOG_VERSION});
        assert_eq!(code(s.manager.start(&request).unwrap_err()), "consent_required");
    }
    assert!(s.opened.lock().unwrap().is_empty() && !s.root.exists());
}

#[test]
fn only_fixed_catalog_requests_are_accepted() {
    let s = setup();
    for (request, expected) in [
        (json!({"id": "../outside", "consent": true, "catalog_version": CATALOG_VERSION}), "catalog_changed"),
        (json!({"id": "test-model", "consent": true, "catalog_version": "stale"}), "catalog_changed"),
        (json!({"id": "test-model", "consent": true, "catalog_version": CATALOG_VERSION, "url": "https://elsewhere/model"}), "download_request_invalid"),
        (json!({"id": 7, "consent": true, "catalog_version": CATALOG_VERSION}), "catalog_changed"),
        (json!("test-model"), "download_request_invalid"),
    ] {
        assert_eq!(code(s.manager.start(&request).unwrap_err()), expected, "{request}");
    }
    assert!(s.opened.lock().unwrap().is_empty());
}

/// The test entry under a non-commercial license (as NLLB-200's CC-BY-NC-4.0).
fn non_commercial() -> Model {
    Model { license: "CC-BY-NC-4.0".into(), ..entry() }
}

fn with_acknowledged(acknowledged: Option<serde_json::Value>, consent: bool) -> serde_json::Value {
    let mut request = json!({"id": "test-model", "consent": consent, "catalog_version": CATALOG_VERSION});
    if let Some(acknowledged) = acknowledged {
        request["acknowledged"] = acknowledged;
    }
    request
}

fn restrictions(m: &Downloads) -> Json {
    m.catalog().get("models").unwrap().as_array().unwrap()[0].get("restrictions").cloned().unwrap()
}

#[test]
fn a_non_commercial_entry_starts_only_with_its_acknowledgement() {
    let s = setup_with(non_commercial(), None);
    assert_eq!(restrictions(&s.manager), Json::from(vec![Json::from("non_commercial")]));
    for (acknowledged, consent, expected) in [
        (None, true, "model_download_restriction_unacknowledged"),
        (Some(json!([])), true, "model_download_restriction_unacknowledged"),
        // The acknowledgement does not stand in for the consent.
        (Some(json!(["non_commercial"])), false, "consent_required"),
        // Not a list of distinct known kinds.
        (Some(json!(["non_commercial", "non_commercial"])), true, "download_request_invalid"),
        (Some(json!(["non_commercial", "gemma_terms"])), true, "download_request_invalid"),
        (Some(json!("non_commercial")), true, "download_request_invalid"),
        (Some(json!([true])), true, "download_request_invalid"),
        (Some(json!(null)), true, "download_request_invalid"),
    ] {
        let request = with_acknowledged(acknowledged, consent);
        assert_eq!(code(s.manager.start(&request).unwrap_err()), expected, "{request}");
    }
    assert!(s.opened.lock().unwrap().is_empty() && !s.root.exists(), "a refused start writes and fetches nothing");
    assert_eq!(s.manager.state().get("jobs"), Some(&Json::Object(Object::new())));
    s.manager.start(&with_acknowledged(Some(json!(["non_commercial"])), true)).unwrap();
    let job = finish(&s.manager);
    assert_eq!(phase(&job), "ready");
    // The receipt stays the entry itself: the acknowledgement is not recorded in it.
    let receipt = fs::read_to_string(model_path(&job).with_file_name("receipt.json")).unwrap();
    assert_eq!(receipt, Json::from_serialize(&non_commercial()).to_python_indented());
}

/// The test entry as a local translation model, the only kind that asks for the Gemma terms. A
/// translation entry holds the folder's `manifest.json` and ONNX files (`validate_catalog`).
fn translation_entry() -> Model {
    let file = |filename: &str, role: &str| Artifact { filename: filename.into(), size: CONTENT.len() as u64, sha256: sha(CONTENT), role: role.into(), remote: None };
    Model {
        target: catalog::TRANSLATION_TARGET.into(),
        notice: "translation".into(),
        artifacts: vec![file("manifest.json", "manifest"), file("encoder.onnx", "encoder")],
        ..entry()
    }
}

#[test]
fn a_speech_entry_under_the_gemma_terms_needs_no_acknowledgement() {
    // As Irodori-TTS v4 Large: the license names the Gemma terms, but only translation
    // entries ask for them (decision 4 of the LLM runtime plan).
    let s = setup_with(Model { license: "Gemma Terms of Use + MIT".into(), ..entry() }, None);
    assert_eq!(restrictions(&s.manager), Json::from(Vec::<Json>::new()));
    let request = with_acknowledged(Some(json!(["gemma_terms"])), true);
    assert_eq!(code(s.manager.start(&request).unwrap_err()), "download_request_invalid");
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

#[test]
fn an_entry_under_the_gemma_terms_starts_only_with_that_acknowledgement() {
    let s = setup_with(Model { license: "Gemma Terms of Use + MIT".into(), ..translation_entry() }, None);
    assert_eq!(restrictions(&s.manager), Json::from(vec![Json::from("gemma_terms")]));
    for (acknowledged, expected) in [
        (None, "model_download_restriction_unacknowledged"),
        (Some(json!([])), "model_download_restriction_unacknowledged"),
        // Another kind does not stand in for it.
        (Some(json!(["non_commercial"])), "download_request_invalid"),
        (Some(json!(["gemma_terms", "gemma_terms"])), "download_request_invalid"),
    ] {
        let request = with_acknowledged(acknowledged, true);
        assert_eq!(code(s.manager.start(&request).unwrap_err()), expected, "{request}");
    }
    assert!(s.opened.lock().unwrap().is_empty() && !s.root.exists(), "a refused start writes and fetches nothing");
    s.manager.start(&with_acknowledged(Some(json!(["gemma_terms"])), true)).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

#[test]
fn an_entry_with_both_restrictions_needs_both() {
    let s = setup_with(Model { license: "Gemma Terms of Use + CC-BY-NC-4.0".into(), ..translation_entry() }, None);
    assert_eq!(restrictions(&s.manager), Json::from(vec![Json::from("non_commercial"), Json::from("gemma_terms")]));
    for acknowledged in [json!(["gemma_terms"]), json!(["non_commercial"])] {
        let request = with_acknowledged(Some(acknowledged), true);
        assert_eq!(code(s.manager.start(&request).unwrap_err()), "model_download_restriction_unacknowledged", "{request}");
    }
    // The order the dialog lists them in does not matter.
    s.manager.start(&with_acknowledged(Some(json!(["gemma_terms", "non_commercial"])), true)).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

#[test]
fn an_unrestricted_entry_takes_the_request_as_before_and_no_acknowledgement_it_does_not_carry() {
    let s = setup();
    assert_eq!(restrictions(&s.manager), Json::from(Vec::<Json>::new()));
    // Acknowledging what the entry does not carry, or what no entry can, is not a request
    // the dialog makes.
    for acknowledged in [json!(["non_commercial"]), json!(["other"]), json!(null)] {
        let request = with_acknowledged(Some(acknowledged), true);
        assert_eq!(code(s.manager.start(&request).unwrap_err()), "download_request_invalid", "{request}");
    }
    assert!(s.opened.lock().unwrap().is_empty() && !s.root.exists());
    // An empty list names nothing, as leaving it out does.
    s.manager.start(&with_acknowledged(Some(json!([])), true)).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

#[test]
fn verified_completion_does_not_apply_or_load_and_can_be_applied_explicitly() {
    let s = setup();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!(phase(&job), "ready");
    assert_eq!(job.get("received_bytes"), Some(&Json::from(CONTENT.len() as u64)));
    let target = model_path(&job);
    assert_eq!(fs::read(&target).unwrap(), CONTENT);
    assert_eq!(*s.opened.lock().unwrap(), [format!("https://huggingface.co/author/model/resolve/{}/model.gguf", "a".repeat(40))]);
    // The receipt is the entry as Python's json.dumps(indent=2) wrote it, in UTF-8.
    let receipt = fs::read_to_string(target.with_file_name("receipt.json")).unwrap();
    assert_eq!(receipt, Json::from_serialize(&entry()).to_python_indented());
    let mut applied = Vec::new();
    let answer = s
        .manager
        .apply("test-model", text(&job, "job_id"), |e, paths| {
            assert_eq!(e.id, "test-model");
            applied.push(paths.clone());
            Ok(())
        })
        .unwrap();
    assert_eq!(applied, [vec![("model".to_string(), target.to_string_lossy().into_owned())]]);
    assert_eq!(phase(answer.get("jobs").unwrap().get("test-model").unwrap()), "applied");
}

#[test]
fn state_reports_files_downloaded_in_an_earlier_run() {
    let s = setup();
    let downloaded = |m: &Downloads| m.state().get("downloaded").cloned().unwrap();
    assert_eq!(downloaded(&s.manager), Json::from(Object::new()));
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    let expected = Json::from(Object::new().with("test-model", job.get("paths").unwrap().clone()));
    assert_eq!(downloaded(&s.manager), expected);
    s.manager.close(Duration::from_secs(2));

    // After a restart there is no job, but the files are still reported.
    let restarted = Downloads::with(&s.root, vec![entry()], Arc::new(|_: &str| body(b"")), Options { reserve_bytes: 0, ..Options::default() }).unwrap();
    assert_eq!(restarted.state().get("jobs"), Some(&Json::from(Object::new())));
    assert_eq!(downloaded(&restarted), expected);
    // A file of the wrong size, or a folder in its place, is not reported (no hashing here).
    let model = model_path(&job);
    fs::write(&model, [CONTENT, b"x"].concat()).unwrap();
    assert_eq!(downloaded(&restarted), Json::from(Object::new()));
    fs::remove_file(&model).unwrap();
    fs::create_dir(&model).unwrap();
    assert_eq!(downloaded(&restarted), Json::from(Object::new()));
    restarted.close(Duration::from_secs(2));
    assert_eq!(s.opened.lock().unwrap().len(), 1);
}

#[test]
fn catalog_text_beyond_ascii_is_written_as_utf8() {
    let s = setup_with(Model { name: "PP-OCRv6 small · Japanese".into(), ..entry() }, None);
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!(phase(&job), "ready");
    assert!(fs::read_to_string(model_path(&job).with_file_name("receipt.json")).unwrap().contains("·"));
}

#[test]
fn incomplete_oversized_or_corrupt_download_never_publishes() {
    let corrupt = vec![b'x'; CONTENT.len()];
    for (data, expected) in [(b"GGUFwrong".to_vec(), "size_mismatch"), (vec![b'x'; 200], "size_mismatch"), (corrupt, "hash_mismatch")] {
        let s = setup();
        s.manager.set_transport(Arc::new(move |_: &str| body(&data)));
        start(&s.manager).unwrap();
        let job = finish(&s.manager);
        assert_eq!((phase(&job), text(&job, "error_code")), ("failed", expected));
        assert_eq!(job.get("paths"), Some(&Json::Object(Object::new())));
        assert!(files_named(&s.root, ".gguf").is_empty() && partials(&s.root).is_empty());
    }
}

/// A body that waits for a release before each read.
struct Gated {
    data: Cursor<Vec<u8>>,
    entered: Arc<Flag>,
    release: Arc<Flag>,
}

impl Read for Gated {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.entered.set();
        assert!(self.release.wait(Duration::from_secs(2)));
        self.data.read(buf)
    }
}

impl Body for Gated {}

#[test]
fn cancel_keeps_no_partial_path_and_old_job_cannot_cancel_retry() {
    let s = setup();
    let (entered, release) = (Arc::new(Flag::default()), Arc::new(Flag::default()));
    let (e, r) = (entered.clone(), release.clone());
    s.manager.set_transport(Arc::new(move |_: &str| -> Result<Box<dyn Body>, Error> { Ok(Box::new(Gated { data: Cursor::new(CONTENT.to_vec()), entered: e.clone(), release: r.clone() })) }));
    start(&s.manager).unwrap();
    assert!(entered.wait(STUCK));
    let old = text(&job(&s.manager), "job_id").to_string();
    s.manager.cancel("test-model", &old).unwrap();
    release.set();
    assert_eq!(phase(&finish(&s.manager)), "cancelled");
    assert!(files_named(&s.root, ".gguf").is_empty());
    s.manager.set_transport(Arc::new(|_: &str| body(CONTENT)));
    start(&s.manager).unwrap();
    let retry = finish(&s.manager);
    assert_eq!(phase(&retry), "ready");
    assert_eq!(code(s.manager.cancel("test-model", &old).unwrap_err()), "stale_job");
    assert_eq!(text(&job(&s.manager), "job_id"), text(&retry, "job_id"));
}

#[test]
fn disk_preflight_fails_without_network() {
    let s = setup_with(entry(), Some(0));
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "insufficient_space"));
    assert!(s.opened.lock().unwrap().is_empty());
}

#[test]
fn disk_full_during_write_leaves_no_selectable_file() {
    let s = setup();
    s.manager.hooks().sync = Some(Box::new(|_| Err(io::Error::from(io::ErrorKind::StorageFull))));
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "insufficient_space"));
    assert!(files_named(&s.root, ".gguf").is_empty() && partials(&s.root).is_empty());
    #[cfg(unix)]
    {
        let s = setup();
        s.manager.hooks().sync = Some(Box::new(|_| Err(io::Error::from_raw_os_error(libc::ENOSPC))));
        start(&s.manager).unwrap();
        assert_eq!(text(&finish(&s.manager), "error_code"), "insufficient_space");
    }
}

#[test]
fn network_failure_removes_staging_and_preserves_unrelated_files() {
    let s = setup();
    fs::create_dir_all(&s.root).unwrap();
    fs::write(s.root.join("user.pth"), b"user model").unwrap();
    s.manager.set_transport(Arc::new(|_: &str| -> Result<Box<dyn Body>, Error> { Err(Error::Io(io::Error::other("network private details"))) }));
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "download_failed"));
    assert_eq!(fs::read(s.root.join("user.pth")).unwrap(), b"user model");
    assert!(partials(&s.root).is_empty());
}

#[test]
fn complete_cache_is_reverified_and_a_damaged_one_is_downloaded_again() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(s.opened.lock().unwrap().len(), 1);
    // Truncated, same size but other bytes (a hash failure), and gone: each is replaced by a
    // fresh, verified download at the same place, and nothing is left beside it.
    let same_size = vec![b'x'; CONTENT.len()];
    for (n, damage) in [Some(b"bad cache".to_vec()), Some(same_size), None].into_iter().enumerate() {
        match damage {
            Some(bytes) => fs::write(&path, bytes).unwrap(),
            None => fs::remove_file(&path).unwrap(),
        }
        start(&s.manager).unwrap();
        let job = finish(&s.manager);
        assert_eq!(phase(&job), "ready", "{job:?}");
        assert_eq!(model_path(&job), path);
        assert_eq!(fs::read(&path).unwrap(), CONTENT);
        assert_eq!(s.opened.lock().unwrap().len(), n + 2);
        assert!(partials(&s.root).is_empty());
    }
}

fn unreadable(m: &Downloads) -> Vec<String> {
    let state = m.state();
    let listed = state.get("unreadable").and_then(Json::as_array).expect("every answer lists them");
    listed.iter().map(|id| id.as_str().unwrap().to_string()).collect()
}

// #517: a published file speech.cpp could not read is listed until its files are verified again,
// and it is left where it is: getting it again is a download, which asks for the consent.
#[test]
fn a_file_speech_cpp_cannot_read_is_listed_until_its_files_are_verified_again() {
    let s = setup();
    assert!(unreadable(&s.manager).is_empty());
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    // Not a file of the catalog's: a model of one's own, or a path beside the published one.
    assert_eq!(s.manager.mark_unreadable(&s.root.join("mine.gguf")), None);
    assert_eq!(s.manager.mark_unreadable(&path.with_file_name("other.gguf")), None);
    assert!(unreadable(&s.manager).is_empty());

    fs::write(&path, b"bad cache").unwrap();
    assert_eq!(s.manager.mark_unreadable(&path).as_deref(), Some("test-model"));
    assert_eq!(s.manager.mark_unreadable(&path), None, "recorded already");
    assert_eq!(unreadable(&s.manager), ["test-model"], "listed once");
    // The same file by another spelling of its path.
    let spelled = path.parent().unwrap().join("..").join(path.parent().unwrap().file_name().unwrap()).join("model.gguf");
    assert_eq!(s.manager.mark_unreadable(&spelled), None, "the same entry, recorded already");
    assert_eq!(fs::read(&path).unwrap(), b"bad cache", "nothing is removed by the mark");
    assert_eq!(s.opened.lock().unwrap().len(), 1, "nothing is downloaded by the mark");
    // A check that finds the files changed leaves it listed.
    check(&s.manager).unwrap_err();
    assert_eq!(unreadable(&s.manager), ["test-model"]);

    // The download the user agrees to replaces the damaged folder and verifies the new files.
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(fs::read(&path).unwrap(), CONTENT);
    assert!(unreadable(&s.manager).is_empty());

    // A check whose files match ends it too. A file that is gone is marked as well.
    fs::rename(&path, path.with_extension("moved")).unwrap();
    assert_eq!(s.manager.mark_unreadable(&path).as_deref(), Some("test-model"));
    fs::rename(path.with_extension("moved"), &path).unwrap();
    check(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert!(unreadable(&s.manager).is_empty());

    // So does a verification whose files match (#517): the files are those the catalog pins.
    assert_eq!(s.manager.mark_unreadable(&path).as_deref(), Some("test-model"));
    verify(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "verified");
    assert!(unreadable(&s.manager).is_empty());
    // One that finds them changed leaves it listed, as a check does.
    fs::write(&path, vec![b'x'; CONTENT.len()]).unwrap();
    assert_eq!(s.manager.mark_unreadable(&path).as_deref(), Some("test-model"));
    verify(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "failed");
    assert_eq!(unreadable(&s.manager), ["test-model"]);
}

#[test]
fn a_download_marks_an_unowned_corrupt_file_without_replacing_it() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    fs::remove_file(path.with_file_name("owner.json")).unwrap();
    let corrupt = vec![b'x'; CONTENT.len()];
    fs::write(&path, &corrupt).unwrap();
    start(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "error_code"), "hash_mismatch");
    assert_eq!(fs::read(&path).unwrap(), corrupt);
    assert_eq!(s.opened.lock().unwrap().len(), 1);
    assert_eq!(unreadable(&s.manager), ["test-model"]);
    fs::write(&path, CONTENT).unwrap();
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert!(unreadable(&s.manager).is_empty());
}

#[test]
fn a_damaged_cache_holding_anything_else_is_kept_and_fails() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    fs::write(&path, b"bad cache").unwrap();
    // A file this app did not write: the folder is not only its own, so nothing is moved.
    fs::write(path.with_file_name("notes.txt"), b"mine").unwrap();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "size_mismatch"));
    assert_eq!(fs::read(&path).unwrap(), b"bad cache");
    assert_eq!(fs::read(path.with_file_name("notes.txt")).unwrap(), b"mine");
    fs::remove_file(path.with_file_name("notes.txt")).unwrap();

    // No marker (placed by hand): kept as well.
    fs::remove_file(path.with_file_name("owner.json")).unwrap();
    start(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "error_code"), "size_mismatch");
    assert_eq!(fs::read(&path).unwrap(), b"bad cache");
    assert_eq!(s.opened.lock().unwrap().len(), 1, "no download over kept files");
}

#[test]
fn a_damaged_cache_whose_staging_name_is_taken_is_kept() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    fs::write(&path, b"bad cache").unwrap();
    let marker = fs::read_to_string(path.with_file_name("owner.json")).unwrap();
    let name = serde_json::from_str::<serde_json::Value>(&marker).unwrap()["directory"].as_str().unwrap().to_string();
    // Something else of the user's under that name.
    fs::create_dir(s.root.join(&name)).unwrap();
    fs::write(s.root.join(&name).join("keep"), b"keep").unwrap();
    start(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "error_code"), "size_mismatch");
    assert_eq!(fs::read(&path).unwrap(), b"bad cache");
    assert_eq!(fs::read(s.root.join(&name).join("keep")).unwrap(), b"keep");
}

#[test]
fn a_damaged_cache_moved_aside_by_a_run_that_stopped_is_removed_by_the_next() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    fs::write(&path, b"bad cache").unwrap();
    // What a run that stopped right after moving it leaves: the folder under its staging name.
    let published = path.parent().unwrap().to_path_buf();
    let marker = fs::read_to_string(published.join("owner.json")).unwrap();
    let name = serde_json::from_str::<serde_json::Value>(&marker).unwrap()["directory"].as_str().unwrap().to_string();
    fs::rename(&published, s.root.join(&name)).unwrap();
    assert_eq!(s.manager.state().get("downloaded"), Some(&Json::from(Object::new())), "not offered while aside");
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(fs::read(&path).unwrap(), CONTENT);
    assert!(partials(&s.root).is_empty());
}

#[test]
fn restart_right_after_ready_waits_for_the_finishing_worker() {
    let s = setup();
    let release = Arc::new(Flag::default());
    let gate = release.clone();
    s.manager.hooks().before_lease_close = Some(Arc::new(move || {
        gate.wait(Duration::from_secs(3));
    }));
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    // The first worker still holds the lease; the second waits for it instead of failing busy.
    start(&s.manager).unwrap();
    release.set();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(s.opened.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn symlink_destination_cannot_overwrite_outside_file() {
    let s = setup();
    let outside = s._dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("model.gguf"), b"do not change").unwrap();
    fs::create_dir_all(&s.root).unwrap();
    std::os::unix::fs::symlink(&outside, s.root.join("test-model")).unwrap();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "unsafe_destination"));
    assert_eq!(fs::read(outside.join("model.gguf")).unwrap(), b"do not change");
    assert!(s.opened.lock().unwrap().is_empty());
}

#[test]
fn tampered_file_cannot_be_applied() {
    let s = setup();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    fs::write(model_path(&job), b"changed").unwrap();
    let error = s.manager.apply("test-model", text(&job, "job_id"), |_, _| panic!("applied corrupt data")).unwrap_err();
    assert_eq!(code(error), "size_mismatch");
    assert_eq!(unreadable(&s.manager), ["test-model"]);
    // Still ready: the user can download again or put the file back.
    assert_eq!(phase(&self::job(&s.manager)), "ready");
}

#[test]
fn reapplying_a_repaired_file_clears_only_the_failed_hash_check() {
    let s = setup();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    let path = model_path(&job);
    let apply = || s.manager.apply("test-model", text(&job, "job_id"), |_, _| Ok(()));
    fs::write(&path, vec![b'x'; CONTENT.len()]).unwrap();
    assert_eq!(code(apply().unwrap_err()), "hash_mismatch");
    assert_eq!(unreadable(&s.manager), ["test-model"]);
    fs::write(&path, CONTENT).unwrap();
    apply().unwrap();
    assert!(unreadable(&s.manager).is_empty());

    check(&s.manager).unwrap();
    let next = finish(&s.manager);
    fs::write(&path, vec![b'x'; CONTENT.len()]).unwrap();
    let retry = || s.manager.apply("test-model", text(&next, "job_id"), |_, _| Ok(()));
    assert_eq!(code(retry().unwrap_err()), "hash_mismatch");
    s.manager.mark_unreadable(&path);
    assert_eq!(unreadable(&s.manager), ["test-model"]);
    fs::write(&path, CONTENT).unwrap();
    retry().unwrap();
    assert_eq!(unreadable(&s.manager), ["test-model"]);
}

#[test]
fn failed_setting_application_keeps_download_available() {
    let s = setup();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    let error = s.manager.apply("test-model", text(&job, "job_id"), |_, _| Err(Error::Code("settings_changed"))).unwrap_err();
    assert_eq!(code(error), "settings_changed");
    assert!(unreadable(&s.manager).is_empty());
    assert_eq!(phase(&self::job(&s.manager)), "ready");
    // A stale or unknown job id is refused before anything is verified.
    assert_eq!(code(s.manager.apply("test-model", "other", |_, _| Ok(())).unwrap_err()), "stale_job");
}

#[test]
fn close_prohibits_future_network_or_apply() {
    let s = setup();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert!(s.manager.close(Duration::from_secs(2)));
    assert_eq!(code(start(&s.manager).unwrap_err()), "downloads_closed");
    assert_eq!(code(s.manager.apply("test-model", text(&job, "job_id"), |_, _| Ok(())).unwrap_err()), "downloads_closed");
    assert_eq!(s.opened.lock().unwrap().len(), 1);
}

struct Failing;

impl Read for Failing {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::UnexpectedEof, "incomplete read"))
    }
}

impl Body for Failing {}

#[test]
fn unexpected_stream_error_is_a_failure_not_a_stuck_job() {
    let s = setup();
    s.manager.set_transport(Arc::new(|_: &str| -> Result<Box<dyn Body>, Error> { Ok(Box::new(Failing)) }));
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "download_failed"));
}

/// A body whose read blocks until it is aborted.
struct Blocked {
    entered: Arc<Flag>,
    aborted: Arc<Flag>,
}

impl Read for Blocked {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        self.entered.set();
        self.aborted.wait(Duration::from_secs(2));
        Ok(0)
    }
}

impl Body for Blocked {
    fn aborter(&self) -> Option<Aborter> {
        let aborted = self.aborted.clone();
        Some(Aborter::new(move || aborted.set()))
    }
}

#[test]
fn cancel_aborts_a_blocked_body_and_never_publishes() {
    let s = setup();
    let (entered, aborted) = (Arc::new(Flag::default()), Arc::new(Flag::default()));
    let (e, a) = (entered.clone(), aborted.clone());
    s.manager.set_transport(Arc::new(move |_: &str| -> Result<Box<dyn Body>, Error> { Ok(Box::new(Blocked { entered: e.clone(), aborted: a.clone() })) }));
    start(&s.manager).unwrap();
    assert!(entered.wait(STUCK));
    let id = text(&job(&s.manager), "job_id").to_string();
    s.manager.cancel("test-model", &id).unwrap();
    assert!(aborted.wait(Duration::from_millis(200)));
    assert_eq!(phase(&finish(&s.manager)), "cancelled");
    assert!(s.manager.close(Duration::from_secs(2)) && partials(&s.root).is_empty());
}

#[test]
fn multi_file_bundle_failure_never_publishes_first_file() {
    let mut model = entry();
    model.artifacts.push(Artifact { filename: "features.index".into(), role: "index".into(), ..model.artifacts[0].clone() });
    let s = setup_with(model, None);
    s.manager.set_transport(Arc::new(|url: &str| if url.ends_with(".gguf") { body(CONTENT) } else { body(b"bad second file") }));
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "failed");
    assert!(files_named(&s.root, "model.gguf").is_empty());
}

#[test]
fn a_second_start_while_one_runs_is_busy() {
    let s = setup();
    let (entered, release) = (Arc::new(Flag::default()), Arc::new(Flag::default()));
    let (e, r) = (entered.clone(), release.clone());
    s.manager.set_transport(Arc::new(move |_: &str| -> Result<Box<dyn Body>, Error> { Ok(Box::new(Gated { data: Cursor::new(CONTENT.to_vec()), entered: e.clone(), release: r.clone() })) }));
    start(&s.manager).unwrap();
    assert!(entered.wait(STUCK));
    assert_eq!(code(start(&s.manager).unwrap_err()), "download_busy");
    release.set();
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

#[test]
fn transport_rejects_unapproved_urls() {
    for url in [
        "http://huggingface.co/x",
        "https://huggingface.co.evil/x",
        "https://localhost/x",
        "https://user:pass@huggingface.co/x",
        "https://huggingface.co:444/x",
        "http://us.aws.cdn.hf.co/x",
        "https://us.aws.cdn.hf.co.evil/x",
        "https://other.aws.cdn.hf.co/x",
        "https://evil@us.aws.cdn.hf.co/x",
        "https://huggingface.co/x#fragment",
        "https://huggingface.co/x\u{1}",
    ] {
        assert!(validate_url(url, &HOSTS).is_err(), "{url}");
    }
    assert!(validate_url("https://us.aws.cdn.hf.co/bridge/file?test=nonsecret", &HOSTS).is_ok());
    assert!(validate_url("https://HuggingFace.co:443/x", &HOSTS).is_ok());
    // A port that is not a number is not a refusal code: a job reports download_failed.
    assert!(matches!(validate_url("https://huggingface.co:x/", &HOSTS), Err(Error::Other(_))));
}

/// Routes every connection to `port` on this PC, whatever the URL's host.
fn to_loopback(port: u16) -> impl Fn(&str, u16) -> io::Result<(astarot_net_transport::Stream, astarot_net_transport::Cancel)> {
    move |_: &str, _: u16| transport::connect("127.0.0.1", port, Duration::from_secs(5), None)
}

#[test]
fn redirects_are_followed_only_to_the_fixed_hosts() {
    let server = serve(|request, stream| match request.path.as_str() {
        "/start" => answer(stream, 302, &[("Location", "https://us.aws.cdn.hf.co/bridge/file?sig=a%2Fb")], b""),
        "/relative" => answer(stream, 307, &[("Location", "/api/resolve-cache/x")], b""),
        "/api/resolve-cache/x" | "/bridge/file?sig=a%2Fb" => answer(stream, 200, &[], b"payload"),
        "/elsewhere" => answer(stream, 302, &[("Location", "https://evil.example/x")], b""),
        "/missing" => answer(stream, 404, &[], b"no"),
        "/partial" => answer(stream, 206, &[], b"part"),
        "/nolocation" => answer(stream, 302, &[], b""),
        path if path.starts_with("/loop") => {
            let n: u32 = path[5..].parse().unwrap_or(0);
            answer(stream, 302, &[("Location", &format!("/loop{}", n + 1))], b"");
        }
        _ => answer(stream, 500, &[], b""),
    });
    let connect = to_loopback(server.port);
    let open = |path: &str| open_via(&format!("https://huggingface.co{path}"), &HOSTS, &connect);
    let read = |path: &str| -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        open(path)?.read_to_end(&mut out).unwrap();
        Ok(out)
    };
    assert_eq!(read("/start").unwrap(), b"payload");
    assert_eq!(read("/relative").unwrap(), b"payload");
    assert_eq!(code(read("/elsewhere").unwrap_err()), "download_url_rejected");
    assert_eq!(code(read("/partial").unwrap_err()), "download_http_error");
    assert!(matches!(read("/missing"), Err(Error::Other(_))));
    assert!(matches!(read("/nolocation"), Err(Error::Other(_))));
    // Five redirects are followed, the sixth is a loop.
    let before = server.requests().len();
    assert!(matches!(read("/loop0"), Err(Error::Other(_))));
    assert_eq!(server.requests().len() - before, 6);
    let sent = server.requests().into_iter().find(|r| r.path == "/start").unwrap();
    assert_eq!(
        sent.headers.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect::<Vec<_>>(),
        [("Host", "huggingface.co"), ("User-Agent", "ASTAROT-model-download/1"), ("Accept-Encoding", "identity"), ("Connection", "close")]
    );
    // The first hop goes to the URL's own host only after it was checked.
    assert_eq!(code(open_via("https://evil.example/x", &HOSTS, &connect).err().unwrap()), "download_url_rejected");
}

#[test]
fn a_chunked_body_is_read_whole() {
    let server = serve(|_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nGGUF\r\n3;x=y\r\nabc\r\n0\r\nTrailer: 1\r\n\r\n");
    });
    let mut out = Vec::new();
    open_via("https://huggingface.co/x", &HOSTS, &to_loopback(server.port)).unwrap().read_to_end(&mut out).unwrap();
    assert_eq!(out, b"GGUFabc");
}

/// Answers 200 with a long declared length, sends one byte and stalls.
fn stalled_server() -> (crate::testing::Server, Arc<Flag>, Arc<Flag>) {
    let (entered, release) = (Arc::new(Flag::default()), Arc::new(Flag::default()));
    let (e, r) = (entered.clone(), release.clone());
    let server = serve(move |_, stream| {
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\nG");
        let _ = stream.flush();
        e.set();
        r.wait(Duration::from_secs(5));
    });
    (server, entered, release)
}

// A body that stalls after its first byte ends as soon as the manager closes, on Windows too:
// there a read blocked on the socket did not end when another thread shut the socket down, and
// closing waited for the read's timeout (15 s, #884). Reads now wait with poll and look whether
// they were stopped (`astarot_net_transport::Socket`).
#[test]
fn real_stopped_http_body_is_aborted_on_close() {
    let s = setup();
    let (server, entered, release) = stalled_server();
    let url = server.url("/body");
    s.manager.set_transport(Arc::new(move |_: &str| -> Result<Box<dyn Body>, Error> { Ok(Box::new(open_loopback(&url)?)) }));
    start(&s.manager).unwrap();
    assert!(entered.wait(STUCK));
    thread::sleep(Duration::from_millis(100));
    let began = Instant::now();
    assert!(s.manager.close(Duration::from_secs(1)));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(phase(&finish(&s.manager)), "cancelled");
    assert!(partials(&s.root).is_empty() && files_named(&s.root, ".gguf").is_empty());
    release.set();
}

#[test]
fn a_live_owners_partial_is_kept_and_a_dead_owners_is_reclaimed() {
    let s = setup();
    fs::create_dir_all(&s.root).unwrap();
    // What a killed owner leaves: a marked staging directory with a partial file.
    let partial = s.root.join(format!(".partial-{}", "0".repeat(32)));
    fs::create_dir(&partial).unwrap();
    mark_owned(&partial, &entry()).unwrap();
    fs::write(partial.join("model.gguf"), b"GGU").unwrap();
    // While another owner (another process, or a Python owner) holds the root, nothing is
    // touched and the start fails busy.
    let mut other = RootLease::new(&s.root);
    other.acquire().unwrap();
    start(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "error_code"), "download_busy");
    assert!(partial.is_dir());
    other.close();
    // Unrecognized staging is never removed.
    let foreign = s.root.join(".partial-user-stuff");
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("keep"), "keep").unwrap();
    let unknown = s.root.join(format!(".partial-{}", "1".repeat(32)));
    fs::create_dir(&unknown).unwrap();
    mark_owned(&unknown, &entry()).unwrap();
    fs::write(unknown.join("notes.txt"), "mine").unwrap();
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert!(!partial.exists());
    assert_eq!(fs::read_to_string(foreign.join("keep")).unwrap(), "keep");
    assert_eq!(fs::read_to_string(unknown.join("notes.txt")).unwrap(), "mine");
}

#[test]
fn a_marker_written_by_python_is_recognized() {
    let s = setup();
    fs::create_dir_all(&s.root).unwrap();
    let partial = s.root.join(format!(".partial-{}", "a".repeat(32)));
    fs::create_dir(&partial).unwrap();
    // json.dump(dict(...)) as staging.py writes it, keys in a different order.
    let python = format!(
        r#"{{"product": "VRCT-VOX-model-download-v1", "id": "test-model", "revision": "{}", "files": ["model.gguf"], "directory": "{}"}}"#,
        "a".repeat(40),
        partial.file_name().unwrap().to_string_lossy()
    );
    fs::write(partial.join("owner.json"), python).unwrap();
    fs::write(partial.join("receipt.json"), "{}").unwrap();
    recover_owned(&s.root, &[entry()], &[]).unwrap();
    assert!(!partial.exists());
}

/// A staging directory marked with `product`, as Python's `json.dump` writes the marker.
fn partial_marked(root: &Path, digit: char, product: &str) -> PathBuf {
    fs::create_dir_all(root).unwrap();
    let partial = root.join(format!(".partial-{}", digit.to_string().repeat(32)));
    fs::create_dir(&partial).unwrap();
    let marker = json!({"product": product, "id": "test-model", "revision": "a".repeat(40), "files": ["model.gguf"],
        "directory": partial.file_name().unwrap().to_string_lossy()});
    fs::write(partial.join("owner.json"), marker.to_string()).unwrap();
    fs::write(partial.join("model.gguf"), b"GGU").unwrap();
    partial
}

/// ADR-014: from 0.6.0 the marker names ASTAROT.
#[test]
fn the_marker_names_astarot() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    let marker: serde_json::Value = serde_json::from_slice(&fs::read(path.with_file_name("owner.json")).unwrap()).unwrap();
    assert_eq!(marker["product"], "ASTAROT-model-download-v1");
}

/// ADR-014, 2.11: a staging directory marked under either spelling is this app's.
#[test]
fn a_marker_under_either_name_is_recognized_and_no_other() {
    let s = setup();
    let old = partial_marked(&s.root, 'b', "VRCT-VOX-model-download-v1");
    let new = partial_marked(&s.root, 'c', "ASTAROT-model-download-v1");
    let other = partial_marked(&s.root, 'd', "ASTAROT-model-download-v2");
    let empty = partial_marked(&s.root, 'e', "");
    recover_owned(&s.root, &[entry()], &[]).unwrap();
    assert!(!old.exists() && !new.exists());
    assert_eq!(fs::read(other.join("model.gguf")).unwrap(), b"GGU");
    assert_eq!(fs::read(empty.join("model.gguf")).unwrap(), b"GGU");
}

#[test]
fn a_damaged_cache_marked_by_0_5_is_downloaded_again() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    // What 0.5.x left, with its own marker, damaged since.
    let marker_path = path.with_file_name("owner.json");
    let marker = fs::read_to_string(&marker_path).unwrap().replace("ASTAROT-model-download-v1", "VRCT-VOX-model-download-v1");
    assert!(marker.contains("VRCT-VOX-model-download-v1"));
    fs::write(&marker_path, marker).unwrap();
    fs::write(&path, b"bad cache").unwrap();
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(fs::read(&path).unwrap(), CONTENT);
    assert_eq!(s.opened.lock().unwrap().len(), 2);
    assert!(partials(&s.root).is_empty());
}

#[test]
fn closing_waits_no_longer_than_its_timeout_for_a_committing_callback() {
    let s = setup();
    start(&s.manager).unwrap();
    let job = finish(&s.manager);
    let id = text(&job, "job_id").to_string();
    let (inside, release) = (Arc::new(Flag::default()), Arc::new(Flag::default()));
    let applied = Arc::new(AtomicUsize::new(0));
    thread::scope(|scope| {
        let (i, r, a) = (inside.clone(), release.clone(), applied.clone());
        let manager = &s.manager;
        let applying = scope.spawn(move || {
            manager.apply("test-model", &id, |_, _| {
                i.set();
                r.wait(Duration::from_secs(3));
                a.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        });
        assert!(inside.wait(Duration::from_secs(2)));
        let began = Instant::now();
        assert!(!s.manager.close(Duration::from_millis(100)));
        assert!(began.elapsed() < Duration::from_secs(1));
        release.set();
        // The commit had begun before the close: it completes.
        assert!(applying.join().unwrap().is_ok());
    });
    assert_eq!(applied.load(Ordering::SeqCst), 1);
    assert!(s.manager.close(Duration::from_secs(1)));
}

// CT-11 (docs/spec/contracts.md): the shipped catalog pins revisions, sizes and SHA-256.
#[test]
fn the_default_catalog_validates_and_names_each_remote() {
    let entries = catalog::catalog();
    catalog::validate_catalog(&entries).unwrap();
    let ocr = entries.iter().find(|m| m.id == "ppocrv6-small").unwrap();
    assert_eq!(ocr.artifacts[0].remote, Some(Remote { repo: "PaddlePaddle/PP-OCRv6_small_det_onnx".into(), revision: astarot_model_catalog::OCR_DET_REV.into(), path: "inference.onnx".into() }));
    let mut bad = entries.clone();
    bad[0].artifacts[0].filename = "../x.gguf".into();
    assert_eq!(catalog::validate_catalog(&bad), Err("catalog_invalid"));
    let mut bad = entries.clone();
    bad.push(bad[0].clone());
    assert_eq!(catalog::validate_catalog(&bad), Err("catalog_invalid"));
    let mut bad = entries;
    bad[0].revision = "main".into();
    assert_eq!(catalog::validate_catalog(&bad), Err("catalog_invalid"));
    let _ = transport::USER_AGENT;
}

#[test]
fn a_download_whose_thread_cannot_start_puts_the_entry_back_and_can_be_asked_for_again() {
    let s = setup();
    start(&s.manager).unwrap();
    let ready = finish(&s.manager);
    assert_eq!(phase(&ready), "ready");

    s.manager.hooks().thread_unavailable = true;
    assert!(matches!(start(&s.manager), Err(Error::Io(_))));
    // Not left "queued", which would answer download_busy for good: the entry's earlier job is
    // back as it was.
    assert_eq!(job(&s.manager), ready);

    s.manager.hooks().thread_unavailable = false;
    start(&s.manager).expect("a new request is taken");
    assert_ne!(text(&job(&s.manager), "job_id"), text(&ready, "job_id"), "a new job");
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

#[test]
fn a_first_download_whose_thread_cannot_start_leaves_no_job_behind() {
    let s = setup();
    s.manager.hooks().thread_unavailable = true;
    assert!(matches!(start(&s.manager), Err(Error::Io(_))));
    assert_eq!(job(&s.manager), Json::Null, "no entry was started");
    assert!(s.opened.lock().unwrap().is_empty(), "nothing was fetched");

    s.manager.hooks().thread_unavailable = false;
    start(&s.manager).expect("the download can be asked for again");
    assert_eq!(phase(&finish(&s.manager)), "ready");
}

// #1263: a model already on the PC is used without its acquisition's review. Its files are
// checked, never downloaded: a download asks for the consent, a check does not.
fn check(m: &Downloads) -> Result<Json, Error> {
    m.check(&json!({"id": "test-model", "catalog_version": m.catalog_version()}))
}

#[test]
fn files_on_the_pc_are_checked_without_consent_and_never_downloaded() {
    let s = setup();
    // Nothing on the PC: nothing to check, and nothing starts.
    assert_eq!(code(check(&s.manager).unwrap_err()), "model_not_downloaded");
    assert!(s.opened.lock().unwrap().is_empty());
    assert_eq!(s.manager.state().get("jobs"), Some(&Json::Object(Object::new())));
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    assert_eq!(s.opened.lock().unwrap().len(), 1);
    // On the PC: checked and ready with its paths, without the network.
    check(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!(phase(&job), "ready");
    assert_eq!(model_path(&job), path);
    assert_eq!(s.opened.lock().unwrap().len(), 1, "a check downloads nothing");
    // Of its size, other bytes: the check fails, the file is left as it is, and nothing is downloaded.
    let changed = vec![b'x'; CONTENT.len()];
    fs::write(&path, &changed).unwrap();
    check(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "model_files_changed"));
    assert_eq!(fs::read(&path).unwrap(), changed);
    assert_eq!(s.opened.lock().unwrap().len(), 1);
    assert!(partials(&s.root).is_empty());
    // Of another size, or gone: not on the PC as the catalog has it, so the check is refused.
    fs::write(&path, b"bad").unwrap();
    assert_eq!(code(check(&s.manager).unwrap_err()), "model_not_downloaded");
    fs::remove_file(&path).unwrap();
    assert_eq!(code(check(&s.manager).unwrap_err()), "model_not_downloaded");
    assert_eq!(s.opened.lock().unwrap().len(), 1);
}

// #517: the files of a model on the PC are verified when the user asks, for bytes that changed while
// the size did not. A verification is a check with nothing to apply after it.
fn verify(m: &Downloads) -> Result<Json, Error> {
    m.verify(&json!({"id": "test-model", "catalog_version": m.catalog_version()}))
}

#[test]
fn a_verification_says_whether_the_files_match_and_leaves_nothing_to_apply() {
    let s = setup();
    // Nothing on the PC: nothing to verify, and nothing starts.
    assert_eq!(code(verify(&s.manager).unwrap_err()), "model_not_downloaded");
    assert_eq!(s.manager.state().get("jobs"), Some(&Json::Object(Object::new())));
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    // The answer names the job the core accepted, and what it does.
    let answer = verify(&s.manager).unwrap();
    let accepted = answer.get("jobs").and_then(|jobs| jobs.get("test-model")).cloned().unwrap();
    assert_eq!(text(&accepted, "action"), "verify");
    let job = finish(&s.manager);
    assert_eq!(text(&job, "job_id"), text(&accepted, "job_id"));
    // The files match: verified, with every byte hashed and no paths to apply.
    assert_eq!((phase(&job), job.get("error_code")), ("verified", Some(&Json::Null)));
    assert_eq!(job.get("received_bytes"), Some(&Json::from(CONTENT.len() as u64)));
    assert_eq!(job.get("paths"), Some(&Json::Object(Object::new())));
    assert_eq!(s.opened.lock().unwrap().len(), 1, "a verification downloads nothing");
    // Nothing waits to be applied, and the files stay listed as on the PC.
    let refused = s.manager.apply("test-model", text(&job, "job_id"), |_, _| panic!("nothing is applied"));
    assert_eq!(code(refused.unwrap_err()), "download_not_ready");
    assert!(s.manager.downloaded().get("test-model").is_some());
    // Of its size, other bytes: the verification fails and says so after hashing every byte, the
    // file is left as it is, and nothing is downloaded.
    let changed = vec![b'x'; CONTENT.len()];
    fs::write(&path, &changed).unwrap();
    verify(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!((phase(&job), text(&job, "error_code")), ("failed", "model_files_changed"));
    assert!(unreadable(&s.manager).is_empty(), "a failed verify keeps the downloaded status");
    assert_eq!(job.get("received_bytes"), Some(&Json::from(CONTENT.len() as u64)), "the bytes hashed are counted");
    assert_eq!(fs::read(&path).unwrap(), changed);
    assert_eq!(s.opened.lock().unwrap().len(), 1);
    assert!(partials(&s.root).is_empty());
    // Getting them again is the download the user agrees to, which replaces them.
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(fs::read(&path).unwrap(), CONTENT);
    // Of another size, or gone: not on the PC as the catalog has it, so the verification is refused.
    fs::write(&path, b"bad").unwrap();
    assert_eq!(code(verify(&s.manager).unwrap_err()), "model_not_downloaded");
    // It takes what a check takes, and nothing else.
    fs::write(&path, CONTENT).unwrap();
    for request in [json!({"id": "test-model"}), json!(null), json!({"id": "test-model", "catalog_version": CATALOG_VERSION, "consent": true})] {
        assert_eq!(code(s.manager.verify(&request).unwrap_err()), "download_request_invalid", "{request}");
    }
    assert_eq!(code(s.manager.verify(&json!({"id": "test-model", "catalog_version": "old"})).unwrap_err()), "catalog_changed");
}

#[test]
fn every_job_says_what_it_does() {
    let s = setup();
    start(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "action"), "download");
    check(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "action"), "check");
    verify(&s.manager).unwrap();
    assert_eq!(text(&finish(&s.manager), "action"), "verify");
}

#[test]
fn a_verification_waits_its_turn_and_can_be_cancelled_keeping_the_files() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    // The download's worker is done first: it would otherwise meet the hook below and hold the
    // verification behind it.
    last_worker_ended(&s.manager);
    // The first verification ends but its worker is held, so the next one stays queued behind it.
    let release = Arc::new(Flag::default());
    let gate = release.clone();
    s.manager.hooks().before_lease_close = Some(Arc::new(move || {
        gate.wait(Duration::from_secs(30));
    }));
    verify(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "verified");
    let queued = verify(&s.manager).unwrap().get("jobs").and_then(|jobs| jobs.get("test-model")).cloned().unwrap();
    assert_eq!(phase(&queued), "queued");
    // While it waits, a download, a check or another verification is refused.
    assert_eq!(code(verify(&s.manager).unwrap_err()), "download_busy");
    assert_eq!(code(check(&s.manager).unwrap_err()), "download_busy");
    assert_eq!(code(start(&s.manager).unwrap_err()), "download_busy");
    s.manager.cancel("test-model", text(&queued, "job_id")).unwrap();
    release.set();
    let job = finish(&s.manager);
    assert_eq!((text(&job, "job_id"), phase(&job)), (text(&queued, "job_id"), "cancelled"));
    assert_eq!(fs::read(&path).unwrap(), CONTENT);
    assert_eq!(s.opened.lock().unwrap().len(), 1);
}

/// Waits until the worker of the last job has ended, so that a hook put in now meets only later jobs.
fn last_worker_ended(m: &Downloads) {
    let worker = m.inner.state.lock().unwrap().worker.as_ref().map(|worker| worker.done.clone());
    assert!(worker.is_none_or(|done| done.wait(Duration::from_secs(5))), "the last worker ended");
}

#[test]
fn a_server_failure_found_after_a_verification_was_asked_for_stays_listed() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    last_worker_ended(&s.manager);
    // Found before the verification is asked for: taken off once the files match.
    assert!(s.manager.mark_unreadable(&path).is_some());
    let release = Arc::new(Flag::default());
    let gate = release.clone();
    s.manager.hooks().before_lease_close = Some(Arc::new(move || {
        gate.wait(Duration::from_secs(30));
    }));
    verify(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "verified");
    assert!(unreadable(&s.manager).is_empty());
    // The next one waits behind the first one's worker. A server fails on the file meanwhile: that
    // is newer than what the verification looks at, so it stays when the files match.
    verify(&s.manager).unwrap();
    assert_eq!(s.manager.mark_unreadable(&path).as_deref(), Some("test-model"));
    release.set();
    assert_eq!(phase(&finish(&s.manager)), "verified");
    assert_eq!(unreadable(&s.manager), ["test-model"]);
    // A download that puts new files in their place takes it off whenever it was found.
    fs::write(&path, vec![b'x'; CONTENT.len()]).unwrap();
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert!(unreadable(&s.manager).is_empty());
}

#[test]
fn a_finding_counts_from_when_it_was_last_found() {
    let mut marks = Marks::default();
    assert!(marks.mark("a"));
    assert!(marks.mark("b"));
    let asked = marks.next;
    // Found again after the job was asked for: not newly listed, but newer than the job.
    assert!(!marks.mark("a"));
    marks.clear("a", Some(asked));
    marks.clear("b", Some(asked));
    assert_eq!(marks.ids.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["a"]);
    // New files: every finding of the entry goes.
    marks.clear("a", None);
    assert!(marks.ids.is_empty());
}

#[test]
fn a_verification_leaves_what_other_downloads_left_behind() {
    let s = setup();
    start(&s.manager).unwrap();
    finish(&s.manager);
    // What a killed owner leaves: a marked staging directory, which a download or a check reclaims.
    let partial = s.root.join(format!(".partial-{}", "2".repeat(32)));
    fs::create_dir(&partial).unwrap();
    mark_owned(&partial, &entry()).unwrap();
    fs::write(partial.join("model.gguf"), b"GGU").unwrap();
    verify(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "verified");
    assert!(partial.is_dir(), "a verification only reads its own files");
    check(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert!(!partial.exists(), "a check reclaims it as before");
}

#[test]
fn a_download_that_replaces_damaged_files_counts_only_the_bytes_it_receives() {
    let s = setup();
    start(&s.manager).unwrap();
    let path = model_path(&finish(&s.manager));
    fs::write(&path, vec![b'x'; CONTENT.len()]).unwrap();
    // The bytes received when the new file is written: the old file's hash counted nothing here.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (inner, written) = (Arc::downgrade(&s.manager.inner), seen.clone());
    s.manager.hooks().sync = Some(Box::new(move |file| {
        if let Some(inner) = inner.upgrade() {
            written.lock().unwrap().push(inner.state.lock().unwrap().job("test-model").map(|job| job.received_bytes));
        }
        file.sync_all()
    }));
    start(&s.manager).unwrap();
    assert_eq!(phase(&finish(&s.manager)), "ready");
    assert_eq!(*seen.lock().unwrap(), [Some(CONTENT.len() as u64)]);
}

#[test]
fn a_check_takes_exactly_the_entry_and_the_catalog_version() {
    let s = setup();
    start(&s.manager).unwrap();
    finish(&s.manager);
    for request in [json!({"id": "test-model"}), json!({"catalog_version": CATALOG_VERSION}), json!("test-model"), json!(null),
        // A check takes no consent: a request with one is not a check.
        json!({"id": "test-model", "catalog_version": CATALOG_VERSION, "consent": true})] {
        assert_eq!(code(s.manager.check(&request).unwrap_err()), "download_request_invalid", "{request}");
    }
    for request in [json!({"id": "other", "catalog_version": CATALOG_VERSION}), json!({"id": "test-model", "catalog_version": "old"})] {
        assert_eq!(code(s.manager.check(&request).unwrap_err()), "catalog_changed", "{request}");
    }
}

#[test]
fn a_checked_model_is_applied_as_a_downloaded_one_and_its_license_was_acknowledged_when_it_came() {
    // A non-commercial entry: its download asked for the acknowledgement, its check does not.
    let s = setup_with(non_commercial(), None);
    assert_eq!(code(s.manager.start(&with_acknowledged(None, true)).unwrap_err()), "model_download_restriction_unacknowledged");
    s.manager.start(&with_acknowledged(Some(json!(["non_commercial"])), true)).unwrap();
    let path = model_path(&finish(&s.manager));
    check(&s.manager).unwrap();
    let job = finish(&s.manager);
    assert_eq!(phase(&job), "ready");
    let mut applied = Vec::new();
    let answer = s.manager.apply("test-model", text(&job, "job_id"), |_, paths| {
        applied.push(paths.clone());
        Ok(())
    }).unwrap();
    assert_eq!(applied, [vec![("model".to_string(), path.to_string_lossy().into_owned())]]);
    assert_eq!(phase(answer.get("jobs").unwrap().get("test-model").unwrap()), "applied");
}

// #1297, #1301: a start, a check, a cancel and an apply answer with the files on the PC, as the
// state does. Their answer is a newer observation than the last poll, so the UI takes it in place
// of the state it holds: without the files, its pages lost every model on the PC.
#[test]
fn every_answer_carries_the_files_on_the_pc() {
    let s = setup();
    let on_pc = |answer: &Json| answer.get("downloaded").cloned();
    // Nothing on the PC yet: the start's answer says so too.
    assert_eq!(on_pc(&start(&s.manager).unwrap()), Some(Json::Object(Object::new())));
    let path = model_path(&finish(&s.manager));
    let files = s.manager.downloaded();
    assert_eq!(files.get("test-model").and_then(|f| f.get("model")).and_then(Json::as_str), Some(path.to_string_lossy().as_ref()));
    let checked = check(&s.manager).unwrap();
    assert_eq!(on_pc(&checked), Some(files.clone()));
    let job = finish(&s.manager);
    let applied = s.manager.apply("test-model", text(&job, "job_id"), |_, _| Ok(())).unwrap();
    assert_eq!(on_pc(&applied), Some(files.clone()));
    assert_eq!(on_pc(&s.manager.cancel("test-model", text(&job, "job_id")).unwrap()), Some(files.clone()));
    assert_eq!(on_pc(&s.manager.state()), Some(files));
}

/// The catalog's answer sends the kinds of model (#1579), in the targets' order, so the UI keeps no
/// list of its own.
#[test]
fn the_catalog_sends_each_kind_with_what_the_app_does_with_it() {
    let s = setup();
    let kinds = serde_json::to_value(s.manager.catalog()).unwrap()["kinds"].clone();
    let ids: Vec<&str> = kinds.as_array().unwrap().iter().map(|kind| kind["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["japanese", "multilingual", "asr", "vad", "diarization", "rvc", "ocr", "translation", "voicevox"]);
    assert_eq!(kinds[0], json!({"id": "japanese", "speech": true, "user_files": [{"role": "model", "suffix": ".gguf"}], "pathless": false}));
    assert_eq!(kinds[5], json!({"id": "rvc", "speech": false, "user_files": [{"role": "model", "suffix": ".pth"}, {"role": "index", "suffix": ".index"}], "pathless": false}));
    assert_eq!(kinds[7], json!({"id": "translation", "speech": false, "user_files": [], "pathless": true}));
    assert_eq!(kinds[8], json!({"id": "voicevox", "speech": false, "user_files": [], "pathless": true}));
}
