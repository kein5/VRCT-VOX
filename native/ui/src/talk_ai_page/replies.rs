//! Drafts never enter settings, generic request slots or transcript views.
use super::*;
use astarot_core::controller::talk_ai::{Candidate, OscTarget, ReviewView};
use text::reply as words;

#[derive(Default)]
pub(super) struct Panel {
    session: Option<u64>,
    shown: Option<Candidate>,
    target: Option<OscTarget>,
    edit: Option<String>,
    result: Option<Key>,
    sending: Option<std::sync::mpsc::Receiver<bool>>,
}

fn button(ui: &mut Ui<'_>, page: &mut PageUi<'_>, label: Key) -> bool {
    let response = ui.button(label.to_string()).outline().response();
    page.tab_stop(&response);
    response.clicked()
}

fn muted_request(ui: &mut Ui<'_>) {
    let reason = words::MUTED.to_string();
    ui.text(reason.clone()).w_fill();
    ui.button(words::ASK.to_string()).outline().disabled(true).aria_description(reason).response();
}

fn address(ui: &mut Ui<'_>, target: &OscTarget) {
    let sound = if target.sound {
        words::SOUND_ON
    } else {
        words::SOUND_OFF
    };
    ui.text(tr!(words::ADDRESS, ip = target.ip.as_str(), port = target.port.to_string(), sound = sound.to_string()))
        .w_fill();
}

impl Panel {
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, page: &mut PageUi<'_>, link: &CoreLink, id: u64) {
        if self.session != Some(id) {
            *self = Self {
                session: Some(id),
                ..Self::default()
            };
        }
        if let Some(rx) = &self.sending {
            use std::sync::mpsc::TryRecvError;
            self.result = Some(match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(true) => words::SENT,
                _ => words::FAILED,
            });
            self.sending = None;
        }
        let core = link.backend().core();
        let Some(view) = core.reply_view(id) else {
            *self = Self::default();
            return;
        };
        ui.text(words::TITLE.to_string()).w_fill();
        if !matches!(view, ReviewView::Draft(_)) {
            self.shown = None;
            self.edit = None;
        }
        if let Some(result) = self.result {
            ui.text(result.to_string()).w_fill();
        }
        match view {
            ReviewView::Consent(target) => {
                address(ui, &target);
                if button(ui, page, words::ALLOW) && self.target.as_ref() == Some(&target) {
                    core.allow_replies(&target);
                }
                self.target = Some(target);
            }
            ReviewView::Ready => {
                ui.text(words::HINT.to_string()).w_fill();
                if button(ui, page, words::ASK) && core.request_reply(id) {
                    self.result = None;
                }
            }
            ReviewView::Muted => muted_request(ui),
            ReviewView::Waiting => {
                ui.text(words::WAITING.to_string()).w_fill();
            }
            ReviewView::Failed => {
                ui.text(words::STOPPED.to_string()).w_fill();
            }
            ReviewView::Draft(draft) => {
                let fresh = self.shown.as_ref() != Some(&draft);
                if fresh {
                    self.shown = Some(draft.clone());
                    self.edit = None;
                    self.result = None;
                }
                address(ui, &draft.target);
                if button(ui, page, words::REJECT) {
                    core.revise_reply(&draft, None);
                    return;
                }
                if let Some(edit) = &mut self.edit {
                    let field = ui
                        .text_input(edit)
                        .aria_label(words::EDIT.to_string())
                        .w_fill()
                        .response();
                    page.tab_stop(&field);
                    if button(ui, page, words::CHECK) {
                        if core.revise_reply(&draft, Some(edit.clone())) {
                            self.edit = None;
                        } else {
                            self.result = Some(words::INVALID);
                        }
                    }
                } else {
                    ui.text(draft.text.clone()).w_fill();
                    if button(ui, page, words::EDIT) {
                        self.edit = Some(draft.text.clone());
                        return;
                    }
                    if !fresh && button(ui, page, words::SEND) {
                        // Never block the stop control behind an OSC lifecycle lock.
                        let core = core.clone();
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.sending = Some(rx);
                        let _ = std::thread::Builder::new().name("talk-reply".into()).spawn(move || {
                            let _ = tx.send(core.approve_reply(&draft));
                        });
                        self.shown = None;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct Muted;

    impl App for Muted {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            muted_request(ui);
        }
    }

    #[test]
    fn muted_request_is_disabled_and_explains_how_to_resume() {
        for locale in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(locale);
            let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
            let mut target = Offscreen::new(320., 180., 1.).unwrap();
            let _ = ctx.frame(&mut target, &mut Muted);
            let nodes = ctx.accessibility().nodes;
            let ask = words::ASK.to_string();
            let reason = words::MUTED.to_string();
            let (_, button) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(&ask))
                .unwrap();
            assert!(button.is_disabled());
            assert_eq!(button.description(), Some(reason.as_str()));
            assert!(nodes.iter().any(|(_, node)| node.value() == Some(&reason) || node.label() == Some(&reason)));
        }
    }
}
