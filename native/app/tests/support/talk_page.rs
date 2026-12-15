//! Mount the Talk AI settings page after opting in.
use astarot_core::config::keys;
use astarot_ui::core_link::CoreLink;
use astarot_ui::settings_frame::{FrameContext, PageId, SettingsFrame};
use astarot_ui::talk_ai_page::TalkAiPage;
use cpui::{App, Ui, accesskit::Role};
use segal_cpui::SegalTheme;
use std::sync::Arc;
use crate::support::{Run, Stage};

pub struct Host {
    frame: SettingsFrame,
    pub(super) open: Option<PageId>,
    theme: SegalTheme,
    pub(super) page: TalkAiPage,
    pub(super) dialogs: astarot_platform::QueuedDialogs,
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

pub fn mount(run: &Run, width: f32) -> Stage<Host> {
    run.ready();
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);
    let config = run.link.backend().core().config();
    config.write_json(keys::EXPERIMENTAL_FEATURES, serde_json::json!({"talk_ai_conversation": true})).unwrap();
    let mut host = Host { dialogs: astarot_platform::QueuedDialogs::new(), frame: SettingsFrame::new(), open: None, theme, page: TalkAiPage::default(), link: run.link.clone() };
    host.frame.open_page(PageId::TalkAi);
    let features = config.read_json(keys::EXPERIMENTAL_FEATURES);
    let height = if features["talk_ai_proxy"] == true { 4200. } else { 2400. };
    let mut stage = Stage::new(host, theme.to_cpui_theme(), width, height);
    stage.frames_until("provider catalog", |s| {
        s.find(Role::ComboBox, &astarot_i18n::keys::cpui::settings::talk_ai::PROVIDER.to_string()).is_some()
    });
    stage
}
