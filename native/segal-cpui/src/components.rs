//! Segal-specific layout and display primitives built on CPUI containers.
//!
//! Following the two-tier split from the UI framework PoC report:
//! - Complex interactive/IME/accessibility controls (`TextInput`, `Switch`, `Slider`, `Select`,
//!   `Button`, `List`, `Dialog`) use CPUI's built-in widgets styled through [`SegalTheme::to_cpui_theme`].
//! - Domain layout shells (`setting_group`, `setting_row`, `status_readout`, `section_header`)
//!   live here so ASTAROT's spacing, borders, and narrow-width stacking rules stay consistent.

use cpui::accesskit::Role;
use cpui::{Align, Color, Font, FontWeight, IconName, Place, Rect, Response, Side, Ui, Widget};

use crate::tokens::{SegalTheme, tint_over};

/// Width threshold (logical px) below which [`setting_row`] stacks the control beneath its label
/// (`DESIGN.md`: "Field labels stack below 700px").
pub const NARROW_BREAKPOINT: f32 = 700.0;

const MIN_LABEL_WIDTH_AT_100: f32 = 220.0;
const MAX_LABEL_WIDTH_AT_100: f32 = 280.0;
const MIN_CONTROL_WIDTH_AT_100: f32 = 260.0;
const LABEL_WIDTH_RATIO: f32 = 0.34;

/// Computes the label column width (logical px) for a two-column [`setting_row`], or returns
/// `None` when the row should stack vertically.
///
/// Stacks whenever `available_width` is below [`NARROW_BREAKPOINT`] or cannot fit both a scaled
/// label column and a usable control column side by side.
pub fn setting_row_label_width(available_width: f32, theme: &SegalTheme) -> Option<f32> {
    if available_width < NARROW_BREAKPOINT {
        return None;
    }
    two_column_label_width(available_width, theme)
}

/// The label column's width for a row that has `available_width` in a window `window_width`
/// wide, or `None` when the row stacks: in a window under [`NARROW_BREAKPOINT`], or where the row
/// cannot hold two columns. The window decides, not the row's own width: beside a navigation
/// rail a row is narrower than the breakpoint in a window that is not (`DESIGN.md`: the labels
/// stack under 42rem of content or in a 700 px window).
fn row_label_width(window_width: f32, available_width: f32, theme: &SegalTheme) -> Option<f32> {
    if window_width < NARROW_BREAKPOINT {
        return None;
    }
    two_column_label_width(available_width, theme)
}

/// The label column's width for a row that has `available_width`, or `None` when that width
/// cannot hold a scaled label column and a usable control column side by side.
fn two_column_label_width(available_width: f32, theme: &SegalTheme) -> Option<f32> {
    let scale = (theme.ui_scaling_percent as f32 / 100.0).max(0.4);
    let gap = theme.spacing.medium;
    let min_label = (MIN_LABEL_WIDTH_AT_100 * scale).round();
    let max_label = (MAX_LABEL_WIDTH_AT_100 * scale).round();
    let min_control = (MIN_CONTROL_WIDTH_AT_100 * scale).round();
    if available_width < min_label + gap + min_control {
        return None;
    }
    let max_for_row = (available_width - gap - min_control).min(max_label);
    Some(
        (available_width * LABEL_WIDTH_RATIO)
            .clamp(min_label, max_for_row)
            .round(),
    )
}

/// Semantic tone for [`status_readout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadoutTone {
    Info,
    Active,
    Warning,
    Failed,
}

/// Shows a tooltip bubble anchored to `anchor` when triggered by keyboard focus.
///
/// Only a settings row's control opens it, for the row's label: CPUI's own tooltip opens on the
/// keyboard focus of the widget it is on only, and below it only.
///
/// Mirrors CPUI's built-in hover tooltip styling (`Theme::tooltip` / `tooltip_foreground`) and
/// exposes `Role::Tooltip` to AccessKit so keyboard users get the same explanation as pointer hover.
/// Opens above the anchor in stacked narrow layouts (`DESIGN.md`: does not cover the control below).
fn show_focus_tooltip(
    ui: &mut Ui<'_>,
    anchor: Rect,
    text: &str,
    max_width: Option<f32>,
    above: bool,
) {
    if anchor.w <= 0.0 || anchor.h <= 0.0 {
        return;
    }
    let t = ui.theme();
    let place = if above {
        Place::Anchored {
            anchor,
            side: Side::Top,
            align: Align::Start,
        }
    } else {
        Place::Below(anchor)
    };
    const PAD_X: f32 = 8.0;
    let constrained_text_w = max_width.and_then(|limit| {
        let inner = (limit - PAD_X * 2.0).max(0.0);
        let natural = ui.font_system().measure(Font::ui(t.font_size_sm), text).ceil();
        (natural > inner).then_some(inner)
    });
    let mut overlay = ui
        .overlay(place)
        .px(PAD_X)
        .py(4.0)
        .bg(t.tooltip)
        .rounded(t.radius_sm);
    if let Some(limit) = max_width {
        overlay = overlay.max_w(limit);
    }
    overlay.children(|ui| {
        let mut tip = ui
            .text(text)
            .text_sm()
            .text_color(t.tooltip_foreground)
            .aria_role(Role::Tooltip);
        if let Some(w) = constrained_text_w {
            tip = tip.w(w);
        }
        drop(tip);
    });
}

/// The width a label's text is given so that it wraps inside its place, or `None` while it fits
/// on one line and keeps its own width. Its place is the label column (`fixed_width`) or, in the
/// stacked layout, the width that is left, less `reserved` for what stands beside the text.
fn label_wrap_width(ui: &mut Ui<'_>, fixed_width: Option<f32>, reserved: f32, font: Font, text: &str) -> Option<f32> {
    let max_text_width = match fixed_width {
        Some(width) => Some((width - reserved).max(0.0)),
        None => {
            let avail = ui.available_width();
            (avail > 0.0).then(|| (avail - reserved).max(0.0))
        }
    };
    let natural_width = ui.font_system().measure(font, text).ceil();
    max_text_width.filter(|&max_w| natural_width > max_w)
}

/// Hoverable text with a trailing info icon so [`cpui::Element::tooltip`] attaches to a real
/// interactive container (`children_with_response` registers in `ctx.widgets`, unlike plain
/// non-selectable `ui.text`), while constraining long labels so they wrap inside the remaining
/// column width without pushing or clipping the info icon.
struct TooltipLabel<'a> {
    text: &'a str,
    description: &'a str,
    text_size: f32,
    font_weight: FontWeight,
    text_color: Color,
    fixed_width: Option<f32>,
    fill_width: bool,
    icon_size: f32,
    icon_color: Color,
    icon_gap: f32,
    focusable_icon: bool,
    heading: bool,
    /// Whether the info mark stands by the text's last line, after a sentence, rather than
    /// beside the middle of a name.
    mark_after_last_line: bool,
    /// Where the info mark's response is put, to open its tooltip on the mark's keyboard focus.
    icon: Option<&'a mut Option<Response>>,
}

impl Widget for TooltipLabel<'_> {
    fn show(mut self, ui: &mut Ui<'_>) -> Response {
        let reserved_icon = self.icon_size + self.icon_gap;
        let text_font = Font::ui(self.text_size).weight(self.font_weight);
        let constrained_width = label_wrap_width(ui, self.fixed_width, reserved_icon, text_font, self.text);

        // Let the text shaper keep the mark with the last word of a wrapped lead.
        // The whole sentence owns the tooltip. The control describes it without the mark.
        if self.mark_after_last_line && !self.focusable_icon && constrained_width.is_some() {
            let (_, response) = ui.row().w_fill().children_with_response(|ui| {
                ui.text(format!("{}\u{a0}ⓘ", self.text))
                    .w_fill()
                    .text_size(self.text_size)
                    .font_weight(self.font_weight)
                    .text_color(self.text_color)
                    .aria_value(self.text);
            });
            return response;
        }
        let row = match self.fixed_width {
            Some(width) => ui.row().w(width).overflow_hidden(),
            None if self.fill_width => ui.row().w_fill(),
            None => ui.row(),
        }
        .gap(self.icon_gap);
        let row = if self.mark_after_last_line { row.items_end() } else { row.items_center() };

        let (_, response) = row.children_with_response(|ui| {
            let mut label_el = ui
                .text(self.text)
                .text_size(self.text_size)
                .font_weight(self.font_weight)
                .text_color(self.text_color);
            if self.heading {
                label_el = label_el.aria_role(Role::Heading).aria_label(self.text);
            }
            if let Some(w) = constrained_width {
                label_el = label_el.w(w);
            }
            drop(label_el);

            let icon_size = self.icon_size;
            let icon_color = self.icon_color;
            let icon = ui.canvas(icon_size, icon_size).rounded(icon_size * 0.5);
            // A mark that takes the keyboard itself, as a heading's does, is named by the label
            // and tells the description as its accessible description. A row's mark is left out
            // of what assistive technology reads, as the Tauri app's mark is: the row's controls
            // tell the description (cpui#336).
            let icon = if self.focusable_icon {
                icon.focusable().aria_role(Role::Button).aria_label(self.text).aria_description(self.description)
            } else {
                icon
            };
            let icon_resp = icon.paint(|p| {
                let color = if p.response().focused() || p.response().hovered() {
                    p.theme().foreground
                } else {
                    icon_color
                };
                p.icon(
                    IconName::Info,
                    Rect::new(0.0, 0.0, icon_size, icon_size),
                    color,
                );
            });
            if let Some(slot) = self.icon.as_deref_mut() {
                *slot = Some(icon_resp);
            }
        });
        response
    }
}

/// Gives a label's info mark CPUI's tooltip, which opens while the mark has the keyboard focus,
/// unless the pointer rests on the label, whose own tooltip says the same. It is declared also
/// while the mark has no focus: CPUI then lets the tooltip open again after Escape closed it.
fn info_mark_tooltip(ui: &mut Ui<'_>, mark: Option<Response>, label: &Response, text: &str) {
    if let Some(mark) = mark.filter(|_| !label.hovered()) {
        ui.tooltip(&mark, text);
    }
}

/// Top-level page or section heading with an optional tooltip subtitle.
///
/// The subtitle is exposed via CPUI's `.tooltip(...)` on pointer hover, via a keyboard-focusable
/// info mark (`DESIGN.md`: "a heading's mark takes focus itself"), and as the info mark's
/// accessible description even before hover or focus.
pub fn section_header(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, subtitle: Option<&str>) {
    ui.row().w_fill().items_center().children(|ui| match subtitle {
        Some(sub) => {
            let mut info = None;
            let widget = TooltipLabel {
                text: title,
                description: sub,
                text_size: theme.typography.heading,
                font_weight: FontWeight::SEMIBOLD,
                text_color: theme.palette.text,
                fixed_width: None,
                fill_width: false,
                icon_size: theme.typography.body,
                icon_color: theme.palette.description_text,
                icon_gap: theme.spacing.xsmall + 2.0,
                focusable_icon: true,
                heading: true,
                mark_after_last_line: false,
                icon: Some(&mut info),
            };
            let label_resp = ui.add(widget).tooltip(sub).response();
            info_mark_tooltip(ui, info, &label_resp, sub);
        }
        None => {
            ui.text(title).aria_role(Role::Heading).aria_label(title)
                .text_size(theme.typography.heading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.text);
        }
    });
}

/// Raised Dark Studio setting group card with a section title and hairline border.
pub fn setting_group(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    title: &str,
    body: impl FnOnce(&mut Ui<'_>),
) {
    ui.column()
        .w_fill()
        .px(theme.spacing.medium)
        .py(theme.spacing.small + 2.0)
        .gap(theme.spacing.xsmall)
        .bg(theme.palette.surface)
        .border(1.0, theme.palette.border)
        .rounded(theme.radii.group)
        .children(|ui| {
            ui.text(title).aria_role(Role::Heading).aria_label(title)
                .text_size(theme.typography.subheading)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.palette.secondary_text);
            body(ui);
        });
}

/// Gives a control of a settings row the row's description as its own accessible description.
///
/// A row draws its description only in the tooltip of its label, which also opens while a control
/// of the row has the keyboard focus. Each control whose focus opens it carries the same words
/// for assistive technology (`DESIGN.md`: the words stay the control's accessible description),
/// so that a screen reader says them where the tooltip shows them.
pub trait RowDescription: Sized {
    /// Tells assistive technology the row's `description` about this control. A row without a
    /// description leaves the control as it is.
    fn row_description(self, description: Option<&str>) -> Self;
}

impl<W: Widget> RowDescription for cpui::Element<'_, '_, W> {
    fn row_description(self, description: Option<&str>) -> Self {
        match description {
            Some(words) => self.aria_description(words),
            None => self,
        }
    }
}

/// One settings row with a label, optional tooltip description, and right-aligned control.
///
/// The optional `description` is exposed via CPUI's `.tooltip(...)` on pointer hover, via a
/// focusable info mark for keyboard users, and in AccessKit before hover. `control` gives its
/// controls the same words ([`RowDescription::row_description`]). Callers that want
/// focusing the row's own control to reveal the tooltip without adding an extra Tab stop on the
/// info mark can use [`setting_row_with_focus`]. Automatically stacks the control under the label
/// when the available width is narrower than [`NARROW_BREAKPOINT`] or too tight for a scaled
/// two-column layout.
pub fn setting_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>),
) {
    render_setting_row(ui, theme, RowWords::Label { label, description }, true, |ui| {
        control(ui);
        false
    });
}

/// One settings row whose optional tooltip description opens on pointer hover over the label AND
/// while any control rendered by `control` reports keyboard focus (`Response::focused()`).
///
/// Keeps Tab order strictly on the setting controls (matching `DESIGN.md`: the tooltip opens while
/// the pointer is on the label and while the row has keyboard focus). Each control whose focus
/// `control` reports carries the description ([`RowDescription::row_description`]): the tooltip
/// opens for it, and a screen reader says the same words. The row's info mark is left out of the
/// AccessKit tree, as the Tauri app's mark is, so that the words are not read twice.
pub fn setting_row_with_focus(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
) {
    render_setting_row(ui, theme, RowWords::Label { label, description }, false, control);
}

/// One settings row whose name is followed by a sentence that stays on screen, with the row's
/// `details` as the hint after that sentence.
///
/// For what leaves the PC, or what a switch changes beyond itself (`DESIGN.md`: said in one
/// sentence that stays on screen; its details are the hint after that sentence, not after the
/// label). The `lead` sentence goes under the name in the description's look, and the info mark
/// follows its last line; the name has no mark. The details open in a tooltip under the
/// sentence, so that it stays in view beside them, while the pointer is on the sentence and while
/// a control rendered by `control` reports keyboard focus. In the stacked layout that tooltip
/// opens above the sentence, as a row's does above its label, so that it does not cover the
/// control. Each control whose focus `control` reports carries [`lead_description`] as its
/// accessible description, and the info mark is left out of the AccessKit tree, as in
/// [`setting_row_with_focus`].
pub fn setting_row_with_lead(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    lead: &str,
    details: &str,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
) {
    render_setting_row(ui, theme, RowWords::Lead { label, lead, details }, false, control);
}

/// The accessible description of a control of a [`setting_row_with_lead`]: the sentence, then the
/// details (`DESIGN.md`: "The control is described by the sentence, then the details").
pub fn lead_description(lead: &str, details: &str) -> String {
    format!("{lead} {details}")
}

/// What a settings row says beside its control.
#[derive(Clone, Copy)]
enum RowWords<'a> {
    /// The row's name, with the description as the name's hint.
    Label { label: &'a str, description: Option<&'a str> },
    /// The row's name, then a sentence that stays on screen with the details as its hint.
    Lead { label: &'a str, lead: &'a str, details: &'a str },
}

impl<'a> RowWords<'a> {
    /// The words of the row's tooltip.
    fn hint(self) -> Option<&'a str> {
        match self {
            Self::Label { description, .. } => description,
            Self::Lead { details, .. } => Some(details),
        }
    }
}

fn render_setting_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    words: RowWords<'_>,
    focusable_info: bool,
    control: impl FnOnce(&mut Ui<'_>) -> bool,
) {
    let (window_width, _) = ui.window_size();
    let label_width = row_label_width(window_width, ui.available_width(), theme);
    let stacked = label_width.is_none();
    let mut info = None;
    let mut label_resp: Option<Response> = None;
    let mut control_focused = false;

    match label_width {
        None => {
            ui.column()
                .w_fill()
                .py(theme.spacing.xsmall)
                .gap(theme.spacing.xsmall)
                .children(|ui| {
                    label_resp = row_words(ui, theme, words, None, focusable_info, &mut info);
                    control_focused = control(ui);
                });
        }
        Some(width) => {
            ui.row()
                .w_fill()
                .py(theme.spacing.xsmall)
                .gap(theme.spacing.medium)
                .items_center()
                .children(|ui| {
                    label_resp = row_words(ui, theme, words, Some(width), focusable_info, &mut info);
                    control_focused = control(ui);
                });
        }
    }

    // The tooltip belongs to what carries the info mark: the name, or the sentence after it.
    let description = words.hint();
    if let (Some(desc), Some(resp)) = (description, label_resp) {
        info_mark_tooltip(ui, info, &resp, desc);
    }
    if let (Some(desc), Some(resp)) = (description, label_resp)
        && control_focused
        && !resp.hovered()
    {
        // Cap width to the label column in two-column layouts so a long focus tooltip never
        // extends over an adjacent open Select dropdown menu.
        let max_w = label_width.or_else(|| {
            let avail = ui.available_width();
            (avail > 0.0).then_some(avail)
        });
        show_focus_tooltip(ui, resp.rect(), desc, max_w, stacked);
    }
}

/// The size of a settings row's info mark, after its name or after its sentence.
fn row_mark_size(theme: &SegalTheme) -> f32 {
    (theme.typography.description + 2.0).max(12.0)
}

/// The room between a settings row's words and their info mark.
fn row_mark_gap(theme: &SegalTheme) -> f32 {
    theme.spacing.xsmall + 2.0
}

/// Draws what a row says beside its control. Returns the response of what carries the info mark,
/// which the row's tooltip belongs to: the name, or the sentence after it.
fn row_words(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    words: RowWords<'_>,
    fixed_width: Option<f32>,
    focusable_icon: bool,
    info: &mut Option<Response>,
) -> Option<Response> {
    let (label, lead, details) = match words {
        RowWords::Label { label, description } => {
            return row_label(ui, theme, label, description, fixed_width, focusable_icon, info);
        }
        RowWords::Lead { label, lead, details } => (label, lead, details),
    };
    let mut sentence = None;
    let column = match fixed_width {
        Some(width) => ui.column().w(width),
        None => ui.column().w_fill(),
    };
    column.gap(2.0).children(|ui| {
        row_label(ui, theme, label, None, fixed_width, focusable_icon, &mut None);
        // The description's look: what the row is said to do, not its name.
        let widget = TooltipLabel {
            text: lead,
            description: details,
            text_size: theme.typography.description,
            font_weight: FontWeight::NORMAL,
            text_color: theme.palette.description_text,
            fixed_width,
            fill_width: fixed_width.is_none(),
            icon_size: row_mark_size(theme),
            icon_color: theme.palette.description_text,
            icon_gap: row_mark_gap(theme),
            focusable_icon,
            heading: false,
            mark_after_last_line: true,
            icon: Some(info),
        };
        sentence = Some(ui.add(widget).tooltip(details).response());
    });
    sentence
}

fn row_label(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    description: Option<&str>,
    fixed_width: Option<f32>,
    focusable_icon: bool,
    info: &mut Option<Response>,
) -> Option<Response> {
    let icon_size = row_mark_size(theme);
    let icon_gap = row_mark_gap(theme);
    match description {
        Some(desc) => {
            let widget = TooltipLabel {
                text: label,
                description: desc,
                text_size: theme.typography.body,
                font_weight: FontWeight::MEDIUM,
                text_color: theme.palette.text,
                fixed_width,
                fill_width: fixed_width.is_none(),
                icon_size,
                icon_color: theme.palette.description_text,
                icon_gap,
                focusable_icon,
                heading: false,
                mark_after_last_line: false,
                icon: Some(info),
            };
            Some(ui.add(widget).tooltip(desc).response())
        }
        None => {
            // The same box and the same width for the text as a label with a description gets
            // (`TooltipLabel`), less the info mark: a row of the column's width, and a width on
            // the text only when it has to wrap. A text that fills a fixed column instead takes
            // no height in the row, is centred as a box of none and is cut away whole.
            let font = Font::ui(theme.typography.body).weight(FontWeight::MEDIUM);
            let wrap_width = label_wrap_width(ui, fixed_width, 0.0, font, label);
            let row = match fixed_width {
                Some(width) => ui.row().w(width).overflow_hidden(),
                None => ui.row().w_fill(),
            };
            row.items_center().children(|ui| {
                let mut text = ui
                    .text(label)
                    .text_size(theme.typography.body)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.palette.text);
                if let Some(width) = wrap_width {
                    text = text.w(width);
                }
                drop(text);
            });
            None
        }
    }
}

/// What a setting shows under its control while its change waits for the app to start again
/// (`DESIGN.md`: the setting changed carries the warning badge with a plain button under it).
///
/// `badge` says that a restart is needed and `button` offers it. Nothing restarts by itself:
/// the caller acts on the returned button's response. Place it in the row's control, under
/// the control itself. `description` is the row's description, which the button carries as the
/// row's other controls do ([`RowDescription`]); `None` outside a row.
pub fn restart_offer(ui: &mut Ui<'_>, theme: &SegalTheme, badge: &str, button: &str, description: Option<&str>) -> Response {
    let mut response = None;
    ui.column().items_start().gap(theme.spacing.xsmall).children(|ui| {
        ui.row()
            .px(theme.spacing.small)
            .py(2.0)
            .bg(tint_over(theme.palette.warning_tint, theme.palette.surface))
            .border(1.0, theme.palette.state_warning)
            .rounded(theme.radii.control)
            .children(|ui| {
                // Words, not only a color: the amber repeats what the badge says.
                ui.text(badge)
                    .text_size(theme.typography.description)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.palette.state_warning);
            });
        response = Some(ui.button(button).small().row_description(description).response());
    });
    response.expect("the column's children run once")
}

/// Environment/status readout modeled after `DESIGN.md`'s `env-readout` (surface card with a
/// 3 px colored accent bar on the left).
pub fn status_readout(ui: &mut Ui<'_>, theme: &SegalTheme, tone: ReadoutTone, text: &str) {
    // The readout is the surface, tinted in the tone's color where the tone is a state.
    let p = theme.palette;
    let (rule_color, text_color, tint) = match tone {
        ReadoutTone::Info => (p.readout_rule, p.secondary_text, None),
        ReadoutTone::Active => (p.state_active, p.state_active, Some(p.highlight_tint)),
        ReadoutTone::Warning => (p.state_warning, p.state_warning, Some(p.warning_tint)),
        ReadoutTone::Failed => (p.state_failed, p.state_failed, Some(p.failed_tint)),
    };
    let bg_color = tint.map_or(p.surface, |tint| tint_over(tint, p.surface));

    ui.row()
        .w_fill()
        .bg(bg_color)
        .border(1.0, theme.palette.border)
        .rounded(theme.radii.control)
        .items_stretch()
        .children(|ui| {
            // 3 px vertical rule on the left edge (DESIGN.md: env-readout borderLeft).
            ui.column()
                .w(3.0)
                .bg(rule_color)
                .rounded(theme.radii.hairline);
            ui.row()
                .w_fill()
                .px(12.0)
                .py(8.0)
                .items_center()
                .children(|ui| {
                    ui.text(text).aria_role(Role::Status).aria_label(text)
                        .text_size(theme.typography.readout)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_color);
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct LayoutHarness {
        theme: SegalTheme,
        checked: bool,
    }

    impl App for LayoutHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().fill().p(16.0).gap(12.0).children(|ui| {
                section_header(ui, &self.theme, "見出し", Some("補足説明"));
                setting_group(ui, &self.theme, "グループ", |ui| {
                    setting_row(ui, &self.theme, "スイッチ項目", Some("説明文"), |ui| {
                        ui.switch(&mut self.checked, "オン").row_description(Some("説明文"));
                    });
                });
                status_readout(ui, &self.theme, ReadoutTone::Active, "設定を読み込みました");
            });
        }
    }

    #[test]
    fn components_render_at_wide_and_narrow_widths() {
        let theme = SegalTheme::dark_studio();
        for width in [860.0_f32, 480.0_f32] {
            let mut target = Offscreen::new(width, 400.0, 1.0).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            let mut app = LayoutHarness {
                theme,
                checked: true,
            };
            let out = ctx.frame(&mut target, &mut app);
            assert!(out.drawn);
            for (role, name) in [(Role::Heading, "見出し"), (Role::Heading, "グループ"), (Role::Status, "設定を読み込みました")] {
                assert!(ctx.accessibility().nodes.iter().any(|(_, node)| node.role() == role && node.label() == Some(name)), "{role:?}: {name}");
            }
            let snap = target.snapshot();
            assert_eq!(snap.width, width as u32);
            assert_eq!(snap.height, 400);
        }
    }

    #[test]
    fn the_window_decides_whether_a_row_stacks_and_the_row_whether_two_columns_fit() {
        let theme = SegalTheme::dark_studio();
        // Beside a 208 px rail in the default window, a row has some 600 px: two columns.
        assert_eq!(row_label_width(870.0, 606.0, &theme), Some(220.0));
        // The same row in a window under the breakpoint stacks.
        assert_eq!(row_label_width(699.0, 606.0, &theme), None);
        // A wide window does not help a row too narrow for a label and a usable control.
        assert_eq!(row_label_width(1280.0, 480.0, &theme), None);
        // At a larger UI size the columns need more room.
        let large = SegalTheme::dark_studio().with_ui_scaling(200);
        assert_eq!(row_label_width(1280.0, 900.0, &large), None);
        assert!(row_label_width(1280.0, 1000.0, &large).is_some());
        // A row as wide as its window is judged as before.
        assert_eq!(row_label_width(860.0, 802.0, &theme), setting_row_label_width(802.0, &theme));
    }

    #[test]
    fn setting_row_label_width_scales_and_stacks_cleanly() {
        let normal = SegalTheme::dark_studio();
        assert_eq!(setting_row_label_width(480.0, &normal), None);
        assert_eq!(setting_row_label_width(699.0, &normal), None);
        // 860 logical px window (1077 physical px at 125% DPI) has ~802 px inside the group card.
        let at_860_inner = setting_row_label_width(802.0, &normal).expect("two-column at 802px");
        assert!((220.0..=280.0).contains(&at_860_inner));
        // Wide window caps label width so the control keeps generous horizontal room.
        assert_eq!(setting_row_label_width(1400.0, &normal), Some(280.0));
        // High UI scaling on a compact window stacks rather than crushing label/control.
        let high_scale = SegalTheme::dark_studio().with_ui_scaling(150);
        assert_eq!(setting_row_label_width(720.0, &high_scale), None);
        assert!(setting_row_label_width(1280.0, &high_scale).is_some());
    }

    #[test]
    fn descriptions_render_in_tooltips_not_inline() {
        use cpui::Key;
        use cpui::accesskit::Role;
        use std::time::{Duration, Instant};

        const HEADER_SUBTITLE: &str = "既存コアの設定をプロセス内で直接読み書きします";
        const ROW1_DESC: &str =
            "起動時に列挙した ONNX Runtime デバイス（SELECTED_TRANSLATION_COMPUTE_DEVICE）";
        const ROW2_DESC: &str = "選択中デバイスが対応する計算精度（SELECTED_TRANSLATION_COMPUTE_TYPE）";

        struct TooltipHarness {
            theme: SegalTheme,
            dev: String,
            compute: String,
            dev_opts: Vec<(String, String)>,
            compute_opts: Vec<(String, String)>,
            header_rect: cpui::Rect,
            row1_rect: cpui::Rect,
            row2_rect: cpui::Rect,
        }

        impl App for TooltipHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    let (_, h) = ui.column().w_fill().children_with_response(|ui| {
                        section_header(ui, &self.theme, "ASTAROT 設定（CPUI 基盤）", Some(HEADER_SUBTITLE));
                    });
                    self.header_rect = h.rect();
                    setting_group(ui, &self.theme, "翻訳・日本語入力", |ui| {
                        let (_, r1) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row_with_focus(
                                ui,
                                &self.theme,
                                "翻訳演算デバイス",
                                Some(ROW1_DESC),
                                |ui| {
                                    ui.select(&mut self.dev, &self.dev_opts)
                                        .w_fill()
                                        .aria_label("翻訳演算デバイス")
                                        .row_description(Some(ROW1_DESC))
                                        .response()
                                        .focused()
                                },
                            );
                        });
                        self.row1_rect = r1.rect();
                        let (_, r2) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row_with_focus(
                                ui,
                                &self.theme,
                                "計算精度",
                                Some(ROW2_DESC),
                                |ui| {
                                    ui.select(&mut self.compute, &self.compute_opts)
                                        .w_fill()
                                        .aria_label("計算精度")
                                        .row_description(Some(ROW2_DESC))
                                        .response()
                                        .focused()
                                },
                            );
                        });
                        self.row2_rect = r2.rect();
                    });
                });
            }
        }

        let tooltip_text = |ctx: &mut Context| -> Option<String> {
            let nodes = ctx.accessibility().nodes;
            let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
            if let Some(val) = tip.value() {
                return Some(val.to_owned());
            }
            nodes
                .iter()
                .filter(|(id, _)| tip.children().contains(id))
                .filter_map(|(_, n)| n.value())
                .next()
                .map(str::to_owned)
        };
        let has_inline_text = |ctx: &mut Context, needle: &str| -> bool {
            ctx.accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Label && n.value() == Some(needle))
        };
        // The description the control with the keyboard focus carries.
        let focused_description = |ctx: &mut Context| -> Option<String> {
            let tree = ctx.accessibility();
            let focus = tree.focus;
            tree.nodes.into_iter().find(|(id, _)| *id == focus).and_then(|(_, n)| n.description().map(str::to_owned))
        };
        let has_accessible_description = |ctx: &mut Context, needle: &str| -> bool {
            ctx.accessibility().nodes.iter().any(|(_, n)| {
                n.role() != Role::Tooltip
                    && (n.label().is_some_and(|l| l.contains(needle))
                        || n.description().is_some_and(|d| d.contains(needle)))
            })
        };

        let theme = SegalTheme::dark_studio();
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        let mut target = Offscreen::with_fonts(860.0, 400.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(theme.to_cpui_theme());
        let mut app = TooltipHarness {
            theme,
            dev: "cpu:0".to_string(),
            compute: "int8".to_string(),
            dev_opts: vec![("cpu:0".to_string(), "cpu (cpu:0)".to_string())],
            compute_opts: vec![("int8".to_string(), "int8".to_string())],
            header_rect: cpui::Rect::default(),
            row1_rect: cpui::Rect::default(),
            row2_rect: cpui::Rect::default(),
        };

        let t0 = Instant::now();
        let frame_at = |ctx: &mut Context, target: &mut Offscreen, app: &mut TooltipHarness, ms: u64| {
            ctx.input.time = Some(t0 + Duration::from_millis(ms));
            ctx.frame(target, app)
        };
        let _ = frame_at(&mut ctx, &mut target, &mut app, 0);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 16);

        // Before hover/focus: descriptions are NOT rendered inline and no tooltip popup is open,
        // yet assistive technology can still read every description, as an accessible description.
        assert!(!has_inline_text(&mut ctx, HEADER_SUBTITLE));
        assert!(!has_inline_text(&mut ctx, ROW1_DESC));
        assert!(!has_inline_text(&mut ctx, ROW2_DESC));
        assert_eq!(tooltip_text(&mut ctx), None);
        assert!(has_accessible_description(&mut ctx, HEADER_SUBTITLE));
        assert!(has_accessible_description(&mut ctx, ROW1_DESC));
        assert!(has_accessible_description(&mut ctx, ROW2_DESC));
        // A row's description is told by its control alone (cpui#336): the row's mark is not
        // read, as the Tauri app's is not.
        for (name, desc) in [("翻訳演算デバイス", ROW1_DESC), ("計算精度", ROW2_DESC)] {
            let nodes = ctx.accessibility().nodes;
            let told: Vec<(Role, Option<&str>)> = nodes.iter().filter(|(_, n)| n.description() == Some(desc)).map(|(_, n)| (n.role(), n.label())).collect();
            assert_eq!(told, [(Role::ComboBox, Some(name))], "{name}");
        }
        // The heading's mark is named by the heading and tells the subtitle as its description.
        let mark = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("ASTAROT 設定（CPUI 基盤）"));
        assert_eq!(mark.and_then(|(_, n)| n.description().map(str::to_owned)).as_deref(), Some(HEADER_SUBTITLE));

        // Keyboard focus: Tab 1 focuses section_header's info mark -> shows header subtitle tooltip.
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 24);
        assert_eq!(
            tooltip_text(&mut ctx).as_deref(),
            Some(HEADER_SUBTITLE),
            "focusing section_header info mark should reveal subtitle tooltip"
        );
        // It is CPUI's tooltip, on the mark itself: one bubble, whose words are its text.
        let tips: Vec<_> = ctx.accessibility().nodes.into_iter().filter(|(_, n)| n.role() == Role::Tooltip).collect();
        assert_eq!(tips.len(), 1);
        assert_eq!(tips[0].1.value(), None, "Segal's own bubble carries its words as the value");
        // Escape closes it; once the keyboard has left the mark and come back, it opens again.
        ctx.input.push_key(Key::Escape);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 25);
        assert_eq!(tooltip_text(&mut ctx), None, "Escape closes the mark's tooltip");
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 26);
        ctx.input.shift = true;
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 27);
        ctx.input.shift = false;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 28);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(HEADER_SUBTITLE), "back on the mark, it opens again");

        // Tab 2 focuses row 1's Select control -> shows row 1 description tooltip constrained
        // to the label column so it never overlaps the adjacent Select dropdown menu.
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 32);
        assert_eq!(
            tooltip_text(&mut ctx).as_deref(),
            Some(ROW1_DESC),
            "focusing row 1 control should reveal row 1 tooltip"
        );
        // A screen reader says the same words about the control as the bubble shows.
        assert_eq!(focused_description(&mut ctx).as_deref(), Some(ROW1_DESC));
        {
            let tree = ctx.accessibility();
            let tip_bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Tooltip)
                .and_then(|(_, n)| n.bounds())
                .expect("focus tooltip bounds");
            let select_bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.role() == Role::ComboBox
                        && n.label().is_some_and(|l| l.contains("翻訳演算デバイス"))
                })
                .and_then(|(_, n)| n.bounds())
                .expect("row 1 select bounds");
            assert!(
                tip_bounds.x1 <= select_bounds.x0 - theme.spacing.medium as f64 + 1.0,
                "focus tooltip must stay within label column and not overlap Select: tip={tip_bounds:?}, select={select_bounds:?}"
            );
        }

        // Tab 3 focuses row 2's Select control -> switches to row 2 description tooltip.
        ctx.input.push_key(Key::Tab);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 40);
        assert_eq!(
            tooltip_text(&mut ctx).as_deref(),
            Some(ROW2_DESC),
            "focusing row 2 control should reveal row 2 tooltip"
        );
        assert_eq!(focused_description(&mut ctx).as_deref(), Some(ROW2_DESC));

        // Reset focus by clicking neutral background, then verify pointer hover path still works.
        ctx.input.pointer = Some((4.0, 4.0));
        ctx.input.pressed = true;
        ctx.input.down = true;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 48);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 56);
        ctx.input.released = false;
        let _ = frame_at(&mut ctx, &mut target, &mut app, 64);
        assert_eq!(tooltip_text(&mut ctx), None);

        // Hover row 1's label: stays hidden before TOOLTIP_DELAY, then shows exact description.
        // CPUI shows the next tooltip at once for a while after one was shown, as for the info
        // mark above: that while is over first.
        ctx.input.pointer = Some((app.row1_rect.x + 24.0, app.row1_rect.y + app.row1_rect.h * 0.5));
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1080);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1096);
        assert_eq!(tooltip_text(&mut ctx), None, "tooltip should wait for hover delay");

        let _ = frame_at(&mut ctx, &mut target, &mut app, 1300);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(ROW1_DESC));

        // Moving to row 2 within the warm window switches immediately to row 2's description.
        ctx.input.pointer = Some((app.row2_rect.x + 24.0, app.row2_rect.y + app.row2_rect.h * 0.5));
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1316);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1332);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(ROW2_DESC));

        // Hovering section_header shows its subtitle in a tooltip.
        ctx.input.pointer = Some((
            app.header_rect.x + 24.0,
            app.header_rect.y + app.header_rect.h * 0.5,
        ));
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1348);
        let _ = frame_at(&mut ctx, &mut target, &mut app, 1364);
        assert_eq!(tooltip_text(&mut ctx).as_deref(), Some(HEADER_SUBTITLE));
    }

    /// A row with a lead keeps its sentence on screen under its name, and its details are the hint
    /// after that sentence: they open under it, or above it in the stacked layout, while the switch
    /// has the keyboard. The switch is described by the sentence, then the details, and the mark
    /// is not read (`DESIGN.md`: what leaves the PC).
    #[test]
    fn a_row_with_a_lead_keeps_its_sentence_on_screen_and_opens_its_details_after_it() {
        use cpui::Key;
        use cpui::accesskit::Role;
        use std::time::{Duration, Instant};

        const NAME: &str = "利用状況を送信する";
        const LEAD: &str = "起動したことと、起きたエラーの種類（エラーコード）を開発者へ送ります。";
        const DETAILS: &str = "アプリのバージョン、OSの種類とバージョン、表示言語が付きます。会話の文字や音声は送りません。";

        struct LeadHarness {
            theme: SegalTheme,
            on: bool,
        }

        impl App for LeadHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "利用状況の送信", |ui| {
                        let described = lead_description(LEAD, DETAILS);
                        setting_row_with_lead(ui, &self.theme, NAME, LEAD, DETAILS, |ui| {
                            ui.switch(&mut self.on, "").aria_label(NAME).row_description(Some(&described)).response().focused()
                        });
                    });
                });
            }
        }

        let bounds = |ctx: &Context, role: Role, find: &dyn Fn(&cpui::accesskit::Node) -> bool| {
            ctx.accessibility().nodes.into_iter().find(|(_, n)| n.role() == role && find(n)).and_then(|(_, n)| n.bounds())
        };
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        let theme = SegalTheme::dark_studio();
        for width in [860.0_f32, 480.0] {
            let mut target = Offscreen::with_fonts(width, 400.0, 1.0, &font_set).expect("offscreen");
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut app = LeadHarness { theme, on: false };
            let t0 = Instant::now();
            let mut ms = 0;
            let mut frames = |ctx: &mut Context, target: &mut Offscreen, app: &mut LeadHarness, count: u64| {
                for _ in 0..count {
                    ms += 16;
                    ctx.input.time = Some(t0 + Duration::from_millis(ms));
                    let _ = ctx.frame(target, app);
                }
            };
            frames(&mut ctx, &mut target, &mut app, 2);
            // Under the breakpoint the switch goes under the sentence.
            let stacked = width < NARROW_BREAKPOINT;

            // The sentence is on screen under the name; the details are not.
            let name = bounds(&ctx, Role::Label, &|n| n.value() == Some(NAME)).expect("the name");
            let sentence = bounds(&ctx, Role::Label, &|n| n.value() == Some(LEAD)).expect("the sentence stays on screen");
            assert!(sentence.y0 >= name.y1 - 0.5, "{width}: the sentence is under the name: {sentence:?} {name:?}");
            assert!(bounds(&ctx, Role::Label, &|n| n.value() == Some(DETAILS)).is_none(), "{width}: the details are a hint");
            // The switch alone tells them, after the sentence: the mark is not read.
            let tree = ctx.accessibility();
            let told: Vec<(Role, Option<&str>)> = tree.nodes.iter().filter(|(_, n)| n.description().is_some_and(|d| d.contains(DETAILS))).map(|(_, n)| (n.role(), n.description())).collect();
            let described = lead_description(LEAD, DETAILS);
            assert_eq!(told, [(Role::Switch, Some(described.as_str()))], "{width}");
            assert!(tree.nodes.iter().all(|(_, n)| n.role() != Role::Note), "{width}: the mark is not read");

            // The switch's keyboard focus opens the details after the sentence: under it, beside
            // the switch, or above it where the switch is under it.
            ctx.input.push_key(Key::Tab);
            frames(&mut ctx, &mut target, &mut app, 2);
            let tree = ctx.accessibility();
            let (_, tip) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Tooltip).expect("the bubble opens with the keyboard");
            assert_eq!(tip.value(), Some(DETAILS), "{width}");
            let bubble = tip.bounds().expect("the bubble's bounds");
            let switch = bounds(&ctx, Role::Switch, &|n| n.label() == Some(NAME)).expect("the switch");
            if stacked {
                assert!(bubble.y1 <= sentence.y0 + 0.5, "{width}: above the sentence: {bubble:?} {sentence:?}");
                assert!(bubble.y1 <= switch.y0, "{width}: it does not cover the switch: {bubble:?} {switch:?}");
            } else {
                assert!(bubble.y0 >= sentence.y1 - 0.5, "{width}: under the sentence: {bubble:?} {sentence:?}");
                assert!(bubble.x1 <= switch.x0, "{width}: within the name's column: {bubble:?} {switch:?}");
            }

            // The pointer resting on the sentence opens the details under it.
            ctx.input.push_key(Key::Escape);
            ctx.input.pointer = Some((4.0, 4.0));
            ctx.input.pressed = true;
            ctx.input.down = true;
            frames(&mut ctx, &mut target, &mut app, 1);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            frames(&mut ctx, &mut target, &mut app, 1);
            ctx.input.released = false;
            frames(&mut ctx, &mut target, &mut app, 60);
            assert!(ctx.accessibility().nodes.iter().all(|(_, n)| n.role() != Role::Tooltip), "{width}: closed");
            ctx.input.pointer = Some((((sentence.x0 + sentence.x1) / 2.0) as f32, ((sentence.y0 + sentence.y1) / 2.0) as f32));
            frames(&mut ctx, &mut target, &mut app, 20);
            let tree = ctx.accessibility();
            let (_, tip) = tree.nodes.iter().find(|(_, n)| n.role() == Role::Tooltip).expect("the pointer on the sentence opens the bubble");
            let words = tip.value().map(str::to_owned).or_else(|| {
                tree.nodes.iter().filter(|(id, _)| tip.children().contains(id)).find_map(|(_, n)| n.value()).map(str::to_owned)
            });
            assert_eq!(words.as_deref(), Some(DETAILS), "{width}");
            assert!(tip.bounds().expect("bounds").y0 >= sentence.y1 - 0.5, "{width}: under the sentence");
        }
    }

    /// A row without a description draws its label as a row with one does, in both layouts
    /// (the settings screen's "always on top" and "clear the message box" rows are such rows).
    #[test]
    fn a_row_without_a_description_draws_its_label_in_both_layouts() {
        use cpui::accesskit::Role;

        const WITH_DESCRIPTION: &str = "再送信ボタンを表示";
        const PLAIN: &str = "常に手前に表示";
        const PLAIN_LONG: &str = "送信後にメッセージ欄をクリア（とても長い項目名でも切れずに折り返して全部が読めること）";

        struct RowsHarness {
            theme: SegalTheme,
            values: [bool; 3],
            row_available: f32,
            row_rects: [Rect; 3],
        }

        impl App for RowsHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "表示", |ui| {
                        self.row_available = ui.available_width();
                        let rows = [(WITH_DESCRIPTION, Some("説明")), (PLAIN, None), (PLAIN_LONG, None)];
                        for (index, (label, description)) in rows.into_iter().enumerate() {
                            let value = &mut self.values[index];
                            let (_, row) = ui.column().w_fill().children_with_response(|ui| {
                                setting_row_with_focus(ui, &self.theme, label, description, |ui| {
                                    ui.switch(value, "").aria_label(label).response().focused()
                                });
                            });
                            self.row_rects[index] = row.rect();
                        }
                    });
                });
            }
        }

        let font_set = crate::FontConfig::default().to_cpui_font_set();
        for &scale in &[100_i64, 150, 200] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(scale);
            // Stacked, the default window (at 100% and at 125% DPI) and a wide one.
            for &(width, dpi) in &[(600.0_f32, 1.0_f32), (860.0, 1.0), (860.0, 1.25), (1440.0, 1.0)] {
                let mut target = Offscreen::with_fonts(width, 700.0, dpi, &font_set).expect("offscreen");
                let mut ctx = Context::new(theme.to_cpui_theme());
                let mut app = RowsHarness {
                    theme,
                    values: [false, true, true],
                    row_available: 0.0,
                    row_rects: [Rect::default(); 3],
                };
                let _ = ctx.frame(&mut target, &mut app);
                let out = ctx.frame(&mut target, &mut app);
                assert!(out.drawn);
                let at = format!("width={width} dpi={dpi} scale={scale}");

                let label_width = row_label_width(width, app.row_available, &theme);
                let bounds_of = |ctx: &mut Context, label: &str| {
                    ctx.accessibility()
                        .nodes
                        .iter()
                        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(label))
                        .and_then(|(_, n)| n.bounds())
                        .unwrap_or_else(|| panic!("no label text for {label:?} at {at}"))
                };
                let snap = target.snapshot();
                let s = theme.palette.surface;
                let surface =
                    [(s.r * 255.0).round() as u8, (s.g * 255.0).round() as u8, (s.b * 255.0).round() as u8];
                // Whether anything but the group's ground is drawn in the rectangle (logical px).
                let inked = |x0: f64, y0: f64, x1: f64, y1: f64| -> bool {
                    let px = |v: f64| (v * f64::from(dpi)).round().max(0.0) as u32;
                    let (x0, x1) = (px(x0), px(x1).min(snap.width));
                    let (y0, y1) = (px(y0), px(y1).min(snap.height));
                    (y0..y1).any(|y| {
                        (x0..x1).any(|x| {
                            let argb = snap.pixels[(y * snap.width + x) as usize];
                            let rgb = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8];
                            rgb.iter().zip(surface).any(|(c, s)| c.abs_diff(s) > 24)
                        })
                    })
                };

                for (index, label) in [WITH_DESCRIPTION, PLAIN, PLAIN_LONG].into_iter().enumerate() {
                    let bounds = bounds_of(&mut ctx, label);
                    let row = app.row_rects[index];
                    let (row_top, row_bottom) = (f64::from(row.y), f64::from(row.y + row.h));
                    assert!(
                        bounds.x1 - bounds.x0 >= f64::from(theme.typography.body)
                            && bounds.y1 - bounds.y0 >= f64::from(theme.typography.body),
                        "label {label:?} has no room at {at}: {bounds:?}"
                    );
                    assert!(
                        bounds.y0 >= row_top - 1.0 && bounds.y1 <= row_bottom + 1.0,
                        "label {label:?} lies outside its row at {at}: {bounds:?}, row={row:?}"
                    );
                    let column_right = match label_width {
                        Some(w) => f64::from(row.x + w),
                        None => f64::from(row.x + row.w),
                    };
                    assert!(
                        bounds.x0 >= f64::from(row.x) - 1.0 && bounds.x1 <= column_right + 1.0,
                        "label {label:?} lies outside its column at {at}: {bounds:?}, right={column_right}"
                    );
                    assert!(
                        inked(bounds.x0, bounds.y0, bounds.x1, bounds.y1),
                        "label {label:?} is not drawn at {at}: {bounds:?}"
                    );
                }
                // The long name wraps inside its column: it is not cut at the column's edge.
                if label_width.is_some() {
                    let long = bounds_of(&mut ctx, PLAIN_LONG);
                    assert!(
                        long.y1 - long.y0 > f64::from(theme.typography.body) * 1.6,
                        "a long label should wrap at {at}: {long:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn long_unbroken_description_never_touches_adjacent_select_control() {
        use cpui::Rect;
        use cpui::accesskit::Role;

        struct ComputeDeviceRowHarness {
            theme: SegalTheme,
            selected: String,
            options: Vec<(String, String)>,
            label: &'static str,
            description: &'static str,
            row_rect: Rect,
            control_rect: Rect,
            row_available: f32,
        }

        impl App for ComputeDeviceRowHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().p(12.0).gap(6.0).children(|ui| {
                    setting_group(ui, &self.theme, "翻訳・日本語入力（IME・演算デバイス）", |ui| {
                        self.row_available = ui.available_width();
                        let (_, r) = ui.column().w_fill().children_with_response(|ui| {
                            setting_row(
                                ui,
                                &self.theme,
                                self.label,
                                Some(self.description),
                                |ui| {
                                    let resp = ui
                                        .select(&mut self.selected, &self.options)
                                        .w_fill()
                                        .response();
                                    self.control_rect = resp.rect();
                                },
                            );
                        });
                        self.row_rect = r.rect();
                    });
                });
            }
        }

        let cases = [
            (
                "翻訳演算デバイス",
                "起動時に列挙した ONNX Runtime デバイス（SELECTED_TRANSLATION_COMPUTE_DEVICE）",
                false,
            ),
            (
                "翻訳演算デバイス（VERY_LONG_UNBROKEN_LABEL_THAT_EXCEEDS_STANDARD_LABEL_WIDTH）",
                "非常に長い識別子（VERY_LONG_UNBROKEN_SETTING_KEY_NAME_THAT_EXCEEDS_STANDARD_LABEL_WIDTH）",
                true,
            ),
        ];

        // Cover narrow stacked, breakpoint, default 860 (1077px @ 125% DPI), 1077 logical px, and wide.
        let font_set = crate::FontConfig::default().to_cpui_font_set();
        for &(label, desc, expect_wrap_in_two_col) in &cases {
            for &scale in &[100_i64, 125, 150] {
                let theme = SegalTheme::dark_studio().with_ui_scaling(scale);
                for &(width, dpi) in &[
                    (480.0_f32, 1.0_f32),
                    (699.0, 1.0),
                    (760.0, 1.0),
                    (860.0, 1.25),
                    (1077.0, 1.0),
                    (1440.0, 1.0),
                ] {
                    let mut target =
                        Offscreen::with_fonts(width, 400.0, dpi, &font_set).expect("offscreen");
                    let mut ctx = Context::new(theme.to_cpui_theme());
                    let mut app = ComputeDeviceRowHarness {
                        theme,
                        selected: "cpu:0".to_string(),
                        options: vec![("cpu:0".to_string(), "cpu (cpu:0)".to_string())],
                        label,
                        description: desc,
                        row_rect: Rect::default(),
                        control_rect: Rect::default(),
                        row_available: 0.0,
                    };
                    // Two frames so `available_width()` and responses reflect laid-out bounds.
                    let _ = ctx.frame(&mut target, &mut app);
                    let out = ctx.frame(&mut target, &mut app);
                    assert!(out.drawn);

                    let tree = ctx.accessibility();
                    let label_bounds = tree
                        .nodes
                        .iter()
                        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(label))
                        .and_then(|(_, n)| n.bounds())
                        .expect("label text bounds");
                    let icon_bounds = tree
                        .nodes
                        .iter()
                        .find(|(_, n)| n.label() == Some(label) && n.description() == Some(desc))
                        .and_then(|(_, n)| n.bounds())
                        .expect("info icon bounds");

                    let expected_label_w = row_label_width(width, app.row_available, &theme);
                    match expected_label_w {
                        Some(label_w) => {
                            let label_col_right = f64::from(app.row_rect.x + label_w);
                            assert!(
                                label_bounds.x1 <= label_col_right + 1.0,
                                "label text overflowed column at width={width} dpi={dpi} scale={scale}: text_x1={}, col_right={label_col_right}",
                                label_bounds.x1
                            );
                            assert!(
                                icon_bounds.x0 >= label_bounds.x1 - 1.0
                                    && icon_bounds.x1 <= label_col_right + 1.0
                                    && (icon_bounds.x1 - icon_bounds.x0) >= 11.5,
                                "info icon clipped or pushed outside label column at width={width} dpi={dpi} scale={scale}: icon={icon_bounds:?}, text_x1={}, col_right={label_col_right}",
                                label_bounds.x1
                            );
                            if expect_wrap_in_two_col {
                                assert!(
                                    (label_bounds.y1 - label_bounds.y0) > f64::from(theme.typography.body) * 1.6,
                                    "long label should wrap onto multiple lines instead of clipping horizontally at width={width} scale={scale}: height={}",
                                    label_bounds.y1 - label_bounds.y0
                                );
                            }

                            let expected_control_x =
                                app.row_rect.x + label_w + theme.spacing.medium;
                            assert!(
                                app.control_rect.x + 0.5 >= expected_control_x,
                                "control overlapped label gap at width={width} dpi={dpi} scale={scale}: control_x={}, expected>={expected_control_x}",
                                app.control_rect.x
                            );
                            assert!(
                                app.control_rect.w >= (MIN_CONTROL_WIDTH_AT_100 * (scale as f32 / 100.0)).round() - 1.0,
                                "control too narrow at width={width} dpi={dpi} scale={scale}: control_w={}",
                                app.control_rect.w
                            );
                            // Pixel-level check: the inner strip of the gap between the label
                            // column and the ComboBox must stay pure surface color (no glyph bleed).
                            let snap = target.snapshot();
                            let s = theme.palette.surface;
                            let surface = [
                                (s.r * 255.0).round() as u8,
                                (s.g * 255.0).round() as u8,
                                (s.b * 255.0).round() as u8,
                            ];
                            let gap_x0 = ((app.row_rect.x + label_w + 2.0) * dpi).ceil() as u32;
                            let gap_x1 = ((app.control_rect.x - 2.0) * dpi).floor() as u32;
                            let y0 = (app.row_rect.y * dpi).ceil() as u32;
                            let y1 = ((app.row_rect.y + app.row_rect.h) * dpi)
                                .floor()
                                .min(snap.height as f32) as u32;
                            assert!(
                                gap_x1 > gap_x0,
                                "expected positive gap strip at width={width} dpi={dpi} scale={scale}"
                            );
                            for y in y0..y1 {
                                for x in gap_x0..gap_x1 {
                                    let argb = snap.pixels[(y * snap.width + x) as usize];
                                    let r = ((argb >> 16) & 0xff) as u8;
                                    let g = ((argb >> 8) & 0xff) as u8;
                                    let b = (argb & 0xff) as u8;
                                    let diff = r
                                        .abs_diff(surface[0])
                                        .max(g.abs_diff(surface[1]))
                                        .max(b.abs_diff(surface[2]));
                                    assert!(
                                        diff <= 2,
                                        "glyph bled into gap at ({x},{y}) for width={width} dpi={dpi} scale={scale}: rgb=({r},{g},{b}) vs surface={surface:?}"
                                    );
                                }
                            }
                        }
                        None => {
                            // Stacked layout: both label and info icon stay inside row width,
                            // and control fills the row width underneath the label.
                            let row_right = f64::from(app.row_rect.x + app.row_rect.w);
                            assert!(
                                icon_bounds.x1 <= row_right + 1.0,
                                "stacked info icon overflowed row width at width={width} scale={scale}: icon={icon_bounds:?}, row_right={row_right}"
                            );
                            assert!(
                                (app.control_rect.x - app.row_rect.x).abs() <= 1.0,
                                "stacked control should align to row left at width={width} scale={scale}"
                            );
                            assert!(
                                app.control_rect.w >= app.row_rect.w - 2.0,
                                "stacked control should fill row width at width={width} scale={scale}"
                            );
                        }
                    }
                }
            }
        }
    }
}
