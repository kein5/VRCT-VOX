//! Talk AI settings. Only explicit confirmation can start a conversation.
//! The output choice and sharing acknowledgement expire with this visit or start.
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
    ChoiceRow, SwitchRow, TextSpec, Texts, Writes, choice_row, multiline_field, refusal_words, said_under, switch_row,
    text_field_with,
};
use crate::settings_frame::{PageId, PageUi};

mod proxy;
mod transcript;
use proxy::Proxy;

mod avatar;
mod replies;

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
    proxy: Proxy,
    picker_error: Option<Key>,
    transcript: transcript::Transcript,
    writes: Writes,
    fields: Texts,
    catalog: Read,
    sources: Read,
    openai: Read,
    gemini: Read,
    check: Read,
    devices: Read,
    route: Route,
    game: String,
    stream: String,
    review: Option<Review>,
    acknowledged: bool,
    source: Option<String>,
    screen_review: Option<ScreenReview>,
    silent: bool,
    replies: replies::Panel,
}

#[derive(PartialEq)]
struct ScreenReview {
    model: String,
    generation: astarot_platform::TalkTarget,
    destination: String,
    source: String,
    interval: i64,
    edge: i64,
    detail: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Route {
    #[default]
    Game,
    Stream,
    Both,
}

impl Route {
    fn choice(self) -> (&'static str, Key) {
        match self {
            Self::Game => ("game", text::output::GAME),
            Self::Stream => ("stream", text::output::STREAM),
            Self::Both => ("both", text::output::BOTH),
        }
    }
}

#[derive(PartialEq)]
struct Review {
    provider: String,
    destination: String,
    route: Route,
    game: Option<String>,
    stream: Option<String>,
    epoch: u64,
    instructions: String,
    voice: String,
    model: String,
}

impl TalkAiPage {
    fn reset_answers(&mut self) {
        self.route = Route::Game;
        self.game.clear();
        self.stream.clear();
        self.review = None;
        self.acknowledged = false;
    }

    fn answers(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: &CoreLink) {
        use crate::core_link::talk_ai::Consent;
        use text::{consent, output};
        let provider = config.read(keys::TALK_AI_PROVIDER);
        let Some(entry) = self
            .catalog
            .value
            .as_array()
            .and_then(|entries| entries.iter().find(|e| e["id"] == provider))
            .cloned()
        else {
            return;
        };
        let destination = if provider == "vllm_omni" {
            config.read(keys::TALK_AI_LOCAL_URL)
        } else {
            entry["destination"].as_str().unwrap_or_default().to_owned()
        };
        let options = [Route::Game, Route::Stream, Route::Both].map(|r| {
            let (id, label) = r.choice();
            (id.to_owned(), label.to_string())
        });
        if let Some(next) = choice_row(
            ui,
            theme,
            page,
            ChoiceRow {
                id: "talk_ai_output",
                label: output::PURPOSE,
                description: Some(output::ROUTES),
                value: self.route.choice().0,
                options: &options,
                disabled: false,
                refusal: None,
            },
        ) {
            self.route = match next.as_str() {
                "both" => Route::Both,
                "stream" => Route::Stream,
                _ => Route::Game,
            };
            self.review = None;
            self.acknowledged = false;
            if self.route == Route::Game { self.stream.clear(); }
            if self.route == Route::Stream { self.game.clear(); }
        }
        use astarot_core::controller::messages::plan::conversation::{selectable, shared_device};
        let mut devices = vec![(String::new(), output::LOCAL.to_string())];
        for item in self.devices.value["devices"].as_array().into_iter().flatten() {
            if let Some(id) = item["id"].as_str().filter(|id| !id.is_empty() && selectable(id)) {
                let name = item["label"].as_str().unwrap_or(id);
                let label = if shared_device(id) { format!("{} · {name}", output::SHARED) } else { name.to_owned() };
                devices.push((id.to_owned(), label));
            }
        }
        for (active, id, label, selected) in [
            (self.route != Route::Stream, "talk_ai_game_device", output::GAME_DEVICE, &mut self.game),
            (self.route != Route::Game, "talk_ai_stream_device", output::STREAM_DEVICE, &mut self.stream),
        ] {
            if active && let Some(next) = choice_row(ui, theme, page, ChoiceRow {
                id, label, description: None, value: selected, options: &devices,
                disabled: devices.len() == 1, refusal: self.devices.error.as_deref(),
            }) {
                *selected = next;
            }
        }
        let game = (self.route != Route::Stream).then_some(self.game.as_str());
        let stream = (self.route != Route::Game).then_some(self.stream.as_str());
        let shared: Vec<_> = game.into_iter().chain(stream).filter(|id| shared_device(id)).collect();
        let public = !shared.is_empty();
        if public {
            status_readout(ui, theme, ReadoutTone::Warning, &output::WARNING.to_string());
        }
        let review = Review {
            provider,
            destination,
            route: self.route,
            game: game.map(str::to_owned),
            stream: stream.map(str::to_owned),
            epoch: link.backend().core().delivery_epoch(),
            instructions: config.read(keys::TALK_AI_INSTRUCTIONS),
            voice: config.read(keys::TALK_AI_VOICE),
            model: config.read(keys::TALK_AI_GEMINI_MODEL),
        };
        let missing = match review.provider.as_str() {
            "openai" if self.openai.value["configured"] != true => Some(text::START_NEEDS_KEY),
            "gemini" if self.gemini.value["configured"] != true => Some(text::START_NEEDS_GEMINI_KEY),
            "gemini" if review.model.is_empty() => Some(text::START_NEEDS_MODEL),
            _ => None,
        };
        if let Some(reason) = missing {
            status_readout(ui, theme, ReadoutTone::Info, &reason.to_string());
        }
        let blocked = missing.is_some() || self.writes.has_pending() || self.proxy.review.is_some()
            || review.destination.is_empty()
            || (review.provider == "vllm_omni" && self.fields.text(URL) != Some(&review.destination))
            || [INSTRUCTIONS, VOICE, MODEL].iter().any(|id| self.fields.is_changed(id))
            || [INSTRUCTIONS, VOICE, MODEL, PROVIDER, OPENAI_KEY, GEMINI_KEY]
                .iter()
                .any(|id| self.fields.problem(id).is_some() || self.writes.refusal(id).is_some());
        if blocked || self.review.as_ref() != Some(&review) {
            self.review = None;
            self.acknowledged = false;
            if link.talk_ai().phase == Phase::Failed && link.talk_ai().mode != Some(crate::core_link::talk_ai::Mode::Proxy) {
                status_readout(ui, theme, ReadoutTone::Failed, &output::FAILED.to_string());
            }
            let start = ui.button(text::START.to_string()).disabled(blocked).response();
            if !blocked {
                page.tab_stop(&start);
                if start.clicked() {
                    self.review = Some(review);
                }
            }
            return;
        }
        ui.text(consent::TITLE.to_string()).w_fill();
        ui.text(output::SENDS.to_string()).w_fill();
        let name = entry["name"].as_str().unwrap_or_default();
        ui.text(format!("{name} · {}", review.destination)).w_fill();
        if entry["cloud"] == true {
            ui.text(consent::CLOUD.to_string()).w_fill();
        }
        for (purpose, device) in [(output::GAME, game), (output::STREAM, stream)] {
            if let Some(id) = device {
                let label = devices.iter().find(|(key, _)| key == id).map_or(id, |(_, name)| name.as_str());
                ui.text(format!("{purpose} · {label}")).w_fill();
            }
        }
        let cancel = ui.button(consent::CANCEL.to_string()).outline().response();
        page.tab_stop(&cancel);
        if cancel.clicked() {
            self.reset_answers();
            return;
        }
        if public && !self.acknowledged {
            let ack = ui.button(output::ACKNOWLEDGE.to_string()).outline().response();
            page.tab_stop(&ack);
            self.acknowledged = ack.clicked();
            return;
        }
        let agree = ui.button(consent::AGREE.to_string()).primary().response();
        page.tab_stop(&agree);
        if agree.clicked() {
            link.start_talk_ai(Consent::Planned {
                provider: &review.provider,
                destination: &review.destination,
                game, stream, confirmed: shared,
                epoch: review.epoch,
            });
            self.reset_answers();
        }
    }

    pub fn waits(&mut self, link: &CoreLink) -> bool {
        self.writes.poll(link);
        self.writes.has_pending()
    }

    pub fn left(&mut self, link: Option<&CoreLink>) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        if let Some(link) = link {
            link.cancel_unsubmitted_talk();
        }
        for (id, value) in self.fields.take_left() {
            self.save(link, id, value);
        }
        self.fields.forget(OPENAI_KEY);
        self.fields.forget(GEMINI_KEY);
        self.check = Read::default();
        self.reset_answers();
        self.source = None;
        self.proxy = Proxy::default();
        self.screen_review = None;
        self.transcript = Default::default();
        self.replies = Default::default();
    }

    fn poll(&mut self, link: &CoreLink) {
        self.writes.poll(link);
        if !self.open {
            self.devices.request(link, "/get/data/voice_output_devices");
            self.sources.request(link, "/get/data/talk_ai_screen_sources");
        }
        if !self.open || self.writes.take_ended("talk_ai_local_vision") {
            self.catalog.request(link, "/get/data/talk_ai_catalog");
        }
        self.devices.poll(link);
        self.catalog.poll(link);
        self.sources.poll(link);
        for (id, read) in [(OPENAI_KEY, &mut self.openai), (GEMINI_KEY, &mut self.gemini)] {
            if self.writes.take_ended(id) || !self.open {
                if id == OPENAI_KEY {
                    self.proxy.invalidate();
                }
                read.request(link, &endpoint::get_data(id));
            }
            read.poll(link);
        }
        // Keep rejected text editable. Only a successful write replaces it
        // with the core's saved value. Secrets are erased on submission.
        for id in [URL, MODEL, VOICE, INSTRUCTIONS] {
            if self.writes.take_ended(id) && self.writes.refusal(id).is_none() {
                self.fields.sent(id);
            }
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
        if id == proxy::NAMES {
            let names = proxy::names(&value);
            if names.len() > 5 {
                self.fields.set_problem(id, Some(tr!(text::proxy::names::errors::OVER_LIMIT, count = names.len()).to_string()));
                return;
            }
            self.writes.send(link, id, &endpoint::set_data(id), Some(&json!(names)));
            return;
        }
        if matches!(id, INSTRUCTIONS | proxy::NOTE) {
            let count = value.chars().count();
            if count > 1000 {
                let error = if id == proxy::NOTE { text::proxy::instructions::errors::TOO_LONG } else { text::instructions::errors::TOO_LONG };
                self.fields.set_problem(id, Some(error.message().arg("count", count.to_string()).to_string()));
                return;
            }
        }
        if self.writes.send(link, id, &endpoint::set_data(id), Some(&json!(value))) && matches!(id, OPENAI_KEY | GEMINI_KEY) {
            self.fields.sent(id);
        }
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>, dialogs: &dyn astarot_platform::DialogService) -> Option<PageId> {
        let mut open = None;
        let ready = link.filter(|link| link.is_ready());
        if let Some(link) = ready {
            self.poll(link);
        } else {
            self.left(link);
        }
        let link = ready;
        let busy = link.is_some_and(|link| locked(link.talk_ai().phase));
        let edit = link.filter(|_| !busy);
        if busy {
            self.reset_answers();
            self.fields = Texts::default();
            self.check = Read::default();
        }
        let proxy_enabled = config.read(keys::EXPERIMENTAL_FEATURES).talk_ai_proxy_enabled();
        if !proxy_enabled {
            self.transcript = Default::default();
        }
        if busy || !proxy_enabled {
            self.proxy = Proxy::default();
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
            if let Some(link) = edit {
                self.answers(ui, theme, page, config, link);
            } else if let Some(link) = link {
                use astarot_platform::TalkAction;
                let live = link.talk_ai();
                if live.mode == Some(crate::core_link::talk_ai::Mode::Direct) {
                    for (action, label) in [(TalkAction::Interrupt, text::INTERRUPT), (TalkAction::EndTurn, text::END_TURN)] {
                        if live.allows(action) {
                            let button = ui.button(label.to_string()).outline().response();
                            page.tab_stop(&button);
                            if button.clicked() {
                                link.control_talk_ai(action, live.generation);
                            }
                        }
                    }
                }
            }
            if proxy_enabled && let Some(link) = link {
                setting_group(ui, theme, &text::proxy::TITLE.to_string(), |ui| {
                    let view = link.talk_ai();
                    if view.mode == Some(crate::core_link::talk_ai::Mode::Proxy) {
                        proxy::status(ui, theme, &view);
                    } else if locked(view.phase) {
                        status_readout(ui, theme, ReadoutTone::Info, &text::proxy::OTHER_OPEN.to_string());
                    }
                    if !locked(view.phase) {
                        open = self.proxy_settings(ui, theme, page, config, link);
                    }
                });
                self.transcript.show(ui, theme, page, link);
            }
            let provider = config.read(keys::TALK_AI_PROVIDER);
            let vision = self.catalog.value.as_array().is_some_and(|items| items.iter()
                .any(|e| e["id"] == provider && e["vision"] == true));
            if !vision || (provider == "vllm_omni" && !config.read(keys::TALK_AI_LOCAL_VISION)) {
                self.screen_review = None;
                status_readout(ui, theme, ReadoutTone::Info, &text::badge::VOICE_ONLY.to_string());
            } else {
                self.screen(ui, theme, page, config, link);
            }
            self.avatar(ui, theme, page, config, edit, dialogs);
        });
        open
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
                (focused, submitted) = if matches!(id, INSTRUCTIONS | proxy::NOTE) {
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
                if key.is_none() && !pending && self.fields.text(id) == Some(saved) {
                    self.writes.clear_refusal(id);
                }
                let problem = match (id, self.writes.refusal_code(id)) {
                    (proxy::NAMES, Some("talk_settings_invalid")) => Some(text::proxy::names::errors::TALK_SETTINGS_INVALID),
                    (proxy::MODEL, Some("talk_settings_invalid")) => Some(text::proxy::model::errors::TALK_SETTINGS_INVALID),
                    (proxy::NOTE, Some("talk_settings_invalid")) => Some(text::proxy::instructions::errors::TALK_SETTINGS_INVALID),
                    (proxy::URL, Some("talk_settings_invalid")) => Some(text::proxy::local_url::errors::TALK_SETTINGS_INVALID),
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

    fn screen(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: Option<&CoreLink>) {
        let live = link.map(|l| l.talk_ai()).unwrap_or_default();
        let edit = link.filter(|_| !locked(live.phase));
        use crate::settings::talk_ai::source_label;
        use text::screen::{self, detail, interval, long_edge, source};
        setting_group(ui, theme, &screen::TITLE.to_string(), |ui| {
            status_readout(ui, theme, ReadoutTone::Info, &screen::INTRO.to_string());
            if let Some(error) = &self.sources.error {
                status_readout(ui, theme, ReadoutTone::Failed, error);
            }
            let options: Vec<_> = ["window", "vr", "monitor"]
                .into_iter()
                .filter(|id| self.sources.value.as_array().is_some_and(|sources| sources.iter().any(|v| v == id)))
                .filter_map(|id| Some((id.to_owned(), source_label(id)?.to_string())))
                .collect();
            if let Some(id) = &live.screen_source {
                self.source = Some(id.clone());
            }
            if !options.iter().any(|(id, _)| Some(id) == self.source.as_ref()) {
                self.source = options.first().map(|(id, _)| id.clone());
                self.screen_review = None;
            }
            if let Some(selected) = &self.source
                && let Some(next) = choice_row(
                    ui,
                    theme,
                    page,
                    ChoiceRow {
                        id: "talk_ai_screen_source",
                        label: source::LABEL,
                        description: Some(source::DESC),
                        value: selected,
                        options: &options,
                        disabled: edit.is_none() && !live.can_share(),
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
            if let Some(link) = link {
                self.screen_controls(ui, theme, page, config, link);
            }
        });
    }

    fn screen_controls(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, config: &Config, link: &CoreLink) {
        use text::screen;
        let live = link.talk_ai();
        if live.phase != Phase::Ready || live.screen_source.is_none() { self.replies = Default::default(); }
        if !live.can_share() {
            self.screen_review = None;
            if live.phase == Phase::Ready && live.screen_source.is_some() {
                let stop = ui.button(screen::STOP.to_string()).outline().response();
                page.tab_stop(&stop);
                if stop.clicked() {
                    link.control_talk_ai(astarot_platform::TalkAction::Stop, live.generation);
                }
                if let Some(id) = live.session_id {
                    self.replies.show(ui, page, link, id);
                }
            } else if live.phase == Phase::Failed {
                use astarot_core::errors::UiErrorCode;
                use text::errors;
                let reason = match live.error.as_deref().and_then(UiErrorCode::from_wire) {
                    Some(UiErrorCode::TalkScreenCancelled) => errors::TALK_SCREEN_CANCELLED,
                    Some(UiErrorCode::TalkWindowUnavailable) => errors::TALK_WINDOW_UNAVAILABLE,
                    Some(UiErrorCode::TalkMonitorUnavailable) => errors::TALK_MONITOR_UNAVAILABLE,
                    Some(UiErrorCode::TalkVrUnavailable) => errors::TALK_VR_UNAVAILABLE,
                    Some(UiErrorCode::TalkScreenWorker) => errors::TALK_SCREEN_WORKER,
                    Some(UiErrorCode::TalkScreenEncodeFailed) => errors::TALK_SCREEN_ENCODE_FAILED,
                    _ => return,
                };
                status_readout(ui, theme, ReadoutTone::Warning, &reason.to_string());
            }
            return;
        }
        let provider = config.read(keys::TALK_AI_PROVIDER);
        let Some(entry) = self.catalog.value.as_array().and_then(|items| {
            items.iter().find(|e| e["id"] == provider && e["vision"] == true)
        }).filter(|_| live.provider_id.as_ref() == Some(&provider)) else {
            self.screen_review = None;
            return;
        };
        let destination = if provider == "vllm_omni" {
            config.read(keys::TALK_AI_LOCAL_URL)
        } else {
            entry["destination"].as_str().unwrap_or_default().to_owned()
        };
        let Some(source) = self.source.as_ref() else { return };
        let Some(label) = crate::settings::talk_ai::source_label(source) else { return };
        let ms = config.read(keys::TALK_AI_SCREEN_INTERVAL_MS);
        let px = config.read(keys::TALK_AI_SCREEN_LONG_EDGE);
        let review = ScreenReview {
            model: config.read(keys::TALK_AI_GEMINI_MODEL),
            generation: live.generation, destination, source: source.clone(), interval: ms, edge: px,
            detail: config.read(keys::TALK_AI_SCREEN_DETAIL),
        };
        if review.destination.is_empty() {
            self.screen_review = None;
            return;
        }
        let opening = self.screen_review.as_ref() != Some(&review);
        if opening {
            self.screen_review = None;
            let start = ui.button(screen::START.to_string()).outline().response();
            page.tab_stop(&start);
            if !start.clicked() { return; }
            self.silent = false;
            self.screen_review = Some(review);
        }
        let Some(review) = &self.screen_review else { return };
        use text::screen_consent as consent;
        ui.text(consent::TITLE.to_string()).w_fill();
        ui.text(tr!(consent::WHAT, name = entry["name"].as_str().unwrap_or_default()).to_string()).w_fill();
        ui.text(review.destination.clone()).w_fill();
        ui.text(format!("{} · {label}", consent::SOURCE)).w_fill();
        let selected = provider == "gemini" && source == "window";
        let model = &review.model;
        if selected {
            use text::reply;
            ui.text(model.clone()).w_fill();
            ui.text(tr!(reply::FRAMES, seconds = (ms.max(1000) as f64 / 1000.).to_string())).w_fill();
            let toggle = ui.button(if self.silent {reply::REVOKE} else {reply::SILENT}.to_string()).outline().response();
            page.tab_stop(&toggle);
            if toggle.clicked() { self.silent = !self.silent; }
        } else {
            ui.text(tr!(consent::PICTURES, seconds = (ms as f64 / 1000.).to_string(), px = px.to_string()).to_string()).w_fill();
        }
        if source == "monitor" {
            ui.text(consent::MONITOR.to_string()).w_fill();
        }
        if crate::settings::talk_ai::uses_picker() && source != "vr" {
            let pick = if source == "monitor" { consent::PICK_MONITOR } else { consent::PICK_WINDOW };
            ui.text(pick.to_string()).w_fill();
            ui.text(consent::CANCEL_PICKER.to_string()).w_fill();
        }
        if review.destination.starts_with("ws://") && !astarot_core::net_policy::is_loopback_url(&review.destination) {
            ui.text(consent::UNENCRYPTED.to_string()).w_fill();
        }
        ui.text(consent::STOP_VALUE.to_string()).w_fill();
        let cancel = ui.key("cancel_screen", |ui| ui.button(text::consent::CANCEL.to_string()).outline().response());
        page.tab_stop(&cancel);
        if opening { ui.focus(&cancel); }
        if cancel.clicked() {
            self.screen_review = None;
            return;
        }
        let agree = ui.key("share_screen", |ui| ui.button(consent::AGREE.to_string()).primary().response());
        page.tab_stop(&agree);
        if !opening && agree.clicked() {
            let grant = selected.then(|| json!({"model":model,"node":"talk.screen","protocol":"gemini-live-v1beta",
                "version":config.environment().version,"silent":self.silent}));
            link.confirm_screen(review.generation, &review.destination, source, grant);
            self.screen_review = None;
        }
    }
}

fn numbers<const N: usize>(saved: i64, choices: [i64; N], label: impl Fn(i64) -> String) -> Vec<(String, String)> {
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
