//! Talk AI setup only. Opening the page reads the catalog and key status.
//! Only the connection button may contact a server. Output and source are
//! choices for a future consent dialog, never instructions to start sending.

use astarot_core::config::{Config, keys};
use astarot_i18n::{
    Key,
    keys::{config_page::common::connection_check, cpui::settings::talk_ai as labels, talk_ai as text},
    tr,
};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme, setting_group, setting_row_with_focus, status_readout};
use serde_json::{Value, json};

use crate::core_link::{CoreLink, RequestSlot, endpoint, talk_ai::Phase};
use crate::setting_rows::{
    ChoiceRow, SwitchRow, TextSpec, Texts, Writes, choice_row, multiline_field, refusal_words, said_under, switch_row, text_field_with,
};
use crate::settings_frame::PageUi;

const PROVIDER: &str = "talk_ai_provider";
const VOICE: &str = "talk_ai_voice";
const INSTRUCTIONS: &str = "talk_ai_instructions";
const URL: &str = "talk_ai_local_url";
const MODEL: &str = "talk_ai_gemini_model";
const OPENAI_KEY: &str = "talk_ai_auth_key";
const GEMINI_KEY: &str = "talk_ai_gemini_auth_key";

fn locked(phase: Phase) -> bool {
    !matches!(phase, Phase::Idle | Phase::Failed)
}

#[derive(Default)]
struct Read {
    slot: RequestSlot,
    value: Value,
    error: Option<String>,
}

impl Read {
    fn poll(&mut self, link: &CoreLink) {
        if let Some(reply) = self.slot.poll(link) {
            match reply.outcome {
                Ok(value) => self.value = value,
                Err(e) => self.error = Some(refusal_words(&e, &reply.endpoint)),
            }
        }
    }

    fn request(&mut self, link: &CoreLink, endpoint: &str) {
        self.error = None;
        self.value = Value::Null;
        self.slot.send(link, endpoint, None);
    }
}

#[derive(Default)]
pub struct TalkAiPage {
    open: bool,
    writes: Writes,
    fields: Texts,
    catalog: Read,
    sources: Read,
    openai: Read,
    gemini: Read,
    check: Read,
    virtual_mic: bool,
    source: Option<String>,
}

impl TalkAiPage {
    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    pub fn left(&mut self, link: Option<&CoreLink>) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        for (id, value) in self.fields.take_left() {
            self.save(link, id, value);
        }
        self.fields.forget(OPENAI_KEY);
        self.fields.forget(GEMINI_KEY);
        self.check = Read::default();
        self.virtual_mic = false;
        self.source = None;
    }

    fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
        if !self.open {
            self.catalog.request(link, "/get/data/talk_ai_catalog");
            self.sources.request(link, "/get/data/talk_ai_screen_sources");
        }
        self.catalog.poll(link);
        self.sources.poll(link);
        for (id, read) in [(OPENAI_KEY, &mut self.openai), (GEMINI_KEY, &mut self.gemini)] {
            if self.writes.take_ended(id) || !self.open {
                read.request(link, &endpoint::get_data(id));
            }
            read.poll(link);
        }
        // Keep a rejected address visible for correction. Escape restores the
        // saved address and makes it eligible for an explicit check again.
        if self.writes.take_ended(URL) && self.writes.refusal(URL).is_none() {
            self.fields.sent(URL);
        }
        self.check.poll(link);
        self.open = true;
    }

    fn save(&mut self, link: Option<&CoreLink>, id: &'static str, value: String) {
        let Some(link) = link.filter(|link| !locked(link.talk_ai().phase)) else { return };
        if matches!(id, OPENAI_KEY | GEMINI_KEY) && value.trim().is_empty() {
            return;
        }
        if id == VOICE && self.writes.is_pending(PROVIDER) {
            return;
        }
        if id == INSTRUCTIONS {
            let count = value.chars().count();
            if count > 1000 {
                self.fields.set_problem(id, Some(tr!(text::instructions::errors::TOO_LONG, count = count.to_string()).to_string()));
                return;
            }
        }
        if self.writes.send(link, id, &endpoint::set_data(id), Some(&json!(value))) && id != URL {
            self.fields.sent(id);
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let link = link.filter(|link| link.is_ready());
        if let Some(link) = link {
            self.poll(link);
        } else {
            self.left(None);
        }
        let busy = link.is_some_and(|link| locked(link.talk_ai().phase));
        let edit = link.filter(|_| !busy);
        if busy {
            self.virtual_mic = false;
            self.fields = Texts::default();
            self.check = Read::default();
        }
        page.section(ui, "talk_ai", |ui, page| {
            setting_group(ui, theme, &text::providers::TITLE.to_string(), |ui| {
                status_readout(ui, theme, ReadoutTone::Info, &text::LEAD.to_string());
                if busy {
                    status_readout(ui, theme, ReadoutTone::Warning, &text::LOCKED.to_string());
                }
                if let Some(error) = &self.catalog.error {
                    status_readout(ui, theme, ReadoutTone::Failed, error);
                } else if let Some(items) = self.catalog.value.as_array() {
                    let options: Vec<_> = items
                        .iter()
                        .filter_map(|item| Some((item["id"].as_str()?.to_owned(), item["name"].as_str()?.to_owned())))
                        .collect();
                    let selected = config.read(keys::TALK_AI_PROVIDER);
                    if let Some(next) = choice_row(
                        ui,
                        theme,
                        page,
                        ChoiceRow {
                            id: PROVIDER,
                            label: labels::PROVIDER,
                            description: Some(text::providers::INTRO),
                            value: &selected,
                            options: &options,
                            disabled: edit.is_none() || self.writes.is_pending(PROVIDER) || self.writes.is_pending(VOICE),
                            refusal: self.writes.refusal(PROVIDER),
                        },
                    ) && let Some(link) = edit
                        && self.writes.send(link, PROVIDER, &endpoint::set_data(PROVIDER), Some(&json!(next)))
                    {
                        // The core clears the voice with the provider change. Never submit
                        // the previous voice on focus loss in this same frame.
                        self.fields.forget(VOICE);
                        self.writes.clear_refusal(VOICE);
                    }
                } else {
                    status_readout(ui, theme, ReadoutTone::Info, &text::providers::LOADING.to_string());
                }
            });
            setting_group(ui, theme, &text::providers::group::LOCAL.to_string(), |ui| {
                if let Some(local) = self.catalog.value.as_array().and_then(|items| items.iter().find(|item| item["id"] == "vllm_omni"))
                    && let Some(model) = local["recommended_model"].as_str()
                    && let Some(minimum) = local["minimum_gpu_memory_gib"].as_u64()
                    && let Some(recommended) = local["recommended_gpu_memory_gib"].as_u64()
                {
                    let memory =
                        tr!(text::fact::GPU_VALUE, minimum = minimum.to_string(), recommended = recommended.to_string()).to_string();
                    let guidance = tr!(labels::HARDWARE, model = model, memory = memory).to_string();
                    status_readout(ui, theme, ReadoutTone::Info, &guidance);
                }
                let url = config.read(keys::TALK_AI_LOCAL_URL);
                self.field(ui, theme, page, edit, URL, text::local_url::LABEL, text::local_url::DESC, &url);
                self.connection(ui, theme, page, edit, &url);
                switch_row(
                    ui,
                    theme,
                    page,
                    &mut self.writes,
                    edit,
                    SwitchRow {
                        id: "talk_ai_local_vision",
                        name: "talk_ai_local_vision",
                        label: labels::VISION,
                        description: Some(text::local_vision::DESC),
                        on: config.read(keys::TALK_AI_LOCAL_VISION),
                        blocked: None,
                    },
                );
            });
            setting_group(ui, theme, &text::providers::group::API.to_string(), |ui| {
                status_readout(ui, theme, ReadoutTone::Info, &text::providers::group_help::API.to_string());
                self.field(ui, theme, page, edit, OPENAI_KEY, text::key::LABEL, text::key::DESC, "");
                status_readout(ui, theme, ReadoutTone::Info, &text::fact::DIRECT_CLIENT.to_string());
                self.field(ui, theme, page, edit, GEMINI_KEY, text::key_gemini::LABEL, text::key_gemini::DESC, "");
                self.field(
                    ui,
                    theme,
                    page,
                    edit,
                    MODEL,
                    text::gemini_model::LABEL,
                    text::gemini_model::DESC,
                    &config.read(keys::TALK_AI_GEMINI_MODEL),
                );
            });
            setting_group(ui, theme, &text::behavior::TITLE.to_string(), |ui| {
                if let Some(next) = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        id: "talk_ai_output",
                        label: text::output::LABEL,
                        description: Some(text::output::DESC),
                        value: if self.virtual_mic { "virtual_mic" } else { "headphones" },
                        options: &[
                            ("headphones".into(), text::output::HEADPHONES.to_string()),
                            ("virtual_mic".into(), text::output::VIRTUAL_MIC.to_string()),
                        ],
                        disabled: edit.is_none(),
                        refusal: None,
                    },
                ) {
                    self.virtual_mic = next == "virtual_mic";
                }
                self.field(ui, theme, page, edit, VOICE, labels::VOICE, text::voice::DESC, &config.read(keys::TALK_AI_VOICE));
                self.field(
                    ui,
                    theme,
                    page,
                    edit,
                    INSTRUCTIONS,
                    labels::INSTRUCTIONS,
                    text::instructions::DESC,
                    &config.read(keys::TALK_AI_INSTRUCTIONS),
                );
            });
            if config.read(keys::TALK_AI_PROVIDER) == "vllm_omni" && !config.read(keys::TALK_AI_LOCAL_VISION) {
                status_readout(ui, theme, ReadoutTone::Info, &text::badge::VOICE_ONLY.to_string());
            } else {
                self.screen(ui, theme, page, config, edit);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        edit: Option<&CoreLink>,
        id: &'static str,
        label: Key,
        description: Key,
        saved: &str,
    ) {
        let key = match id {
            OPENAI_KEY => Some(&self.openai),
            GEMINI_KEY => Some(&self.gemini),
            _ => None,
        };
        let pending = self.writes.is_pending(id);
        let disabled =
            edit.is_none() || (id == VOICE && self.writes.is_pending(PROVIDER)) || key.is_some_and(|read| read.slot.is_pending());
        let name = label.to_string();
        let hint = description.to_string();
        let (mut focused, mut submitted, mut remove) = (false, false, false);
        setting_row_with_focus(ui, theme, &name, Some(&hint), |ui| {
            ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| {
                let spec = TextSpec { id, name: &name, description: Some(&hint), saved, width: None, disabled, pending };
                (focused, submitted) = if id == INSTRUCTIONS {
                    multiline_field(ui, page, &mut self.fields, spec)
                } else {
                    text_field_with(ui, page, &mut self.fields, spec, key.is_some())
                };
                if let Some(read) = key {
                    let configured = read.value["configured"] == true;
                    if let Some(error) = &read.error {
                        said_under(ui, theme, None, Some(error));
                    } else if !read.slot.is_pending() {
                        let state = if !configured {
                            text::key::NONE
                        } else if read.value["stored"] == true {
                            text::key::STORED
                        } else {
                            text::key::MEMORY
                        };
                        ui.text(state.to_string()).w_fill();
                    }
                    if configured {
                        let words = text::key::REMOVE.to_string();
                        let button = ui
                            .button(&words)
                            .small()
                            .outline()
                            .aria_label(format!("{name}: {words}"))
                            .disabled(disabled || pending)
                            .response();
                        if !disabled && !pending {
                            page.tab_stop(&button);
                            remove = button.clicked();
                        }
                    }
                }
                let problem = match (id, self.writes.refusal_code(id)) {
                    (MODEL, Some("talk_settings_invalid")) => Some(text::gemini_model::errors::TALK_SETTINGS_INVALID),
                    (VOICE, Some("talk_settings_invalid")) => Some(text::voice::errors::TALK_SETTINGS_INVALID),
                    (INSTRUCTIONS, Some("talk_settings_invalid")) => Some(text::instructions::errors::TALK_SETTINGS_INVALID),
                    _ => None,
                }
                .map(|key| key.to_string());
                said_under(ui, theme, None, self.fields.problem(id).or(problem.as_deref()).or(self.writes.refusal(id)));
            });
            focused
        });
        if remove && let Some(link) = edit {
            self.fields.forget(id);
            self.writes.send(link, id, &endpoint::set_data(id), Some(&Value::Null));
        } else if let Some(value) = self.fields.settle(id, saved, focused, submitted)
            && !disabled
            && !pending
        {
            self.save(edit, id, value);
            ui.request_repaint();
        }
    }

    fn connection(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, edit: Option<&CoreLink>, url: &str) {
        let dirty = self.fields.text(URL) != Some(url) || self.writes.is_pending(URL);
        if dirty {
            self.check = Read::default();
        } else {
            self.writes.clear_refusal(URL);
        }
        let pending = self.check.slot.is_pending();
        let disabled = edit.is_none() || dirty || pending;
        let button = ui.button(connection_check::BUTTON_LABEL.to_string()).outline().disabled(disabled).response();
        if !disabled {
            page.tab_stop(&button);
            if button.clicked()
                && let Some(link) = edit
            {
                self.check.request(link, "/run/check_talk_ai_local_server");
            }
        }
        if let Some(error) = &self.check.error {
            status_readout(ui, theme, ReadoutTone::Failed, error);
        } else {
            let state = if dirty {
                labels::UNSAVED
            } else if self.check.slot.is_pending() {
                text::state::CHECKING
            } else if self.check.value["destination"] != url {
                text::state::ADDRESS_SET
            } else if self.check.value["answered"] == true {
                text::state::ANSWERED
            } else {
                text::state::NO_ANSWER
            };
            if state == text::state::NO_ANSWER {
                let reason = match self.check.value["error"].as_str() {
                    Some("talk_unreachable") => text::errors_local::TALK_UNREACHABLE,
                    Some("talk_endpoint_not_found") => text::errors::TALK_ENDPOINT_NOT_FOUND,
                    Some("talk_handshake_refused") => text::errors::TALK_HANDSHAKE_REFUSED,
                    _ => state,
                };
                status_readout(ui, theme, ReadoutTone::Failed, &reason.to_string());
            } else {
                status_readout(ui, theme, ReadoutTone::Info, &state.to_string());
            }
        }
    }

    fn screen(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, edit: Option<&CoreLink>) {
        use text::screen::{self, detail, interval, long_edge, source};
        setting_group(ui, theme, &screen::TITLE.to_string(), |ui| {
            status_readout(ui, theme, ReadoutTone::Info, &screen::INTRO.to_string());
            if let Some(error) = &self.sources.error {
                status_readout(ui, theme, ReadoutTone::Failed, error);
            }
            let options: Vec<_> = [("window", source::WINDOW), ("vr", source::VR), ("monitor", source::MONITOR)]
                .into_iter()
                .filter(|(id, _)| self.sources.value.as_array().is_some_and(|sources| sources.iter().any(|v| v == id)))
                .map(|(id, label)| (id.to_owned(), label.to_string()))
                .collect();
            if let Some((first, _)) = options.first()
                && let Some(next) = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        id: "talk_ai_screen_source",
                        label: source::LABEL,
                        description: Some(source::DESC),
                        value: self.source.as_ref().unwrap_or(first),
                        options: &options,
                        disabled: edit.is_none(),
                        refusal: None,
                    },
                )
            {
                self.source = Some(next);
            }
            let ms = config.read(keys::TALK_AI_SCREEN_INTERVAL_MS);
            let px = config.read(keys::TALK_AI_SCREEN_LONG_EDGE);
            let intervals = numbers(ms, [500, 1000, 2000, 5000, 10000], |v| {
                let key = if v == 1000 { interval::DEFAULT } else { interval::VALUE };
                key.message().arg("seconds", (v as f64 / 1000.0).to_string()).to_string()
            });
            let edges = numbers(px, [512, 768, 1024, 1536, 2048], |v| {
                let key = if v == 1024 { long_edge::DEFAULT } else { long_edge::VALUE };
                key.message().arg("px", v.to_string()).to_string()
            });
            for (id, label, desc, value, options) in [
                ("talk_ai_screen_interval_ms", labels::INTERVAL, interval::DESC, ms.to_string(), intervals),
                ("talk_ai_screen_long_edge", labels::SIZE, long_edge::DESC, px.to_string(), edges),
                (
                    "talk_ai_screen_detail",
                    labels::DETAIL,
                    detail::DESC,
                    config.read(keys::TALK_AI_SCREEN_DETAIL),
                    vec![
                        ("auto".into(), detail::AUTO.to_string()),
                        ("low".into(), detail::LOW.to_string()),
                        ("high".into(), detail::HIGH.to_string()),
                    ],
                ),
            ] {
                if let Some(next) = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        id,
                        label,
                        description: Some(desc),
                        value: &value,
                        options: &options,
                        disabled: edit.is_none() || self.writes.is_pending(id),
                        refusal: self.writes.refusal(id),
                    },
                ) && let Some(link) = edit
                {
                    let data = next.parse::<i64>().map(Value::from).unwrap_or(Value::String(next));
                    self.writes.send(link, id, &endpoint::set_data(id), Some(&data));
                }
            }
        });
    }
}

fn numbers(saved: i64, choices: [i64; 5], label: impl Fn(i64) -> String) -> Vec<(String, String)> {
    let mut values = choices.to_vec();
    if !values.contains(&saved) {
        values.push(saved);
        values.sort_unstable();
    }
    values.into_iter().map(|v| (v.to_string(), label(v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_modes_lock_from_the_start_request_until_the_session_ends() {
        for phase in [Phase::Starting, Phase::Connecting, Phase::Ready, Phase::Stopping] {
            assert!(locked(phase));
        }
        assert!(!locked(Phase::Idle));
        assert!(!locked(Phase::Failed));
    }

    #[test]
    fn a_saved_interval_between_presets_stays_selected() {
        let options = numbers(750, [500, 1000, 2000, 5000, 10000], |value| value.to_string());
        assert_eq!(options[1].0, "750");
        assert_eq!(options.len(), 6);
    }
}
