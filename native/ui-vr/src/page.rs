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
    #[cfg(test)]
    stop_rect: Option<cpui::Rect>,
    pub stop_files: Option<u64>,
    pub stop_all: bool,
    project: String,
    file_progress: Option<String>,
    file_warning: Option<String>,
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
            #[cfg(test)]
            stop_rect: None,
            stop_files: None,
            stop_all: false,
            project: String::new(),
            file_progress: None,
            file_warning: None,
            active_count: None,
            state_read: None,
            theme,
            caption,
            language,
        }
    }

    pub fn update_notices(&mut self, project: String, progress: Option<String>, warning: Option<String>) -> bool {
        let changed = self.project != project || self.file_progress != progress || self.file_warning != warning;
        self.project = project;
        self.file_progress = progress;
        self.file_warning = warning;
        changed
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
                        if let Some(id) = self.saving {
                            let stop = ui.key(("stop-files", id), |ui| {
                                ui.with_theme(theme.clone(), |ui| ui.button(astarot_i18n::keys::io_flow::FILE_STOP).outline().response())
                            });
                            #[cfg(test)]
                            { self.stop_rect = Some(stop.rect()); }
                            if stop.clicked() {
                                self.stop_files = Some(id);
                            }
                        }
                        let response = ui.key("stop-all", |ui| {
                            ui.with_theme(theme, |ui| ui.button(astarot_i18n::keys::io_flow::STOP_ALL).outline().response())
                        });
                        if response.clicked() {
                            self.stop_all = true;
                        }
                    });
                for line in self.file_progress.iter().chain(&self.file_warning) {
                    ui.text(line).w_fill().text_size(20.).text_color(palette.text);
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VrPanelHost;
    use astarot_vr_overlay::surface::{PageHandoff, PanelSurface, PointerInput};
    use std::sync::Arc;

    #[test]
    fn save_progress_redraws_while_stop_all_failure_and_gap_stay_visible() {
        use astarot_i18n::keys::io_flow as words;
        let mut page = VrPage::new(VrLayout::for_panel(960, 560), SegalTheme::dark_studio(), String::new(), "en");
        let stop = words::STOP_FAILED.to_string();
        let gap = Some(words::FILE_INCOMPLETE.to_string());
        for message in [
            astarot_i18n::tr!(words::FILE_FINISHING, n = 2).to_string(),
            astarot_i18n::tr!(words::FILE_FINISHED, n = 2).to_string(),
        ] {
            let progress = Some(message);
            assert!(page.update_notices(stop.clone(), progress.clone(), gap.clone()));
            assert_eq!(page.project, stop);
            assert_eq!(page.file_progress, progress);
            assert_eq!(page.file_warning, gap);
            assert!(!page.update_notices(stop.clone(), progress, gap.clone()));
        }
    }

    #[test]
    fn queued_click_targets_the_displayed_run_and_release_cannot_switch_buttons() {
        let layout = VrLayout::for_panel(960, 560);
        let theme = SegalTheme::dark_studio();
        let mut page = VrPage::new(layout, theme, String::new(), "en");
        page.saving = Some(1);
        let surface = Arc::new(PageHandoff::default());
        let mut host =
            VrPanelHost::attach(surface.clone(), page, theme, &Default::default(), layout.atlas.0, layout.atlas.1).unwrap();
        host.render_and_publish();
        let id = host.instance_id();
        let rect = host.app().stop_rect.unwrap();
        let x = (rect.x + rect.w / 2.) as i64;
        let y = (rect.y + rect.h / 2.) as i64;
        let down = || surface.pointer(id, PointerInput::Down { x, y });
        let up = || surface.pointer(id, PointerInput::Up { x, y });
        down();
        up();
        host.pump_then_update(|page| {
            page.saving = Some(2);
            true
        })
        .unwrap();
        assert_eq!(host.app_mut().stop_files.take(), Some(1));
        for next in [Some(3), None] {
            host.render_and_publish();
            down();
            host.pump_then_update(|page| {
                page.saving = next;
                true
            })
            .unwrap();
            up();
            host.pump_and_render().unwrap();
            assert_eq!(host.app().stop_files, None);
            assert!(!host.app().stop_all);
        }
    }
}
