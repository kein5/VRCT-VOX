//! Setting up a runtime: the review that shows what is fetched and asks for consent, and the
//! setup it starts.
//!
//! A runtime is the software a feature runs on (ONNX Runtime with a GPU's libraries, llama.cpp's
//! server, VOICEVOX CORE). Like a model it is fetched only after its license terms, size and
//! location were shown and the user agreed (`AGENTS.md`, "User actions and consent"). The rules
//! are the shipping app's (`VcRuntimeSetup.tsx`, `useVcRuntimes.ts`):
//!
//! - The review says what is fetched and under which terms, how much is transferred and how
//!   much free space it needs, what it connects to, where it is saved, and that fetching starts
//!   nothing else.
//! - It starts only once the consent is ticked. The consent is for one review: the box is
//!   cleared each time the review opens, and it is recorded nowhere. It is given for the version
//!   that was shown; the core refuses a start with another one.
//! - Nothing here starts a setup but the review's Start. Drawing the list only reads the catalog
//!   and the state.
//! - A setup can be stopped while it runs. One that failed or was stopped says why, and goes on
//!   through a new review, which skips the steps already done.
//!
//! A runtime that is set up is used by its feature. Choosing it there is that feature's page's
//! step and is not done here.

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use astarot_i18n::keys::model_downloads as model_text;
use astarot_i18n::keys::vc_runtime as text;
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::{FontWeight, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, progress, separator, status_readout};
use serde_json::{Value, json};

use crate::core_link::CoreLink;
use crate::fetch_flow::{self, Fetch, UNCONFIRMED, review_buttons, review_in};
use crate::model_downloads::{file_size, links};

const REVIEW_DIALOG: &str = "runtime-setup-review";

/// The key of a runtime's own words where it has some (`<key>_<notice>`), else the common one.
fn words_for(key: &str, notice: &str) -> Option<Key> {
    Key::find(&format!("vc_runtime.{key}_{notice}"))
        .or_else(|| Key::find(&format!("vc_runtime.{key}")))
        .filter(|key| key.variables().is_empty())
}

/// A refusal or a failure in words: the runtime's own for its code, the code's common ones, or
/// the code itself for one this screen does not know.
pub fn error_words(code: &str, notice: &str) -> String {
    Key::find(&format!("vc_runtime.errors.{code}_{notice}"))
        .or_else(|| Key::find(&format!("vc_runtime.errors.{code}")))
        .filter(|key| key.variables().is_empty())
        .map_or_else(|| code.to_owned(), |key| key.to_string())
}

fn text_of(value: &Value, name: &str) -> String {
    value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// One runtime of the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    pub id: String,
    pub name: String,
    /// The digest of what is fetched: the consent is given for it.
    pub version: String,
    pub license: String,
    /// The pages of the terms and licenses.
    pub licenses: Vec<String>,
    /// Which words describe it (`vc_runtime.notice_<notice>`).
    pub notice: String,
    pub download_bytes: u64,
    pub disk_bytes: u64,
    pub destination: String,
}

impl Runtime {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            id: value.get("id")?.as_str()?.to_owned(),
            name: text_of(value, "name"),
            version: value.get("version")?.as_str()?.to_owned(),
            license: text_of(value, "license"),
            licenses: value
                .get("licenses")
                .and_then(Value::as_array)
                .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default(),
            notice: text_of(value, "notice"),
            download_bytes: value.get("download_bytes").and_then(Value::as_u64).unwrap_or(0),
            disk_bytes: value.get("disk_bytes").and_then(Value::as_u64).unwrap_or(0),
            destination: text_of(value, "destination"),
        })
    }

    /// How much is transferred and how much free space it needs.
    pub fn size_words(&self) -> String {
        tr!(text::SIZE, download = file_size(self.download_bytes), disk = file_size(self.disk_bytes)).to_string()
    }
}

/// What the start of a setup sends: the runtime, the consent, and the version the user saw.
pub fn start_request(runtime: &Runtime, version: &str) -> Value {
    json!({ "id": runtime.id, "consent": true, "version": version })
}

/// A setup that runs or ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub job_id: String,
    pub phase: String,
    pub step: u64,
    pub steps: u64,
    pub warning_code: Option<String>,
    pub error_code: Option<String>,
}

impl Job {
    fn parse(value: &Value) -> Option<Self> {
        let code = |name: &str| value.get(name).and_then(Value::as_str).filter(|code| !code.is_empty()).map(str::to_owned);
        Some(Self {
            job_id: value.get("job_id")?.as_str()?.to_owned(),
            phase: text_of(value, "phase"),
            step: value.get("step").and_then(Value::as_u64).unwrap_or(0),
            steps: value.get("steps").and_then(Value::as_u64).unwrap_or(0),
            warning_code: code("warning_code"),
            error_code: code("error_code"),
        })
    }

    /// Whether it still runs, so it can be stopped and its state is read again.
    pub fn is_active(&self) -> bool {
        matches!(self.phase.as_str(), "queued" | "tools" | "python" | "packages" | "engine" | "libraries" | "assets" | "verifying" | "cancelling")
    }

    /// Whether it ended without the runtime ready: its review then goes on where it stopped.
    pub fn can_resume(&self) -> bool {
        matches!(self.phase.as_str(), "failed" | "cancelled")
    }

    /// The phase in words.
    pub fn words(&self, notice: &str) -> String {
        words_for(&format!("phase_{}", self.phase), notice).map_or_else(|| self.phase.clone(), |key| key.to_string())
    }

    /// How far the setup is, from 0 to 1, while its steps are known.
    pub fn fraction(&self) -> Option<f64> {
        (self.steps > 0).then(|| (self.step as f64 / self.steps as f64).clamp(0.0, 1.0))
    }

    fn tone(&self) -> ReadoutTone {
        match self.phase.as_str() {
            "ready" => ReadoutTone::Active,
            "failed" => ReadoutTone::Failed,
            "restart_required" => ReadoutTone::Warning,
            _ => ReadoutTone::Info,
        }
    }
}

/// The review that is open: the runtime, the version it was opened with, and the consent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Review {
    runtime: String,
    version: String,
    consent: bool,
    /// A link that could not be opened, shown to be copied.
    link_error: Option<String>,
}

/// The runtime setups over a [`CoreLink`]: the catalog, the state, the review and its start.
#[derive(Default)]
pub struct RuntimeSetup {
    runtimes: Vec<Runtime>,
    jobs: HashMap<String, Job>,
    installed: BTreeSet<String>,
    /// The reads, and the start or the stop on its way.
    fetch: Fetch,
    /// The runtime the start or the stop on its way is about.
    asked_of: Option<String>,
    review: Option<Review>,
    /// What the core refused of the last start or stop: its code, and the runtime's words.
    refusal: Option<(String, String)>,
}

impl RuntimeSetup {
    pub fn new() -> Self {
        Self::default()
    }

    /// The catalog's runtimes, in its order.
    pub fn runtimes(&self) -> &[Runtime] {
        &self.runtimes
    }

    pub fn job(&self, id: &str) -> Option<&Job> {
        self.jobs.get(id)
    }

    /// Whether the runtime is set up on this PC.
    pub fn is_installed(&self, id: &str) -> bool {
        self.installed.contains(id)
    }

    /// Whether a start or a stop waits for its answer, or a setup runs.
    pub fn is_busy(&self) -> bool {
        self.fetch.is_pending() || self.jobs.values().any(Job::is_active)
    }

    /// Whether a runtime fetched during this run waits for ASTAROT to start again before it can
    /// take effect.
    pub fn waits_for_restart(&self) -> bool {
        self.jobs.values().any(|job| job.phase == "restart_required")
    }

    /// The runtime whose review is open.
    pub fn reviewed(&self) -> Option<&str> {
        self.review.as_ref().map(|review| review.runtime.as_str())
    }

    /// What the core refused of the last start or stop, in words.
    pub fn refusal(&self) -> Option<String> {
        self.refusal.as_ref().map(|(code, notice)| match code.as_str() {
            // The two refusals the runtimes share with the models, in the models' words.
            UNCONFIRMED | "consent_required" => crate::model_downloads::error_words(code),
            _ => error_words(code, notice),
        })
    }

    /// Once a frame for the settings top bar and the list: reads what is due and takes the answers
    /// ([`fetch_flow::poll`]). Starts nothing.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        fetch_flow::poll(self, link, now)
    }

    /// The start or the stop was refused, or is unconfirmed: kept with the words of the runtime
    /// it was about.
    fn refused(&mut self, code: String) {
        let notice = self.notice_of(self.asked_of.as_deref().unwrap_or_default());
        self.refusal = Some((code, notice));
    }

    /// The start or the stop was accepted: it is no longer unconfirmed.
    fn accepted(&mut self, _request: crate::core_link::RequestId) {
        if self.refusal.as_ref().is_some_and(|(code, _)| code == UNCONFIRMED) {
            self.refusal = None;
        }
    }

    fn notice_of(&self, id: &str) -> String {
        self.runtimes.iter().find(|runtime| runtime.id == id).map(|runtime| runtime.notice.clone()).unwrap_or_default()
    }

    fn take_catalog(&mut self, catalog: &Value) {
        self.runtimes = catalog
            .get("runtimes")
            .and_then(Value::as_array)
            .map(|runtimes| runtimes.iter().filter_map(Runtime::parse).collect())
            .unwrap_or_default();
    }

    fn apply_state(&mut self, state: &Value) {
        if let Some(jobs) = state.get("jobs").and_then(Value::as_object) {
            self.jobs = jobs.iter().filter_map(|(id, job)| Some((id.clone(), Job::parse(job)?))).collect();
        }
        if let Some(installed) = state.get("installed").and_then(Value::as_object) {
            self.installed = installed.keys().cloned().collect();
        }
    }

    /// Opens the review of a runtime, with the consent not ticked.
    pub fn open_review(&mut self, ui: &mut Ui<'_>, id: &str) {
        if self.review_of(id) {
            ui.open_dialog(REVIEW_DIALOG);
        }
    }

    fn review_of(&mut self, id: &str) -> bool {
        let Some(runtime) = self.runtimes.iter().find(|runtime| runtime.id == id) else { return false };
        self.review = Some(Review { runtime: id.to_owned(), version: runtime.version.clone(), consent: false, link_error: None });
        self.refusal = None;
        true
    }

    /// The review's Start: sends the setup's start with the consent given in the review. True
    /// when it was sent, which is only with the consent ticked.
    pub fn start_reviewed(&mut self, link: &CoreLink, now: Instant) -> bool {
        let Some(review) = self.review.as_ref() else { return false };
        let Some(runtime) = self.runtimes.iter().find(|runtime| runtime.id == review.runtime) else { return false };
        if self.is_busy() || !link.is_ready() || !review.consent {
            return false;
        }
        let request = start_request(runtime, &review.version);
        self.asked_of = Some(runtime.id.clone());
        self.fetch.send(link, "start_vc_runtime_setup", &request, now);
        self.review = None;
        true
    }

    /// Stops the setup of a runtime that runs.
    pub fn cancel(&mut self, link: &CoreLink, id: &str, now: Instant) -> bool {
        let Some(job) = self.jobs.get(id).filter(|job| job.is_active() && job.phase != "cancelling") else { return false };
        self.fetch.cancel(link, "cancel_vc_runtime_setup", id, &job.job_id, now);
        self.asked_of = Some(id.to_owned());
        true
    }

    /// Takes the core's answers as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, catalog: &Value, state: &Value) {
        fetch_flow::given(self, catalog, state);
    }

    /// Opens a review without a window and sets its consent, for a test of the start without
    /// drawing. `version` stands for the version the review was opened with; none means the
    /// catalog's.
    #[doc(hidden)]
    pub fn review_for_test(&mut self, id: &str, version: Option<&str>, consent: bool) {
        if self.review_of(id)
            && let Some(review) = self.review.as_mut()
        {
            review.consent = consent;
            if let Some(version) = version {
                review.version = version.to_owned();
            }
        }
    }

    /// Draws the list of runtimes: each with its license and size, what its setup is doing, and
    /// the button that opens its review or stops its setup. Draws the review while one is open.
    /// `link` carries a press to the core; without one the list only shows.
    /// `stops` is told of each row's button that can be pressed: its host makes them stops of Tab,
    /// so that Tab also reaches the rows that have scrolled out of view.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        link: Option<&CoreLink>,
        urls: &dyn UrlOpener,
        now: Instant,
        stops: &mut dyn FnMut(&cpui::Response),
    ) {
        if self.runtimes.is_empty() {
            self.fetch.show_missing(ui, theme, link.is_some_and(CoreLink::is_ready), stops, [text::LOADING_LIST, text::CATALOG_ERROR, text::CATALOG_EMPTY]);
            return;
        }
        if let Some(refusal) = self.refusal() {
            status_readout(ui, theme, ReadoutTone::Failed, &refusal);
        }
        let busy = self.is_busy();
        let mut review = None;
        let mut cancel = None;
        for runtime in &self.runtimes {
            let job = self.jobs.get(&runtime.id);
            let style = cpui::Style::column().w_fill().gap(theme.spacing.xsmall).py(theme.spacing.small);
            let name = tr!(text::TITLE, name = &runtime.name).to_string();
            ui.container(style).children(|ui| {
                ui.text(&name).font_weight(FontWeight::SEMIBOLD);
                let facts = [runtime.license.clone(), runtime.size_words()].join(" · ");
                ui.text(facts).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                if let Some(job) = job {
                    status_readout(ui, theme, job.tone(), &job.words(&runtime.notice));
                    if job.is_active() && job.phase != "cancelling" {
                        progress(ui, theme, ReadoutTone::Info, &tr!(text::PROGRESS).to_string(), job.fraction());
                    }
                    if let Some(code) = &job.error_code {
                        status_readout(ui, theme, ReadoutTone::Failed, &error_words(code, &runtime.notice));
                    }
                    if let Some(warning) = job.warning_code.as_deref().and_then(|code| Key::find(&format!("vc_runtime.warnings.{code}"))) {
                        status_readout(ui, theme, ReadoutTone::Warning, &warning.to_string());
                    }
                } else if self.installed.contains(&runtime.id) {
                    status_readout(ui, theme, ReadoutTone::Active, &tr!(text::INSTALLED).to_string());
                }
                if job.is_some_and(Job::is_active) {
                    let cancelling = job.is_some_and(|job| job.phase == "cancelling");
                    let off = link.is_none() || cancelling;
                    let stop = ui.button(tr!(text::CANCEL)).small().outline().disabled(off).aria_label([text::CANCEL.to_string(), name.clone()].join(" · ")).response();
                    if !off {
                        stops(&stop);
                    }
                    if stop.clicked() {
                        cancel = Some(runtime.id.clone());
                    }
                } else if job.is_some_and(|job| job.phase == "restart_required") {
                    // Fetched, and waiting for the next start to take the place of the libraries in
                    // use: fetching again in this run would change nothing.
                } else if !self.installed.contains(&runtime.id) || job.is_some_and(Job::can_resume) {
                    // Opens the review only: nothing is fetched before its Start.
                    let words = if job.is_some_and(Job::can_resume) { text::RESUME } else { text::REVIEW };
                    let open = ui.button(words.to_string()).small().outline().disabled(busy).aria_label([words.to_string(), name.clone()].join(" · ")).response();
                    if !busy {
                        stops(&open);
                    }
                    if open.clicked() {
                        review = Some(runtime.id.clone());
                    }
                }
            });
            separator(ui, theme);
        }
        fetch_flow::after_rows(self, ui, theme, link, urls, now, (review, cancel));
    }

    /// The review of the runtime being reviewed, while its dialog is open.
    fn show_review(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let Some(mut review) = review_in(ui, REVIEW_DIALOG, &mut self.review) else { return };
        let Some(runtime) = self.runtimes.iter().find(|runtime| runtime.id == review.runtime).cloned() else {
            ui.close_dialog(REVIEW_DIALOG);
            return;
        };
        let busy = self.is_busy();
        let (mut back, mut start) = (false, false);
        let title = tr!(text::WARNING_TITLE).to_string();
        let small = theme.typography.description;
        dialog(ui, theme, REVIEW_DIALOG, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(tr!(text::TITLE, name = &runtime.name)).font_weight(FontWeight::SEMIBOLD);
                if let Some(notice) = words_for("notice", &runtime.notice).filter(|_| !runtime.notice.is_empty()) {
                    ui.text(notice.to_string()).text_size(small);
                }
                ui.text(runtime.size_words()).text_size(small);
                if let Some(connection) = words_for("connection_notice", &runtime.notice).filter(|_| !runtime.notice.is_empty()) {
                    ui.text(connection.to_string()).text_size(small);
                }
                if let Some(no_start) = words_for("no_start", &runtime.notice) {
                    ui.text(no_start.to_string()).text_size(small);
                }
                ui.text(tr!(model_text::LICENSE_LINKS)).text_size(small);
                links(ui, urls, &runtime.licenses, &mut review.link_error);
                if let Some(url) = &review.link_error {
                    status_readout(ui, theme, ReadoutTone::Failed, &tr!(model_text::LINK_ERROR).to_string());
                    ui.text(url).mono().text_size(small).selectable();
                }
                ui.text(tr!(model_text::DESTINATION)).text_size(small);
                ui.text(&runtime.destination).mono().text_size(small).selectable();

                ui.checkbox(&mut review.consent, tr!(text::CONSENT));
                let (back_words, start_words) = (model_text::BACK.to_string(), text::START.to_string());
                (back, start) = review_buttons(ui, theme.spacing.small, &back_words, &start_words, review.consent, busy);
            });
        });
        fetch_flow::end_review(self, ui, review, (back, start), link, now);
    }
}

fetch_flow::fetched!(RuntimeSetup, Review, "vc_runtime_catalog", "vc_runtime_state", "vc_runtime_failed", REVIEW_DIALOG);

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Value {
        json!({ "runtimes": [
            { "id": "onnxruntime-directml", "name": "ONNX Runtime (DirectML)", "version": "v1", "license": "MIT", "licenses": ["https://example.test/license"],
              "notice": "onnx_directml", "download_bytes": 30 * 1024 * 1024, "disk_bytes": 80 * 1024 * 1024, "destination": "vc_runtimes/onnxruntime-directml" },
            { "id": "broken", "name": "No version" },
        ] })
    }

    fn job(phase: &str) -> Job {
        Job { job_id: "j".into(), phase: phase.into(), step: 2, steps: 4, warning_code: None, error_code: None }
    }

    #[test]
    fn a_runtime_is_read_with_the_version_its_consent_is_for() {
        let mut setup = RuntimeSetup::new();
        setup.set_for_test(&catalog(), &json!({ "observation_id": "1", "jobs": {}, "installed": {} }));
        assert_eq!(setup.runtimes().len(), 1, "a row without a version cannot be agreed to, and is left out");
        let runtime = &setup.runtimes()[0];
        assert_eq!(start_request(runtime, &runtime.version), json!({ "id": "onnxruntime-directml", "consent": true, "version": "v1" }));
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(runtime.size_words(), "Download about 30.0 MiB · Free space needed about 0.08 GiB");
    }

    #[test]
    fn a_setup_says_its_phase_in_the_runtimes_own_words_where_it_has_some() {
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(job("libraries").words("onnx_directml"), "Fetching ONNX Runtime and DirectML");
        assert_eq!(job("libraries").words("rvc"), "Fetching ONNX Runtime and the CUDA libraries. This takes a while");
        assert_eq!(job("unheard_of").words("rvc"), "unheard_of");
        assert_eq!(job("libraries").fraction(), Some(0.5));
        assert!(job("verifying").is_active() && job("cancelling").is_active());
        assert!(!job("ready").is_active() && !job("restart_required").is_active());
        assert!(job("failed").can_resume() && job("cancelled").can_resume() && !job("ready").can_resume());
        assert_eq!(error_words("vc_runtime_libraries_failed", "voicevox"), "VOICEVOX CORE, its ONNX Runtime or the dictionary could not be fetched, or they do not match the pinned versions. Check your network and free space.");
        assert_eq!(error_words("vc_runtime_space", "voicevox"), "Not enough free space. Free some on the destination drive and start again.");
        assert_eq!(error_words("unheard_of", "rvc"), "unheard_of");
    }

    #[test]
    fn a_finished_setup_can_still_require_a_restart() {
        let mut setup = RuntimeSetup::new();
        for (id, phase) in [(1, "libraries"), (2, "restart_required"), (3, "ready")] {
            setup.set_for_test(&catalog(), &json!({
                "observation_id": id.to_string(),
                "jobs": { "onnxruntime-directml": { "job_id": "j", "phase": phase } }
            }));
            assert_eq!(setup.waits_for_restart(), phase == "restart_required", "{phase}");
        }
    }

    #[test]
    fn an_older_state_does_not_take_a_newer_one_away() {
        let mut setup = RuntimeSetup::new();
        let running = json!({ "observation_id": "5", "jobs": { "onnxruntime-directml": { "job_id": "j", "phase": "libraries", "step": 1, "steps": 4 } }, "installed": {} });
        setup.set_for_test(&catalog(), &running);
        assert!(setup.is_busy());
        setup.set_for_test(&catalog(), &json!({ "observation_id": "4", "jobs": {}, "installed": {} }));
        assert!(setup.is_busy(), "the read that set out before the start changes nothing");
        setup.set_for_test(&catalog(), &json!({ "observation_id": "6", "jobs": {}, "installed": { "onnxruntime-directml": "x" } }));
        assert!(!setup.is_busy());
        assert!(setup.is_installed("onnxruntime-directml"));
    }
}
