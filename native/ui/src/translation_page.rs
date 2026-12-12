//! The Translation page of the settings: the model that translates on this PC, and the APIs and
//! servers that translate elsewhere.
//!
//! The rules are the shipping app's (`Translation.tsx`, `AuthKey.tsx`, `useLLMConnection.ts`,
//! `ctranslate2License.ts`), as far as this screen goes:
//!
//! - The model that translates on this PC is chosen among the ones on this PC. One with a
//!   non-commercial license is used only once the user agreed to it, in a dialog that names the
//!   license. A model is downloaded only from its review, after the consent ([`ModelDownloads`]).
//! - An API key is typed into a field that hides it, and saved with Enter or when the keyboard
//!   leaves the field. The saved key is never shown, nor read by this page: the page says only
//!   whether one is saved, and offers to delete it. A model of the service is chosen once a key
//!   is saved.
//! - LM Studio and Ollama: their address, a check of the connection, and their model once they
//!   are reached. The OpenAI-compatible server: its address, its key and its model.
//! - The temperature the LLM engines are asked with, under "More settings".
//!
//! Showing the page asks no service and downloads nothing: it reads what the core keeps
//! (whether a server was reached at its last check, the models added to the translation
//! catalog, the download catalog). A connection is checked with its button.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use astarot_core::config::{Config, keys};
use astarot_i18n::keys::config_page::common as common_text;
use astarot_i18n::keys::config_page::translation as text;
use astarot_i18n::keys::cpui::settings::translation as own_text;
use astarot_i18n::keys::{main_page, model_downloads as download_text};
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, dialog, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint};
use crate::fetch_flow::review_buttons;
use crate::model_downloads::{ModelDownloads, RowAction};
use crate::setting_rows::{CREDENTIAL_REENTRY_REQUIRED, ChoiceRow, KeyAction, KeyRow, TextSpec, Texts, Writes, choice_row, key_row, land, said_under, text_field};
use crate::settings_frame::{PageUi, sections};

/// The rows of the page, by their ids among the settings the search finds.
pub mod rows {
    pub const MODEL: &str = "translation.model";
    pub const DOWNLOADS: &str = "translation.downloads";
    pub const DEEPL_KEY: &str = "translation.deepl_auth_key";
    pub const GOOGLE_KEY: &str = "translation.google_cloud_auth_key";
    pub const PAPAGO_ID: &str = "translation.papago_client_id";
    pub const PAPAGO_KEY: &str = "translation.papago_auth_key";
    pub const PLAMO_KEY: &str = "translation.plamo_auth_key";
    pub const PLAMO_MODEL: &str = "translation.select_plamo_model";
    pub const GEMINI_KEY: &str = "translation.gemini_auth_key";
    pub const GEMINI_MODEL: &str = "translation.select_gemini_model";
    pub const OPENAI_KEY: &str = "translation.openai_auth_key";
    pub const OPENAI_MODEL: &str = "translation.select_openai_model";
    pub const GROQ_KEY: &str = "translation.groq_auth_key";
    pub const GROQ_MODEL: &str = "translation.select_groq_model";
    pub const OPENROUTER_KEY: &str = "translation.openrouter_auth_key";
    pub const OPENROUTER_MODEL: &str = "translation.select_openrouter_model";
    pub const LMSTUDIO_URL: &str = "translation.lmstudio_url";
    pub const LMSTUDIO_CONNECTION: &str = "translation.lmstudio_connection";
    pub const LMSTUDIO_MODEL: &str = "translation.select_lmstudio_model";
    pub const OLLAMA_URL: &str = "translation.ollama_url";
    pub const OLLAMA_CONNECTION: &str = "translation.ollama_connection";
    pub const OLLAMA_MODEL: &str = "translation.select_ollama_model";
    pub const COMPATIBLE_URL: &str = "translation.openai_compatible_url";
    pub const COMPATIBLE_KEY: &str = "translation.openai_compatible_auth_key";
    pub const COMPATIBLE_MODEL: &str = "translation.select_openai_compatible_model";
    pub const TEMPERATURE: &str = "translation.temperature";
}

/// The dialog that asks for the agreement to a non-commercial license.
const LICENSE_DIALOG: &str = "translation-weight-license";
/// How long the page waits before it reads again what it could not read.
const READ_AGAIN: Duration = Duration::from_secs(2);

/// A translation model the app offers for download (`ctranslate2_weight_type_status` in
/// `ui_configs.ts`).
pub struct BuiltIn {
    pub id: &'static str,
    pub name: &'static str,
    pub license: &'static str,
    pub non_commercial: bool,
    pub license_url: Option<&'static str>,
    pub model_card_url: &'static str,
}

// i18n-exempt-start: the models' names and licenses, as their publishers name them
pub const BUILT_IN: &[BuiltIn] = &[
    BuiltIn { id: "m2m100_418M-ct2-int8", name: "M2M100 418M · int8", license: "MIT", non_commercial: false, license_url: None, model_card_url: "https://huggingface.co/facebook/m2m100_418M" },
    BuiltIn { id: "m2m100_1.2B-ct2-int8", name: "M2M100 1.2B · int8", license: "MIT", non_commercial: false, license_url: None, model_card_url: "https://huggingface.co/facebook/m2m100_1.2B" },
    BuiltIn {
        id: "nllb-200-distilled-600M-ct2-int8",
        name: "NLLB-200 distilled 600M · int8",
        license: "CC-BY-NC-4.0",
        non_commercial: true,
        license_url: Some("https://creativecommons.org/licenses/by-nc/4.0/"),
        model_card_url: "https://huggingface.co/facebook/nllb-200-distilled-600M",
    },
    BuiltIn {
        id: "nllb-200-distilled-1.3B-ct2-int8",
        name: "NLLB-200 distilled 1.3B · int8",
        license: "CC-BY-NC-4.0",
        non_commercial: true,
        license_url: Some("https://creativecommons.org/licenses/by-nc/4.0/"),
        model_card_url: "https://huggingface.co/facebook/nllb-200-distilled-1.3B",
    },
];
// i18n-exempt-end

pub fn built_in(id: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|weight| weight.id == id)
}

/// Whether a temperature can be sent: empty (each engine keeps its own), or a number from 0 to
/// 2 with at most two decimals (`fieldChecks.ts`, the core's schema).
pub fn temperature_holds(typed: &str) -> bool {
    if typed.is_empty() {
        return true;
    }
    let bytes = typed.as_bytes();
    let form = match bytes {
        [digit] => digit.is_ascii_digit(),
        [digit, b'.', rest @ ..] => digit.is_ascii_digit() && (1..=2).contains(&rest.len()) && rest.iter().all(u8::is_ascii_digit),
        _ => false,
    };
    form && typed.parse::<f64>().is_ok_and(|value| value <= 2.0)
}

/// Whether an address of LM Studio or Ollama can be sent: `http://` or `https://` and no spaces
/// (`fieldChecks.ts`).
pub fn server_url_holds(typed: &str) -> bool {
    // The scheme in any case, as the core takes it (`HTTP://` too).
    let scheme = |prefix: &str| typed.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)).then(|| &typed[prefix.len()..]);
    let rest = scheme("http://").or_else(|| scheme("https://"));
    rest.is_some_and(|rest| !rest.is_empty() && !rest.chars().any(char::is_whitespace))
}

/// Whether a Papago Client ID can be sent: at most 256 characters, none of them a control one.
pub fn client_id_holds(typed: &str) -> bool {
    typed.chars().count() <= 256 && !typed.chars().any(char::is_control)
}

/// A service that takes an API key, with its model when it lists some.
struct KeyService {
    row: &'static str,
    /// The service's name among the saved keys (`AUTH_KEYS`).
    engine: &'static str,
    /// The key's name in its endpoints (`/set/data/<name>`, `/delete/data/<name>`).
    name: &'static str,
    label: Key,
    /// Where the user gets a key.
    page: &'static str,
    model: Option<ModelChoice>,
}

/// The model of a service, chosen among the ones it lists.
struct ModelChoice {
    row: &'static str,
    /// Its name in its endpoint (`/set/data/<name>`).
    name: &'static str,
    label: Key,
    saved: fn(&Config) -> Option<String>,
    offered: fn(&Config) -> Vec<Value>,
}

fn key_services() -> [KeyService; 7] {
    use text::*;
    [
        KeyService { row: rows::DEEPL_KEY, engine: "DeepL_API", name: "deepl_auth_key", label: deepl_auth_key::LABEL, page: "https://www.deepl.com/ja/your-account/keys", model: None },
        KeyService { row: rows::GOOGLE_KEY, engine: "Google_Cloud_API", name: "google_cloud_auth_key", label: google_cloud_auth_key::LABEL, page: "https://console.cloud.google.com/apis/credentials", model: None },
        KeyService {
            row: rows::PLAMO_KEY,
            engine: "Plamo_API",
            name: "plamo_auth_key",
            label: plamo_auth_key::LABEL,
            page: "https://plamo.preferredai.jp/api",
            model: Some(ModelChoice { row: rows::PLAMO_MODEL, name: "selected_plamo_model", label: select_plamo_model::LABEL, saved: |config| config.translation().plamo_model, offered: |config| config.read(keys::SELECTABLE_PLAMO_MODEL_LIST) }),
        },
        KeyService {
            row: rows::GEMINI_KEY,
            engine: "Gemini_API",
            name: "gemini_auth_key",
            label: gemini_auth_key::LABEL,
            page: "https://aistudio.google.com/api-keys",
            model: Some(ModelChoice { row: rows::GEMINI_MODEL, name: "selected_gemini_model", label: select_gemini_model::LABEL, saved: |config| config.translation().gemini_model, offered: |config| config.read(keys::SELECTABLE_GEMINI_MODEL_LIST) }),
        },
        KeyService {
            row: rows::OPENAI_KEY,
            engine: "OpenAI_API",
            name: "openai_auth_key",
            label: openai_auth_key::LABEL,
            page: "https://platform.openai.com/api-keys",
            model: Some(ModelChoice { row: rows::OPENAI_MODEL, name: "selected_openai_model", label: select_openai_model::LABEL, saved: |config| config.translation().openai_model, offered: |config| config.read(keys::SELECTABLE_OPENAI_MODEL_LIST) }),
        },
        KeyService {
            row: rows::GROQ_KEY,
            engine: "Groq_API",
            name: "groq_auth_key",
            label: groq_auth_key::LABEL,
            page: "https://console.groq.com/keys",
            model: Some(ModelChoice { row: rows::GROQ_MODEL, name: "selected_groq_model", label: select_groq_model::LABEL, saved: |config| config.translation().groq_model, offered: |config| config.read(keys::SELECTABLE_GROQ_MODEL_LIST) }),
        },
        KeyService {
            row: rows::OPENROUTER_KEY,
            engine: "OpenRouter_API",
            name: "openrouter_auth_key",
            label: openrouter_auth_key::LABEL,
            page: "https://openrouter.ai/keys",
            model: Some(ModelChoice {
                row: rows::OPENROUTER_MODEL,
                name: "selected_openrouter_model",
                label: select_openrouter_model::LABEL,
                saved: |config| config.translation().openrouter_model,
                offered: |config| config.read(keys::SELECTABLE_OPENROUTER_MODEL_LIST),
            }),
        },
    ]
}

/// A server of one's own that the page checks the connection to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Server {
    LmStudio,
    Ollama,
}

impl Server {
    fn name(self) -> &'static str {
        match self {
            Self::LmStudio => "lmstudio",
            Self::Ollama => "ollama",
        }
    }
}

/// The page over a [`CoreLink`].
#[derive(Default)]
pub struct TranslationPage {
    /// The address of the OpenAI-compatible server last sent, and one the core did not save
    /// alone because a key is saved: a key typed after it goes with it.
    compatible_sent: Option<String>,
    compatible_unsaved: Option<String>,
    /// The address the last key of the OpenAI-compatible server was sent with: its success ends
    /// only that address's wait, not one refused after it.
    compatible_key_pair: Option<String>,
    writes: Writes,
    texts: Texts,
    downloads: ModelDownloads,
    /// The translation catalog as read last: the names of the models added to it.
    catalog: Option<Value>,
    catalog_read: RequestSlot,
    /// Whether each server was reached at its last check, as read last.
    connected: HashMap<Server, bool>,
    connected_reads: Vec<(Server, RequestSlot)>,
    /// Servers whose read under way was sent before a change that may change its answer: that
    /// answer is not taken, and the server is read again once it comes.
    read_again: Vec<Server>,
    /// Servers whose last check the core refused (reached, but with no model): no connection
    /// until the next check or a new address.
    check_failed: Vec<Server>,
    /// Whether the page read since it was shown.
    asked: bool,
    asked_at: Option<Instant>,
    /// The non-commercial model whose license is asked for, and whether it was agreed to.
    license_for: Option<String>,
    license_agreed: bool,
    /// What the rows of the download list answered in this frame, for the review after them.
    pressed: RowAction,
    /// A link that could not be opened, said with its address.
    link_failed: Option<String>,
    was_ready: bool,
}

impl TranslationPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// The downloads of the page's models.
    pub fn downloads_mut(&mut self) -> &mut ModelDownloads {
        &mut self.downloads
    }

    /// Whether the server was reached at its last check; none while it is not known.
    pub fn connected(&self, server: Server) -> Option<bool> {
        self.connected.get(&server).copied()
    }

    /// The model whose license is asked for.
    pub fn license_asked(&self) -> Option<&str> {
        self.license_for.as_deref()
    }

    /// Takes what the core would have said, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, catalog: Option<Value>, connected: &[(Server, bool)]) {
        self.catalog = catalog;
        self.connected = connected.iter().copied().collect();
    }

    fn read_connected(&mut self, link: &CoreLink, server: Server) {
        if self.connected_reads.iter().any(|(read, slot)| *read == server && slot.is_pending()) {
            // The read under way may tell how things were before: it is asked again after it.
            if !self.read_again.contains(&server) {
                self.read_again.push(server);
            }
            return;
        }
        let mut slot = RequestSlot::new();
        slot.send(link, &endpoint::get_data(&format!("connected_{}", server.name())), None);
        self.connected_reads.push((server, slot));
    }

    /// Once a frame while the page is shown: reads what the core keeps once, takes the answers,
    /// and reads again after a change that may change it. Returns how long until the next look.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, ..Self::default() };
        }
        if !ready {
            return None;
        }
        self.writes.poll(link);
        // An address the core refused alone is kept for the key typed next; a key saved with
        // it, or an address saved, ends that.
        if self.writes.take_ended(rows::COMPATIBLE_URL) {
            let sent = self.compatible_sent.take();
            match self.writes.refusal_code(rows::COMPATIBLE_URL) {
                // Refused because a key is saved: the address waits for the key typed next.
                Some(code) if code == CREDENTIAL_REENTRY_REQUIRED => self.compatible_unsaved = sent,
                // Refused for itself: the row says why, and the user corrects the address.
                Some(_) => {}
                None if self.writes.refusal(rows::COMPATIBLE_URL).is_some() => {}
                None => self.compatible_unsaved = None,
            }
        }
        if self.writes.take_ended(rows::COMPATIBLE_KEY) {
            let pair = self.compatible_key_pair.take();
            if self.writes.refusal(rows::COMPATIBLE_KEY).is_none() && self.compatible_unsaved == pair {
                self.compatible_unsaved = None;
            }
        }
        let due = self.asked_at.is_some_and(|at| now.saturating_duration_since(at) >= READ_AGAIN);
        if !self.asked || (due && self.catalog.is_none() && !self.catalog_read.is_pending()) {
            self.asked = true;
            self.asked_at = Some(now);
            self.catalog_read.send(link, &endpoint::get_data("translation_catalog"), None);
            for server in [Server::LmStudio, Server::Ollama] {
                self.read_connected(link, server);
            }
            // Shown again: a model may have been downloaded from another page meanwhile.
            self.downloads.read_state_again();
        }
        if let Some(Ok(catalog)) = self.catalog_read.poll(link).map(|reply| reply.outcome) {
            self.catalog = Some(catalog);
        }
        let mut answered = Vec::new();
        let mut stale = Vec::new();
        let read_again = &mut self.read_again;
        self.connected_reads.retain_mut(|(server, slot)| match slot.poll(link) {
            Some(reply) => {
                if let Some(at) = read_again.iter().position(|again| again == server) {
                    // Sent before the change: its answer is not taken.
                    read_again.remove(at);
                    stale.push(*server);
                } else if let Ok(Value::Bool(connected)) = reply.outcome {
                    answered.push((*server, connected));
                }
                false
            }
            None => slot.is_pending(),
        });
        // A check that found no model stays failed: a read of the core's value does not undo it.
        let check_failed = &self.check_failed;
        self.connected.extend(answered.into_iter().map(|(server, connected)| (server, connected && !check_failed.contains(&server))));
        for server in stale {
            self.read_connected(link, server);
        }
        // A check, or a new address, says anew whether the server is reached.
        for (server, rows) in [(Server::LmStudio, [rows::LMSTUDIO_CONNECTION, rows::LMSTUDIO_URL]), (Server::Ollama, [rows::OLLAMA_CONNECTION, rows::OLLAMA_URL])] {
            let checked = self.writes.take_ended(rows[0]);
            let moved = self.writes.take_ended(rows[1]);
            if checked || moved {
                // A check the core refused (the server answered with no model) is no
                // connection, also where the server was reached: it is not read back as one.
                if checked && !moved && self.writes.refusal(rows[0]).is_some() {
                    self.connected.insert(server, false);
                    // Kept until the next check or a new address: the core's own value still
                    // says that the server was reached, and is not read back as a connection.
                    if !self.check_failed.contains(&server) {
                        self.check_failed.push(server);
                    }
                } else {
                    self.check_failed.retain(|failed| *failed != server);
                    self.read_connected(link, server);
                }
            }
        }
        // A model added to the catalog may have been downloaded: its name is read again.
        let wait = self.downloads.poll(link, now);
        let reading = self.catalog_read.is_pending() || !self.connected_reads.is_empty() || BUSY_ROWS.iter().any(|row| self.writes.is_pending(row));
        let next = if self.catalog.is_none() { Some(READ_AGAIN) } else { None };
        match (wait, reading, next) {
            (Some(wait), _, _) => Some(wait),
            (None, true, _) => Some(Duration::from_millis(100)),
            (None, false, next) => next,
        }
    }

    /// The page is no longer shown: what was typed and not saved is saved now, as when the
    /// keyboard leaves a field, and nothing more is read until it is shown again. Its host calls
    /// this for every frame that draws another page; it sends at most once.
    pub fn left(&mut self, config: &Config, link: Option<&CoreLink>) {
        for (id, typed) in self.texts.take_left() {
            self.save_text(id, &typed, config, link);
        }
        self.asked = false;
        self.asked_at = None;
    }

    /// Whether a change sent from the page still waits for the core's answer: the app waits
    /// for it before it stops the core.
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    /// Checks what was typed into a field and sends it, or says why it is not sent.
    fn save_text(&mut self, id: &'static str, typed: &str, config: &Config, link: Option<&CoreLink>) {
        let Some(link) = link else { return };
        let translation = config.translation();
        let (name, value, problem): (String, Value, Option<String>) = match id {
            rows::TEMPERATURE => {
                let typed = typed.trim();
                ("llm_translation_temperature".into(), json!(typed), (!temperature_holds(typed)).then(|| text::llm_translation_temperature::errors::INVALID.to_string()))
            }
            rows::LMSTUDIO_URL | rows::OLLAMA_URL => {
                let typed = typed.trim();
                let (name, invalid) = if id == rows::LMSTUDIO_URL { ("lmstudio_url", text::lmstudio_url::errors::INVALID) } else { ("ollama_url", text::ollama_url::errors::INVALID) };
                (name.into(), json!(typed), (!server_url_holds(typed)).then(|| invalid.to_string()))
            }
            rows::COMPATIBLE_URL => {
                self.compatible_sent = Some(typed.trim().to_owned());
                ("openai_compatible_url".into(), json!(typed.trim()), None)
            }
            rows::PAPAGO_ID => {
                let typed = typed.trim();
                // An empty field keeps the saved ID: it is not a change to send.
                if typed.is_empty() {
                    self.texts.sent(id);
                    return;
                }
                ("papago_client_id".into(), json!(typed), (!client_id_holds(typed)).then(|| text::papago_client_id::errors::INVALID.to_string()))
            }
            // A key: an empty field keeps the saved key, and nothing is sent.
            key => {
                if typed.trim().is_empty() {
                    return;
                }
                let Some(name) = key_name(key) else { return };
                // A key of the OpenAI-compatible server goes with the address the core did not
                // save alone, never to the address saved before.
                if key == rows::COMPATIBLE_KEY && self.writes.is_pending(rows::COMPATIBLE_URL) {
                    return;
                }
                let pair = if key == rows::COMPATIBLE_KEY { self.compatible_unsaved.clone() } else { None };
                if key == rows::COMPATIBLE_KEY {
                    self.compatible_key_pair = pair.clone();
                }
                match pair {
                    Some(url) => (format!("{name}_and_url"), json!({ "url": url, "auth_key": typed }), None),
                    None => (name.to_owned(), json!(typed), None),
                }
            }
        };
        if let Some(problem) = problem {
            self.texts.set_problem(id, Some(problem));
            return;
        }
        let saved = match id {
            rows::TEMPERATURE => Some(translation.llm_temperature),
            rows::LMSTUDIO_URL => Some(translation.lmstudio_url),
            rows::OLLAMA_URL => Some(translation.ollama_url),
            rows::COMPATIBLE_URL => Some(translation.openai_compatible_url),
            rows::PAPAGO_ID => Some(translation.papago_client_id),
            _ => None,
        };
        if saved.as_ref().is_some_and(|saved| value.as_str() == Some(saved.as_str())) {
            // The saved address of the OpenAI-compatible server again: an address the core did
            // not save alone is given up, and a key typed next goes to the saved one alone.
            if id == rows::COMPATIBLE_URL {
                self.compatible_unsaved = None;
                self.compatible_sent = None;
            }
            self.texts.sent(id);
            return;
        }
        if self.writes.send(link, id, &endpoint::set_data(&name), Some(&value)) {
            self.texts.sent(id);
        }
    }

    /// Draws the model that translates on this PC and its downloads: the page's first part.
    pub fn show_local(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let ready = link.is_some_and(CoreLink::is_ready);
        page.section(ui, sections::TRANSLATION_LOCAL, |ui, page| {
            setting_group(ui, theme, &tr!(text::local_section::LABEL).to_string(), |ui| {
                ui.text(tr!(text::local_section::DESC)).w_fill().text_size(theme.typography.description).text_color(theme.palette.description_text);
                self.show_model(ui, theme, page, config, link, ready);
                ui.text(tr!(download_text::HELP)).w_fill().text_size(theme.typography.description).text_color(theme.palette.description_text);
                // Nothing is downloaded from here: each row opens its review.
                let ids: Vec<String> = self.downloads.models().iter().filter(|model| model.target == "translation").map(|model| model.id.clone()).collect();
                if let Some(refusal) = self.downloads.refusal() {
                    status_readout(ui, theme, ReadoutTone::Failed, &refusal);
                }
                self.downloads.use_devices(config);
                if !ids.is_empty() {
                    ModelDownloads::layout_switch(ui, theme, config, &mut |control| page.tab_stop(control));
                }
                let pressed = self.downloads.show_rows(ui, theme, Some(config), link, &mut |control| page.tab_stop(control), Some(&ids));
                self.pressed = pressed;
            });
        });
    }

    /// The model that translates on this PC: one of the ones on this PC.
    fn show_model(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool) {
        let saved = config.translation().weight_type;
        let on_pc = config.offered().weight_types;
        let names = self.catalog_names();
        let mut options: Vec<(String, String)> = Vec::new();
        for weight in BUILT_IN {
            if weight.id == saved || on_pc.get(weight.id).and_then(Value::as_bool) == Some(true) {
                options.push((weight.id.to_owned(), weight.name.to_owned()));
            }
        }
        if let Some(on_pc) = on_pc.as_object() {
            for (weight, there) in on_pc {
                if weight.contains(':') && (there.as_bool() == Some(true) || *weight == saved) {
                    let name = names.get(weight).cloned().unwrap_or_else(|| weight.split_once(':').map_or(weight.clone(), |(_, id)| id.to_owned()));
                    options.push((weight.clone(), name));
                }
            }
        }
        if !options.iter().any(|(id, _)| *id == saved) {
            options.push((saved.clone(), saved.clone()));
        }
        let pending = self.writes.is_pending(rows::MODEL);
        let refusal = self.writes.refusal(rows::MODEL).map(str::to_owned);
        let chosen = choice_row(
            ui,
            theme,
            page,
            ChoiceRow { id: rows::MODEL, label: text::ctranslate2_weight_type::LABEL, description: Some(text::ctranslate2_weight_type::DESC), value: &saved, options: &options, disabled: !ready || pending, refusal: refusal.as_deref() },
        );
        // What the model in use may be used for.
        let license = match built_in(&saved) {
            Some(weight) if weight.non_commercial => (true, tr!(text::ctranslate2_weight_type::LICENSE_NON_COMMERCIAL, license = weight.license).to_string()),
            Some(weight) => (false, tr!(text::ctranslate2_weight_type::LICENSE_COMMERCIAL, license = weight.license).to_string()),
            None => (false, text::ctranslate2_weight_type::CUSTOM_MODEL.to_string()),
        };
        note(ui, theme, &license.1, license.0);
        if let Some(chosen) = chosen {
            match built_in(&chosen) {
                // A non-commercial license is agreed to first, in its dialog.
                Some(weight) if weight.non_commercial => {
                    self.license_for = Some(chosen);
                    self.license_agreed = false;
                    ui.open_dialog(LICENSE_DIALOG);
                }
                _ => {
                    if let Some(link) = link {
                        self.writes.send(link, rows::MODEL, &endpoint::set_data("selected_ctranslate2_weight_type"), Some(&json!(chosen)));
                    }
                }
            }
            ui.request_repaint();
        }
    }

    /// The names of the models added to the translation catalog, by their weight's id.
    fn catalog_names(&self) -> HashMap<String, String> {
        let engines = self.catalog.as_ref().and_then(|catalog| catalog.get("engine")).and_then(Value::as_array);
        engines
            .into_iter()
            .flatten()
            .filter_map(|entry| Some((entry.get("weight")?.as_str()?.to_owned(), entry.get("name")?.as_str()?.to_owned())))
            .collect()
    }

    /// Draws the APIs and the servers, and the temperature under "More settings": the page's
    /// part after the processing device. Then the reviews and dialogs over the page.
    #[allow(clippy::too_many_arguments)]
    pub fn show_rest(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, urls: &dyn UrlOpener, now: Instant) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let mut open: Option<&'static str> = None;

        page.section(ui, sections::TRANSLATION_API, |ui, page| {
            setting_group(ui, theme, &tr!(text::api_section::LABEL).to_string(), |ui| {
                ui.text(tr!(text::api_section::DESC)).w_fill().text_size(theme.typography.description).text_color(theme.palette.description_text);
                ui.text(tr!(text::LLM_PRIVACY_LEAD)).w_fill().text_size(theme.typography.description).text_color(theme.palette.description_text);
                let saved_keys = config.read(keys::AUTH_KEYS);
                for service in key_services() {
                    let has_key = saved_keys.has(service.engine);
                    let description = (service.row == rows::DEEPL_KEY).then(|| tr!(text::deepl_auth_key::DESC, translator = main_page::TRANSLATOR.to_string()).to_string());
                    let description = description.or_else(|| (service.row == rows::GOOGLE_KEY).then(|| text::google_cloud_auth_key::DESC.to_string()));
                    if self.key_row(ui, theme, page, link, ready, KeyRow { id: service.row, name: service.name, label: service.label, description: description.as_deref(), has_key, page_url: Some(service.page), pair_url: None }).get_key {
                        open = Some(service.page);
                    }
                    if service.row == rows::GOOGLE_KEY {
                        self.show_papago(ui, theme, page, config, link, ready, saved_keys.has("Papago_API"), &mut open);
                    }
                    if let Some(model) = &service.model {
                        let blocked = (!has_key).then(|| common_text::CORRECT_AUTH_KEY_REQUIRED.to_string());
                        self.model_row(ui, theme, page, config, link, ready, model, blocked);
                    }
                }
            });
        });

        page.section(ui, sections::TRANSLATION_SERVERS, |ui, page| {
            for server in [Server::LmStudio, Server::Ollama] {
                let title = if server == Server::LmStudio { "LM Studio" } else { "Ollama" };
                // i18n-exempt: the servers' names
                setting_group(ui, theme, title, |ui| self.show_server(ui, theme, page, config, link, ready, server));
            }
            // The group names the server; its rows say only what they set. "OpenAI-compatible"
            // is one word that does not break, and a narrow window keeps the rows whole.
            setting_group(ui, theme, &tr!(own_text::COMPATIBLE_TITLE).to_string(), |ui| {
                let translation = config.translation();
                self.show_text(ui, theme, page, config, link, ready, rows::COMPATIBLE_URL, own_text::COMPATIBLE_URL, Some(text::openai_compatible_url::DESC), &translation.openai_compatible_url);
                let has_key = config.read(keys::AUTH_KEYS).has("OpenAI_Compatible");
                let pair = self.compatible_unsaved.clone();
                // The key waits for a change of the address on its way: the core would check it
                // with the address saved before.
                let url_saving = self.writes.is_pending(rows::COMPATIBLE_URL);
                let key_waited = self.writes.is_pending(rows::COMPATIBLE_KEY);
                let action = self.key_row(ui, theme, page, link, ready && !url_saving, KeyRow { id: rows::COMPATIBLE_KEY, name: "openai_compatible_auth_key", label: own_text::COMPATIBLE_KEY, description: None, has_key, page_url: None, pair_url: pair.as_deref() });
                // A request sent now: a key sent with an address notes that address for its
                // answer; a key sent alone, or a deletion, notes none.
                if !key_waited && self.writes.is_pending(rows::COMPATIBLE_KEY) {
                    self.compatible_key_pair = action.sent_with;
                }
                let model = ModelChoice {
                    row: rows::COMPATIBLE_MODEL,
                    name: "selected_openai_compatible_model",
                    label: own_text::COMPATIBLE_MODEL,
                    saved: |config| config.translation().openai_compatible_model,
                    offered: |config| config.read(keys::SELECTABLE_OPENAI_COMPATIBLE_MODEL_LIST),
                };
                self.model_row(ui, theme, page, config, link, ready, &model, None);
            });
        });

        page.advanced(ui, |ui, page| {
            page.section(ui, sections::TRANSLATION_LLM, |ui, page| {
                setting_group(ui, theme, &tr!(text::SECTION_LABEL_LLM_OPTIONS).to_string(), |ui| {
                    let saved = config.translation().llm_temperature;
                    self.show_text(ui, theme, page, config, link, ready, rows::TEMPERATURE, text::llm_translation_temperature::LABEL, Some(text::llm_translation_temperature::DESC), &saved);
                });
            });
        });

        if let Some(url) = &self.link_failed {
            status_readout(ui, theme, ReadoutTone::Failed, &tr!(astarot_i18n::keys::model_downloads::LINK_ERROR).to_string());
            // i18n-exempt: a URL to copy
            ui.text(url).mono().w_fill().text_size(theme.typography.description).selectable();
        }
        if let Some(url) = open {
            self.link_failed = urls.open(url).is_err().then(|| url.to_owned());
            ui.request_repaint();
        }

        self.show_license_dialog(ui, theme, link, ready, urls);
        let pressed = std::mem::take(&mut self.pressed);
        self.downloads.after_rows(ui, theme, None, link, urls, now, pressed);
    }

    /// A row with a text field, saved on Enter and when the keyboard leaves it.
    #[allow(clippy::too_many_arguments)]
    fn show_text(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, id: &'static str, label: Key, description: Option<Key>, saved: &str) {
        let pending = self.writes.is_pending(id);
        let refusal = self.writes.refusal(id).map(str::to_owned);
        // The field fills its row, so that a narrow window keeps the whole row in view.
        let name = label.to_string();
        let description = description.map(|key| key.to_string());
        let (mut focused, mut submitted) = (false, false);
        setting_row_with_focus(ui, theme, &name, description.as_deref(), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let spec = TextSpec { id, name: &name, description: description.as_deref(), saved, width: None, disabled: !ready, pending };
                (focused, submitted) = text_field(ui, page, &mut self.texts, spec);
                said_under(ui, theme, None, self.texts.problem(id).or(refusal.as_deref()));
            });
            focused
        });
        // Enter on the saved address of the OpenAI-compatible server gives up an address that
        // waits for a key, also when nothing was typed (the field shows the saved one).
        if submitted && id == rows::COMPATIBLE_URL && self.texts.text(id).unwrap_or(saved).trim() == saved.trim() {
            self.compatible_unsaved = None;
        }
        if let Some(typed) = self.texts.settle(id, saved, focused, submitted) {
            self.save_text(id, &typed, config, link);
        }
    }

    /// The Papago Client ID and its secret.
    #[allow(clippy::too_many_arguments)]
    fn show_papago(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, has_key: bool, open: &mut Option<&'static str>) {
        let saved = config.translation().papago_client_id;
        self.show_text(ui, theme, page, config, link, ready, rows::PAPAGO_ID, text::papago_client_id::LABEL, Some(text::papago_client_id::DESC), &saved);
        let page_url = "https://www.ncloud.com/product/aiService/papagoTranslation";
        // The core checks the secret with the Client ID it has saved: while a new ID is on its
        // way, the secret waits, so that it is not checked against the ID before.
        let id_saving = self.writes.is_pending(rows::PAPAGO_ID);
        if self.key_row(ui, theme, page, link, ready && !id_saving, KeyRow { id: rows::PAPAGO_KEY, name: "papago_auth_key", label: text::papago_auth_key::LABEL, description: None, has_key, page_url: Some(page_url), pair_url: None }).get_key {
            *open = Some(page_url);
        }
    }

    /// A row with an API key ([`key_row`]). Answers what was done.
    fn key_row(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, ready: bool, row: KeyRow<'_>) -> KeyAction {
        key_row(ui, theme, page, &mut self.texts, &mut self.writes, link, ready, row)
    }

    /// The model of a service, among the ones it lists.
    #[allow(clippy::too_many_arguments)]
    fn model_row(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, model: &ModelChoice, blocked: Option<String>) {
        let saved = (model.saved)(config).unwrap_or_default();
        let mut options: Vec<(String, String)> = (model.offered)(config).iter().filter_map(Value::as_str).map(|name| (name.to_owned(), name.to_owned())).collect();
        if !saved.is_empty() && !options.iter().any(|(name, _)| *name == saved) {
            options.insert(0, (saved.clone(), saved.clone()));
        }
        if options.is_empty() {
            options.push((String::new(), String::new()));
        }
        let pending = self.writes.is_pending(model.row);
        let refusal = self.writes.refusal(model.row).map(str::to_owned);
        let disabled = !ready || pending || blocked.is_some() || options.iter().all(|(name, _)| name.is_empty());
        let chosen = choice_row(ui, theme, page, ChoiceRow { id: model.row, label: model.label, description: None, value: &saved, options: &options, disabled, refusal: refusal.as_deref() });
        if let Some(blocked) = &blocked {
            note(ui, theme, blocked, true);
        }
        if let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty())
            && let Some(link) = link
        {
            self.writes.send(link, model.row, &endpoint::set_data(model.name), Some(&json!(chosen)));
            ui.request_repaint();
        }
    }

    /// LM Studio or Ollama: the address, the check of the connection and the model.
    #[allow(clippy::too_many_arguments)]
    fn show_server(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, ready: bool, server: Server) {
        let translation = config.translation();
        let (url_row, connection_row, url, url_label, url_description, check_label) = match server {
            Server::LmStudio => (rows::LMSTUDIO_URL, rows::LMSTUDIO_CONNECTION, translation.lmstudio_url.clone(), own_text::LMSTUDIO_URL, None, text::lmstudio_connection_check::LABEL),
            Server::Ollama => (rows::OLLAMA_URL, rows::OLLAMA_CONNECTION, translation.ollama_url.clone(), text::ollama_url::LABEL, Some(text::ollama_url::DESC), text::ollama_connection_check::LABEL),
        };
        // The address and the check of one server go one after the other: a check that read the
        // address before a change of it would end on the server before. The address takes no
        // change while a check runs, and no check starts while a change of it waits.
        let checking = self.writes.is_pending(connection_row);
        // The model of the server goes in the same line: while it is being set, neither the
        // address nor the check starts, and it is not chosen while either of them, or the read
        // of the connection after them, is under way.
        let model_row_id = match server {
            Server::LmStudio => rows::LMSTUDIO_MODEL,
            Server::Ollama => rows::OLLAMA_MODEL,
        };
        let model_pending = self.writes.is_pending(model_row_id);
        self.show_text(ui, theme, page, config, link, ready && !checking && !model_pending, url_row, url_label, url_description, &url);

        // Whether it was reached at its last check, and the check.
        let connected = self.connected(server);
        let label = check_label.to_string();
        let mut check = false;
        setting_row_with_focus(ui, theme, &label, None, |ui| {
            let mut focused = false;
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let (tone, words) = match (checking, connected) {
                    (true, _) => (ReadoutTone::Info, Some(common_text::connection_check::CHECKING)),
                    (false, Some(true)) => (ReadoutTone::Active, Some(common_text::connection_check::CONNECTED)),
                    (false, Some(false)) => (ReadoutTone::Warning, Some(common_text::connection_check::DISCONNECTED)),
                    (false, None) => (ReadoutTone::Info, None),
                };
                if let Some(words) = words {
                    status_readout(ui, theme, tone, &words.to_string());
                }
                let words = common_text::connection_check::BUTTON_LABEL.to_string();
                let said = [label.as_str(), words.as_str()].join(": ");
                let off = !ready || checking || model_pending || self.writes.is_pending(url_row);
                let button = ui.button(&words).small().outline().disabled(off).aria_label(&said).response();
                land(ui, page, connection_row, &button, off);
                check = button.clicked() && !off;
                focused = button.focused();
                said_under(ui, theme, None, self.writes.refusal(connection_row));
            });
            focused
        });
        if check && let Some(link) = link {
            self.writes.send(link, connection_row, &endpoint::run(&format!("{}_connection", server.name())), None);
            ui.request_repaint();
        }

        let model = match server {
            Server::LmStudio => ModelChoice { row: rows::LMSTUDIO_MODEL, name: "selected_lmstudio_model", label: text::select_lmstudio_model::LABEL, saved: |config| config.translation().lmstudio_model, offered: |config| config.read(keys::SELECTABLE_LMSTUDIO_MODEL_LIST) },
            Server::Ollama => ModelChoice { row: rows::OLLAMA_MODEL, name: "selected_ollama_model", label: text::select_ollama_model::LABEL, saved: |config| config.translation().ollama_model, offered: |config| config.read(keys::SELECTABLE_OLLAMA_MODEL_LIST) },
        };
        let required = match server {
            Server::LmStudio => text::select_lmstudio_model::CONNECTION_REQUIRED,
            Server::Ollama => text::select_ollama_model::CONNECTION_REQUIRED,
        };
        let reading = self.connected_reads.iter().any(|(read, slot)| *read == server && slot.is_pending());
        let settling = checking || reading || self.writes.is_pending(url_row);
        let blocked = if settling {
            Some(common_text::connection_check::CHECKING.to_string())
        } else {
            (connected != Some(true)).then(|| required.to_string())
        };
        self.model_row(ui, theme, page, config, link, ready, &model, blocked);
    }

    /// The question before a model with a non-commercial license is used.
    fn show_license_dialog(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, ready: bool, urls: &dyn UrlOpener) {
        if !ui.is_dialog_open(LICENSE_DIALOG) {
            self.license_for = None;
            return;
        }
        let Some(weight) = self.license_for.as_deref().and_then(built_in) else {
            ui.close_dialog(LICENSE_DIALOG);
            return;
        };
        let (mut cancel, mut agree, mut open) = (false, false, None);
        let title = text::ctranslate2_weight_type::CONFIRM_TITLE.to_string();
        let mut agreed = self.license_agreed;
        dialog(ui, theme, LICENSE_DIALOG, &title, |ui| {
            ui.column().w_fill().gap(theme.spacing.small).children(|ui| {
                ui.text(tr!(text::ctranslate2_weight_type::CONFIRM_BODY, weight_type = weight.name, license = weight.license)).w_fill();
                ui.row().gap(theme.spacing.small).children(|ui| {
                    if let Some(url) = weight.license_url
                        && ui.button(tr!(text::ctranslate2_weight_type::LICENSE_LINK)).small().outline().clicked()
                    {
                        open = Some(url);
                    }
                    if ui.button(tr!(text::ctranslate2_weight_type::MODEL_CARD_LINK)).small().outline().clicked() {
                        open = Some(weight.model_card_url);
                    }
                });
                ui.checkbox(&mut agreed, tr!(text::ctranslate2_weight_type::CONFIRM_CHECK));
                let (no, yes) = (text::ctranslate2_weight_type::CONFIRM_CANCEL.to_string(), text::ctranslate2_weight_type::CONFIRM_SELECT.to_string());
                (cancel, agree) = review_buttons(ui, theme.spacing.small, &no, &yes, agreed, !ready);
            });
        });
        self.license_agreed = agreed;
        if let Some(url) = open {
            self.link_failed = urls.open(url).is_err().then(|| url.to_owned());
        }
        if agree && let Some(link) = link {
            let request = json!({ "weight_type": weight.id, "accept_non_commercial_license": true });
            self.writes.send(link, rows::MODEL, &endpoint::set_data("selected_ctranslate2_weight_type"), Some(&request));
        }
        if cancel || agree {
            ui.close_dialog(LICENSE_DIALOG);
            self.license_for = None;
            ui.request_repaint();
        }
    }
}

/// A line under a row that wraps in a narrow window: what a choice means, or why it waits.
fn note(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, warning: bool) {
    let color = if warning { theme.palette.state_failed } else { theme.palette.secondary_text };
    ui.text(words).w_fill().text_size(theme.typography.description).text_color(color);
}

/// The rows whose change keeps the page looking while it waits.
const BUSY_ROWS: &[&str] = &[rows::MODEL, rows::LMSTUDIO_CONNECTION, rows::OLLAMA_CONNECTION, rows::LMSTUDIO_URL, rows::OLLAMA_URL];

/// The key's name in its endpoints, by its row.
fn key_name(row: &str) -> Option<&'static str> {
    if row == rows::COMPATIBLE_KEY {
        return Some("openai_compatible_auth_key");
    }
    if row == rows::PAPAGO_KEY {
        return Some("papago_auth_key");
    }
    key_services().into_iter().find(|service| service.row == row).map(|service| service.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temperature_is_empty_or_from_0_to_2_with_two_decimals_at_most() {
        for good in ["", "0", "0.3", "1.25", "2", "2.0", "2.00"] {
            assert!(temperature_holds(good), "{good}");
        }
        for bad in ["2.01", "3", "-1", "0.123", "1.", ".5", "10", "a", " 1"] {
            assert!(!temperature_holds(bad), "{bad}");
        }
    }

    #[test]
    fn a_server_address_is_http_or_https_without_spaces() {
        assert!(server_url_holds("http://127.0.0.1:1234/v1"));
        assert!(server_url_holds("https://studio.local:11434"));
        assert!(!server_url_holds("127.0.0.1:1234"));
        assert!(!server_url_holds("http://"));
        assert!(!server_url_holds("http://a b"));
        assert!(!server_url_holds("ftp://host"));
        // The scheme in any case, as the core takes it.
        assert!(server_url_holds("HTTP://127.0.0.1:1234/v1"));
        assert!(!server_url_holds("HTTP:// a"));
    }

    #[test]
    fn a_client_id_is_one_line_of_256_characters_at_most() {
        assert!(client_id_holds(&"a".repeat(256)));
        assert!(!client_id_holds(&"a".repeat(257)));
        assert!(!client_id_holds("a\nb"));
    }

    #[test]
    fn every_key_row_knows_its_endpoint() {
        for row in [rows::DEEPL_KEY, rows::GOOGLE_KEY, rows::PAPAGO_KEY, rows::PLAMO_KEY, rows::GEMINI_KEY, rows::OPENAI_KEY, rows::GROQ_KEY, rows::OPENROUTER_KEY, rows::COMPATIBLE_KEY] {
            assert!(key_name(row).is_some_and(|name| name.ends_with("_auth_key")), "{row}");
        }
        assert_eq!(key_name(rows::TEMPERATURE), None);
    }
}
