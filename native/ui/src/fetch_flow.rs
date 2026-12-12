//! What the model downloads and the runtime setups do alike: read a catalog once and a state
//! while something runs, send one start or stop at a time, and ask for consent in a review.
//!
//! Both keep the same rules (`model_downloads`, `runtime_setup`): nothing is fetched before the
//! review's Start, an older state never takes the place of a newer one, and a request the core
//! has not answered in time is said to be unconfirmed while its answer is still waited for.

use std::time::{Duration, Instant};

use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{SegalTheme, focus_when_shown};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestId, RequestSlot, endpoint};

/// How often the state is read while something runs or a request waits.
pub const POLL_EVERY: Duration = Duration::from_millis(750);
/// How long a request waits for its answer before it is said to be unconfirmed.
pub const REQUEST_WAIT: Duration = Duration::from_secs(10);
/// The refusal said of a request the core has not answered in time.
pub(crate) const UNCONFIRMED: &str = "request_unconfirmed";

/// What came from the core since the last frame.
#[derive(Default)]
pub(crate) struct Answers {
    pub catalog: Option<Value>,
    /// The states to take, oldest first: only those newer than every state taken before.
    pub states: Vec<Value>,
    /// The start or the stop was answered and accepted.
    pub accepted: Option<RequestId>,
    pub late_results: Vec<(RequestId, Option<String>)>,
    /// The start or the stop was refused: the core's code, or none where it gave none.
    pub refused: Option<Option<String>>,
    /// The start or the stop has just waited [`REQUEST_WAIT`] without an answer.
    pub unconfirmed: bool,
}

#[derive(Default, Debug, PartialEq)]
enum Catalog {
    #[default]
    Initial,
    Loading,
    Failed,
    Loaded,
}

/// The reads and the one request of a list of things to fetch.
#[derive(Default)]
pub(crate) struct Fetch {
    catalog_read: RequestSlot,
    catalog: Catalog,
    state_read: RequestSlot,
    state_asked: Option<Instant>,
    // Refresh requests can reset state_asked without extending an in-flight read.
    state_sent: Option<Instant>,
    missed_reads: u8,
    progress_paused: bool,
    /// The newest state taken, by the core's number for it.
    observation: Option<u128>,
    /// The start or the stop on its way, and when it was sent.
    request: RequestSlot,
    request_sent: Option<(Instant, RequestId)>,
    resumable_start: bool,
    // Late replies refresh the list but cannot authorize an automatic apply.
    late: Vec<(RequestId, RequestSlot)>,
    // Only the command reply identifies the job we asked for. A newer state read
    // may already show another job for the same model.
    accepted_job: Option<String>,
    requested_model: Option<String>,
    was_ready: bool,
}

impl Fetch {
    /// Whether a start or a stop waits for its answer.
    pub fn is_pending(&self) -> bool {
        self.request.is_pending()
    }

    // Release the controls while retaining the original request for a late reply.
    // Runtime installation keeps its own existing wait policy.
    pub fn expire_model_command(&mut self, now: Instant, pending: impl FnOnce(RequestId) -> bool) -> Option<RequestId> {
        let (sent, id) = self.request_sent?;
        // Queued checks are classified by their receipt time in take().
        if now.saturating_duration_since(sent) < REQUEST_WAIT || !pending(id) {
            return None;
        }
        self.request_sent = None;
        self.requested_model = None;
        self.late.push((id, std::mem::take(&mut self.request)));
        self.read_state_again();
        Some(id)
    }

    /// A reviewed download or its companion VAD check can resume after a timeout.
    pub fn take_expired_start(&mut self) -> Option<RequestSlot> {
        if self.resumable_start { self.late.pop().map(|(_, slot)| slot) } else { None }
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.request_sent.map(|(sent, _)| REQUEST_WAIT.saturating_sub(now.saturating_duration_since(sent)))
    }

    pub fn awaiting_late_reply(&self) -> bool {
        !self.late.is_empty()
    }

    /// Whether `state` is newer than every state taken before, by the core's number for it. A
    /// read that set out before a start may arrive after the start's own answer, and would take
    /// the job away. A state without a number is taken.
    pub fn is_newer(&mut self, state: &Value) -> bool {
        let observation = state.get("observation_id").and_then(Value::as_str).and_then(|id| id.parse::<u128>().ok());
        if let (Some(seen), Some(new)) = (self.observation, observation)
            && new < seen
        {
            return false;
        }
        // A command reply can report a new job in the frame a progress read expires.
        self.missed_reads = 0;
        self.progress_paused = false;
        if observation.is_some() {
            self.observation = observation;
        }
        true
    }

    /// Takes the answers that came. A catalog that may have changed (a refusal) is read again.
    pub fn take(&mut self, link: &CoreLink, now: Instant) -> Answers {
        let mut answers = Answers::default();
        if let Some(reply) = self.catalog_read.poll(link) {
            answers.catalog = self.catalog_result(reply.outcome);
        }
        let mut states = Vec::new();
        if let Some(reply) = self.state_read.poll(link) {
            self.state_sent = None;
            match reply.outcome {
                Ok(state) => states.push(state),
                Err(_) => self.missed_state(),
            }
        } else {
            self.expire_state(now);
        }
        self.late.retain_mut(|(_, slot)| {
            if let Some(reply) = slot.poll(link) {
                let error = match reply.outcome {
                    Ok(state) => {
                        states.push(state);
                        None
                    }
                    Err(error) => Some(error.error_code().unwrap_or("download_failed").to_owned()),
                };
                answers.late_results.push((reply.id, error));
            }
            slot.is_pending()
        });
        if let Some((received, reply)) = self.request.poll_timed(link) {
            let sent = self.request_sent.take();
            match reply.outcome {
                Ok(state) if !self.resumable_start && reply.endpoint == "/run/check_model_download"
                    && sent.is_some_and(|(at, _)| received.saturating_duration_since(at) >= REQUEST_WAIT) =>
                {
                    // A late standalone check can update the catalog, but cannot authorize a save.
                    self.requested_model = None;
                    answers.refused = Some(Some("model_check_timeout".into()));
                    states.push(state);
                }
                Ok(state) => {
                    self.accepted_job = self.requested_model.take().and_then(|id| {
                        state.get("jobs")?.get(id)?.get("job_id")?.as_str().map(str::to_owned)
                    });
                    answers.accepted = Some(reply.id);
                    states.push(state);
                }
                Err(error) => {
                    answers.refused = Some(error.error_code().map(str::to_owned));
                    // The next review shows the catalog as it is now.
                    self.catalog = Catalog::Initial;
                }
            }
        }
        answers.states = states.into_iter().filter(|state| self.is_newer(state)).collect();
        if self.request_sent.is_some_and(|(sent, _)| now.saturating_duration_since(sent) >= REQUEST_WAIT) {
            self.request_sent = None;
            answers.unconfirmed = true;
        }
        answers
    }

    pub fn should_read_progress(&self, busy: bool) -> bool {
        !self.progress_paused && (self.state_asked.is_none() || busy)
    }

    fn expire_state(&mut self, now: Instant) {
        if self.state_sent.is_some_and(|sent| now.saturating_duration_since(sent) >= REQUEST_WAIT) {
            self.state_read.cancel();
            self.missed_state();
        }
    }

    #[cfg(test)]
    pub(crate) fn miss_both_progress_reads(&mut self) {
        self.missed_state();
        self.missed_state();
        assert!(self.progress_unavailable());
    }

    fn missed_state(&mut self) {
        self.state_sent = None;
        self.missed_reads = self.missed_reads.saturating_add(1);
        if self.missed_reads == 1 {
            self.read_state_again();
        }
    }

    pub fn progress_unavailable(&mut self) -> bool {
        if self.missed_reads < 2 { return false; }
        self.missed_reads = 0;
        self.progress_paused = true;
        true
    }

    /// Reads the catalog once, and the state at first and then while `busy`. Returns how long
    /// until the next read is due, or none while nothing runs.
    pub fn ask(&mut self, link: &CoreLink, now: Instant, catalog: &str, state: &str, busy: bool) -> Option<Duration> {
        if self.catalog == Catalog::Initial {
            self.catalog = Catalog::Loading;
            self.catalog_read.send(link, &endpoint::get_data(catalog), None);
        }
        if self.progress_paused { return None; }
        let due = self.state_asked.is_none_or(|asked| now.saturating_duration_since(asked) >= POLL_EVERY);
        if self.should_read_progress(busy) && due && !self.state_read.is_pending() {
            self.state_asked = Some(now);
            self.state_sent = Some(now);
            self.state_read.send(link, &endpoint::get_data(state), None);
        }
        // A read on its way is not sent again: its answer wakes the screen, so until then no
        // frame is asked for sooner than the next read would be.
        let wait = if self.state_read.is_pending() && due {
            POLL_EVERY
        } else {
            self.state_asked.map_or(Duration::ZERO, |asked| (asked + POLL_EVERY).saturating_duration_since(now))
        };
        let timeout = self.state_sent.map(|sent| REQUEST_WAIT.saturating_sub(now.saturating_duration_since(sent)));
        if busy { Some(wait.min(timeout.unwrap_or(wait))) } else { timeout }
    }

    fn catalog_result(&mut self, result: Result<Value, crate::core_link::CoreError>) -> Option<Value> {
        self.catalog = if result.is_ok() { Catalog::Loaded } else { Catalog::Failed };
        result.ok()
    }

    pub fn catalog_answered(&self) -> bool {
        matches!(self.catalog, Catalog::Failed | Catalog::Loaded)
    }

    fn retry_catalog(&mut self) {
        if self.catalog == Catalog::Failed {
            self.catalog = Catalog::Initial;
        }
    }

    pub fn show_missing(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, ready: bool, stops: &mut dyn FnMut(&cpui::Response), words: [astarot_i18n::Key; 3]) {
        use segal_cpui::{ReadoutTone, status_readout};
        let [loading, failed, empty] = words;
        if self.catalog == Catalog::Failed {
            status_readout(ui, theme, ReadoutTone::Failed, &failed.to_string());
            let retry = ui.button(astarot_i18n::keys::model_downloads::CATALOG_RETRY.to_string()).disabled(!ready).response();
            if ready {
                stops(&retry);
                if retry.clicked() {
                    self.retry_catalog();
                    ui.request_repaint();
                }
            }
        } else {
            let message = if self.catalog == Catalog::Loaded { empty } else { loading };
            ui.text(message.to_string()).text_size(theme.typography.description).text_color(theme.palette.secondary_text);
        }
    }

    /// Reads the state again at the next look: a screen that is shown again may have missed a
    /// download made from another screen.
    pub fn read_state_again(&mut self) {
        self.progress_paused = false;
        self.state_asked = None;
    }

    /// Sends a start or a stop (`/run/<name>`).
    pub fn send(&mut self, link: &CoreLink, name: &str, request: &Value, now: Instant) -> RequestId {
        self.resumable_start = name == "start_model_download";
        self.accepted_job = None;
        self.requested_model = request.get("id").and_then(Value::as_str).map(str::to_owned);
        let id = self.request.send(link, &endpoint::run(name), Some(request));
        self.request_sent = Some((now, id));
        id
    }

    /// The ASR review also covered this local check. Standalone checks still expire.
    pub fn check_companion_vad(&mut self, link: &CoreLink, request: &Value, now: Instant) {
        self.send(link, "check_model_download", request, now);
        self.resumable_start = true;
    }

    pub fn tracks_request(&self, id: RequestId) -> bool {
        self.request_sent.is_some_and(|(_, request)| request == id)
            || self.late.iter().any(|(request, _)| *request == id)
    }

    pub fn accepted_job(&self) -> Option<&str> {
        self.accepted_job.as_deref()
    }

    /// Stops the job `job_id` of `id` (`/run/<name>`).
    pub fn cancel(&mut self, link: &CoreLink, name: &str, id: &str, job_id: &str, now: Instant) {
        self.send(link, name, &json!({ "id": id, "job_id": job_id }), now);
    }
}

/// A list of things to fetch, as far as the models and the runtimes are alike.
pub(crate) trait Fetched: Default {
    /// The names of the catalog's and the state's reads (`/get/data/<name>`).
    const CATALOG: &'static str;
    const STATE: &'static str;
    /// The code said of a refusal the core gave no code for.
    const FAILED: &'static str;
    /// The dialog of the review.
    const DIALOG: &'static str;
    type Review;

    fn fetch(&mut self) -> &mut Fetch;
    fn review(&mut self) -> &mut Option<Self::Review>;
    fn is_busy(&self) -> bool;
    fn take_catalog(&mut self, catalog: &Value);
    fn apply_state(&mut self, state: &Value);
    /// The start or the stop was refused, or is unconfirmed ([`UNCONFIRMED`]).
    fn refused(&mut self, code: String);
    /// The start or the stop was accepted: it is no longer unconfirmed.
    fn accepted(&mut self, request: RequestId);
    fn open_review(&mut self, ui: &mut Ui<'_>, id: &str);
    fn start_reviewed(&mut self, link: &CoreLink, now: Instant) -> bool;
    fn cancel(&mut self, link: &CoreLink, id: &str, now: Instant) -> bool;
    fn show_review(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant);
}

/// Makes a list [`Fetched`] from its own methods of the same names, its `fetch` and its `review`.
macro_rules! fetched {
    ($list:ty, $review:ty, $catalog:literal, $state:literal, $failed:literal, $dialog:expr) => {
        impl $crate::fetch_flow::Fetched for $list {
            const CATALOG: &'static str = $catalog;
            const STATE: &'static str = $state;
            const FAILED: &'static str = $failed;
            const DIALOG: &'static str = $dialog;
            type Review = $review;

            fn fetch(&mut self) -> &mut $crate::fetch_flow::Fetch {
                &mut self.fetch
            }
            fn review(&mut self) -> &mut Option<$review> {
                &mut self.review
            }
            fn is_busy(&self) -> bool {
                <$list>::is_busy(self)
            }
            fn take_catalog(&mut self, catalog: &serde_json::Value) {
                <$list>::take_catalog(self, catalog);
            }
            fn apply_state(&mut self, state: &serde_json::Value) {
                <$list>::apply_state(self, state);
            }
            fn refused(&mut self, code: String) {
                <$list>::refused(self, code);
            }
            fn accepted(&mut self, request: $crate::core_link::RequestId) {
                <$list>::accepted(self, request);
            }
            fn open_review(&mut self, ui: &mut cpui::Ui<'_>, id: &str) {
                <$list>::open_review(self, ui, id);
            }
            fn start_reviewed(&mut self, link: &$crate::core_link::CoreLink, now: std::time::Instant) -> bool {
                <$list>::start_reviewed(self, link, now)
            }
            fn cancel(&mut self, link: &$crate::core_link::CoreLink, id: &str, now: std::time::Instant) -> bool {
                <$list>::cancel(self, link, id, now)
            }
            fn show_review(
                &mut self,
                ui: &mut cpui::Ui<'_>,
                theme: &segal_cpui::SegalTheme,
                link: Option<&$crate::core_link::CoreLink>,
                urls: &dyn astarot_platform::UrlOpener,
                now: std::time::Instant,
            ) {
                <$list>::show_review(self, ui, theme, link, urls, now);
            }
        }
    };
}
pub(crate) use fetched;

/// Once a frame while the list is shown: reads the catalog once and the state while something
/// runs, and takes the answers. Starts nothing. A core that came or went starts the list anew.
/// Returns how long until the next read is due, or none while nothing runs.
pub(crate) fn poll<T: Fetched>(list: &mut T, link: &CoreLink, now: Instant) -> Option<Duration> {
    poll_while(list, link, now, |list| list.is_busy(), |list| *list = T::default(), |_, _, _| {})
}

/// Capture interrupted work at the same transition that clears the list.
pub(crate) fn sync_ready<T: Fetched>(list: &mut T, ready: bool, reset: impl FnOnce(&mut T)) {
    if ready != list.fetch().was_ready {
        reset(list);
        list.fetch().was_ready = ready;
    }
}

/// Reading progress can outlive the timeout that releases a page's controls.
pub(crate) fn poll_while<T: Fetched>(
    list: &mut T, link: &CoreLink, now: Instant, keep_reading: impl FnOnce(&mut T) -> bool, reset: impl FnOnce(&mut T),
    mut late_reply: impl FnMut(&mut T, RequestId, Option<String>),
) -> Option<Duration> {
    let ready = link.is_ready();
    sync_ready(list, ready, reset);
    if !ready {
        return None;
    }
    let answers = list.fetch().take(link, now);
    if let Some(catalog) = &answers.catalog {
        list.take_catalog(catalog);
    }
    for state in &answers.states {
        list.apply_state(state);
    }
    for (id, error) in answers.late_results {
        late_reply(list, id, error);
    }
    if let Some(code) = answers.refused {
        list.refused(code.unwrap_or_else(|| T::FAILED.to_owned()));
    } else if answers.unconfirmed {
        list.refused(UNCONFIRMED.to_owned());
    } else if let Some(request) = answers.accepted {
        list.accepted(request);
    }
    let busy = keep_reading(list);
    list.fetch().ask(link, now, T::CATALOG, T::STATE, busy)
}

/// Takes a catalog and a state as given, the state unless a newer one was taken already: for a
/// screen drawn without a core.
pub(crate) fn given<T: Fetched>(list: &mut T, catalog: &Value, state: &Value) {
    list.take_catalog(catalog);
    list.fetch().catalog = Catalog::Loaded;
    if list.fetch().is_newer(state) {
        list.apply_state(state);
    }
}

/// What follows the rows of a list: the review a row's button asked for is opened, the stop a
/// row's button asked for is sent, and the review is drawn while one is open.
pub(crate) fn after_rows<T: Fetched>(
    list: &mut T,
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    link: Option<&CoreLink>,
    urls: &dyn UrlOpener,
    now: Instant,
    (review, cancel): (Option<String>, Option<String>),
) {
    if let Some(id) = review {
        list.open_review(ui, &id);
    }
    if let (Some(id), Some(link)) = (cancel, link) {
        list.cancel(link, &id, now);
    }
    list.show_review(ui, theme, link, urls, now);
}

/// What follows a frame of a review: it is kept, dropped by Back, or started. A start that was
/// sent closes the review; one that was not leaves it open.
pub(crate) fn end_review<T: Fetched>(list: &mut T, ui: &mut Ui<'_>, review: T::Review, (back, start): (bool, bool), link: Option<&CoreLink>, now: Instant) {
    *list.review() = Some(review);
    if back {
        *list.review() = None;
        ui.close_dialog(T::DIALOG);
    } else if start
        && let Some(link) = link
        && list.start_reviewed(link, now)
    {
        ui.close_dialog(T::DIALOG);
    }
}

/// The review of a dialog for this frame: none, and the dialog closed, when there is nothing to
/// review; none, and the review dropped, when the dialog was closed by Escape or a press
/// outside, since the review is over then and what was ticked with it.
pub(crate) fn review_in<R>(ui: &mut Ui<'_>, dialog: &str, review: &mut Option<R>) -> Option<R> {
    if !ui.is_dialog_open(dialog) {
        *review = None;
        return None;
    }
    let taken = review.take();
    if taken.is_none() {
        ui.close_dialog(dialog);
    }
    taken
}

/// The two buttons that end a review: Back, and Start once everything is agreed to. Back has
/// the keyboard when the review opens, so that Enter starts nothing. Returns what was pressed.
pub(crate) fn review_buttons(ui: &mut Ui<'_>, gap: f32, back: &str, start: &str, agreed: bool, busy: bool) -> (bool, bool) {
    let mut pressed = (false, false);
    ui.row().w_fill().gap(gap).justify_end().children(|ui| {
        let back_button = ui.button(back).outline().response();
        focus_when_shown(ui, &back_button);
        pressed.0 = back_button.clicked();
        pressed.1 = ui.button(start).primary().disabled(!agreed || busy).clicked() && agreed;
    });
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_and_a_check_have_independent_deadlines() {
        let now = Instant::now();
        let mut check = Fetch { request_sent: Some((now, RequestId::for_test(1))), requested_model: Some("voice".into()), ..Fetch::default() };
        let mut cancel = Fetch { request_sent: Some((now + Duration::from_secs(2), RequestId::for_test(2))), ..Fetch::default() };
        assert!(check.expire_model_command(now + REQUEST_WAIT, |_| false).is_none());
        assert!(!check.awaiting_late_reply());
        assert_eq!(check.expire_model_command(now + REQUEST_WAIT, |_| true), Some(RequestId::for_test(1)));
        assert!(cancel.expire_model_command(now + REQUEST_WAIT, |_| true).is_none());
        assert!(check.requested_model.is_none());
        assert!(check.awaiting_late_reply());
        assert!(check.tracks_request(RequestId::for_test(1)));
        assert!(!check.tracks_request(RequestId::for_test(2)));
        assert_eq!(cancel.expire_model_command(now + REQUEST_WAIT + Duration::from_secs(2), |_| true), Some(RequestId::for_test(2)));
        assert!(cancel.expire_model_command(now + REQUEST_WAIT + Duration::from_secs(3), |_| true).is_none());
    }

    #[test]
    fn an_older_state_is_not_taken_after_a_newer_one() {
        let mut fetch = Fetch::default();
        let state = |id: &str| json!({ "observation_id": id });
        assert!(fetch.is_newer(&state("5")));
        assert!(!fetch.is_newer(&state("4")), "the read that set out before the start");
        assert!(fetch.is_newer(&state("5")), "the same state again changes nothing, and is taken");
        assert!(fetch.is_newer(&state("6")));
        assert!(fetch.is_newer(&json!({})), "a state without a number is taken");
        assert!(!fetch.is_newer(&state("5")));
    }

    #[test]
    fn a_missing_progress_reply_allows_one_new_read_then_reports_failure() {
        let now = Instant::now();
        let mut fetch = Fetch { state_sent: Some(now), state_asked: Some(now), ..Fetch::default() };
        fetch.expire_state(now + REQUEST_WAIT);
        assert!(fetch.state_asked.is_none());
        assert!(!fetch.progress_unavailable());
        fetch.state_sent = Some(now + REQUEST_WAIT);
        fetch.read_state_again();
        fetch.expire_state(now + REQUEST_WAIT * 2);
        assert!(fetch.progress_unavailable());
        assert!(!fetch.should_read_progress(true), "no third read while the job is still active");
        assert!(!fetch.progress_unavailable());
        assert!(!fetch.should_read_progress(true));
        fetch.read_state_again();
        assert!(fetch.should_read_progress(false));
    }

    #[test]
    fn a_fresh_check_reply_supersedes_a_progress_timeout_in_the_same_frame() {
        let mut fetch = Fetch { missed_reads: 2, observation: Some(3), ..Fetch::default() };
        assert!(!fetch.is_newer(&json!({"observation_id":"2"})));
        assert_eq!(fetch.missed_reads, 2);
        let check = json!({"observation_id":"4", "jobs":{"voice":{"job_id":"new","phase":"verifying"}}});
        assert!(fetch.is_newer(&check));
        assert!(!fetch.progress_unavailable());
    }

    #[test]
    fn a_catalog_failure_offers_keyboard_retry_in_both_languages() {
        use astarot_i18n::keys::{model_downloads as model, vc_runtime as runtime};
        use cpui::{App, Context, Key, Offscreen, accesskit::Role};

        struct List(Fetch, [astarot_i18n::Key; 3]);
        impl App for List {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().children(|ui| {
                    self.0.show_missing(ui, &SegalTheme::dark_studio(), true, &mut |_| {}, self.1);
                });
            }
        }
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for words in [
                [model::LOADING, model::CATALOG_ERROR, model::CATALOG_EMPTY],
                [runtime::LOADING_LIST, runtime::CATALOG_ERROR, runtime::CATALOG_EMPTY],
            ] {
                let mut list = List(Fetch { catalog: Catalog::Failed, ..Fetch::default() }, words);
                let mut target = Offscreen::new(480.0, 260.0, 1.0).expect("offscreen");
                let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
                ctx.set_window_focused(true);
                let _ = ctx.frame(&mut target, &mut list);
                let tree = ctx.accessibility();
                for (role, key) in [(Role::Status, words[1]), (Role::Button, model::CATALOG_RETRY)] {
                    assert!(tree.nodes.iter().any(|(_, n)| n.role() == role && n.label() == Some(key.to_string().as_str())));
                }
                ctx.input.push_key(Key::Tab);
                let _ = ctx.frame(&mut target, &mut list);
                ctx.input.push_key(Key::Enter);
                let _ = ctx.frame(&mut target, &mut list);
                assert_eq!(list.0.catalog, Catalog::Initial);
                let _ = ctx.frame(&mut target, &mut list);
                assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(words[0].to_string().as_str())));
                list.0.catalog = Catalog::Loaded;
                let _ = ctx.frame(&mut target, &mut list);
                assert!(ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(words[2].to_string().as_str())));
            }
        }
    }

    #[test]
    fn retry_only_resets_a_failed_catalog_and_empty_success_finishes_loading() {
        let now = Instant::now();
        let mut fetch = Fetch { catalog: Catalog::Loading, state_asked: Some(now), observation: Some(9), ..Fetch::default() };
        fetch.retry_catalog();
        assert_eq!(fetch.catalog, Catalog::Loading);
        assert!(fetch.catalog_result(Err(crate::core_link::CoreError::RunEnded { exit_code: 1 })).is_none());
        assert_eq!(fetch.catalog, Catalog::Failed);
        assert!(fetch.catalog_answered());
        fetch.retry_catalog();
        assert_eq!(fetch.catalog, Catalog::Initial);
        assert_eq!(fetch.state_asked, Some(now));
        assert_eq!(fetch.observation, Some(9));
        assert!(!fetch.is_pending());
        for empty in [json!({"models":[]}), json!({"runtimes":[]})] {
            assert_eq!(fetch.catalog_result(Ok(empty.clone())), Some(empty));
            fetch.retry_catalog();
            assert_eq!(fetch.catalog, Catalog::Loaded);
        }
    }
}
