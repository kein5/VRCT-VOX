//! The Speech recognition page of the settings, after the start and the microphone of the voice
//! route: the engine, the models that recognize on this PC, the APIs that recognize elsewhere,
//! the filter of Whisper's results, and under "More settings" how the microphone's and the
//! speaker's speech is cut into messages.
//!
//! The rules are the shipping app's (`Transcription.tsx`, `AuthKey.tsx`, `WordFilter.tsx`), as
//! far as this screen goes:
//!
//! - The engine is chosen among the ones the core can use now. An API engine is usable once its
//!   key is saved (and, for one's own Whisper server, its address); the ones that are not are
//!   listed under the choice with what they need.
//! - A model of speech.cpp is downloaded only from its review, after the consent
//!   ([`ModelDownloads`]).
//! - An API key is typed into a field that hides it. The saved key is never shown, nor read by
//!   this page ([`key_row`]). A model of the service is chosen once a key is saved.
//! - The filter of Whisper's results is shown while a Whisper engine is chosen. A slider is
//!   saved when it is let go.
//! - The word filter: Enter or "Add" adds the words typed, split at commas; typing alone saves
//!   nothing. A word is removed with its button.
//! - The timeouts are whole seconds. A record timeout longer than the phrase timeout is refused
//!   by the core, so it is not sent.
//!
//! Showing the page asks no service, turns no microphone on and downloads nothing: it reads the
//! settings and the download catalog the core keeps.

use std::time::{Duration, Instant};

use astarot_core::config::Config;
use astarot_i18n::keys::config_page::common as common_text;
use astarot_i18n::keys::config_page::transcription as text;
use astarot_i18n::keys::cpui::settings::transcription as own_text;
use astarot_i18n::keys::{config_page, model_downloads as download_text, realtime as realtime_text, source_models, speech_servers, transcription_consent};
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, endpoint};
use crate::model_downloads::{ModelDownloads, RowAction};
use crate::setting_rows::{
    CREDENTIAL_REENTRY_REQUIRED, ChoiceRow, KeyRow, SliderRow, Sliders, SwitchRow, TextSpec, Texts, Writes, choice_row, key_row, key_write, said_under, slider_row, switch_row, text_field,
};
use crate::settings_frame::{PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const ENGINE: &str = "transcription.engine";
    pub const CAPTION_ADDRESS: &str = "transcription.caption_address";
    pub const CAPTION_MODEL: &str = "transcription.caption_model";
    pub const SERVER: &str = "transcription.server";
    pub const MIC_MODEL: &str = "transcription.mic_model";
    pub const LISTENING_MODEL: &str = "transcription.listening_model";
    pub const DOWNLOADS: &str = "transcription.downloads";
    pub const GROQ_KEY: &str = "transcription.groq_whisper_auth_key";
    pub const GROQ_MODEL: &str = "transcription.select_groq_whisper_model";
    pub const OPENAI_KEY: &str = "transcription.openai_whisper_auth_key";
    pub const OPENAI_MODEL: &str = "transcription.select_openai_whisper_model";
    pub const DEEPGRAM_KEY: &str = "transcription.deepgram_auth_key";
    pub const DEEPGRAM_MODEL: &str = "transcription.select_deepgram_model";
    pub const CUSTOM_URL: &str = "transcription.custom_whisper_url";
    pub const CUSTOM_KEY: &str = "transcription.custom_whisper_auth_key";
    pub const CUSTOM_MODEL: &str = "transcription.select_custom_whisper_model";
    pub const MIC_AVG_LOGPROB: &str = "transcription.mic_avg_logprob";
    pub const MIC_NO_SPEECH_PROB: &str = "transcription.mic_no_speech_prob";
    pub const SPEAKER_AVG_LOGPROB: &str = "transcription.speaker_avg_logprob";
    pub const SPEAKER_NO_SPEECH_PROB: &str = "transcription.speaker_no_speech_prob";
    pub const MIC_CONFIRM_BEFORE_SEND: &str = "transcription.mic_confirm_before_send";
    pub const MIC_WORD_FILTER: &str = "transcription.mic_word_filter";
    pub const MIC_RECORD_TIMEOUT: &str = "transcription.mic_record_timeout";
    pub const MIC_PHRASE_TIMEOUT: &str = "transcription.mic_phrase_timeout";
    pub const MIC_MAX_PHRASES: &str = "transcription.mic_max_phrases";
    pub const SPEAKER_RECORD_TIMEOUT: &str = "transcription.speaker_record_timeout";
    pub const SPEAKER_PHRASE_TIMEOUT: &str = "transcription.speaker_phrase_timeout";
    pub const SPEAKER_MAX_PHRASES: &str = "transcription.speaker_max_phrases";
}

/// The engine that recognizes on this PC.
pub const LOCAL_ENGINE: &str = "SpeechCpp";
/// The engines whose results the Whisper filter applies to (`cloudTranscription.ts`).
pub const WHISPER_ENGINES: [&str; 3] = ["Groq_Whisper", "OpenAI_Whisper", "Custom_Whisper"];

/// The engines, in the order the shipping page lists them, with their names.
fn engines() -> [(&'static str, Key); 5] {
    use text::select_transcription_engine::engines::*;
    [(LOCAL_ENGINE, SPEECHCPP), ("Groq_Whisper", GROQ_WHISPER), ("OpenAI_Whisper", OPENAI_WHISPER), ("Deepgram", DEEPGRAM), ("Custom_Whisper", CUSTOM_WHISPER)]
}

/// The name of an engine, as the page shows it; an engine it does not know shows its id.
pub fn engine_name(id: &str) -> String {
    engines().into_iter().find(|(engine, _)| *engine == id).map_or_else(|| id.to_owned(), |(_, name)| name.to_string())
}

/// The words that are added from what was typed into the word filter: split at commas, trimmed,
/// without empty ones and without the ones the list has or that came before
/// (`WordFilter.tsx`).
pub fn words_to_add(typed: &str, listed: &[String]) -> Vec<String> {
    // One look per word, also for a long paste: the words met so far are kept in a set.
    let mut met: std::collections::HashSet<&str> = listed.iter().map(String::as_str).collect();
    let mut added: Vec<String> = Vec::new();
    for word in typed.split(',').map(str::trim).filter(|word| !word.is_empty()) {
        if met.insert(word) {
            added.push(word.to_owned());
        }
    }
    added
}

/// A recognition service that takes an API key, and its model.
struct Service {
    engine: &'static str,
    key_row: &'static str,
    /// The key's name in its endpoints.
    key_name: &'static str,
    key_label: Key,
    key_description: Option<Key>,
    /// Where the user gets a key.
    page: Option<&'static str>,
    model_row: &'static str,
    /// The model's name in its endpoint (`/set/data/<name>`).
    model_name: &'static str,
    model_label: Key,
    saved: fn(&Config) -> Option<String>,
    offered: fn(&Config) -> Vec<Value>,
}

fn services() -> [Service; 4] {
    [
        Service {
            engine: "Groq_Whisper",
            key_row: rows::GROQ_KEY,
            key_name: "groq_whisper_auth_key",
            key_label: text::groq_whisper_auth_key::LABEL,
            key_description: None,
            page: Some("https://console.groq.com/keys"),
            model_row: rows::GROQ_MODEL,
            model_name: "selected_groq_whisper_model",
            model_label: text::select_groq_whisper_model::LABEL,
            saved: |config| config.transcription().groq_whisper_model,
            offered: |config| config.offered().groq_whisper_models,
        },
        Service {
            engine: "OpenAI_Whisper",
            key_row: rows::OPENAI_KEY,
            key_name: "openai_whisper_auth_key",
            key_label: text::openai_whisper_auth_key::LABEL,
            key_description: None,
            page: Some("https://platform.openai.com/api-keys"),
            model_row: rows::OPENAI_MODEL,
            model_name: "selected_openai_whisper_model",
            model_label: text::select_openai_whisper_model::LABEL,
            saved: |config| config.transcription().openai_whisper_model,
            offered: |config| config.offered().openai_whisper_models,
        },
        Service {
            engine: "Deepgram",
            key_row: rows::DEEPGRAM_KEY,
            key_name: "deepgram_auth_key",
            key_label: text::deepgram_auth_key::LABEL,
            key_description: None,
            page: Some("https://console.deepgram.com/"),
            model_row: rows::DEEPGRAM_MODEL,
            model_name: "selected_deepgram_model",
            model_label: text::select_deepgram_model::LABEL,
            saved: |config| config.transcription().deepgram_model,
            offered: |config| config.offered().deepgram_models,
        },
        Service {
            engine: "Custom_Whisper",
            key_row: rows::CUSTOM_KEY,
            key_name: "custom_whisper_auth_key",
            key_label: text::custom_whisper_auth_key::LABEL,
            key_description: Some(text::custom_whisper_auth_key::DESC),
            page: None,
            model_row: rows::CUSTOM_MODEL,
            model_name: "selected_custom_whisper_model",
            model_label: text::select_custom_whisper_model::LABEL,
            saved: |config| config.transcription().custom_whisper_model,
            offered: |config| config.offered().custom_whisper_models,
        },
    ]
}

/// One of the four thresholds of the Whisper filter: a number the slider holds in hundredths.
struct Threshold {
    row: &'static str,
    /// Its name in its endpoint.
    name: &'static str,
    label: Key,
    description: Key,
    saved: fn(&Config) -> f64,
    min: i64,
    max: i64,
}

fn thresholds() -> [Threshold; 4] {
    use text::whisper_filter::*;
    [
        Threshold { row: rows::MIC_AVG_LOGPROB, name: "mic_avg_logprob", label: mic_avg_logprob::LABEL, description: mic_avg_logprob::DESC, saved: |config| config.transcription().mic_avg_logprob, min: -200, max: 0 },
        Threshold { row: rows::MIC_NO_SPEECH_PROB, name: "mic_no_speech_prob", label: mic_no_speech_prob::LABEL, description: mic_no_speech_prob::DESC, saved: |config| config.transcription().mic_no_speech_prob, min: 0, max: 100 },
        Threshold {
            row: rows::SPEAKER_AVG_LOGPROB,
            name: "speaker_avg_logprob",
            label: speaker_avg_logprob::LABEL,
            description: speaker_avg_logprob::DESC,
            saved: |config| config.transcription().speaker_avg_logprob,
            min: -200,
            max: 0,
        },
        Threshold {
            row: rows::SPEAKER_NO_SPEECH_PROB,
            name: "speaker_no_speech_prob",
            label: speaker_no_speech_prob::LABEL,
            description: speaker_no_speech_prob::DESC,
            saved: |config| config.transcription().speaker_no_speech_prob,
            min: 0,
            max: 100,
        },
    ]
}

/// A threshold in the slider's hundredths, and back.
pub fn hundredths(value: f64) -> i64 {
    (value * 100.0).round() as i64
}

/// A value in hundredths as the page says it: two decimals.
pub fn said_hundredths(value: i64) -> String {
    // i18n-exempt: a number
    format!("{:.2}", value as f64 / 100.0)
}

/// One of the six timeouts and counts, chosen in whole numbers.
struct Count {
    row: &'static str,
    /// Its name in its endpoint.
    name: &'static str,
    label: Key,
    description: Key,
    saved: fn(&Config) -> i64,
    max: i64,
}

fn mic_counts() -> [Count; 3] {
    [
        Count { row: rows::MIC_RECORD_TIMEOUT, name: "mic_record_timeout", label: text::mic_record_timeout::LABEL, description: text::mic_record_timeout::DESC, saved: |config| config.transcription().mic_record_timeout, max: 30 },
        Count { row: rows::MIC_PHRASE_TIMEOUT, name: "mic_phrase_timeout", label: text::mic_phrase_timeout::LABEL, description: text::mic_phrase_timeout::DESC, saved: |config| config.transcription().mic_phrase_timeout, max: 30 },
        Count { row: rows::MIC_MAX_PHRASES, name: "mic_max_phrases", label: text::mic_max_phrase::LABEL, description: text::mic_max_phrase::DESC, saved: |config| config.transcription().mic_max_phrases, max: 30 },
    ]
}

fn speaker_counts() -> [Count; 3] {
    [
        Count {
            row: rows::SPEAKER_RECORD_TIMEOUT,
            name: "speaker_record_timeout",
            label: text::speaker_record_timeout::LABEL,
            description: text::speaker_record_timeout::DESC,
            saved: |config| config.transcription().speaker_record_timeout,
            max: 30,
        },
        Count {
            row: rows::SPEAKER_PHRASE_TIMEOUT,
            name: "speaker_phrase_timeout",
            label: text::speaker_phrase_timeout::LABEL,
            description: text::speaker_phrase_timeout::DESC,
            saved: |config| config.transcription().speaker_phrase_timeout,
            max: 30,
        },
        Count {
            row: rows::SPEAKER_MAX_PHRASES,
            name: "speaker_max_phrases",
            label: text::speaker_max_phrase::LABEL,
            description: text::speaker_max_phrase::DESC,
            saved: |config| config.transcription().speaker_max_phrases,
            max: 60,
        },
    ]
}

/// Whether a record timeout and a phrase timeout go together: the record timeout is not longer
/// than the phrase timeout (the core's check, `routes.rs`).
pub fn timeouts_hold(record: i64, phrase: i64) -> bool {
    record <= phrase
}

/// The page over a [`CoreLink`].
pub struct TranscriptionPage {
    /// The address of one's own Whisper server last sent, and one the core did not save alone
    /// because a key is saved: a key typed after it goes with it.
    custom_sent: Option<String>,
    custom_unsaved: Option<String>,
    /// The address the last key of one's own server was sent with: its success ends only that
    /// address's wait, not one refused after it.
    custom_key_pair: Option<String>,
    /// Whether the page was shown since it was last left: shown again, it reads its downloads
    /// again, as one may have been downloaded from another page meanwhile.
    shown: bool,
    writes: Writes,
    texts: Texts,
    sliders: Sliders,
    downloads: ModelDownloads,
    /// Which catalog groups under "On your PC (speech.cpp)" are unfolded.
    vad_open: bool,
    asr_open: bool,
    diarization_open: bool,
    /// The engine that was asked for, until the core has answered.
    engine_asked: Option<String>,
    /// The engine the core kept instead of the one asked for.
    engine_not_chosen: bool,
    /// Why a count was not sent, by its row.
    count_problem: Option<(&'static str, String)>,
    /// What the rows of the download list answered in this frame, for the review/apply after them.
    pressed: RowAction,
    /// A link that could not be opened, said with its address.
    link_failed: Option<String>,
    permission_failed: bool,
    was_ready: bool,
}

impl Default for TranscriptionPage {
    fn default() -> Self {
        Self {
            custom_sent: None,
            custom_unsaved: None,
            custom_key_pair: None,
            shown: false,
            writes: Writes::default(),
            texts: Texts::default(),
            sliders: Sliders::default(),
            downloads: ModelDownloads::default(),
            // Silero VAD and ASR models are open by default so both are immediately reachable;
            // speaker diarization is optional and starts folded.
            vad_open: true,
            asr_open: true,
            diarization_open: false,
            engine_asked: None,
            engine_not_chosen: false,
            count_problem: None,
            pressed: RowAction::default(),
            link_failed: None,
            permission_failed: false,
            was_ready: false,
        }
    }
}

impl TranscriptionPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The downloads of the page's models.
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// Whether the core kept the engine from before when another one was asked for.
    pub fn engine_not_chosen(&self) -> bool {
        self.engine_not_chosen
    }

    /// Continues driving an in-flight download, apply or companion Silero VAD step even while the
    /// user is viewing another page.
    pub fn poll_background(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        if !self.downloads.has_workflow() {
            return None;
        }
        self.downloads.poll_with(link, Some(config), now)
    }

    /// Once a frame while the page is shown: takes the answers, and the download catalog's.
    /// Returns how long until the next look.
    pub fn poll(&mut self, link: &CoreLink, config: &Config, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            self.downloads.reset_for_link();
            *self = Self { was_ready: ready, downloads: std::mem::take(&mut self.downloads), ..Self::default() };
        }
        if !ready {
            return None;
        }
        self.writes.poll(link);
        if !self.shown {
            self.shown = true;
            self.downloads.read_state_again();
        }
        // An address the core refused alone is kept for the key typed next; a key saved with
        // it, or an address saved, ends that.
        if self.writes.take_ended(rows::CUSTOM_URL) {
            let sent = self.custom_sent.take();
            match self.writes.refusal_code(rows::CUSTOM_URL) {
                // Refused because a key is saved: the address waits for the key typed next.
                Some(code) if code == CREDENTIAL_REENTRY_REQUIRED => self.custom_unsaved = sent,
                // Refused for itself: the row says why, and the user corrects the address.
                Some(_) => {}
                None if self.writes.refusal(rows::CUSTOM_URL).is_some() => {}
                None => self.custom_unsaved = None,
            }
        }
        if self.writes.take_ended(rows::CUSTOM_KEY) {
            let pair = self.custom_key_pair.take();
            if self.writes.refusal(rows::CUSTOM_KEY).is_none() && self.custom_unsaved == pair {
                self.custom_unsaved = None;
            }
        }
        // The core answers a choice with the engine it kept: one that cannot be used now is not
        // chosen, and the engine from before stays.
        if self.writes.take_ended(rows::ENGINE)
            && let Some(asked) = self.engine_asked.take()
        {
            self.engine_not_chosen = self.writes.refusal(rows::ENGINE).is_none() && config.transcription().engine.as_deref() != Some(asked.as_str());
        }
        let wait = self.downloads.poll_with(link, Some(config), now);
        let waiting = [rows::ENGINE, rows::MIC_WORD_FILTER, rows::LISTENING_MODEL, rows::SERVER].iter().any(|row| self.writes.is_pending(row));
        match (wait, waiting) {
            (Some(wait), _) => Some(wait),
            (None, true) => Some(Duration::from_millis(100)),
            (None, false) => None,
        }
    }

    /// The page is no longer shown: what was typed into a key or the address and not saved is
    /// saved now, as when the keyboard leaves its field. The word filter saves nothing that was
    /// only typed. Its host calls this for every frame that draws another page.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        for (id, typed) in self.texts.take_left() {
            if id != rows::MIC_WORD_FILTER {
                self.save_text(id, &typed, config, link);
            }
        }
        self.sliders.clear();
        self.shown = false;
    }

    /// Whether a change sent from the page still waits for the core's answer: the app waits
    /// for it before it stops the core.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// Sends what was typed into a key's field or into the address of one's own server.
    fn save_text(&mut self, id: &'static str, typed: &str, config: &Config, link: Option<&CoreLink>) {
        let Some(link) = link else { return };
        if matches!(id, rows::CAPTION_ADDRESS | rows::CAPTION_MODEL) {
            let key = if id == rows::CAPTION_ADDRESS { "base_url" } else { "model" };
            if self.writes.send(link, id, &endpoint::set_data("realtime_asr_settings"), Some(&json!({(key): typed.trim()}))) {
                self.texts.sent(id);
            }
            return;
        }
        if id == rows::CUSTOM_URL {
            let typed = typed.trim();
            if typed == config.transcription().custom_url {
                // The saved address again: an address the core did not save alone is given up,
                // and a key typed next goes to the saved address alone.
                self.custom_unsaved = None;
                self.texts.sent(id);
                return;
            }
            self.custom_sent = Some(typed.to_owned());
            if self.writes.send(link, id, &endpoint::set_data("custom_whisper_url"), Some(&json!(typed))) {
                self.texts.sent(id);
            }
            return;
        }
        // A key: an empty field keeps the saved key, and nothing is sent.
        let Some(service) = services().into_iter().find(|service| service.key_row == id) else { return };
        if typed.trim().is_empty() {
            return;
        }
        // While a change of the address is on its way, the key of one's own server is not sent:
        // the core would check it with the address saved before.
        if id == rows::CUSTOM_KEY && self.writes.is_pending(rows::CUSTOM_URL) {
            return;
        }
        // The key of one's own server goes with the address the core did not save alone, never
        // to the address saved before.
        let pair = if id == rows::CUSTOM_KEY { self.custom_unsaved.clone() } else { None };
        let (endpoint, data) = key_write(service.key_name, pair.as_deref(), typed);
        if self.writes.send(link, id, &endpoint, Some(&data)) {
            if id == rows::CUSTOM_KEY {
                self.custom_key_pair = pair;
            }
            self.texts.sent(id);
        }
    }

    /// Draws the page's rows after the voice route, then the reviews over the page.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let engine = config.transcription().engine;
        let mut open: Option<&'static str> = None;

        page.section(ui, sections::TRANSCRIPTION_ENGINE, |ui, page| {
            setting_group(ui, theme, &tr!(text::SECTION_LABEL_TRANSCRIPTION_ENGINES).to_string(), |ui| {
                self.show_engine(ui, theme, page, config, link, ready, engine.as_deref());
            });
        });

        page.section(ui, sections::TRANSCRIPTION_LOCAL, |ui, page| {
            setting_group(ui, theme, &tr!(text::speechcpp_section::LABEL).to_string(), |ui| {
                describe(ui, theme, &own_text::LOCAL_DESC.to_string());
                if engine.as_deref().is_some_and(|engine| engine != LOCAL_ENGINE) {
                    note(ui, theme, &text::ENGINE_NOT_IN_USE.to_string(), false);
                }
                self.show_local_models(ui, theme, page, config, link, ready, now);
                describe(ui, theme, &download_text::HELP.to_string());
                if let Some(refusal) = self.downloads.refusal() {
                    status_readout(ui, theme, ReadoutTone::Failed, &refusal);
                }
                self.downloads.use_devices(config);
                let mut action = RowAction::default();
                if self.downloads.models().is_empty() {
                    action.merge(self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), None));
                } else {
                    ModelDownloads::layout_switch(ui, theme, config, &mut |control| page.tab_stop(control));
                    // Silero VAD sits first so it is always visible without scrolling past the
                    // recognition model list; diarization is optional and folded by default.
                    action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "vad", &mut self.vad_open));
                    action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "asr", &mut self.asr_open));
                    action.merge(self.downloads.show_group(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), "diarization", &mut self.diarization_open));
                }
                self.pressed = action;
            });
        });

        page.section(ui, sections::TRANSCRIPTION_API, |ui, page| {
            setting_group(ui, theme, &tr!(text::cloud_section::LABEL).to_string(), |ui| {
                describe(ui, theme, &text::cloud_section::DESC.to_string());
                let saved_keys = config.transcription().auth_keys;
                for service in services() {
                    let has_key = saved_keys.has(service.engine);
                    if service.engine == "Custom_Whisper" {
                        self.show_custom_url(ui, theme, page, config, link, ready);
                    }
                    let description = service.key_description.map(|key| key.to_string());
                    let pair = if service.key_row == rows::CUSTOM_KEY { self.custom_unsaved.clone() } else { None };
                    let row = KeyRow { id: service.key_row, name: service.key_name, label: service.key_label, description: description.as_deref(), has_key, page_url: service.page, pair_url: pair.as_deref() };
                    // The key of one's own server waits for a change of its address on its way.
                    let url_saving = service.key_row == rows::CUSTOM_KEY && self.writes.is_pending(rows::CUSTOM_URL);
                    let key_waited = self.writes.is_pending(service.key_row);
                    let action = key_row(ui, theme, page, &mut self.texts, &mut self.writes, link, ready && !url_saving, row);
                    if action.get_key {
                        open = service.page;
                    }
                    // A request of one's own server sent now: a key sent with an address notes
                    // that address for its answer; a key sent alone, or a deletion, notes none.
                    if service.key_row == rows::CUSTOM_KEY && !key_waited && self.writes.is_pending(service.key_row) {
                        self.custom_key_pair = action.sent_with;
                    }
                    let blocked = (!has_key).then(|| common_text::CORRECT_AUTH_KEY_REQUIRED.to_string());
                    self.show_model(ui, theme, page, config, link, ready, &service, blocked);
                }
            });
        });

        // The thresholds apply only to the Whisper engines' results.
        if engine.as_deref().is_some_and(|engine| WHISPER_ENGINES.contains(&engine)) {
            page.section(ui, sections::TRANSCRIPTION_FILTER, |ui, page| {
                setting_group(ui, theme, &tr!(text::whisper_filter::TITLE).to_string(), |ui| {
                    describe(ui, theme, &text::whisper_filter::DESC.to_string());
                    for threshold in thresholds() {
                        self.show_threshold(ui, theme, page, config, link, ready, &threshold);
                    }
                });
            });
        }

        page.advanced(ui, |ui, page| {
            page.section(ui, sections::TRANSCRIPTION_MIC, |ui, page| {
                setting_group(ui, theme, &tr!(text::SECTION_LABEL_MIC).to_string(), |ui| {
                    let on = config.transcription().mic_confirm_before_send;
                    let row = SwitchRow { id: rows::MIC_CONFIRM_BEFORE_SEND, label: text::mic_confirm_before_send::LABEL, description: Some(text::mic_confirm_before_send::DESC), on, name: "mic_confirm_before_send", blocked: None };
                    switch_row(ui, theme, page, &mut self.writes, link, row);
                    self.show_word_filter(ui, theme, page, config, link, ready);
                    let counts = mic_counts();
                    for count in &counts {
                        self.show_count(ui, theme, page, config, link, ready, count, &counts);
                    }
                });
            });
            page.section(ui, sections::TRANSCRIPTION_SPEAKER, |ui, page| {
                setting_group(ui, theme, &tr!(text::SECTION_LABEL_SPEAKER).to_string(), |ui| {
                    let counts = speaker_counts();
                    for count in &counts {
                        self.show_count(ui, theme, page, config, link, ready, count, &counts);
                    }
                });
            });
        });

        if let Some(url) = &self.link_failed {
            status_readout(ui, theme, ReadoutTone::Failed, &tr!(download_text::LINK_ERROR).to_string());
            // i18n-exempt: a URL to copy
            ui.text(url).mono().w_fill().text_size(theme.typography.description).selectable();
        }
        if let Some(url) = open {
            self.link_failed = urls.open(url).is_err().then(|| url.to_owned());
            ui.request_repaint();
        }
        let mut pressed = std::mem::take(&mut self.pressed);
        if let Some((id, _)) = pressed.apply.take_if(|(_, speaker)| *speaker)
            && let Some(link) = link
        {
            self.choose_listening_model(link, &id, config, now);
        }
        self.downloads.after_rows(ui, theme, Some(config), link, urls, now, pressed);
    }

    fn caption_access(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: &CoreLink) {
        let core = link.backend().core();
        let grant = core.caption_permission();
        let show_revoke = grant.selected || grant.needs_repair;
        let mut pending = self.writes.is_pending(rows::SERVER);
        if config.get("REALTIME_ASR_SETTINGS")["server"] == "external" {
            for (id, label, saved) in [
                (rows::CAPTION_ADDRESS, own_text::CAPTION_ADDRESS, grant.address.as_str()),
                (rows::CAPTION_MODEL, own_text::CAPTION_MODEL, grant.model.as_str()),
            ] {
                let name = label.to_string();
                let (mut focused, mut submitted) = (false, false);
                setting_row_with_focus(ui, theme, &name, None, |ui| {
                    let spec = TextSpec { id, name: &name, description: None, saved, width: None, disabled: false, pending: self.writes.is_pending(id) };
                    (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                    focused
                });
                said_under(ui, theme, None, self.writes.refusal(id));
                if let Some(typed) = self.texts.settle(id, saved, focused, submitted) {
                    self.save_text(id, &typed, config, Some(link));
                }
                pending |= self.writes.is_pending(id) || self.texts.is_changed(id);
            }
        } else if !show_revoke {
            return;
        }
        let description = if grant.available {
            tr!(own_text::CAPTION_SCOPE, address = &grant.address, model = &grant.model).to_string()
        } else {
            own_text::CAPTION_UNAVAILABLE.to_string()
        };
        describe(ui, theme, &description);
        if show_revoke && !grant.approved {
            note(ui, theme, &astarot_i18n::keys::cpui::realtime::CAPTION_PERMISSION_REQUIRED.to_string(), true);
        }
        for (allow, label) in [(true, own_text::CAPTION_ALLOW), (false, own_text::CAPTION_REVOKE)] {
            if (allow && (!grant.available || grant.approved)) || (!allow && !show_revoke) {
                continue;
            }
            let off = pending && allow;
            let button = ui.button(&label.to_string()).small().outline().disabled(off).aria_description(&description).response();
            if !off {
                page.tab_stop(&button);
                if button.clicked() {
                    self.permission_failed = !core.set_caption_permission(&grant, allow);
                    ui.request_repaint();
                }
            }
        }
        if self.permission_failed {
            note(ui, theme, &own_text::CAPTION_SAVE_FAILED.to_string(), true);
        }
    }

    /// The downloaded speech.cpp models chosen for Mic input and Listening, and a warning while
    /// Silero VAD is still unset.
    #[allow(clippy::too_many_arguments)]
    fn show_local_models(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, now: Instant) {
        let realtime = config.get("REALTIME_ASR_SETTINGS");
        let server = realtime["server"].as_str().unwrap_or("external");
        let options = [("bundled", speech_servers::BUNDLED), ("external", speech_servers::EXTERNAL)]
            .map(|(id, label)| (id.to_owned(), label.to_string()));
        let row = ChoiceRow {
            id: rows::SERVER,
            label: own_text::SERVER,
            description: Some(own_text::SERVER_HELP),
            value: server,
            options: &options,
            disabled: !ready || self.writes.is_pending(rows::SERVER),
            refusal: self.writes.refusal(rows::SERVER),
        };
        if let Some(chosen) = choice_row(ui, theme, page, row)
            && let Some(link) = link
        {
            self.writes.send(link, rows::SERVER, &endpoint::set_data("realtime_asr_settings"), Some(&json!({ "server": chosen })));
        }
        if let Some(link) = link.filter(|_| ready) {
            self.caption_access(ui, theme, page, config, link);
        }
        let speech = config.get("SPEECH_SERVER_SETTINGS");
        let asr = &speech["profiles"]["asr"];
        let mic_path = asr.get("model").and_then(Value::as_str).unwrap_or_default().to_owned();
        let saved_listening = asr.get("listening_model").and_then(Value::as_str).unwrap_or_default();
        let listening_path = saved_listening.to_owned();
        let vad_path = asr.get("vad_model").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let downloaded: Vec<(String, String)> = self.downloads.downloaded_models("asr").into_iter().map(|model| (model.id.clone(), model.name.clone())).collect();
        let mic_match = self.downloads.find_by_path("asr", &mic_path).map(|model| (model.id.clone(), model.name.clone()));
        let listening_match = self.downloads.find_by_path("asr", &listening_path).map(|model| (model.id.clone(), model.name.clone()));
        let applying = self.downloads.is_busy();
        let servers_busy = link.is_some_and(|link| link.backend().core().recognition_models_busy());

        // Mic input's model: unset, own file (if saved outside catalog), and downloaded catalog models.
        let mut mic_options: Vec<(String, String)> = Vec::new();
        let mic_value = if let Some((id, _)) = &mic_match {
            id.clone()
        } else if mic_path.trim().is_empty() {
            mic_options.push((String::new(), source_models::UNSET.to_string()));
            String::new()
        } else {
            mic_options.push((mic_path.clone(), realtime_text::LISTENING_OWN_FILE.to_string()));
            mic_path.clone()
        };
        mic_options.extend(downloaded.iter().cloned());
        let mic_disabled = !ready || applying || servers_busy || downloaded.is_empty();
        let mic_row = ChoiceRow {
            id: rows::MIC_MODEL,
            label: source_models::MIC,
            description: Some(source_models::HELP),
            value: &mic_value,
            options: &mic_options,
            disabled: mic_disabled,
            refusal: None,
        };
        if let Some(chosen) = choice_row(ui, theme, page, mic_row)
            && downloaded.iter().any(|(id, _)| *id == chosen)
            && let Some(link) = link
        {
            self.downloads.use_model(link, &chosen, false, config, now);
            ui.request_repaint();
        }

        // Listening's model: same as Mic input, own file, and downloaded catalog models.
        let same_label = match &mic_match {
            Some((_, name)) => tr!(realtime_text::LISTENING_SAME_NAMED, model = name).to_string(),
            None => realtime_text::LISTENING_SAME.to_string(),
        };
        let listening_apart = !listening_path.is_empty();
        let missing_mic = listening_apart && mic_path.trim().is_empty();
        let mut listening_options = Vec::new();
        if !missing_mic {
            listening_options.push((String::new(), same_label));
        }
        let listening_value = if !listening_apart {
            String::new()
        } else if let Some((id, _)) = &listening_match {
            id.clone()
        } else {
            listening_options.push((listening_path.clone(), realtime_text::LISTENING_OWN_FILE.to_string()));
            listening_path.clone()
        };
        for (id, name) in &downloaded {
            if mic_match.as_ref().is_none_or(|(mic_id, _)| mic_id != id) || listening_apart {
                listening_options.push((id.clone(), name.clone()));
            }
        }
        let listening_pending = self.writes.is_pending(rows::LISTENING_MODEL);
        let listening_refusal = match self.writes.refusal_code(rows::LISTENING_MODEL) {
            Some("realtime_asr_model_missing") => Some(source_models::MIC_REQUIRED.to_string()),
            Some(code @ ("settings_changed" | "model_target_busy")) => Some(crate::model_downloads::error_words(code)),
            _ => self.writes.refusal(rows::LISTENING_MODEL).map(str::to_owned),
        };
        // A running mic prevents a new apply, but does not use Listening's override.
        if servers_busy {
            listening_options.retain(|(id, _)| id.is_empty() || id == &listening_value);
        }
        let listening_busy = link.is_some_and(|link| link.backend().core().listening_model_busy());
        let listening_disabled = !ready || applying || listening_pending || listening_busy
            || listening_options.len() < 2;
        let listening_row = ChoiceRow {
            id: rows::LISTENING_MODEL,
            label: realtime_text::LISTENING_MODEL,
            description: Some(realtime_text::LISTENING_MODEL_HELP),
            value: &listening_value,
            options: &listening_options,
            disabled: listening_disabled,
            refusal: listening_refusal.as_deref(),
        };
        if let Some(chosen) = choice_row(ui, theme, page, listening_row)
            && let Some(link) = link
        {
            if chosen.is_empty() {
                self.writes.send(
                    link,
                    rows::LISTENING_MODEL,
                    &endpoint::set_data("speech_server_settings"),
                    Some(&json!({
                        "profiles": { "asr": { "listening_model": "" } },
                        "expected_listening_model": saved_listening,
                    })),
                );
            } else if !servers_busy && downloaded.iter().any(|(id, _)| *id == chosen) {
                self.choose_listening_model(link, &chosen, config, now);
            }
            ui.request_repaint();
        }

        if missing_mic && listening_refusal.is_none() {
            status_readout(ui, theme, ReadoutTone::Info, &source_models::MIC_REQUIRED.to_string());
        }
        if downloaded.is_empty() && !self.downloads.models().is_empty() {
            describe(ui, theme, &source_models::NONE_ON_PC.to_string());
        }
        if vad_path.is_empty() {
            status_readout(ui, theme, ReadoutTone::Warning, &own_text::VAD_MISSING_NOTE.to_string());
        }
    }

    fn choose_listening_model(&mut self, link: &CoreLink, id: &str, config: &Config, now: Instant) {
        if self.downloads.use_model(link, id, true, config, now) {
            self.writes.clear_refusal(rows::LISTENING_MODEL);
        }
    }

    /// The engine: one of the ones the core can use now, and the ones it cannot with what they
    /// need.
    #[allow(clippy::too_many_arguments)]
    fn show_engine(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, engine: Option<&str>) {
        let usable = config.offered().transcription_engines;
        let can_use = |id: &str| usable.get(id).and_then(Value::as_bool) == Some(true);
        let saved = engine.unwrap_or_default().to_owned();
        let mut options: Vec<(String, String)> = Vec::new();
        if saved.is_empty() {
            options.push((String::new(), transcription_consent::UNSELECTED.to_string()));
        }
        for (id, name) in engines() {
            if can_use(id) || id == saved {
                options.push((id.to_owned(), name.to_string()));
            }
        }
        let pending = self.writes.is_pending(rows::ENGINE);
        let refusal = self.writes.refusal(rows::ENGINE).map(str::to_owned);
        let row = ChoiceRow {
            id: rows::ENGINE,
            label: text::select_transcription_engine::LABEL,
            // Only what this screen offers: its server and each input's model are not here.
            description: Some(own_text::ENGINE_DESC),
            value: &saved,
            options: &options,
            disabled: !ready || pending,
            refusal: refusal.as_deref(),
        };
        let chosen = choice_row(ui, theme, page, row);
        if self.engine_not_chosen {
            note(ui, theme, &own_text::ENGINE_NOT_CHOSEN.to_string(), true);
        }
        // The engines that cannot be used now, and what each needs: also the one chosen, which
        // stays chosen when its key is deleted, and is then said as a warning.
        let custom_url = config.transcription().custom_url;
        for (id, name) in engines() {
            if can_use(id) || id == LOCAL_ENGINE {
                continue;
            }
            let reason = if id == "Custom_Whisper" && custom_url.trim().is_empty() { text::select_transcription_engine::NEEDS_URL } else { text::select_transcription_engine::NEEDS_KEY };
            note(ui, theme, &tr!(own_text::ENGINE_UNAVAILABLE, engine = name.to_string(), reason = reason.to_string()).to_string(), id == saved);
        }
        if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty())
            && let Some(link) = link
            && self.writes.send(link, rows::ENGINE, &endpoint::set_data("selected_transcription_engine"), Some(&json!(chosen)))
        {
            self.engine_asked = Some(chosen);
            self.engine_not_chosen = false;
            ui.request_repaint();
        }
    }

    /// The address of one's own Whisper server: the field fills its row, so that a narrow window
    /// keeps the whole row in view. Saved on Enter and when the keyboard leaves it.
    fn show_custom_url(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool) {
        let saved = config.transcription().custom_url;
        let pending = self.writes.is_pending(rows::CUSTOM_URL);
        let refusal = self.writes.refusal(rows::CUSTOM_URL).map(str::to_owned);
        let name = text::custom_whisper_url::LABEL.to_string();
        let description = text::custom_whisper_url::DESC.to_string();
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &name, Some(&description), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let spec = TextSpec { id: rows::CUSTOM_URL, name: &name, description: Some(&description), saved: &saved, width: None, disabled: !ready, pending };
                (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                said_under(ui, theme, None, self.texts.problem(rows::CUSTOM_URL).or(refusal.as_deref()));
            });
            focused
        });
        // Enter on the saved address gives up an address that waits for a key, also when
        // nothing was typed (the field shows the saved one).
        if submitted && self.texts.text(rows::CUSTOM_URL).unwrap_or(&saved).trim() == saved.trim() {
            self.custom_unsaved = None;
        }
        if let Some(typed) = self.texts.settle(rows::CUSTOM_URL, &saved, focused, submitted) {
            self.save_text(rows::CUSTOM_URL, &typed, config, link);
        }
    }

    /// The model of a service, among the ones it lists.
    #[allow(clippy::too_many_arguments)]
    fn show_model(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, service: &Service, blocked: Option<String>) {
        let saved = (service.saved)(config).unwrap_or_default();
        let mut options: Vec<(String, String)> = (service.offered)(config).iter().filter_map(Value::as_str).map(|name| (name.to_owned(), name.to_owned())).collect();
        if !saved.is_empty() && !options.iter().any(|(name, _)| *name == saved) {
            options.insert(0, (saved.clone(), saved.clone()));
        }
        if options.is_empty() {
            options.push((String::new(), String::new()));
        }
        let pending = self.writes.is_pending(service.model_row);
        let refusal = self.writes.refusal(service.model_row).map(str::to_owned);
        let disabled = !ready || pending || blocked.is_some() || options.iter().all(|(name, _)| name.is_empty());
        let row = ChoiceRow { id: service.model_row, label: service.model_label, description: None, value: &saved, options: &options, disabled, refusal: refusal.as_deref() };
        let chosen = choice_row(ui, theme, page, row);
        if let Some(blocked) = &blocked {
            note(ui, theme, blocked, true);
        }
        if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty())
            && let Some(link) = link
        {
            self.writes.send(link, service.model_row, &endpoint::set_data(service.model_name), Some(&json!(chosen)));
            ui.request_repaint();
        }
    }

    /// One threshold of the Whisper filter, saved when its slider is let go.
    #[allow(clippy::too_many_arguments)]
    fn show_threshold(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, threshold: &Threshold) {
        let pending = self.writes.is_pending(threshold.row);
        let refusal = self.writes.refusal(threshold.row).map(str::to_owned);
        let said = |value: i64| said_hundredths(value);
        let row = SliderRow {
            id: threshold.row,
            label: threshold.label,
            description: Some(threshold.description),
            value: hundredths((threshold.saved)(config)),
            min: threshold.min,
            max: threshold.max,
            step: 5,
            said: &said,
            disabled: !ready || pending,
            refusal: refusal.as_deref(),
        };
        if let Some(value) = slider_row(ui, theme, page, &mut self.sliders, row)
            && let Some(link) = link
        {
            self.writes.send(link, threshold.row, &endpoint::set_data(threshold.name), Some(&json!(value as f64 / 100.0)));
            ui.request_repaint();
        }
    }

    /// The word filter: the words listed, each with its button, and the field that adds more.
    fn show_word_filter(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool) {
        let listed = config.transcription().mic_word_filter;
        let pending = self.writes.is_pending(rows::MIC_WORD_FILTER);
        let refusal = self.writes.refusal(rows::MIC_WORD_FILTER).map(str::to_owned);
        let label = text::mic_word_filter::LABEL.to_string();
        let description = text::mic_word_filter::DESC.to_string();
        let off = !ready || pending;
        let (mut focused, mut submitted, mut add, mut remove) = (false, false, false, None);
        setting_row_with_focus(ui, theme, &label, Some(&description), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let heading = if listed.is_empty() { text::mic_word_filter::LIST_EMPTY.to_string() } else { tr!(text::mic_word_filter::LIST, count = listed.len()).to_string() };
                ui.text(heading).w_fill().text_size(theme.typography.description).text_color(theme.palette.secondary_text);
                for word in &listed {
                    // The button says which word it removes; a long word wraps.
                    let words = tr!(text::mic_word_filter::REMOVE_WORD, word = word).to_string();
                    let button = ui.button(&words).small().outline().disabled(off).aria_description(&description).response();
                    if !off {
                        page.tab_stop(&button);
                    }
                    if button.clicked() && !off {
                        remove = Some(word.clone());
                    }
                    focused |= button.focused();
                }
                ui.row().w_fill().gap(theme.spacing.small).items_center().children(|ui| {
                    let spec = TextSpec { id: rows::MIC_WORD_FILTER, name: &label, description: Some(&description), saved: "", width: None, disabled: !ready, pending };
                    let (field_focused, field_submitted) = text_field(ui, page, &mut self.texts, spec);
                    focused |= field_focused;
                    submitted = field_submitted;
                    let words = text::mic_word_filter::ADD_BUTTON_LABEL.to_string();
                    let said = [label.as_str(), words.as_str()].join(": ");
                    let button = ui.button(&words).small().outline().disabled(off).aria_label(&said).aria_description(&description).response();
                    if !off {
                        page.tab_stop(&button);
                    }
                    add = button.clicked() && !off;
                    focused |= button.focused();
                });
                said_under(ui, theme, None, refusal.as_deref());
                if refusal.is_some() {
                    note(ui, theme, &config_page::auto_save::LIST_SAVE_FAILED.to_string(), true);
                }
            });
            focused
        });
        // Typing alone saves nothing: only Enter and "Add" do. Leaving the field keeps the text.
        let _ = self.texts.settle(rows::MIC_WORD_FILTER, "", focused, false);
        let Some(link) = link else { return };
        if (submitted || add) && !off {
            let typed = self.texts.text(rows::MIC_WORD_FILTER).unwrap_or_default().to_owned();
            let added = words_to_add(&typed, &listed);
            if added.is_empty() {
                // Nothing new: the field empties, as the shipping page does.
                self.texts.put(rows::MIC_WORD_FILTER, "");
            } else {
                let mut whole = listed.clone();
                whole.extend(added);
                if self.writes.send(link, rows::MIC_WORD_FILTER, &endpoint::set_data("mic_word_filter"), Some(&json!(whole))) {
                    self.texts.sent(rows::MIC_WORD_FILTER);
                }
            }
            ui.request_repaint();
        } else if let Some(word) = remove {
            let whole: Vec<&String> = listed.iter().filter(|listed| **listed != word).collect();
            self.writes.send(link, rows::MIC_WORD_FILTER, &endpoint::set_data("mic_word_filter"), Some(&json!(whole)));
            ui.request_repaint();
        }
    }

    /// One timeout or count, chosen in whole numbers from 0. A record timeout longer than its
    /// phrase timeout is not sent.
    #[allow(clippy::too_many_arguments)]
    fn show_count(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, count: &Count, together: &[Count; 3]) {
        let saved = (count.saved)(config);
        let options: Vec<(String, String)> = (0..=count.max.max(saved)).map(|value| (value.to_string(), value.to_string())).collect();
        // The record timeout and the phrase timeout are checked against each other's saved
        // value: while one of the pair is on its way, the other takes no change.
        let partner = match count.row {
            row if row == together[0].row => Some(together[1].row),
            row if row == together[1].row => Some(together[0].row),
            _ => None,
        };
        let pending = self.writes.is_pending(count.row) || partner.is_some_and(|partner| self.writes.is_pending(partner));
        let refusal = self.writes.refusal(count.row).map(str::to_owned);
        let problem = self.count_problem.as_ref().filter(|(row, _)| *row == count.row).map(|(_, words)| words.clone());
        let shown = saved.to_string();
        let row = ChoiceRow { id: count.row, label: count.label, description: Some(count.description), value: &shown, options: &options, disabled: !ready || pending, refusal: problem.as_deref().or(refusal.as_deref()) };
        let Some(chosen) = choice_row(ui, theme, page, row).and_then(|chosen| chosen.parse::<i64>().ok()) else { return };
        // The record timeout and the phrase timeout of the same input are checked together.
        let (record, phrase) = ((together[0].saved)(config), (together[1].saved)(config));
        let holds = match count.row {
            row if row == together[0].row => timeouts_hold(chosen, phrase),
            row if row == together[1].row => timeouts_hold(record, chosen),
            _ => true,
        };
        if !holds {
            self.count_problem = Some((count.row, own_text::RECORD_AFTER_PHRASE.to_string()));
            ui.request_repaint();
            return;
        }
        self.count_problem = None;
        if let Some(link) = link {
            self.writes.send(link, count.row, &endpoint::set_data(count.name), Some(&json!(chosen)));
            ui.request_repaint();
        }
    }
}

/// A line under a group's heading that says what the group is for.
fn describe(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str) {
    ui.text(words).w_fill().text_size(theme.typography.description).text_color(theme.palette.description_text);
}

/// A line under a row that wraps in a narrow window: what a choice means, or why it waits.
fn note(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, warning: bool) {
    let color = if warning { theme.palette.state_failed } else { theme.palette.secondary_text };
    ui.text(words).w_fill().text_size(theme.typography.description).text_color(color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_typed_are_split_at_commas_without_empty_or_listed_ones() {
        let listed = vec!["foo".to_owned()];
        assert_eq!(words_to_add(" bar , foo,, baz ,bar", &listed), ["bar", "baz"]);
        assert!(words_to_add(" , ,", &listed).is_empty());
        assert!(words_to_add("foo", &listed).is_empty());
    }

    #[test]
    fn a_record_timeout_is_not_longer_than_the_phrase_timeout() {
        assert!(timeouts_hold(3, 3));
        assert!(timeouts_hold(0, 30));
        assert!(!timeouts_hold(4, 3));
    }

    #[test]
    fn a_threshold_goes_to_the_slider_in_hundredths_and_back() {
        assert_eq!(hundredths(-0.8), -80);
        assert_eq!(hundredths(0.6), 60);
        assert_eq!(hundredths(-2.0), -200);
        assert_eq!(said_hundredths(-80), "-0.80");
        assert_eq!(said_hundredths(5), "0.05");
    }

    #[test]
    fn every_engine_has_its_name_and_every_service_is_an_engine() {
        assert_eq!(engine_name("Nope"), "Nope");
        for service in services() {
            assert!(engines().iter().any(|(id, _)| *id == service.engine), "{}", service.engine);
            assert!(service.key_name.ends_with("_auth_key"));
        }
    }
}
