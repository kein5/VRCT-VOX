//! Mount the preview page directly in the frame. The normal menu and deep-link
//! exclusions are exercised in astarot-ui's settings_frame and ime_and_config.
mod support;

use astarot_core::config::keys;
use astarot_ui::core_link::{
    CoreLink,
    talk_ai::{Consent, Phase},
};
use astarot_ui::settings_frame::{FrameContext, PageId, SettingsFrame};
use astarot_ui::talk_ai_page::TalkAiPage;
use cpui::{App, Key, Ui, accesskit::Role};
use segal_cpui::SegalTheme;
use std::sync::Arc;
use support::{Run, Stage};

struct Host {
    frame: SettingsFrame,
    open: Option<PageId>,
    theme: SegalTheme,
    page: TalkAiPage,
    dialogs: astarot_platform::QueuedDialogs,
    link: Arc<CoreLink>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let config = self.link.backend().core().config();
        let cx = FrameContext {
            theme: &self.theme,
            config,
            core: Some(&self.link),
            width: ui.window_size().0,
            in_scroll: false,
            absent_sections: &[],
            kept_pages: &[],
        };
        self.frame.show(ui, &cx, &mut |ui, page| {
            if let Some(target) = self.page.show(ui, &self.theme, page, config, Some(&self.link), &self.dialogs) {
                self.open = Some(target);
            }
        });
    }
}

fn mount(run: &Run, width: f32) -> Stage<Host> {
    run.ready();
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let host = Host { dialogs: astarot_platform::QueuedDialogs::new(), frame: SettingsFrame::new(), open: None, theme, page: TalkAiPage::default(), link: run.link.clone() };
    let features = run.link.backend().core().config().read_json(keys::EXPERIMENTAL_FEATURES);
    let height = if features["talk_ai_proxy"] == true { 4200. } else { 2000. };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), width, height);
    stage.frames_until("provider catalog", |s| {
        s.find(Role::ComboBox, &astarot_i18n::keys::cpui::settings::talk_ai::PROVIDER.to_string()).is_some()
    });
    stage
}

#[test]
fn changing_partner_clears_the_voice_and_never_starts_a_session() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    let config = run.link.backend().core().config();
    stage.click(Role::TextInput, "AI voice name");
    stage.type_text("echo");
    stage.key(Key::Enter);
    stage.frames_until("saved voice", |_| config.read(keys::TALK_AI_VOICE) == "echo");
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("local partner", |s| {
        config.read(keys::TALK_AI_PROVIDER) == "vllm_omni"
            && s.node(Role::TextInput, "AI voice name").value().unwrap_or_default().is_empty()
    });
    assert_eq!(config.read(keys::TALK_AI_VOICE), "");
    assert!(stage.find(Role::ComboBox, "Screen to show").is_none());
    stage.click(Role::Switch, "Allow screen sharing with this server");
    stage.frames_until("image support", |s| s.find(Role::ComboBox, "Screen to show").is_some());
    stage.tab_to(Role::ComboBox, "AI service");
    stage.key(Key::Down);
    stage.frames_until("Gemini", |_| config.read(keys::TALK_AI_PROVIDER) == "gemini");
    stage.click(Role::TextInput, "Gemini Live model");
    stage.type_text("models/test-live");
    stage.key(Key::Enter);
    stage.frames_until("model", |_| config.read(keys::TALK_AI_GEMINI_MODEL) == "models/test-live");
    for name in
        ["Conversation use", "Screen to show", "Time between screenshots", "Screenshot size", "Image detail for OpenAI Realtime"]
    {
        stage.tab_to(Role::ComboBox, name);
        stage.key(Key::Down);
    }
    assert!(stage.says("Stream"));
    assert!(stage.says("Headset view"));
    stage.frames_until("image options", |_| {
        config.read(keys::TALK_AI_SCREEN_INTERVAL_MS) == 2000
            && config.read(keys::TALK_AI_SCREEN_LONG_EDGE) == 1536
            && config.read(keys::TALK_AI_SCREEN_DETAIL) == "low"
    });
    assert!(!run.received().iter().any(|e| e.contains("check_talk_ai")
        || matches!(e.as_str(), "/set/enable/talk_ai" | "/set/enable/talk_ai_screen" | "/set/enable/talk_ai_audio")));
}

#[test]
fn an_unsaved_or_refused_address_never_checks_the_old_server() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    stage.click(Role::TextInput, "Server address");
    stage.type_text("?");
    assert!(stage.node(Role::Button, "Check connection").is_disabled());
    stage.click(Role::Button, "Check connection");
    stage.key(Key::Enter);
    stage.frames_until("refused address", |s| s.says("The Talk AI setting was not accepted"));
    assert!(stage.node(Role::Button, "Check connection").is_disabled());
    assert!(!run.received().iter().any(|e| e.contains("check_talk_ai")));
    assert_eq!(run.read("talk_ai_local_url"), "ws://127.0.0.1:8000/v1/realtime");
    stage.click(Role::TextInput, "Server address");
    stage.key(Key::Escape);
    assert!(!stage.node(Role::Button, "Check connection").is_disabled());
}

#[test]
fn keys_are_separate_masked_and_removed_without_echo() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    for (label, id) in [("OpenAI API key", "talk_ai_auth_key"), ("Gemini API key", "talk_ai_gemini_auth_key")] {
        let remove = format!("{label}: Remove key");
        stage.frames_until("key status", |s| !s.node(Role::PasswordInput, label).is_disabled());
        stage.click(Role::PasswordInput, label);
        stage.type_text("synthetic-entry");
        assert!(!stage.says("synthetic-entry"));
        stage.key(Key::Enter);
        stage.frames_until("key saved", |s| s.find(Role::Button, &remove).is_some());
        assert_eq!(run.read(id)["configured"], true);
        assert!(!stage.says("synthetic-entry"));
        stage.click(Role::Button, &remove);
        stage.frames_until("key removed", |s| s.find(Role::Button, &remove).is_none());
        assert_eq!(run.read(id)["configured"], false);
    }
}

#[test]
fn waiting_for_the_band_locks_the_page_and_drops_an_uncommitted_edit() {
    let _language = astarot_i18n::testing::use_language("ja");
    // This host has no band. Even a confirmed start must stay local.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let run = Run::start_with(|settings, _| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["TALK_AI_LOCAL_URL"] = address.clone().into();
        settings["TALK_AI_LOCAL_VISION"] = true.into();
    });
    let mut stage = mount(&run, 600.);
    stage.tab_to(Role::TextInput, "AIの声の名前");
    stage.type_text("echo");
    assert!(run.link.start_talk_ai(Consent::Audio { provider: "vllm_omni", destination: &address }));
    assert_eq!(run.link.talk_ai().phase, Phase::Starting);
    stage.key(Key::Enter);
    for role in [Role::ComboBox, Role::TextInput, Role::PasswordInput, Role::MultilineTextInput, Role::Switch] {
        for name in stage.labels(role).into_iter().filter(|name| name != "設定を検索") {
            assert!(stage.node(role, &name).is_disabled(), "{role:?} {name}");
        }
    }
    assert!(stage.node(Role::Button, "接続確認").is_disabled());
    assert_eq!(run.read("talk_ai_voice"), "");
    assert!(run.link.stop_talk_ai());
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    assert!(!run.received().iter().any(|name| name == "/set/enable/talk_ai"));
    drop(listener);
}

#[test]
fn only_a_press_checks_the_saved_address_and_editing_discards_its_answer() {
    let _language = astarot_i18n::testing::use_language("en");
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let run = Run::start_with(|settings, _| settings["TALK_AI_LOCAL_URL"] = address.into());
    let mut stage = mount(&run, 900.);
    assert!(stage.says("Address set (not checked)"));
    stage.click(Role::Button, "Check connection");
    assert!(stage.node(Role::Button, "Check connection").is_disabled());
    stage.click(Role::TextInput, "Server address");
    stage.type_text("?");
    drop(listener);
    assert_eq!(run.received().iter().filter(|e| e.as_str() == "/run/check_talk_ai_local_server").count(), 1);
    stage.key(Key::Escape);
    assert!(stage.says("Address set (not checked)"));
    assert!(!stage.says("No answer"));
}

#[test]
fn instructions_count_unicode_characters_and_save_on_leaving_the_field() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    let name = "Instructions for the AI (up to 1,000 characters)";
    stage.click(Role::MultilineTextInput, name);
    stage.type_text(&"あ".repeat(1001));
    stage.key(Key::Tab);
    assert!(stage.says("Shorten them"));
    assert_eq!(run.read("talk_ai_instructions"), "");
    stage.click(Role::MultilineTextInput, name);
    stage.key(Key::End);
    stage.key(Key::Backspace);
    stage.key(Key::Tab);
    stage.frames_until("1000 characters saved", |_| {
        run.link.backend().core().config().read(keys::TALK_AI_INSTRUCTIONS).chars().count() == 1000
    });
}

#[test]
fn review_cancel_and_consent_wait_for_a_painted_band() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
    });
    let mut stage = mount(&run, 720.);
    stage.tab_to(Role::Button, "Start conversation");
    stage.key(Key::Enter);
    stage.frames_until("review", |s| s.find(Role::Button, "Agree and start").is_some());
    assert!(stage.says("Game"));
    stage.click(Role::Button, "Cancel");
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    stage.click(Role::Button, "Start conversation");
    stage.click(Role::Button, "Agree and start");
    assert_eq!(run.link.talk_ai().phase, Phase::Starting);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn sharing_depends_on_the_selected_devices_for_each_use() {
    use astarot_audio_routing::{Result, graph::OutputOption, manager::DeviceBackend, platform::AudioPlatform,
        report::Reporter, virtual_mic::CableDevices};
    struct WithCable;
    impl AudioPlatform for WithCable {
        fn backend(&self, _: Arc<dyn Reporter>) -> Arc<dyn DeviceBackend> {
            Arc::new(support::TwoOfEach)
        }
        fn outputs(&self, _: &[String]) -> Result<Vec<OutputOption>> {
            Ok(["Speakers", "astarot.managed.tts"].map(|id| OutputOption {
                id: id.into(), label: id.into(),
            }).to_vec())
        }
        fn cables(&self) -> Option<Arc<dyn CableDevices>> { None }
    }
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, services| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        services.audio = Arc::new(WithCable);
    });
    let mut stage = mount(&run, 720.);
    let agree = "Agree and start";
    let share = "Share answers through the selected virtual mics";
    for (down, device) in [(0, "Game output"), (1, "Stream output"), (2, "Game output")] {
        stage.tab_to(Role::ComboBox, "Conversation use");
        for _ in 0..down { stage.key(Key::Down); }
        stage.frames_until("devices", |s| !s.node(Role::ComboBox, device).is_disabled());
        stage.tab_to(Role::ComboBox, device);
        stage.key(Key::Down);
        stage.click(Role::Button, "Start conversation");
        assert!(stage.find(Role::Button, share).is_none());
        assert!(stage.find(Role::Button, agree).is_some());
        stage.tab_to(Role::ComboBox, device);
        stage.key(Key::Down);
        assert!(stage.find(Role::Button, agree).is_none());
        assert!(stage.says("Virtual mic · astarot.managed.tts"));
        stage.click(Role::Button, "Start conversation");
        assert!(stage.find(Role::Button, agree).is_none());
        stage.click(Role::Button, share);
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
        if down == 2 {
            stage.tab_to(Role::ComboBox, "Stream output");
            stage.key(Key::Down);
            assert!(stage.find(Role::Button, agree).is_none());
            stage.click(Role::Button, "Start conversation");
            stage.click(Role::Button, share);
            stage.click(Role::Button, agree);
        } else {
            stage.click(Role::Button, "Cancel");
            assert!(stage.says("Game"));
        }
    }
    assert_eq!(run.link.talk_ai().phase, Phase::Starting);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/talk_ai")));
}

#[test]
fn proxy_settings_preserve_the_switch_and_never_start_from_readiness_or_navigation() {
    use astarot_i18n::keys::{cpui::settings::talk_ai as labels, talk_ai::proxy as p};
    let _language = astarot_i18n::testing::use_language("ja");
    let run = Run::start_with(|settings, _| {
        settings["EXPERIMENTAL_FEATURES"] = serde_json::json!({"talk_ai_proxy": true});
        settings["TALK_AI_PROXY_OPTIONS"] = serde_json::json!({"per_minute": 4, "auto_stop_minutes": 0});
    });
    let mut stage = mount(&run, 720.);
    let config = run.link.backend().core().config();
    let readiness = "/get/data/talk_ai_proxy_readiness";
    if PageId::TalkAi.spec().hidden {
        assert!(stage.find(Role::Button, &p::START.to_string()).is_none());
        assert!(!run.received().iter().any(|e| e == readiness));
        assert_eq!(config.read_json(keys::EXPERIMENTAL_FEATURES)["talk_ai_proxy"], true);
        return;
    }
    stage.frames_until("missing names", |s| s.says(&p::missing::TALK_PROXY_NAMES_REQUIRED.to_string()));
    assert!(stage.node(Role::Button, &p::START.to_string()).is_disabled());
    stage.click(Role::TextInput, &p::names::LABEL.to_string());
    stage.type_text("Mio、 Mio2");
    stage.key(Key::Enter);
    stage.frames_until("two names", |_| config.read(keys::TALK_AI_PROXY_NAMES) == ["Mio", "Mio2"]);
    stage.tab_to(Role::ComboBox, &p::backend::LABEL.to_string());
    stage.key(Key::Down);
    stage.frames_until("local server", |s| s.find(Role::TextInput, &p::local_url::LABEL.to_string()).is_some());
    stage.click(Role::TextInput, &p::model::LABEL.to_string());
    stage.type_text("local:1");
    stage.key(Key::Enter);
    stage.frames_until("saved model", |_| config.read(keys::TALK_AI_PROXY_MODEL) == "local:1");
    let model = p::model::LABEL.to_string();
    let error = p::model::errors::TALK_SETTINGS_INVALID.to_string();
    stage.frames_until("model editable", |s| !s.node(Role::TextInput, &model).is_disabled());
    stage.click(Role::TextInput, &model);
    stage.key(Key::End);
    stage.type_text(" invalid");
    stage.key(Key::Enter);
    stage.frames_until("invalid model", |s| s.says(&error));
    assert_eq!(config.read(keys::TALK_AI_PROXY_MODEL), "local:1");
    assert_eq!(stage.node(Role::TextInput, &model).value(), Some("local:1 invalid"));
    stage.click(Role::TextInput, &model);
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, &model).value(), Some("local:1"));
    assert!(!stage.says(&error));
    let url = p::local_url::LABEL.to_string();
    let url_error = p::local_url::errors::TALK_SETTINGS_INVALID.to_string();
    stage.click(Role::TextInput, &url);
    stage.key(Key::End);
    stage.type_text("?");
    stage.key(Key::Enter);
    stage.frames_until("invalid local URL", |s| s.says(&url_error));
    stage.click(Role::TextInput, &url);
    stage.key(Key::End);
    stage.key(Key::Backspace);
    stage.key(Key::Enter);
    assert!(!stage.says(&url_error));
    assert_eq!(stage.node(Role::TextInput, &url).value(), Some(config.read(keys::TALK_AI_PROXY_LOCAL_URL).as_str()));
    stage.click(Role::Switch, &p::chatbox::LABEL.to_string());
    stage.frames_until("chatbox", |_| config.read(keys::TALK_AI_PROXY_OPTIONS).chatbox);
    let options = config.read(keys::TALK_AI_PROXY_OPTIONS);
    assert_eq!((options.per_minute, options.auto_stop_minutes), (4, 0));
    stage.frames_until("listening required", |s| s.says(&p::missing::TALK_PROXY_LISTENING_REQUIRED.to_string()));
    for (action, target) in [(labels::PROXY_LISTENING, PageId::Transcription), (labels::PROXY_SPEECH, PageId::Tts)] {
        stage.tab_to(Role::Button, &action.to_string());
        stage.key(Key::Enter);
        assert_eq!(stage.app.open.take(), Some(target));
    }
    stage.click(Role::Button, &labels::PROXY_LISTENING.to_string());
    assert_eq!(stage.app.open.take(), Some(PageId::Transcription));
    assert!(run.link.start_talk_ai(Consent::Audio { provider: "openai", destination: "test" }));
    stage.frames(3);
    assert!(stage.says(&p::OTHER_OPEN.to_string()));
    assert!(stage.find(Role::Button, &p::START.to_string()).is_none());
    assert!(run.link.stop_talk_ai());
    assert_eq!(config.read_json(keys::EXPERIMENTAL_FEATURES)["talk_ai_proxy"], true);
    assert!(!run.received().iter().any(|e| e.starts_with("/set/enable/") || e.ends_with("/set/data/talk_ai_proxy_notice_ack")));
}

#[test]
fn leaving_before_the_band_cancels_both_kinds_of_start_without_sending() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    for consent in [
        Consent::Proxy { backend: "local", destination: "http://localhost/v1", virtual_mic_ack: true },
        Consent::Audio { provider: "openai", destination: "test" },
    ] {
        stage.frames(2);
        assert!(run.link.start_talk_ai(consent));
        assert_eq!(run.link.talk_ai().phase, Phase::Starting);
        stage.app.page.left(Some(&run.link));
        assert_eq!(run.link.talk_ai().phase, Phase::Idle);
    }
    assert!(!run.received().iter().any(|e| e.starts_with("/set/") && e.contains("talk_ai")));
}

#[test]
fn restoring_a_saved_voice_clears_the_refusal_without_another_write() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start_with(|settings, _| {
        settings["TALK_AI_PROVIDER"] = "vllm_omni".into();
        settings["TALK_AI_VOICE"] = "echo".into();
    });
    let mut stage = mount(&run, 900.);
    let error = astarot_i18n::keys::talk_ai::voice::errors::TALK_SETTINGS_INVALID.to_string();
    stage.click(Role::TextInput, "AI voice name");
    stage.key(Key::End);
    stage.type_text("?");
    stage.key(Key::Enter);
    stage.frames_until("voice refused", |s| s.says(&error));
    assert!(stage.node(Role::Button, "Start conversation").is_disabled());
    stage.click(Role::TextInput, "AI voice name");
    stage.key(Key::Escape);
    assert_eq!(stage.node(Role::TextInput, "AI voice name").value(), Some("echo"));
    assert!(!stage.says(&error));
    assert!(!stage.node(Role::Button, "Start conversation").is_disabled());
    assert_eq!(run.received().iter().filter(|e| e.as_str() == "/set/data/talk_ai_voice").count(), 1);
}

#[test]
fn choosing_an_avatar_saves_only_the_file_and_keeps_conversation_off() {
    use astarot_platform::{DialogOutcome, DialogService, MAIN_WINDOW_SCOPE};
    use astarot_i18n::keys::talk_ai::avatar::{corner,enable,model,size};
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    let mut stage = mount(&run, 900.);
    let config = run.link.backend().core().config();
    stage.tab_to(Role::Button, &model::CHOOSE.to_string());
    stage.key(Key::Enter);
    let (key, request) = stage.app.dialogs.next_request(MAIN_WINDOW_SCOPE).unwrap();
    assert_eq!(request.filters[0].extensions, ["vrm"]);
    stage.app.dialogs.finish(&key, DialogOutcome::Picked(vec!["partner.vrm".into()]));
    stage.frames_until("save VRM", |_| config.read(keys::TALK_AI_AVATAR_MODEL) == "partner.vrm");
    assert!(!config.read(keys::TALK_AI_AVATAR_OVERLAY));
    stage.click(Role::Switch, &enable::LABEL.to_string());
    stage.frames_until("enable avatar", |_| config.read(keys::TALK_AI_AVATAR_OVERLAY));
    stage.tab_to(Role::ComboBox, &corner::LABEL.to_string());
    stage.key(Key::Down);
    stage.frames_until("left", |_| config.read(keys::TALK_AI_AVATAR_CORNER) == "bottom_left");
    stage.tab_to(Role::ComboBox, &size::LABEL.to_string());
    stage.key(Key::Down);
    stage.frames_until("large", |_| config.read(keys::TALK_AI_AVATAR_SIZE) == 60);
    assert_eq!(run.link.talk_ai().phase, Phase::Idle);
}
