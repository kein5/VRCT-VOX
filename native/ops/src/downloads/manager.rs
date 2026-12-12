//! Consent-gated file transactions; applying to the settings is a separate explicit call
//! ([`manager.py`]).
//!
//! [`manager.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/manager.py

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::MutexGuard;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::catalog::{self, artifact_url, Model, CATALOG_VERSION};
use super::guidance::model_guidance;
use super::speechcpp::{model_profile, speech_model};
use super::staging::{mark_owned, reclaim_published, recover_owned, RootLease};
use super::transport::{Aborter, Public, Transport};
use super::verification::{hex, verify_file_chunked};
use super::{absolute_root, create_private_dir, directory, is_disk_full, Error};
use crate::json::{Json, Object};

const CHUNK: usize = 1024 * 1024;
/// The phases of a job that still owns the root or its files.
pub const ACTIVE: [&str; 4] = ["queued", "downloading", "verifying", "cancelling"];
/// Failure codes a job reports as they are; anything else is `download_failed`.
const KNOWN: [&str; 10] = ["insufficient_space", "size_mismatch", "hash_mismatch", "unsafe_destination", "destination_exists", "download_url_rejected", "download_http_error", "download_busy",
    // A check of the files on the PC (`Downloads::check`, #1263): they changed, or went.
    "model_files_changed", "model_not_downloaded"];

type FreeSpace = dyn Fn(&Path) -> io::Result<u64> + Send + Sync;

/// What the manager needs besides the root, the catalog and the transport.
#[derive(Clone)]
pub struct Options {
    /// Room left free on the disk after a download (`insufficient_space` otherwise).
    pub reserve_bytes: u64,
    /// The free bytes of the volume holding a path.
    pub free_space: Arc<FreeSpace>,
}

impl Default for Options {
    fn default() -> Self {
        Options { reserve_bytes: 64 * 1024 * 1024, free_space: Arc::new(super::free_space) }
    }
}

/// A role and the path of its verified file, in catalog order.
pub type Paths = Vec<(String, String)>;

/// What a job does with its entry. A download fetches the files the user consented to; a check
/// verifies the files on the PC before they are applied (#1263); a verification only verifies them,
/// on the user's press, and ends `verified` with nothing to apply (#517). Only a download reaches
/// the network: the others leave files that do not match as they are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Download,
    Check,
    Verify,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Download => "download",
            Action::Check => "check",
            Action::Verify => "verify",
        }
    }

    fn fetches(self) -> bool {
        self == Action::Download
    }
}

#[derive(Clone)]
struct Job {
    job_id: String,
    action: Action,
    phase: &'static str,
    received_bytes: u64,
    total_bytes: u64,
    paths: Paths,
    error_code: Option<&'static str>,
}

impl Job {
    fn to_json(&self) -> Json {
        let paths = self.paths.iter().fold(Object::new(), |o, (role, path)| o.with(role.as_str(), path.as_str()));
        Object::new()
            .with("job_id", self.job_id.as_str())
            .with("action", self.action.name())
            .with("phase", self.phase)
            .with("received_bytes", self.received_bytes)
            .with("total_bytes", self.total_bytes)
            .with("paths", paths)
            .with("error_code", self.error_code)
            .into()
    }
}

/// A one-way signal that can be waited for with a deadline.
#[derive(Default)]
struct Flag {
    set: Mutex<bool>,
    changed: Condvar,
}

impl Flag {
    fn set(&self) {
        *self.set.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn wait(&self, timeout: Duration) -> bool {
        let guard = self.set.lock().unwrap();
        let (guard, _) = self.changed.wait_timeout_while(guard, timeout, |set| !*set).unwrap();
        *guard
    }
}

struct Worker {
    handle: JoinHandle<()>,
    done: Arc<Flag>,
}

#[derive(Default)]
struct State {
    closed: bool,
    jobs: Vec<(String, Job)>,
    // A ready job can be retried after a repair. Remember failed file checks
    // across UI resets independently of speech server failures (#517).
    damaged: std::collections::BTreeSet<String>,
    worker: Option<Worker>,
    apply_done: Option<Arc<Flag>>,
    response: Option<Aborter>,
}

impl State {
    fn job(&mut self, id: &str) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|(k, _)| k == id).map(|(_, j)| j)
    }

    fn checked_job(&mut self, id: &str, job_id: &str) -> Result<&mut Job, Error> {
        self.job(id).filter(|j| j.job_id == job_id).ok_or(Error::Code("stale_job"))
    }

    fn busy(&self) -> bool {
        self.jobs.iter().any(|(_, j)| ACTIVE.contains(&j.phase))
    }

    fn to_json(&self) -> Json {
        let jobs = self.jobs.iter().fold(Object::new(), |o, (id, job)| o.with(id.as_str(), job.to_json()));
        Object::new().with("observation_id", observation_id()).with("jobs", jobs).into()
    }
}

/// The entries a speech server could not use (#517), each with the order it was last found in, so
/// that a job clears only what was found before it was asked for.
#[derive(Default)]
struct Marks {
    ids: Vec<(String, u64)>,
    next: u64,
}

impl Marks {
    /// Records `id` as found now. True when it was not listed yet; a listed one is found again.
    fn mark(&mut self, id: &str) -> bool {
        let at = self.next;
        self.next += 1;
        match self.ids.iter_mut().find(|(listed, _)| listed == id) {
            Some(found) => {
                found.1 = at;
                false
            }
            None => {
                self.ids.push((id.to_owned(), at));
                true
            }
        }
    }

    /// Takes `id` off once its files are verified: every finding with `since` None (new files
    /// replaced them), or only those made before `since`.
    fn clear(&mut self, id: &str, since: Option<u64>) {
        self.ids.retain(|(listed, at)| listed != id || since.is_some_and(|since| *at >= since));
    }
}

/// `str(time.monotonic_ns())`: distinct for every answer of one process.
/// The characters of a VOICEVOX voice model as the catalog lists them: name, credit, terms page,
/// restrictions and styles.
fn voicevox_voices(pack: &catalog::voicevox::VoicePack) -> Vec<Json> {
    pack.characters
        .iter()
        .map(|character| {
            Object::new()
                .with("speaker_uuid", character.speaker_uuid)
                .with("name", character.name)
                .with("credit", character.credit)
                .with("terms", character.terms)
                .with("restrictions", character.restrictions.iter().map(|kind| Json::from(*kind)).collect::<Vec<_>>())
                .with("styles", character.styles.iter().map(|style| Object::new().with("id", u64::from(style.id)).with("name", style.name).into()).collect::<Vec<Json>>())
                .into()
        })
        .collect()
}

fn observation_id() -> String {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos().to_string()
}

#[cfg(test)]
type SyncHook = Box<dyn Fn(&File) -> io::Result<()> + Send + Sync>;

#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHooks {
    pub sync: Option<SyncHook>,
    /// Called without the hooks' lock, so a hook that waits does not hold up a request meanwhile.
    pub before_lease_close: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The download's thread cannot be started, as when the system has no thread left to give.
    pub thread_unavailable: bool,
}

struct Inner {
    root: PathBuf,
    entries: Vec<Model>,
    transport: RwLock<Arc<dyn Transport>>,
    options: Options,
    state: Mutex<State>,
    /// Kept apart from `state` so that closing never waits for a committing callback.
    cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// The entries whose published file speech.cpp could not read in this run, in the order they
    /// were found (#517, [`Downloads::mark_unreadable`]). A lock of its own that is never held
    /// while another is taken: the servers' starts mark files under locks of their own.
    unreadable: Mutex<Marks>,
    closing: AtomicBool,
    #[cfg(test)]
    hooks: Mutex<TestHooks>,
}

/// Why a transaction stopped.
enum Stop {
    Cancelled,
    Failed(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Stop::Failed(error)
    }
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Stop::Failed(Error::Io(error))
    }
}

/// The download manager of one root. Every method is safe to call from any thread.
pub struct Downloads {
    inner: Arc<Inner>,
}

impl Downloads {
    /// A manager for `root` with the reviewed catalog and the public transport.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, Error> {
        Self::with(root, catalog::catalog(), Arc::new(Public::default()), Options::default())
    }

    /// A manager with its own catalog, transport and options (tests, stand-ins).
    pub fn with(root: impl AsRef<Path>, entries: Vec<Model>, transport: Arc<dyn Transport>, options: Options) -> Result<Self, Error> {
        catalog::validate_catalog(&entries).map_err(Error::Code)?;
        Ok(Downloads {
            inner: Arc::new(Inner {
                root: absolute_root(root.as_ref()),
                entries,
                transport: RwLock::new(transport),
                options,
                state: Mutex::new(State::default()),
                cancel: Mutex::new(None),
                unreadable: Mutex::new(Marks::default()),
                closing: AtomicBool::new(false),
                #[cfg(test)]
                hooks: Mutex::new(TestHooks::default()),
            }),
        })
    }

    pub fn catalog_version(&self) -> &'static str {
        CATALOG_VERSION
    }

    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    /// `<root>/<id>/<revision>`, where a verified download is published.
    pub fn destination(&self, entry: &Model) -> PathBuf {
        self.inner.destination(entry)
    }

    pub fn entries(&self) -> &[Model] {
        &self.inner.entries
    }

    #[cfg(test)]
    pub(crate) fn set_transport(&self, transport: Arc<dyn Transport>) {
        *self.inner.transport.write().unwrap() = transport;
    }

    #[cfg(test)]
    pub(crate) fn hooks(&self) -> MutexGuard<'_, TestHooks> {
        self.inner.hooks.lock().unwrap()
    }

    /// What the backend answers for the catalog: every entry with its size, destination,
    /// source pages and guidance, and the kinds of model with what the app does with each
    /// (`kinds`).
    pub fn catalog(&self) -> Json {
        let models = self
            .inner
            .entries
            .iter()
            .map(|m| {
                let Json::Object(mut row) = Json::from_serialize(m) else { unreachable!("a model serializes as an object") };
                row.insert("total_bytes", m.total_bytes());
                row.insert("destination", self.destination(m).to_string_lossy().into_owned());
                // A VOICEVOX voice model: its GitHub release, and the characters in it (ADR-019).
                if let Some(pack) = (m.target == catalog::VOICEVOX_TARGET).then(|| catalog::voicevox::find_pack(&m.id)).flatten() {
                    let release = format!("https://github.com/{}/releases/tag/{}", m.repo, pack.release);
                    row.insert("source", release.clone());
                    row.insert("sources", vec![Json::from(release)]);
                    row.insert("guidance", model_guidance(&m.id));
                    row.insert("speech", speech_model(&m.id));
                    row.insert("profile", model_profile(&m.id));
                    row.insert("restrictions", m.restrictions().into_iter().map(Json::from).collect::<Vec<_>>());
                    row.insert("voices", voicevox_voices(pack));
                    return Json::Object(row);
                }
                row.insert("source", format!("https://huggingface.co/{}/tree/{}", m.repo, m.revision));
                row.insert("guidance", model_guidance(&m.id));
                row.insert("speech", speech_model(&m.id));
                row.insert("profile", model_profile(&m.id));
                let mut sources: Vec<String> = m
                    .artifacts
                    .iter()
                    .map(|a| match &a.remote {
                        Some(r) => format!("https://huggingface.co/{}/tree/{}", r.repo, r.revision),
                        None => format!("https://huggingface.co/{}/tree/{}", m.repo, m.revision),
                    })
                    .collect();
                sources.sort();
                sources.dedup();
                row.insert("sources", sources.into_iter().map(Json::from).collect::<Vec<_>>());
                // What the user acknowledges apart from the consent before it downloads.
                row.insert("restrictions", m.restrictions().into_iter().map(Json::from).collect::<Vec<_>>());
                Json::Object(row)
            })
            .collect::<Vec<_>>();
        Object::new().with("catalog_version", CATALOG_VERSION).with("models", models).with("kinds", kinds()).into()
    }

    /// `{observation_id, jobs: {id: {job_id, action, phase, received_bytes, total_bytes, paths,
    /// error_code}}, downloaded: {id: {role: path}}, unreadable: [id]}`. A start, a check, a verification, a cancel and
    /// an apply answer the same.
    pub fn state(&self) -> Json {
        self.inner.answer(&self.inner.state.lock().unwrap())
    }

    /// `{id: {role: path}}` for every entry whose files are on disk, including those of earlier
    /// runs ([`manager.py`] `downloaded`).
    ///
    /// [`manager.py`]: https://github.com/kein5/astarot/blob/v0.5.2/src-python/models/model_downloads/manager.py
    pub fn downloaded(&self) -> Json {
        self.inner.downloaded()
    }

    /// Records that a speech server cannot use `file` (#517) when it is a file this manager
    /// publishes for an entry: speech.cpp could not read it, or it is gone or does not begin as
    /// GGUF. The answers then list the entry's id in `unreadable` until a download, a check or a
    /// verification of the entry has verified its files again. Its files stay where they are: getting them again
    /// is a download, which asks for the consent, and that download replaces a damaged folder of
    /// the app's own ([`Downloads::start`]). A file of no entry (a model of one's own) marks
    /// nothing. Returns the entry's id when this call recorded it, None when it was recorded
    /// already or is no entry's. Paths are compared as the file system resolves them.
    pub fn mark_unreadable(&self, file: &Path) -> Option<String> {
        let resolved = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let file = resolved(file);
        let entry = self.inner.entries.iter().find(|entry| {
            let destination = self.inner.destination(entry);
            entry.artifacts.iter().any(|artifact| resolved(&destination.join(&artifact.filename)) == file)
        })?;
        self.inner.unreadable.lock().unwrap().mark(&entry.id).then(|| entry.id.clone())
    }

    /// Starts downloading one entry. The request is exactly `{id, consent, catalog_version}`,
    /// with `acknowledged` besides when the entry carries restrictions ([`Model::restrictions`]):
    /// `consent` is `true`, the version is the current catalog's, and `acknowledged` names exactly
    /// the entry's restrictions. Left out, it names none, so a request for an unrestricted entry
    /// is the same as before restrictions existed.
    ///
    /// Errors: `download_request_invalid` (also for an `acknowledged` that is not a list of
    /// distinct [`catalog::RESTRICTIONS`], or that names one the entry does not carry),
    /// `consent_required`, `catalog_changed`, `model_download_restriction_unacknowledged`,
    /// `downloads_closed`, `download_busy`. A refused request writes nothing.
    pub fn start(&self, request: &serde_json::Value) -> Result<Json, Error> {
        const REQUIRED: [&str; 3] = ["id", "consent", "catalog_version"];
        let fields = request.as_object().filter(|o| REQUIRED.iter().all(|k| o.contains_key(*k)) && o.keys().all(|k| REQUIRED.contains(&k.as_str()) || k == "acknowledged"));
        let Some(fields) = fields else { return Err(Error::Code("download_request_invalid")) };
        let Some(acknowledged) = fields.get("acknowledged").map_or(Some(Vec::new()), acknowledgement) else { return Err(Error::Code("download_request_invalid")) };
        if fields["consent"] != serde_json::Value::Bool(true) {
            return Err(Error::Code("consent_required"));
        }
        let entry = match (fields["id"].as_str(), fields["catalog_version"].as_str()) {
            (Some(id), Some(CATALOG_VERSION)) => self.inner.entries.iter().find(|e| e.id == id),
            _ => None,
        };
        let Some(entry) = entry.cloned() else { return Err(Error::Code("catalog_changed")) };
        let restrictions = entry.restrictions();
        if acknowledged.iter().any(|kind| !restrictions.contains(kind)) {
            return Err(Error::Code("download_request_invalid"));
        }
        if restrictions.iter().any(|kind| !acknowledged.contains(kind)) {
            return Err(Error::Code("model_download_restriction_unacknowledged"));
        }
        self.begin(entry, Action::Download)
    }

    /// Checks an entry whose files are on the PC (#1263): their sizes and SHA-256, as a download
    /// checks files it finds published, and nothing more. It never reaches the network, and files
    /// that do not match are left as they are: the job fails with `model_files_changed`, and
    /// getting them again is a download, which asks for the consent. The request is exactly
    /// `{id, catalog_version}`: nothing is acquired, so no consent is asked; it was given when the
    /// files were downloaded. A checked job is ready, and applied as a downloaded one is.
    ///
    /// Errors: `download_request_invalid`, `catalog_changed`, `model_not_downloaded` (a file is
    /// missing or not of its size), `downloads_closed`, `download_busy`. A refused request writes
    /// nothing.
    pub fn check(&self, request: &serde_json::Value) -> Result<Json, Error> {
        let entry = self.on_the_pc(request)?;
        self.begin(entry, Action::Check)
    }

    /// Verifies the files of an entry on the PC when the user asks (#517): their sizes and SHA-256,
    /// as [`check`](Self::check) does, for a file whose bytes changed while its size did not, which
    /// the state's quick look at the sizes cannot see. It never reaches the network and leaves the
    /// files as they are. A job whose files match ends `verified`, which nothing applies; one whose
    /// files do not fails with `model_files_changed`, and getting them again is a download, which
    /// asks for the consent. The request and the refusals are the check's.
    pub fn verify(&self, request: &serde_json::Value) -> Result<Json, Error> {
        let entry = self.on_the_pc(request)?;
        self.begin(entry, Action::Verify)
    }

    /// The entry a check or a verification names: the request is exactly `{id, catalog_version}`,
    /// and its files are on the PC at their sizes.
    fn on_the_pc(&self, request: &serde_json::Value) -> Result<Model, Error> {
        const REQUIRED: [&str; 2] = ["id", "catalog_version"];
        let fields = request.as_object().filter(|o| o.len() == REQUIRED.len() && REQUIRED.iter().all(|k| o.contains_key(*k)));
        let Some(fields) = fields else { return Err(Error::Code("download_request_invalid")) };
        let entry = match (fields["id"].as_str(), fields["catalog_version"].as_str()) {
            (Some(id), Some(CATALOG_VERSION)) => self.inner.entries.iter().find(|e| e.id == id),
            _ => None,
        };
        let Some(entry) = entry.cloned() else { return Err(Error::Code("catalog_changed")) };
        if self.inner.present(&entry).is_none() {
            return Err(Error::Code("model_not_downloaded"));
        }
        Ok(entry)
    }

    /// Starts the job of an entry: a download, or a check or verification of its files on the PC.
    fn begin(&self, entry: Model, action: Action) -> Result<Json, Error> {
        let mut state = self.inner.state.lock().unwrap();
        if state.closed || self.inner.closing.load(Ordering::SeqCst) {
            return Err(Error::Code("downloads_closed"));
        }
        if state.busy() {
            return Err(Error::Code("download_busy"));
        }
        let job = Job { job_id: uuid::Uuid::new_v4().simple().to_string(), action, phase: "queued", received_bytes: 0, total_bytes: entry.total_bytes(), paths: Vec::new(), error_code: None };
        // A server's failure found from now on is newer than what this job verifies.
        let asked = self.inner.unreadable.lock().unwrap().next;
        let job_id = job.job_id.clone();
        let id = entry.id.clone();
        // What the new job replaces, put back if its thread cannot be started.
        let replaced = match state.job(&id) {
            Some(slot) => Some(std::mem::replace(slot, job)),
            None => {
                state.jobs.push((id.clone(), job));
                None
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let replaced_cancel = self.inner.cancel.lock().unwrap().replace(cancel.clone());
        // The new worker joins the previous one first. It stays here until the new one has
        // started, so that a start that fails keeps it.
        let previous = Arc::new(Mutex::new(state.worker.take()));
        let handed = previous.clone();
        let done = Arc::new(Flag::default());
        let inner = self.inner.clone();
        let finished = done.clone();
        let started = self.spawn_worker(move || {
            let previous = handed.lock().unwrap().take();
            inner.run(entry, job_id, cancel, previous, action, asked);
            finished.set();
        });
        match started {
            Ok(handle) => {
                state.worker = Some(Worker { handle, done });
                Ok(self.inner.answer(&state))
            }
            Err(error) => {
                // Nothing runs: the entry, the worker and the cancel flag are put back as they
                // were, so that the entry is not left "queued" for good and can be asked for
                // again.
                state.worker = previous.lock().unwrap().take();
                match replaced {
                    Some(earlier) => {
                        if let Some(slot) = state.job(&id) {
                            *slot = earlier;
                        }
                    }
                    None => state.jobs.retain(|(key, _)| *key != id),
                }
                *self.inner.cancel.lock().unwrap() = replaced_cancel;
                Err(Error::Io(error))
            }
        }
    }

    /// Starts the download's thread.
    fn spawn_worker(&self, work: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
        #[cfg(test)]
        if self.inner.hooks.lock().unwrap().thread_unavailable {
            return Err(io::Error::other("no thread"));
        }
        thread::Builder::new().name("model-download".into()).spawn(work)
    }

    /// Cancels the job if it is still active. A job id that is not the entry's current one:
    /// `stale_job`.
    pub fn cancel(&self, id: &str, job_id: &str) -> Result<Json, Error> {
        let mut state = self.inner.state.lock().unwrap();
        let job = state.checked_job(id, job_id)?;
        if ACTIVE.contains(&job.phase) {
            job.phase = "cancelling";
            self.inner.signal_cancel();
            if let Some(response) = &state.response {
                response.abort();
            }
        }
        Ok(self.inner.answer(&state))
    }

    /// Re-verifies a ready download and hands its paths to `callback`, which saves them in the
    /// settings. The callback runs while the manager's state is locked (the commit point), so
    /// it must not call back into this manager. If it fails, the download stays ready and its
    /// error is returned as it is.
    ///
    /// Errors: `downloads_closed`, `stale_job`, `download_not_ready`, `download_busy`, a
    /// verification failure, or the callback's.
    pub fn apply(&self, id: &str, job_id: &str, callback: impl FnOnce(&Model, &Paths) -> Result<(), Error>) -> Result<Json, Error> {
        let inner = &self.inner;
        let (entry, cancel, done) = {
            let mut state = inner.state.lock().unwrap();
            if state.closed || inner.closing.load(Ordering::SeqCst) {
                return Err(Error::Code("downloads_closed"));
            }
            if state.checked_job(id, job_id)?.phase != "ready" {
                return Err(Error::Code("download_not_ready"));
            }
            if state.busy() {
                return Err(Error::Code("download_busy"));
            }
            let entry = inner.entries.iter().find(|e| e.id == id).cloned().expect("a job exists only for a catalog entry");
            let cancel = Arc::new(AtomicBool::new(false));
            let done = Arc::new(Flag::default());
            *inner.cancel.lock().unwrap() = Some(cancel.clone());
            state.apply_done = Some(done.clone());
            state.checked_job(id, job_id)?.phase = "verifying";
            (entry, cancel, done)
        };
        let result = (|| -> Result<Json, Stop> {
            let destination = inner.destination(&entry);
            directory(&destination)?;
            for artifact in &entry.artifacts {
                inner.verify(&destination.join(&artifact.filename), artifact.size, &artifact.sha256, &cancel)
                    .inspect_err(|stop| {
                        if matches!(stop, Stop::Failed(error) if is_damage(error)) {
                            inner.state.lock().unwrap().damaged.insert(id.to_owned());
                        }
                    })?;
            }
            let mut state = inner.state.lock().unwrap();
            inner.checkpoint(&cancel)?;
            state.damaged.remove(id);
            let job = state.checked_job(id, job_id)?;
            if job.phase != "verifying" {
                return Err(Error::Code("download_not_ready").into());
            }
            // Commit point: the callback rechecks the current settings and target under their
            // own locks before saving only the paths.
            callback(&entry, &job.paths.clone())?;
            job.phase = "applied";
            job.error_code = None;
            Ok(inner.answer(&state))
        })();
        let outcome = match result {
            Ok(answer) => Ok(answer),
            Err(stop) => {
                let mut state = inner.state.lock().unwrap();
                let cancelled = cancel.load(Ordering::SeqCst) || inner.closing.load(Ordering::SeqCst);
                if let Ok(job) = state.checked_job(id, job_id) {
                    if job.phase == "verifying" || job.phase == "cancelling" {
                        if cancelled {
                            job.phase = "cancelled";
                            job.paths.clear();
                            job.error_code = None;
                        } else {
                            job.phase = "ready";
                        }
                    }
                }
                drop(state);
                match stop {
                    _ if cancelled => Err(Error::Code(if inner.closing.load(Ordering::SeqCst) { "downloads_closed" } else { "download_not_ready" })),
                    Stop::Cancelled => Err(Error::Code("download_not_ready")),
                    Stop::Failed(error) => Err(error),
                }
            }
        };
        done.set();
        outcome
    }

    /// Signals cancellation without waiting for the state lock or the workers. Nothing new
    /// starts afterwards, even if a later [`close`](Self::close) times out.
    pub fn request_close(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
        self.inner.signal_cancel();
    }

    /// Cancels everything and waits up to `timeout` for the worker and any apply to finish.
    /// `false` if something is still running.
    pub fn close(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        self.request_close();
        // A committing callback may hold the state lock; wait for it no longer than allowed.
        let mut state = loop {
            match self.inner.state.try_lock() {
                Ok(state) => break state,
                Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return false;
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
        };
        state.closed = true;
        self.inner.signal_cancel();
        if let Some(response) = &state.response {
            response.abort();
        }
        let worker = state.worker.as_ref().map(|w| w.done.clone());
        let apply = state.apply_done.clone();
        drop(state);
        let left = || deadline.saturating_duration_since(Instant::now());
        let worker_done = worker.is_none_or(|done| done.wait(left()));
        let apply_done = apply.is_none_or(|done| done.wait(left()));
        worker_done && apply_done
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        self.request_close();
    }
}

impl Inner {
    /// `{id: {role: path}}` for every entry whose files are on disk ([`Downloads::downloaded`]).
    fn downloaded(&self) -> Json {
        let paths = |paths: Paths| paths.iter().fold(Object::new(), |o, (role, path)| o.with(role.as_str(), path.as_str()));
        self.entries.iter().fold(Object::new(), |o, m| match self.present(m) {
            Some(found) => o.with(m.id.as_str(), paths(found)),
            None => o,
        }).into()
    }

    /// What every answer carries ([`Downloads::state`]): the jobs and the files on disk. A
    /// command's answer is a newer observation than the last poll, so the UI takes it in place of
    /// the state it holds; without the files, the pages that read them lost every model on the PC
    /// until they asked again (#1297, #1301).
    fn answer(&self, state: &State) -> Json {
        let Json::Object(mut answer) = state.to_json() else { unreachable!("the state is an object") };
        answer.insert("downloaded", self.downloaded());
        // A size match in `downloaded` alone cannot clear a failed hash check.
        let mut unreadable = self.unreadable.lock().unwrap().ids.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
        for id in &state.damaged {
            if !unreadable.contains(id) {
                unreadable.push(id.clone());
            }
        }
        answer.insert("unreadable", unreadable.into_iter().map(Json::from).collect::<Vec<_>>());
        Json::Object(answer)
    }

    fn destination(&self, entry: &Model) -> PathBuf {
        self.root.join(&entry.id).join(&entry.revision)
    }

    /// The paths of an entry published in an earlier run: every file a regular file of its pinned
    /// size under real directories. The SHA-256 is checked again when the entry is prepared or
    /// applied, never here (the state is polled while a download runs).
    fn present(&self, entry: &Model) -> Option<Paths> {
        let final_dir = self.destination(entry);
        for folder in [self.root.as_path(), final_dir.parent()?, final_dir.as_path()] {
            if !fs::symlink_metadata(folder).ok()?.file_type().is_dir() {
                return None;
            }
        }
        entry
            .artifacts
            .iter()
            .map(|a| {
                let path = final_dir.join(&a.filename);
                let info = fs::symlink_metadata(&path).ok()?;
                (info.file_type().is_file() && info.len() == a.size).then(|| (a.role.clone(), path.to_string_lossy().into_owned()))
            })
            .collect()
    }

    fn signal_cancel(&self) {
        if let Some(cancel) = self.cancel.lock().unwrap().as_ref() {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    fn checkpoint(&self, cancel: &AtomicBool) -> Result<(), Stop> {
        if cancel.load(Ordering::SeqCst) || self.closing.load(Ordering::SeqCst) {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn verify(&self, path: &Path, size: u64, sha256: &str, cancel: &AtomicBool) -> Result<(), Stop> {
        verify_file_chunked(path, size, sha256, &mut || self.checkpoint(cancel), &mut |_| {}, CHUNK)
    }

    /// [`verify`](Self::verify) for a job, which counts the bytes hashed as received: a long hash of
    /// published files shows how far it has come.
    fn verify_counted(&self, path: &Path, size: u64, sha256: &str, cancel: &AtomicBool, job_id: &str, id: &str) -> Result<(), Stop> {
        verify_file_chunked(path, size, sha256, &mut || self.checkpoint(cancel), &mut |n| self.add_received(job_id, id, n), CHUNK)
    }

    fn add_received(&self, job_id: &str, id: &str, n: u64) {
        if let Some(job) = self.state.lock().unwrap().job(id).filter(|j| j.job_id == job_id) {
            job.received_bytes += n;
        }
    }

    fn set_phase(&self, job_id: &str, id: &str, phase: &'static str) {
        if let Some(job) = self.state.lock().unwrap().job(id).filter(|j| j.job_id == job_id) {
            job.phase = phase;
        }
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        #[cfg(test)]
        if let Some(sync) = &self.hooks.lock().unwrap().sync {
            return sync(file);
        }
        file.sync_all()
    }

    fn run(&self, entry: Model, job_id: String, cancel: Arc<AtomicBool>, previous: Option<Worker>, action: Action, asked: u64) {
        // A finished job is reported before its worker releases the root lease.
        if let Some(previous) = previous {
            let _ = previous.handle.join();
        }
        let mut staging = None;
        let mut lease = RootLease::new(&self.root);
        let outcome = self.download(&entry, &job_id, &cancel, &mut staging, &mut lease, action, asked);
        let cancelled = cancel.load(Ordering::SeqCst);
        let mut terminal: Option<(&'static str, Option<&'static str>)> = match outcome {
            Ok(()) => None,
            Err(Stop::Cancelled) => Some(("cancelled", None)),
            Err(Stop::Failed(_)) if cancelled => Some(("cancelled", None)),
            Err(Stop::Failed(error)) => Some(("failed", Some(failure_code(&error)))),
        };
        if let Some(dir) = staging {
            if fs::remove_dir_all(&dir).is_err() {
                terminal = Some(("failed", Some("partial_cleanup_failed")));
            }
        }
        #[cfg(test)]
        {
            let hook = self.hooks.lock().unwrap().before_lease_close.clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        lease.close();
        let mut state = self.state.lock().unwrap();
        state.response = None;
        // A failure or cancellation is reported only once its partial files are gone, so a
        // finished job never leaves staging behind.
        if let Some((phase, code)) = terminal {
            if let Some(job) = state.job(&entry.id).filter(|j| j.job_id == job_id) {
                job.phase = phase;
                job.paths.clear();
                job.error_code = code;
            }
        }
    }

    /// The job of an entry. A check or a verification of the files on the PC never downloads and
    /// leaves files that do not match as they are (`Downloads::check`, `Downloads::verify`).
    /// `asked`: the order of the server failures recorded when the job was asked for.
    #[allow(clippy::too_many_arguments)]
    fn download(&self, entry: &Model, job_id: &str, cancel: &AtomicBool, staging: &mut Option<PathBuf>, lease: &mut RootLease, action: Action, asked: u64) -> Result<(), Stop> {
        let fetch = action.fetches();
        directory(&self.root.join(&entry.id))?;
        lease.acquire()?;
        // What an interrupted owner left is reclaimed before a job writes anything. A verification
        // writes nothing and only reads its own entry's files, so it leaves the rest of the root
        // as it is, and a failure to clean up another entry's leftovers does not stop it.
        if action != Action::Verify {
            recover_owned(&self.root, &self.entries, &[])?;
        }
        let destination = self.destination(entry);
        let mut published = fs::symlink_metadata(&destination).is_ok();
        // Gone since the check was asked for.
        if !fetch && !published {
            return Err(Error::Code("model_not_downloaded").into());
        }
        if published {
            directory(&destination)?;
            self.set_phase(job_id, &entry.id, "verifying");
            let checked = entry.artifacts.iter().try_for_each(|artifact| self.verify_counted(&destination.join(&artifact.filename), artifact.size, &artifact.sha256, cancel, job_id, &entry.id));
            match checked {
                Ok(()) => {}
                Err(Stop::Failed(error)) if is_damage(&error) => {
                    // A failed check excludes the model even if we cannot replace the files.
                    if action != Action::Verify {
                        self.state.lock().unwrap().damaged.insert(entry.id.clone());
                    }
                    if !fetch {
                        return Err(Error::Code("model_files_changed").into());
                    }
                    // Only a download may replace files published by this app.
                    if !reclaim_published(&self.root, &destination, entry)? {
                        return Err(Stop::Failed(error));
                    }
                    published = false;
                    // The download counts its own bytes, not those the check hashed.
                    if let Some(job) = self.state.lock().unwrap().job(&entry.id).filter(|j| j.job_id == job_id) {
                        job.received_bytes = 0;
                    }
                }
                Err(stop) => return Err(stop),
            }
        }
        if !published {
            if (self.options.free_space)(&self.root)? < entry.total_bytes() + self.options.reserve_bytes {
                return Err(Error::Code("insufficient_space").into());
            }
            let dir = self.root.join(format!(".partial-{}", uuid::Uuid::new_v4().simple()));
            create_private_dir(&dir)?;
            *staging = Some(dir.clone());
            mark_owned(&dir, entry)?;
            for artifact in &entry.artifacts {
                self.checkpoint(cancel)?;
                self.set_phase(job_id, &entry.id, "downloading");
                let url = artifact_url(entry, artifact);
                let transport = self.transport.read().unwrap().clone();
                let mut response = transport.open(&url)?;
                let mut output = OpenOptions::new().write(true).create_new(true).open(dir.join(&artifact.filename))?;
                {
                    let mut state = self.state.lock().unwrap();
                    state.response = response.aborter();
                    self.checkpoint(cancel)?;
                }
                let (mut digest, mut received) = (Sha256::new(), 0u64);
                let mut block = vec![0u8; CHUNK];
                loop {
                    let n = response.read(&mut block)?;
                    if n == 0 {
                        break;
                    }
                    self.checkpoint(cancel)?;
                    received += n as u64;
                    if received > artifact.size {
                        return Err(Error::Code("size_mismatch").into());
                    }
                    output.write_all(&block[..n])?;
                    digest.update(&block[..n]);
                    if let Some(job) = self.state.lock().unwrap().job(&entry.id).filter(|j| j.job_id == job_id) {
                        job.received_bytes += n as u64;
                    }
                }
                output.flush()?;
                self.sync(&output)?;
                drop(output);
                drop(response);
                self.checkpoint(cancel)?;
                self.set_phase(job_id, &entry.id, "verifying");
                if received != artifact.size {
                    return Err(Error::Code("size_mismatch").into());
                }
                if hex(&digest.finalize()) != artifact.sha256 {
                    return Err(Error::Code("hash_mismatch").into());
                }
            }
            // Written as UTF-8 whatever the system's code page ("·" is not in cp932).
            fs::write(dir.join("receipt.json"), Json::from_serialize(entry).to_python_indented())?;
        }
        // Cancellation and publication have one linearization point.
        let mut state = self.state.lock().unwrap();
        self.checkpoint(cancel)?;
        let replaced = staging.is_some();
        if let Some(dir) = staging.as_ref() {
            directory(destination.parent().expect("a destination has a parent"))?;
            if fs::symlink_metadata(&destination).is_ok() {
                return Err(Error::Code("destination_exists").into());
            }
            fs::rename(dir, &destination)?;
            *staging = None;
            super::sync_directory(destination.parent().expect("a destination has a parent"));
        }
        // Its files are verified again: a server's failure to use them no longer stands. When the
        // files were kept, a failure found after the job was asked for is newer than what it
        // verified (a check or a verification does not try the server), and it stays.
        state.damaged.remove(&entry.id);
        self.unreadable.lock().unwrap().clear(&entry.id, (!replaced).then_some(asked));
        if let Some(job) = state.job(&entry.id).filter(|j| j.job_id == job_id) {
            job.received_bytes = job.total_bytes;
            if action == Action::Verify {
                // Only said: the files match, and nothing waits to be applied.
                job.phase = "verified";
            } else {
                job.phase = "ready";
                job.paths = entry.artifacts.iter().map(|a| (a.role.clone(), destination.join(&a.filename).to_string_lossy().into_owned())).collect();
            }
        }
        Ok(())
    }
}

/// The kinds of model as the catalog's answer sends them (`catalog::KINDS`, #1579):
/// `{id, speech, user_files: [{role, suffix}], pathless}`, in the targets' order.
fn kinds() -> Vec<Json> {
    catalog::KINDS
        .iter()
        .map(|kind| {
            let files: Vec<Json> = kind.user_files.iter().map(|(role, suffix)| Object::new().with("role", *role).with("suffix", *suffix).into()).collect();
            Object::new().with("id", kind.id).with("speech", kind.speech).with("user_files", files).with("pathless", kind.pathless).into()
        })
        .collect()
}

/// The restrictions a start request acknowledges: a list of distinct known kinds, or `None`.
fn acknowledgement(value: &serde_json::Value) -> Option<Vec<&'static str>> {
    let mut kinds = Vec::new();
    for item in value.as_array()? {
        let kind = catalog::RESTRICTIONS.into_iter().find(|k| item.as_str() == Some(*k))?;
        if kinds.contains(&kind) {
            return None;
        }
        kinds.push(kind);
    }
    Some(kinds)
}

/// A check that found the published files changed or gone, rather than one that could not run.
fn is_damage(error: &Error) -> bool {
    match error {
        Error::Code(code) => ["size_mismatch", "hash_mismatch"].contains(code),
        Error::Io(io) => io.kind() == io::ErrorKind::NotFound,
        Error::Other(_) => false,
    }
}

fn failure_code(error: &Error) -> &'static str {
    match error {
        Error::Code(code) if KNOWN.contains(code) => code,
        Error::Io(io) if is_disk_full(io) => "insufficient_space",
        _ => "download_failed",
    }
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
