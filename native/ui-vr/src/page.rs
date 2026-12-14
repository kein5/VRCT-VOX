//! The log, wrist launcher and toolbar share one texture. The overlay crops each
//! region and translates laser input back into the same atlas coordinates.
use astarot_i18n::keys::vr_panel as text;
use astarot_vr_overlay::layout::{PANEL_TITLE_BAR_PX, VrLayout};
use cpui::{App, Place, Ui};
use segal_cpui::SegalTheme;

pub struct VrPage {
    pub layout: VrLayout,
    pub open: bool,
    pub recall: bool,
    pub saving: Option<u64>,
    pub stop_files: Option<u64>,
    pub stop_all: bool,
    pub project: String,
    pub active_count: Option<usize>,
    pub state_read: Option<std::time::Instant>,
    theme: SegalTheme,
    caption: String,
    language: &'static str,
}

impl VrPage {
    pub fn new(
        layout: VrLayout,
        theme: SegalTheme,
        caption: String,
        language: &'static str,
    ) -> Self {
        Self {
            layout,
            open: false,
            recall: false,
            saving: None,
            stop_files: None,
            stop_all: false,
            project: String::new(),
            active_count: None,
            state_read: None,
            theme,
            caption,
            language,
        }
    }

    pub fn update(&mut self, layout: VrLayout, caption: String, language: &'static str) -> bool {
        let changed = self.layout != layout || self.caption != caption || self.language != language;
        self.layout = layout;
        self.caption = caption;
        self.language = language;
        changed
    }
}

impl App for VrPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let palette = self.theme.palette;
        // The background extends into both opacity swatches beside the log.
        ui.column().fill().bg(palette.canvas).children(|_| {});
        let (x, y, w, h) = self.layout.panel;
        ui.overlay(Place::At(x as f32, y as f32))
            .w(w as f32)
            .h(h as f32)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(PANEL_TITLE_BAR_PX as f32)
                    .bg(palette.rail)
                    .px(24.)
                    .items_center()
                    .children(|ui| {
                        ui.text(text::WINDOW_LOG).text_size(24.).text_color(palette.text);
                        ui.text(&self.project).w_fill().truncate().text_size(20.).text_color(palette.text);
                        let mut theme = ui.theme();
                        theme.control_height = PANEL_TITLE_BAR_PX as f32;
                        if let Some(id) = self.saving && ui.with_theme(theme.clone(), |ui| ui.button(astarot_i18n::keys::io_flow::FILE_STOP).outline().response()).clicked(){
                            self.stop_files = Some(id);
                        }
                        let response = ui.with_theme(theme, |ui| ui.button(astarot_i18n::keys::io_flow::STOP_ALL).outline().response());
                        if response.clicked() {
                            self.stop_all = true;
                        }
                    });
                ui.scroll().fill().p(24.).children(|ui| {
                    ui.text(&self.caption)
                        .w_fill()
                        .text_size(24.)
                        .text_color(palette.text);
                });
            });
        let (x, y, w, h) = self.layout.launcher;
        ui.overlay(Place::At(x as f32, y as f32))
            .w(w as f32)
            .h(h as f32)
            .bg(palette.rail)
            .children(|ui| {
                ui.row()
                    .fill()
                    .items_center()
                    .gap(24.)
                    .px(32.)
                    .children(|ui| {
                        let log = ui.button(text::WINDOW_LOG).large().w(380.);
                        let log = if self.open {
                            log.primary()
                        } else {
                            log.outline()
                        };
                        if log.clicked() {
                            self.open = !self.open;
                        }
                        if ui
                            .button(text::RECALL_LOG)
                            .large()
                            .w(380.)
                            .disabled(!self.open)
                            .clicked()
                        {
                            self.recall = true;
                        }
                    });
            });
        let (x, y, w, h) = self.layout.toolbar;
        ui.overlay(Place::At(x as f32, y as f32))
            .w(w as f32)
            .h(h as f32)
            .bg(palette.rail)
            .children(|ui| {
                ui.row().fill().items_center().px(24.).children(|ui| {
                    if ui.button(text::RECALL_LOG).large().w_fill().clicked() {
                        self.recall = true;
                    }
                });
            });
    }
}
