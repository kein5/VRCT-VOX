use super::*;
use astarot_i18n::keys::{path_picker, talk_ai::avatar as text_avatar};
use astarot_platform::{
    DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest,
};

const FILE: &str = "talk_ai_avatar_model";
const SWITCH: &str = "talk_ai_avatar_overlay";

impl TalkAiPage {
    pub(super) fn avatar(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        edit: Option<&CoreLink>,
        dialogs: &dyn DialogService,
    ) {
        use text_avatar::{corner, enable, model, size};
        let key = DialogKey::new(FILE);
        if let Some(link) = edit
            && let Some(answer) = dialogs.take_outcome(&key)
        {
            self.picker_error = match answer {
                DialogOutcome::Picked(paths) => match paths.first().and_then(|p| p.to_str()) {
                    Some(path) if path.chars().count() > 1024 => Some(model::TOO_LONG),
                    Some(path) if !path.to_ascii_lowercase().ends_with(".vrm") => {
                        Some(model::NOT_VRM)
                    }
                    Some(path) if astarot_core::controller::talk_ai::valid_avatar_model(path) => {
                        self.writes
                            .send(link, FILE, &endpoint::set_data(FILE), Some(&json!(path)));
                        None
                    }
                    _ => Some(model::INVALID),
                },
                DialogOutcome::Unavailable => Some(path_picker::FILE_PICKER_UNAVAILABLE),
                DialogOutcome::Cancelled => None,
            };
        }
        setting_group(ui, theme, &text_avatar::TITLE.to_string(), |ui| {
            switch_row(
                ui,
                theme,
                page,
                &mut self.writes,
                edit,
                SwitchRow {
                    id: SWITCH,
                    name: SWITCH,
                    label: enable::LABEL,
                    description: Some(enable::DESC),
                    on: config.read(keys::TALK_AI_AVATAR_OVERLAY),
                    blocked: None,
                },
            );
            let saved = config.read(keys::TALK_AI_AVATAR_MODEL);
            let file = std::path::Path::new(&saved)
                .file_name()
                .and_then(|v| v.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| model::NONE.to_string());
            setting_row_with_focus(
                ui,
                theme,
                &model::LABEL.to_string(),
                Some(&model::DESC.to_string()),
                |ui| {
                    let mut focused = false;
                    ui.column().w_fill().children(|ui| {
                        ui.text(&file).w_fill();
                        let disabled = edit.is_none()
                            || !dialogs.is_available()
                            || dialogs.is_pending(&key)
                            || self.writes.is_pending(FILE);
                        let choose = ui
                            .button(model::CHOOSE.to_string())
                            .outline()
                            .disabled(disabled)
                            .aria_description(&file)
                            .response();
                        if !disabled {
                            page.tab_stop(&choose);
                        }
                        focused = choose.focused();
                        if !disabled && choose.clicked() {
                            let request = PickRequest::new(PickKind::File)
                                .title(model::CHOOSE.to_string())
                                .filter(FileFilter::new(model::LABEL.to_string(), &["vrm"]));
                            if dialogs.request(key, request).is_err() {
                                self.picker_error = Some(path_picker::FILE_PICKER_UNAVAILABLE);
                            }
                        }
                    });
                    focused
                },
            );
            if let Some(error) = self.picker_error {
                status_readout(ui, theme, ReadoutTone::Failed, &error.to_string());
            }
            said_under(ui, theme, None, self.writes.refusal(FILE));
            let percent = config.read(keys::TALK_AI_AVATAR_SIZE);
            let sizes = numbers(percent, [25, 40, 60], |v| {
                tr!(size::VALUE, percent = v.to_string()).to_string()
            });
            for (id, label, desc, value, options) in [
                (
                    "talk_ai_avatar_corner",
                    corner::LABEL,
                    corner::DESC,
                    config.read(keys::TALK_AI_AVATAR_CORNER),
                    vec![
                        ("bottom_right".into(), corner::BOTTOM_RIGHT.to_string()),
                        ("bottom_left".into(), corner::BOTTOM_LEFT.to_string()),
                    ],
                ),
                (
                    "talk_ai_avatar_size",
                    size::LABEL,
                    size::DESC,
                    percent.to_string(),
                    sizes,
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
                    let data = next
                        .parse::<i64>()
                        .map(Value::from)
                        .unwrap_or(Value::String(next));
                    self.writes
                        .send(link, id, &endpoint::set_data(id), Some(&data));
                }
            }
        });
    }
}
