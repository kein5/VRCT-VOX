//! Segal's look for widgets CPUI already has: tabs, the navigation sidebar, the combobox, the
//! dialogs, the toasts and the progress bar.
//!
//! CPUI draws each of them from its theme alone. A function here declares CPUI's widget inside
//! [`Ui::with_theme`], with the few tokens that widget reads set to Segal's colors and sizes, so
//! nothing around the widget changes. Keyboard handling, focus and the accessibility roles stay
//! CPUI's; what CPUI leaves out is added here: the role and name of a tab's page, of the sidebar
//! and of its groups, and a progress bar for work of unknown length.
//!
//! Toasts are the exception. CPUI declares them after the app's interface, outside any scoped
//! theme, so they are drawn with [`SegalTheme::to_cpui_theme`] as it is; [`toast`] sets their
//! tone and [`place_toasts`] where they show.
//!
//! The switch keeps CPUI's look, and [`scaled_switch`] gives it a target that grows with the UI
//! scaling, which CPUI's fixed track does not.
//!
//! Every label is the caller's: nothing here shows text of its own.

use std::fmt::Display;
use std::hash::Hash;

use cpui::accesskit::Role;
use cpui::{
    Color, Edges, FontWeight, IconName, Rect, Response, Sizing, Style, Theme, Toast, ToastPosition, Ui, Widget,
};

use crate::components::ReadoutTone;
use crate::tokens::SegalTheme;

/// Width of the settings' navigation rail in logical px at 100% UI scaling (`DESIGN.md` "Layout").
pub const SIDEBAR_WIDTH_BASE: f32 = 208.0;

/// How far CPUI keeps the tabs inside their bar, in logical px.
const TAB_INSET: f32 = 3.0;
/// Width of the focus ring CPUI draws outside a widget, in logical px.
const FOCUS_RING: f32 = 3.0;
/// Horizontal padding CPUI gives a row of a list, in logical px.
const ITEM_PADDING: f32 = 8.0;
/// Height of a sidebar group's name at 100% UI scaling.
const GROUP_LABEL_HEIGHT_BASE: f32 = 24.0;
/// Thickness of a progress bar, in logical px, as CPUI's.
const PROGRESS_HEIGHT: f32 = 6.0;
/// The part of an indeterminate progress bar that is lit, and the seconds it takes to cross.
const PROGRESS_SEGMENT: f32 = 0.4;
const PROGRESS_PERIOD: f32 = 1.6;
/// Space CPUI keeps between a toast and the window's edges, in logical px.
const TOAST_MARGIN: f32 = 16.0;
/// The narrowest a toast stays readable, in logical px at 100% UI scaling.
const TOAST_READABLE_BASE: f32 = 320.0;

fn clear(color: Color) -> Color {
    color.alpha(0.0)
}

fn scale(theme: &SegalTheme) -> f32 {
    theme.ui_scaling_percent as f32 / 100.0
}

/// A container that assistive technology is told the role and the name of. CPUI's own containers
/// carry neither.
struct Region<F> {
    style: Style,
    body: F,
}

impl<F: FnOnce(&mut Ui<'_>)> Widget for Region<F> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        ui.container(self.style).children_with_response(self.body).1
    }
}

fn region<R>(ui: &mut Ui<'_>, style: Style, role: Role, label: &str, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let mut result = None;
    let body = |ui: &mut Ui<'_>| result = Some(body(ui));
    ui.add(Region { style, body }).aria_role(role).aria_label(label);
    result.expect("a region declares its content")
}

/// Controls that belong together, laid out by `style` and named `label` for assistive technology,
/// which reads them as one group. The group shows no name of its own.
pub fn group<R>(ui: &mut Ui<'_>, style: Style, label: &str, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    region(ui, style, Role::Group, label, body)
}

/// The theme CPUI's tab bar is drawn with: no fill under the tabs, the selected one raised as the
/// chosen item of the kit's toggle group is (`packages/segal/src/Toggle.css.ts`), and tabs as
/// high as a compact control.
fn tabs_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    Theme {
        muted: clear(p.surface),
        surface: p.surface_elevated,
        shadow: clear(p.shadow),
        foreground: p.text,
        muted_foreground: p.secondary_text,
        radius_sm: (theme.radii.control - 2.0).max(0.0),
        control_height: base.control_height_sm + 2.0 * TAB_INSET,
        ..*base
    }
}

/// A tab bar choosing one of `tabs`, named `label` for assistive technology.
///
/// One hairline surrounds the tabs and the selected one is raised. Tab reaches the bar once;
/// Left and Right change the tab, and Home and End go to the first and the last. Declare the
/// selected tab's page after it, in [`tab_panel`].
///
/// The bar is as wide as its tabs and takes one row of its container. Where the tabs do not fit
/// the container, they scroll sideways in that row, so no tab is dropped and the container is
/// not pushed wider.
pub fn tabs<V: PartialEq + Clone, T: Display>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    value: &mut V,
    tabs: &[(V, T)],
) -> Response {
    let scoped = tabs_theme(&ui.theme(), theme);
    // CPUI's tabs never narrow, and a plain row of them would widen what holds it. A scroll area
    // does not grow with what is in it. It also cuts off what is outside it, the focus ring
    // included, so it has a ring's width of room inside and starts as far before the row: the
    // tabs start where the row does, and the ring stays in sight. Where the bar runs past the
    // window's edge, CPUI draws the ring inside it instead.
    ui.row().w_fill().h(scoped.control_height).children(|ui| {
        ui.scroll()
            .flex_row()
            .w_fill()
            .p(FOCUS_RING)
            .offset(-FOCUS_RING, -FOCUS_RING)
            .children(|ui| {
                ui.row()
                    .border(1.0, theme.palette.border)
                    .rounded(theme.radii.control)
                    .children(|ui| ui.with_theme(scoped, |ui| ui.tabs(value, tabs).aria_label(label).response()))
            })
    })
}

/// The page of the selected tab: a column as wide as its container, which assistive technology
/// reads as the tab panel named `label`, the tab's own words.
pub fn tab_panel<R>(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let style = Style::column().w_fill().gap(theme.spacing.small);
    region(ui, style, Role::TabPanel, label, body)
}

/// The width of the settings' navigation rail at the theme's UI scaling.
pub fn sidebar_width(theme: &SegalTheme) -> f32 {
    (SIDEBAR_WIDTH_BASE * scale(theme)).round()
}

/// The theme CPUI's sidebar items are drawn with: rows as high as a control, the control radius,
/// and the selection's fill, which CPUI also shows at half strength under the pointer.
fn sidebar_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    Theme {
        muted: p.selected,
        foreground: p.text,
        muted_foreground: p.secondary_text,
        radius_sm: theme.radii.control,
        row_height: base.control_height,
        ..*base
    }
}

/// A navigation rail `width` wide and as tall as its container, on the rail's ground, named
/// `label` for assistive technology. What does not fit scrolls.
///
/// Declare [`sidebar_group`]s and [`sidebar_item`]s in it. [`sidebar_width`] is the width
/// `DESIGN.md` gives the settings' rail.
pub fn sidebar<R>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    width: f32,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    let style = Style::column().w(width.max(0.0)).h_fill().bg(theme.palette.rail);
    region(ui, style, Role::Navigation, label, |ui| {
        ui.scroll()
            .fill()
            .p(theme.spacing.small)
            .gap(theme.spacing.small + theme.spacing.xsmall)
            .children(body)
    })
}

/// A group of sidebar items under its name, which is quieter than the items. Assistive
/// technology reads the group by that name.
pub fn sidebar_group<R>(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let style = Style::column().w_fill().gap(theme.spacing.xsmall);
    region(ui, style, Role::Group, label, |ui| {
        ui.row()
            .w_fill()
            .min_h((GROUP_LABEL_HEIGHT_BASE * scale(theme)).round())
            .px(ITEM_PADDING)
            .items_center()
            .children(|ui| {
                ui.text(label)
                    .text_size(theme.typography.description)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.palette.secondary_text)
                    .truncate();
            });
        body(ui)
    })
}

/// One page of a navigation rail: a row that sets `current` to `value` on a click, or on Space
/// or Enter while it has the keyboard, and carries the selection's fill while they are equal.
///
/// The name stays on one line and ends in an ellipsis where the rail is too narrow for it.
pub fn sidebar_item<V: PartialEq>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    current: &mut V,
    value: V,
    label: &str,
    icon: Option<IconName>,
) -> Response {
    let scoped = sidebar_theme(&ui.theme(), theme);
    ui.with_theme(scoped, |ui| {
        let item = ui.sidebar_item(current, value, label);
        match icon {
            Some(icon) => item.icon(icon).response(),
            None => item.response(),
        }
    })
}

/// Width of the settings' icon rail in logical px at 100% UI scaling (`DESIGN.md` "Layout": the
/// rail a narrow window shows, which widens over the page for the pointer and the keyboard).
pub const SIDEBAR_COMPACT_WIDTH_BASE: f32 = 56.0;

/// Minimum inner width of a compact sidebar row so CPUI's fixed horizontal item padding (8 px on
/// each side) and 13 px icon fit without clipping at low UI scaling.
const SIDEBAR_COMPACT_ITEM_MIN_WIDTH: f32 = 29.0;

/// The width of the settings' icon rail at the theme's UI scaling.
pub fn sidebar_compact_width(theme: &SegalTheme) -> f32 {
    let min_width = (2.0 * theme.spacing.small + SIDEBAR_COMPACT_ITEM_MIN_WIDTH).ceil();
    (SIDEBAR_COMPACT_WIDTH_BASE * scale(theme)).round().max(min_width)
}

/// A group of sidebar items in the icon rail, which has no room for the group's name: a hairline
/// stands where [`sidebar_group`] has the name, as high as it, so the items do not move when the
/// rail widens. Assistive technology still reads the group by its name.
pub fn sidebar_group_rule<R>(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, body: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let style = Style::column().w_fill().gap(theme.spacing.xsmall);
    region(ui, style, Role::Group, label, |ui| {
        ui.row()
            .w_fill()
            .h((GROUP_LABEL_HEIGHT_BASE * scale(theme)).round())
            .px(ITEM_PADDING)
            .items_center()
            .children(|ui| {
                ui.row().w_fill().h(1.0).bg(theme.palette.border).children(|_| {});
            });
        body(ui)
    })
}

/// What a [`sidebar_entry`] shows and is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarEntry<'a> {
    /// The words on the row.
    pub label: &'a str,
    /// The name for assistive technology, which is also the tooltip when the row does not show
    /// it in full: a longer name than `label`, or the row of an icon rail.
    pub name: &'a str,
    pub icon: Option<IconName>,
    /// The row of an icon rail: the icon alone.
    pub compact: bool,
}

/// One page of a navigation rail, as [`sidebar_item`], whose row may show less than its name:
/// a shorter label, or only its icon in an icon rail. The name is what assistive technology reads
/// and what the tooltip says.
pub fn sidebar_entry<V: PartialEq>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    current: &mut V,
    value: V,
    entry: SidebarEntry<'_>,
) -> Response {
    let scoped = sidebar_theme(&ui.theme(), theme);
    ui.with_theme(scoped, |ui| {
        let shown = if entry.compact { "" } else { entry.label };
        let mut item = ui.sidebar_item(current, value, shown).aria_label(entry.name);
        if entry.compact || entry.name != entry.label {
            item = item.tooltip(entry.name);
        }
        match entry.icon {
            Some(icon) => item.icon(icon).response(),
            None => item.response(),
        }
    })
}

/// A row of a navigation rail that does something instead of opening a page, such as showing more
/// of the rail: shaped as [`sidebar_entry`]'s rows, so an icon rail keeps its column, and read by
/// assistive technology as a button named `entry.name`. `tooltip` says what pressing it does.
///
/// Returns its response and whether it was pressed this frame, by the pointer or with Space or
/// Enter while it has the keyboard.
pub fn sidebar_action(ui: &mut Ui<'_>, theme: &SegalTheme, entry: SidebarEntry<'_>, tooltip: &str) -> (Response, bool) {
    let scoped = sidebar_theme(&ui.theme(), theme);
    ui.with_theme(scoped, |ui| {
        // CPUI's row sets its value when pressed: a value it never holds makes every press count.
        let mut pressed = false;
        let shown = if entry.compact { "" } else { entry.label };
        let item = ui.sidebar_item(&mut pressed, true, shown).aria_role(Role::Button).aria_label(entry.name).tooltip(tooltip);
        let response = match entry.icon {
            Some(icon) => item.icon(icon).response(),
            None => item.response(),
        };
        (response, response.changed())
    })
}

/// The theme CPUI's accordion is drawn with for a [`fold`]: the title's ground under the pointer
/// is the lists' hover ground, and its arrow is as quiet as the secondary text.
fn fold_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    Theme {
        muted: p.secondary_hover,
        foreground: p.text,
        muted_foreground: p.secondary_text,
        radius_sm: theme.radii.control,
        ..*base
    }
}

/// A part of a page that is kept closed until it is asked for: a bar with `title` and an arrow,
/// which shows `body` under it while `open`. A click on the bar, or Space or Enter while it has
/// the keyboard, changes `open`; the caller may change it too, to open the fold around something
/// it leads to. Assistive technology reads the bar as a button that is expanded or collapsed.
///
/// Returns what `body` returns, or `None` while closed. The height follows the theme's motion,
/// and changes at once under reduced motion.
pub fn fold<R>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    title: &str,
    open: &mut bool,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> Option<R> {
    let outer = ui.theme();
    let scoped = fold_theme(&outer, theme);
    let mut section = open.then_some(0);
    let result = ui
        .column()
        .w_fill()
        .bg(theme.palette.surface)
        .border(1.0, theme.palette.border)
        .rounded(theme.radii.group)
        .children(|ui| {
            ui.with_theme(scoped, |ui| {
                // What stands in the fold keeps the look it has anywhere else.
                ui.accordion()
                    .value(&mut section)
                    .children(|sections| sections.item(title).children(|ui| ui.with_theme(outer, body)))
            })
        });
    *open = section == Some(0);
    if *open { result } else { None }
}
/// The theme CPUI's combobox is drawn with: the field's border lightens under the pointer, as the
/// kit's field does, and the row the keys or the pointer are on takes the lists' hover ground.
fn combobox_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    Theme {
        surface: p.surface,
        border: p.field_border,
        border_strong: p.description_text,
        muted: p.secondary_hover,
        foreground: p.text,
        muted_foreground: p.description_text,
        ..*base
    }
}

/// A choice among many that is found by name: a field as wide as its container that lists
/// `options` under it and filters them by what is typed. `label` names it for assistive
/// technology, and `placeholder` shows while nothing is chosen.
///
/// Up and Down open the list and move through it, Enter chooses, and Escape closes the list and
/// puts the chosen option back in the field, which keeps the keyboard.
pub fn combobox<V: PartialEq + Clone, T: Display>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    label: &str,
    placeholder: &str,
    value: &mut V,
    options: &[(V, T)],
) -> Response {
    let scoped = combobox_theme(&ui.theme(), theme);
    ui.with_theme(scoped, |ui| {
        let field = ui.combobox(value, options).placeholder(placeholder).w_fill();
        field.aria_label(label).response()
    })
}

/// The theme a dialog's panel is drawn with: the dialogs' ground and edge, the dialog radius, no
/// shadow, and a title of the title size (`packages/segal/src/Dialog.css.ts`).
fn dialog_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    // CPUI sets a panel's title half way between body text and a heading.
    let title = theme.typography.title - theme.typography.body;
    Theme {
        surface: p.dialog,
        border: p.dialog_border,
        shadow: clear(p.shadow),
        scrim: p.scrim,
        foreground: p.text,
        muted_foreground: p.description_text,
        radius_lg: theme.radii.dialog,
        font_size_heading: base.font_size + 2.0 * title,
        ..*base
    }
}

/// A modal dialog over the window, shown while the dialog `key` is open
/// ([`Ui::open_dialog`], [`Ui::close_dialog`]). `title` heads it and names it for assistive
/// technology. Returns what `body` returns, or `None` while closed.
///
/// The keyboard stays inside while it is open. Escape or a press on the dimmed window closes it,
/// and the focus goes back to the widget that had it. CPUI does not move the focus into the
/// dialog by itself: give its first control to [`focus_when_shown`].
pub fn dialog<R>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    key: impl Hash,
    title: &str,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> Option<R> {
    let outer = ui.theme();
    let scoped = dialog_theme(&outer, theme);
    // The panel is the dialog's; what stands in it keeps the look it has anywhere else.
    ui.with_theme(scoped, |ui| ui.dialog(key).title(title).children(|ui| ui.with_theme(outer, body)))
}

/// The words of a [`confirm_dialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmDialog<'a> {
    pub title: &'a str,
    pub description: Option<&'a str>,
    pub cancel: &'a str,
    pub confirm: &'a str,
    /// The action cannot be undone: the confirming button's words take the failed color, and
    /// the cancelling one the focus.
    pub destructive: bool,
}

/// A modal question with two buttons, shown while the dialog `key` is open. Returns whether it
/// was confirmed this frame, which also closes it.
///
/// The confirming button has the focus when it opens, or the cancelling one when the action is
/// [destructive](ConfirmDialog::destructive). Escape cancels; a press outside does nothing.
pub fn confirm_dialog(ui: &mut Ui<'_>, theme: &SegalTheme, key: impl Hash, dialog: ConfirmDialog<'_>) -> bool {
    let mut scoped = dialog_theme(&ui.theme(), theme);
    if dialog.destructive {
        scoped = destructive_confirm_theme(&scoped, theme);
    }
    ui.with_theme(scoped, |ui| {
        let mut alert = ui.alert_dialog(key, dialog.title).cancel(dialog.cancel).confirm(dialog.confirm);
        if let Some(description) = dialog.description {
            alert = alert.description(description);
        }
        if dialog.destructive {
            alert = alert.danger();
        }
        alert.confirmed()
    })
}

/// The theme of a destructive [`confirm_dialog`]: CPUI fills its confirming button with the
/// danger colors, and ASTAROT's destructive action is red words on no fill (`DESIGN.md`
/// "Components"). The button rests on the dialog's own ground, takes the surface under the
/// pointer and the canvas when pressed, as the kit's quiet buttons do, and its words reach 4.5:1
/// on all three. CPUI gives that button no edge.
fn destructive_confirm_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    Theme {
        danger: p.dialog,
        danger_hover: p.surface,
        danger_active: p.canvas,
        danger_foreground: p.state_failed,
        ..*base
    }
}

/// Gives the widget of `response` the keyboard in the frame it first appears, as the first
/// control of a [`dialog`] takes it when the dialog opens.
pub fn focus_when_shown(ui: &mut Ui<'_>, response: &Response) {
    let rect = response.rect();
    if rect.w <= 0.0 && rect.h <= 0.0 {
        ui.focus(response);
    }
}

/// What a [`toast`] tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    /// Something to know: no mark.
    Info,
    /// Something worked: a check in the accent color.
    Success,
    /// Something needs care.
    Warning,
    /// Something failed. Screen readers announce it at once.
    Failed,
}

/// A notice shown for a few seconds where [`place_toasts`] put the notices. Its words are its
/// name for assistive technology, which announces it as a status.
///
/// Returns CPUI's toast to set up further (a second line, an action, a key, how long it stays);
/// it is shown when dropped. Call once per event.
pub fn toast<'u, 'a>(ui: &'u mut Ui<'a>, tone: ToastTone, text: impl Display) -> Toast<'u, 'a> {
    let toast = ui.toast(text);
    match tone {
        ToastTone::Info => toast,
        ToastTone::Success => toast.primary().icon(IconName::Success),
        ToastTone::Warning => toast.warning(),
        ToastTone::Failed => toast.danger(),
    }
}

/// Where the notices show (`DESIGN.md` "Layout": notices do not cover controls).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastPlacement {
    /// On the main page: at the top of the conversation, under the bars and beside the rail.
    Conversation,
    /// In the settings: at the bottom of the content column, beside the rail.
    Settings,
}

/// Puts the notices where `placement` has them, clear of a rail `rail_width` wide on the left
/// and of bars `bars_height` high at the top, in logical px. Call it every frame.
///
/// A window too narrow for a readable notice beside the rail lets the notice slide over the rail.
pub fn place_toasts(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    placement: ToastPlacement,
    rail_width: f32,
    bars_height: f32,
) {
    let (window, _) = ui.window_size();
    let readable = TOAST_READABLE_BASE * scale(theme) + 2.0 * TOAST_MARGIN;
    let left = rail_width.min(window - readable).max(0.0);
    ui.set_toast_position(match placement {
        ToastPlacement::Conversation => ToastPosition::TopLeft,
        ToastPlacement::Settings => ToastPosition::BottomLeft,
    });
    ui.set_toast_insets(Edges {
        left,
        top: bars_height.max(0.0),
        ..Edges::default()
    });
}

/// A hairline across its container between two parts of a page: the quiet line between regions
/// (`DESIGN.md` "Colors": `border`), which assistive technology reads as a separator. CPUI's own
/// separator takes the brighter edge of a field.
pub fn separator(ui: &mut Ui<'_>, theme: &SegalTheme) {
    let scoped = Theme { border: theme.palette.border, ..ui.theme() };
    ui.with_theme(scoped, |ui| ui.separator());
}

/// How a [`danger_button`] is drawn and named.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DangerButton<'a> {
    /// The compact height, for a button beside a field or in a dense row.
    pub small: bool,
    /// Drawn at half strength and does nothing when pressed.
    pub disabled: bool,
    /// Nothing to stop or remove now: drawn at half strength, as a disabled button is, but it
    /// keeps its place in the Tab order and its tooltip, and its press still comes back
    /// (`DESIGN.md` "Components": with nothing to stop, the stop is drawn at half strength and
    /// keeps its tooltip). The caller decides what a press does then.
    pub idle: bool,
    /// The name for assistive technology, when it says more than the words on the button.
    pub name: Option<&'a str>,
}

/// The theme a button that removes or stops something is drawn with, inside `base`: CPUI's
/// outline button, whose words take the failed color. Under the pointer its fill sinks to the
/// canvas, as the destructive confirmation's does. Pressed, CPUI lightens that fill a little
/// toward the words, and the red words still reach 4.5:1 on it; from the raised surface, the
/// Tauri kit's fill under the pointer (`packages/segal/src/Button.css.ts`, `danger`), they would
/// not in every theme. [`danger_button`] draws one; a caller that sets more of the button (its
/// width, its tooltip) declares `ui.button(..).outline()` in it.
pub fn danger_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let p = theme.palette;
    Theme { foreground: p.state_failed, muted: p.canvas, ..*base }
}

/// The theme of a [`danger_theme`] button with nothing to stop or remove now, inside `base`: the
/// button's words, edge and fill at half strength (`Theme::disabled_opacity`), which is how CPUI
/// draws a disabled button, and no other fill under the pointer. Unlike a disabled button it
/// keeps the keyboard and its tooltip, and the focus ring stays at full strength, so where the
/// keyboard is stays plain to see. CPUI still lightens the fill a little toward the words while
/// it is pressed.
pub fn idle_danger_theme(base: &Theme, theme: &SegalTheme) -> Theme {
    let danger = danger_theme(base, theme);
    let half = |color: Color| color.alpha(color.a * base.disabled_opacity);
    let rest = half(danger.surface);
    Theme {
        foreground: half(danger.foreground),
        border_strong: half(danger.border_strong),
        surface: rest,
        muted: rest,
        ..danger
    }
}

/// A button that removes or stops something: red words on no fill, inside the edge of every
/// outlined control (`DESIGN.md` "Components": the `danger` button). Under the pointer and
/// pressed it takes the fills of [`danger_theme`]; red is never a fill, so the primary action
/// stays the one color that is clicked. While [idle](DangerButton::idle) it takes
/// [`idle_danger_theme`].
///
/// Returns the button's response; `clicked()` says whether it was pressed this frame.
pub fn danger_button(ui: &mut Ui<'_>, theme: &SegalTheme, text: impl Display, button: DangerButton<'_>) -> Response {
    let scoped = if button.idle { idle_danger_theme(&ui.theme(), theme) } else { danger_theme(&ui.theme(), theme) };
    ui.with_theme(scoped, |ui| {
        let mut element = ui.button(text).outline().disabled(button.disabled);
        if button.small {
            element = element.small();
        }
        if let Some(name) = button.name {
            element = element.aria_label(name);
        }
        element.response()
    })
}

/// The size of CPUI's switch track in logical px, which no UI scaling changes (`switch.rs` of
/// CPUI 0.2.0).
const SWITCH_TRACK: (f32, f32) = (36.0, 20.0);

/// How a [`scaled_switch`] is named and whether it takes a press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwitchOptions<'a> {
    /// Drawn at half strength; neither the switch nor its target takes a press or the keyboard.
    pub disabled: bool,
    /// The name for assistive technology, where the switch has no words of its own or they say
    /// less than the row's label.
    pub name: Option<&'a str>,
    /// The switch's description for assistive technology: its settings row's description.
    pub description: Option<&'a str>,
    /// The switch ends its row, as on the control panel: it stands at the end of its target,
    /// which grows toward the row's start. Otherwise it stands at the start, where it heads its
    /// column, as in a settings row, and the target grows toward the end.
    pub at_row_end: bool,
}

/// CPUI's switch on a target that grows with the UI scaling (impeccable critique P2 #13).
///
/// CPUI draws the track 36 × 20 px at any scaling, and only the track and its words take the
/// pointer, so at 200% the switch is a quarter of the target it would be if it scaled with the
/// rest of the screen. The switch here stands in a box at least as large as the track would be
/// at the theme's scaling, at its start or, [at a row's end](SwitchOptions::at_row_end), at its
/// end, and a press anywhere in the box toggles `on` as one on the switch does, also one pressed
/// on the track and let go beside it or the other way; the keyboard focus moves to the switch
/// without a ring, as a press on it gives. The track keeps CPUI's look,
/// size and place, and at 100% or less the box is no larger than the switch.
///
/// Returns the switch's response; `changed()` says whether `on` was toggled this frame, by the
/// switch or by its target.
pub fn scaled_switch(ui: &mut Ui<'_>, theme: &SegalTheme, on: &mut bool, text: impl Display, options: SwitchOptions<'_>) -> Response {
    let factor = theme.ui_scaling_percent as f32 / 100.0;
    let (width, height) = (SWITCH_TRACK.0 * factor, SWITCH_TRACK.1 * factor);
    let row = if options.at_row_end { ui.row().justify_end() } else { ui.row() };
    let (mut response, target) = row
        .min_w(width)
        .min_h(height)
        .items_center()
        .disabled(options.disabled)
        .children_with_response(|ui| {
            let mut element = ui.switch(on, text);
            if let Some(name) = options.name {
                element = element.aria_label(name);
            }
            if let Some(description) = options.description {
                element = element.aria_description(description);
            }
            element.response()
        });
    // A press on the switch itself is the switch's; one beside it in the box is the box's. CPUI
    // clicks a widget only when the press and its release are both on it, so a press across the
    // track's edge is neither's: it is the box's when it is let go in the box. A touch lets go
    // where it pressed, and hovers nothing.
    let let_go = target.released() || response.released();
    let across = let_go && !response.clicked() && (target.hovered() || response.hovered());
    // CPUI takes the keyboard from every widget at the end of a pass with a press that no widget
    // claims, and the box claims none: after a press and its release in one frame, as a tap
    // gives, the switch would be left without the keyboard. It asks again in the next pass,
    // which has no press, unless a new press, key or typed text decides where the keyboard goes
    // (CPUI counts only the editing keys in `keys`, every key press in `shortcuts`, and the typed
    // text in `text`). It asks even when its caller has turned it off to save the change: CPUI
    // leaves the keyboard on a widget that is turned off, as after a press on the switch itself,
    // so the switch has it again once it is on, unless Tab, a press or assistive technology has
    // moved it in the meantime. In an open modal dialog CPUI drops a request for a widget that
    // is off, and the switch is left without the keyboard there.
    let again = ("segal.scaled_switch.focus_again", response.id());
    let input = ui.input();
    let interrupted = input.pressed || !input.keys.is_empty() || !input.shortcuts.is_empty() || !input.text.is_empty();
    let focus_again = ui.local_mut(again, || false, std::mem::take) && !interrupted;
    let toggled = (target.clicked() || across) && !options.disabled;
    if toggled {
        *on = !*on;
        response.mark_changed();
        ui.request_repaint();
    }
    if toggled || focus_again {
        ui.focus(&response);
    }
    if toggled && ui.input().pressed {
        ui.local_mut(again, || false, |pending| *pending = true);
    }
    response
}

/// The theme CPUI's progress bar is drawn with: the bars' groove, and the value in the tone's
/// color.
fn progress_theme(base: &Theme, theme: &SegalTheme, tone: ReadoutTone) -> Theme {
    Theme {
        muted: theme.palette.track,
        accent: progress_fill(theme, tone),
        ..*base
    }
}

/// The value of a progress bar: work under way takes the active state's color, the lighter step
/// of the brand that reaches 3:1 on the groove in every theme (the kit's `primary_500_color`
/// stands between it and the primary fill).
pub(crate) fn progress_fill(theme: &SegalTheme, tone: ReadoutTone) -> Color {
    let p = theme.palette;
    match tone {
        ReadoutTone::Info | ReadoutTone::Active => p.state_active,
        ReadoutTone::Warning => p.state_warning,
        ReadoutTone::Failed => p.state_failed,
    }
}

/// A progress bar as wide as its container, named `label` for assistive technology.
///
/// `fraction` is how far the work is, from 0 to 1. `None` is work of unknown length: a lit part
/// crosses the bar, and stands still in its middle under reduced motion. The tone only repeats
/// what the words beside the bar say.
pub fn progress(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    tone: ReadoutTone,
    label: &str,
    fraction: Option<f64>,
) -> Response {
    let Some(fraction) = fraction else {
        return indeterminate_progress(ui, theme, tone, label);
    };
    let scoped = progress_theme(&ui.theme(), theme, tone);
    ui.with_theme(scoped, |ui| ui.progress(fraction).aria_label(label).response())
}

fn indeterminate_progress(ui: &mut Ui<'_>, theme: &SegalTheme, tone: ReadoutTone, label: &str) -> Response {
    let (track, fill) = (theme.palette.track, progress_fill(theme, tone));
    let still = theme.motion.reduced || ui.theme().motion <= 0.0;
    // Where the lit part starts, from just outside the left end to just outside the right one.
    let start = if still {
        (1.0 - PROGRESS_SEGMENT) / 2.0
    } else {
        let turn = ui.elapsed().as_secs_f32() / PROGRESS_PERIOD;
        ui.request_repaint();
        turn.fract() * (1.0 + PROGRESS_SEGMENT) - PROGRESS_SEGMENT
    };
    ui.canvas(Sizing::FILL, PROGRESS_HEIGHT)
        .aria_role(Role::ProgressIndicator)
        .aria_label(label)
        .paint(|painter| {
            let (w, h) = painter.size();
            painter.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, track);
            let (left, right) = ((start * w).max(0.0), ((start + PROGRESS_SEGMENT) * w).min(w));
            if right - left >= h {
                painter.rounded(Rect::new(left, 0.0, right - left, h), h / 2.0, fill);
            }
        })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use cpui::accesskit::{Action, ActionRequest, AriaCurrent, Live, Node, NodeId, TreeId};
    use cpui::{App, Context, Key, Offscreen};

    use super::*;
    use crate::themes::{CUSTOM_PRESET, PRESETS, ThemeColors};
    use crate::tokens::{SegalPalette, contrast_ratio};

    const PAGES: [(u8, &str); 2] = [(0, "一行"), (1, "複数行")];
    const LONG_PAGES: [(u8, &str); 3] =
        [(0, "一行の字幕オーバーレイの設定"), (1, "複数行の字幕オーバーレイの設定"), (2, "位置と回転")];
    const ENGINES: [(&str, &str); 4] = [
        ("a", "Alpha"),
        ("b", "Bravo"),
        ("c", "Charlie"),
        ("d", "お使いのPCで動かす翻訳エンジン（とても長い名前のモデル）"),
    ];
    const NAV: [&str; 3] = ["翻訳", "音声認識", "詳細設定"];
    const LONG_NAV: [&str; 3] =
        ["翻訳と言語の組み合わせの設定", "音声認識（ASR）のモデルとサーバー", "テキスト読み上げ（TTS）の詳細設定"];

    const OPEN: &str = "開く";
    const REMOVE: &str = "削除";
    const NOTIFY: &str = "通知";
    const REVIEW_TITLE: &str = "取得内容の確認";
    const FETCH: &str = "取得";
    const CLOSE: &str = "閉じる";
    const CANCEL: &str = "キャンセル";
    const CONFIRM: &str = "削除する";
    const NOTICE: &str = "保存しました";
    const NAV_LABEL: &str = "設定のページ";
    const TABS_LABEL: &str = "字幕の種類";
    const ENGINE_LABEL: &str = "翻訳エンジン";
    const DOWNLOAD_LABEL: &str = "モデルの取得";
    const START_LABEL: &str = "サーバーの起動";

    /// The six widgets side by side: a rail on the left and a page of the rest.
    struct Gallery {
        theme: SegalTheme,
        rail: f32,
        /// Long Japanese labels in place of the short ones.
        long: bool,
        page: u8,
        nav: u8,
        engine: &'static str,
        notice: ToastTone,
        /// Where the notices show, and how high the bars above them are.
        placement: (ToastPlacement, f32),
        confirmed: u32,
        /// The surface of the theme the dialog's content was declared with.
        inner_surface: Option<Color>,
        /// Where the combobox's field is: CPUI's combobox node covers only the text in it.
        field: Rect,
    }

    impl Gallery {
        fn pages(&self) -> &'static [(u8, &'static str)] {
            if self.long { &LONG_PAGES } else { &PAGES }
        }

        fn nav(&self) -> [&'static str; 3] {
            if self.long { LONG_NAV } else { NAV }
        }
    }

    impl App for Gallery {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let (pages, nav) = (self.pages(), self.nav());
            place_toasts(ui, &theme, self.placement.0, self.rail, self.placement.1);
            ui.row().fill().bg(theme.palette.canvas).children(|ui| {
                sidebar(ui, &theme, NAV_LABEL, self.rail, |ui| {
                    sidebar_group(ui, &theme, "会話の基本", |ui| {
                        sidebar_item(ui, &theme, &mut self.nav, 0, nav[0], Some(IconName::Settings));
                        sidebar_item(ui, &theme, &mut self.nav, 1, nav[1], None);
                    });
                    sidebar_group(ui, &theme, "アプリ", |ui| {
                        sidebar_item(ui, &theme, &mut self.nav, 2, nav[2], None);
                    });
                });
                ui.column().fill().p(16.0).gap(12.0).children(|ui| {
                    tabs(ui, &theme, TABS_LABEL, &mut self.page, pages);
                    tab_panel(ui, &theme, pages[self.page as usize].1, |ui| {
                        self.field = combobox(ui, &theme, ENGINE_LABEL, "エンジンを選択", &mut self.engine, &ENGINES).rect();
                        progress(ui, &theme, ReadoutTone::Active, DOWNLOAD_LABEL, Some(0.4));
                        progress(ui, &theme, ReadoutTone::Warning, START_LABEL, None);
                        if ui.button(OPEN).clicked() {
                            ui.open_dialog("review");
                        }
                        if ui.button(REMOVE).clicked() {
                            ui.open_dialog("remove");
                        }
                        if ui.button(NOTIFY).clicked() {
                            toast(ui, self.notice, NOTICE).description("設定を書き込みました");
                        }
                    });
                    dialog(ui, &theme, "review", REVIEW_TITLE, |ui| {
                        self.inner_surface = Some(ui.theme().surface);
                        let first = ui.button(FETCH).response();
                        focus_when_shown(ui, &first);
                        if ui.button(CLOSE).clicked() {
                            ui.close_dialog("review");
                        }
                    });
                    let words = ConfirmDialog {
                        title: "モデルを削除しますか",
                        description: Some("元に戻せません"),
                        cancel: CANCEL,
                        confirm: CONFIRM,
                        destructive: true,
                    };
                    self.confirmed += u32::from(confirm_dialog(ui, &theme, "remove", words));
                });
            });
        }
    }

    struct Stage {
        ctx: Context,
        target: Offscreen,
        app: Gallery,
        start: Instant,
        ms: u64,
    }

    impl Stage {
        /// The gallery in the default theme, without motion, in a window wide enough for all of it.
        fn new() -> Self {
            Self::with(SegalTheme::dark_studio().with_reduced_motion(true), 900.0, 600.0, false)
        }

        fn with(theme: SegalTheme, width: f32, height: f32, long: bool) -> Self {
            let app = Gallery {
                theme,
                rail: sidebar_width(&theme).min((width * 0.4).round()),
                long,
                page: 0,
                nav: 0,
                engine: "",
                notice: ToastTone::Success,
                placement: (ToastPlacement::Settings, 0.0),
                confirmed: 0,
                inner_surface: None,
                field: Rect::new(0.0, 0.0, 0.0, 0.0),
            };
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut stage = Self {
                ctx,
                target: Offscreen::new(width, height, 1.0).expect("offscreen"),
                app,
                start: Instant::now(),
                ms: 0,
            };
            stage.frames(3);
            stage
        }

        /// Draws `count` frames, 16 ms apart.
        fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.ms += 16;
                self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
                let _ = self.ctx.frame(&mut self.target, &mut self.app);
            }
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.keys.push(key);
            self.frames(2);
        }

        fn shift_tab(&mut self) {
            self.ctx.input.shift = true;
            self.ctx.input.keys.push(Key::Tab);
            self.frames(1);
            self.ctx.input.shift = false;
            self.frames(1);
        }

        fn type_text(&mut self, text: &str) {
            self.ctx.input.text.push_str(text);
            self.frames(2);
        }

        /// Presses and releases at a point, then takes the pointer away.
        fn click_at(&mut self, x: f32, y: f32) {
            self.ctx.input.pointer = Some((x, y));
            self.frames(1);
            (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
            self.frames(1);
            (self.ctx.input.released, self.ctx.input.down) = (true, false);
            self.frames(1);
            self.ctx.input.pointer = None;
            self.frames(2);
        }

        fn click(&mut self, role: Role, label: &str) {
            let r = self.rect(role, label);
            self.click_at(r.x + r.w / 2.0, r.y + r.h / 2.0);
        }

        fn nodes(&self) -> Vec<(NodeId, Node)> {
            self.ctx.accessibility().nodes
        }

        fn find(&self, role: Role, label: &str) -> Option<Node> {
            self.nodes().into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
        }

        fn node(&self, role: Role, label: &str) -> Node {
            self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}"))
        }

        fn first(&self, role: Role) -> Option<Node> {
            self.nodes().into_iter().find(|(_, n)| n.role() == role).map(|(_, n)| n)
        }

        fn rect(&self, role: Role, label: &str) -> Rect {
            rect_of(&self.node(role, label))
        }

        /// The role and the name of the widget that has the keyboard.
        fn focused(&self) -> Option<(Role, String)> {
            let tree = self.ctx.accessibility();
            let focus = tree.focus;
            let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
            Some((node.role(), node.label().unwrap_or_default().to_owned()))
        }

        fn is_focused(&self, role: Role, label: &str) -> bool {
            self.focused().is_some_and(|(r, l)| r == role && l == label)
        }

        /// Presses Tab until the widget has the keyboard.
        fn tab_to(&mut self, role: Role, label: &str) {
            for _ in 0..24 {
                if self.is_focused(role, label) {
                    return;
                }
                self.key(Key::Tab);
            }
            panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
        }

        fn pixel(&self, x: f32, y: f32) -> u32 {
            let shot = self.target.snapshot();
            shot.pixels[(y.floor() as u32 * shot.width + x.floor() as u32) as usize] & 0x00ff_ffff
        }

        fn shot(&self) -> Vec<u32> {
            self.target.snapshot().pixels.clone()
        }

        fn palette(&self) -> SegalPalette {
            self.app.theme.palette
        }
    }

    fn rect_of(node: &Node) -> Rect {
        let b = node.bounds().expect("bounds");
        Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32)
    }

    fn rgb(color: Color) -> u32 {
        let channel = |v: f32| (v * 255.0).round() as u32;
        (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
    }

    /// `over`, as translucent as it is, on the opaque `under`.
    fn on(under: Color, over: Color) -> Color {
        let blend = |u: f32, o: f32| u + (o - u) * over.a;
        Color { r: blend(under.r, over.r), g: blend(under.g, over.g), b: blend(under.b, over.b), a: 1.0 }
    }

    /// Whether two pixels differ by at most `by` on every channel: a blended color is rounded.
    fn close(a: u32, b: u32, by: u32) -> bool {
        [16, 8, 0].into_iter().all(|shift| ((a >> shift) & 0xff).abs_diff((b >> shift) & 0xff) <= by)
    }

    #[track_caller]
    fn assert_pixel(stage: &Stage, (x, y): (f32, f32), expected: Color, what: &str) {
        let got = stage.pixel(x, y);
        assert!(close(got, rgb(expected), 2), "{what} at ({x}, {y}): {got:06x}, expected {:06x}", rgb(expected));
    }

    /// The middle of the left edge of `r`, `inside` px in.
    fn left_of(r: Rect, inside: f32) -> (f32, f32) {
        (r.x + inside, r.y + r.h / 2.0)
    }

    /// The user's own colors that leave the least contrast for a widget, of the pairs the themes'
    /// tests sweep, and one more.
    const OWN_COLORS: [(u32, u32); 5] =
        [(0x00ff00, 0xff00ff), (0x3b51d3, 0xff0000), (0xb4065f, 0x000000), (0xff00ff, 0x00ff00), (0x10272b, 0xff8800)];

    /// Every preset and a theme of the user's own colors, without motion.
    fn themes() -> impl Iterator<Item = (&'static str, SegalTheme)> {
        let (base, accent) = OWN_COLORS[4];
        let own = (CUSTOM_PRESET, ThemeColors::from_rgb(base, accent));
        let named = PRESETS.iter().map(|preset| (preset.id, preset.colors));
        named.chain([own]).map(|(name, colors)| (name, SegalTheme::from_colors(colors).with_reduced_motion(true)))
    }

    #[test]
    fn every_widget_has_its_role_and_its_name() {
        let mut stage = Stage::new();
        let navigation = stage.node(Role::Navigation, NAV_LABEL);
        assert_eq!(navigation.children().len(), 2, "two groups");
        let group = stage.node(Role::Group, "会話の基本");
        assert_eq!(group.children().len(), 3, "its name and two pages");
        let current = stage.node(Role::Link, NAV[0]);
        assert_eq!(current.aria_current(), Some(AriaCurrent::Page));
        assert_eq!(stage.node(Role::Link, NAV[1]).aria_current(), None);

        let list = stage.node(Role::TabList, TABS_LABEL);
        assert_eq!(list.children().len(), 2);
        assert_eq!(stage.node(Role::Tab, PAGES[0].1).is_selected(), Some(true));
        assert_eq!(stage.node(Role::Tab, PAGES[1].1).is_selected(), Some(false));
        // The page is named by its tab, and holds what was declared in it.
        let panel = stage.node(Role::TabPanel, PAGES[0].1);
        assert_eq!(panel.children().len(), 6);

        // The combobox carries its name itself, and nothing around it is named again.
        let combobox = stage.node(Role::ComboBox, ENGINE_LABEL);
        assert_eq!(combobox.is_expanded(), Some(false));
        assert!(stage.find(Role::Group, ENGINE_LABEL).is_none());

        let download = stage.node(Role::ProgressIndicator, DOWNLOAD_LABEL);
        assert_eq!((download.numeric_value(), download.min_numeric_value(), download.max_numeric_value()), (Some(0.4), Some(0.0), Some(1.0)));
        // Work of unknown length has no value.
        assert_eq!(stage.node(Role::ProgressIndicator, START_LABEL).numeric_value(), None);

        stage.click(Role::Button, OPEN);
        let dialog = stage.node(Role::Dialog, REVIEW_TITLE);
        assert!(dialog.is_modal());
        stage.key(Key::Escape);
        assert!(stage.first(Role::Dialog).is_none());

        stage.click(Role::Button, NOTIFY);
        let notice = stage.node(Role::Status, NOTICE);
        assert_eq!(notice.live(), Some(Live::Polite));
        assert_eq!(notice.description(), Some("設定を書き込みました"));
    }

    #[test]
    fn a_notice_of_a_failure_is_announced_at_once() {
        let mut stage = Stage::new();
        stage.app.notice = ToastTone::Failed;
        stage.click(Role::Button, NOTIFY);
        assert_eq!(stage.node(Role::Status, NOTICE).live(), Some(Live::Assertive));
    }

    #[test]
    fn tabs_are_one_hairline_with_the_selected_tab_raised() {
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            let bar = stage.rect(Role::TabList, TABS_LABEL);
            assert_eq!(bar.h, 38.0, "{name}: 32 px tabs, 2 px around them and the hairline");
            assert_pixel(&stage, left_of(bar, 0.0), p.border, &format!("{name}: the hairline"));
            assert_pixel(&stage, (bar.x + bar.w / 2.0, bar.y), p.border, &format!("{name}: the hairline on top"));
            let (first, second) = (stage.rect(Role::Tab, PAGES[0].1), stage.rect(Role::Tab, PAGES[1].1));
            assert_eq!((first.h, first.y - bar.y), (32.0, 3.0), "{name}");
            assert_pixel(&stage, left_of(first, 3.0), p.surface_elevated, &format!("{name}: the selected tab"));
            assert_pixel(&stage, left_of(second, 3.0), p.canvas, &format!("{name}: a tab at rest has no fill"));
            assert_pixel(&stage, left_of(bar, 1.5), p.canvas, &format!("{name}: no fill under the tabs"));

            stage.tab_to(Role::TabList, TABS_LABEL);
            stage.key(Key::Right);
            assert_eq!(stage.app.page, 1, "{name}");
            assert_pixel(&stage, left_of(second, 3.0), p.surface_elevated, &format!("{name}: the mark follows"));
            assert_pixel(&stage, left_of(first, 3.0), p.canvas, &format!("{name}: and leaves the first tab"));
        }
    }

    #[test]
    fn the_keyboard_moves_through_the_tabs() {
        let mut stage = Stage::with(SegalTheme::dark_studio().with_reduced_motion(true), 900.0, 600.0, true);
        stage.tab_to(Role::TabList, TABS_LABEL);
        stage.key(Key::Right);
        assert_eq!(stage.app.page, 1);
        assert_eq!(stage.node(Role::Tab, LONG_PAGES[1].1).is_selected(), Some(true));
        assert!(stage.find(Role::TabPanel, LONG_PAGES[1].1).is_some(), "the page is the selected tab's");
        stage.key(Key::End);
        assert_eq!(stage.app.page, 2);
        stage.key(Key::Home);
        assert_eq!(stage.app.page, 0);
        stage.key(Key::Left);
        assert_eq!(stage.app.page, 0, "the first tab is an end");
        // The bar is one stop: the next Tab leaves it.
        stage.key(Key::Tab);
        assert_eq!(stage.focused().map(|(role, _)| role), Some(Role::ComboBox));
        stage.shift_tab();
        assert!(stage.is_focused(Role::TabList, TABS_LABEL));

        // A press on a tab selects it too.
        stage.click(Role::Tab, LONG_PAGES[2].1);
        assert_eq!(stage.app.page, 2);
    }

    #[test]
    fn tabs_too_wide_for_their_container_scroll_sideways() {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        let mut stage = Stage::with(theme, 480.0, 600.0, true);
        let p = stage.palette();
        // The page is 480 - 192 (the rail) - 2 × 16 (its padding) wide.
        let (left, right) = (192.0 + 16.0, 480.0 - 16.0);
        let list = stage.rect(Role::TabList, TABS_LABEL);
        assert!(list.w > right - left, "the tabs are wider than the page: {list:?}");
        assert_eq!((list.x, list.y, list.h), (left, 16.0, 38.0), "the tabs keep their place and their size");
        let middle = list.y + list.h / 2.0;
        assert_pixel(&stage, (left, middle), p.border, "the bar's hairline on the left");
        assert_pixel(&stage, (right - 1.5, middle), p.canvas, "the tabs are cut off within the page");
        assert_pixel(&stage, (right + 4.0, middle), p.canvas, "and nothing is drawn past it");
        // The page under the bar keeps its width and its place.
        let panel = stage.rect(Role::TabPanel, LONG_PAGES[0].1);
        assert_eq!((panel.x, panel.y, panel.w), (left, 16.0 + 38.0 + 12.0, right - left));

        // The keys still reach every tab, and the focus ring shows. The bar runs past the edge
        // of the window, so CPUI draws the ring inside it.
        stage.tab_to(Role::TabList, TABS_LABEL);
        let ring = stage.ctx.theme().ring;
        assert_pixel(&stage, (left + 1.0, middle), on(p.canvas, ring), "the focus ring");
        assert_pixel(&stage, (left + 20.0, list.y + 1.0), on(p.canvas, ring), "the focus ring on top");
        stage.key(Key::End);
        assert_eq!(stage.app.page, 2);
    }

    #[test]
    fn the_sidebar_is_the_rail_with_the_selected_page_filled() {
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            let rail = stage.rect(Role::Navigation, NAV_LABEL);
            assert_eq!((rail.x, rail.y, rail.w, rail.h), (0.0, 0.0, 208.0, 600.0), "{name}");
            assert_pixel(&stage, (2.0, 590.0), p.rail, &format!("{name}: the rail's ground"));
            assert_pixel(&stage, (rail.w + 2.0, 590.0), p.canvas, &format!("{name}: the page beside it"));
            let (first, second) = (stage.rect(Role::Link, NAV[0]), stage.rect(Role::Link, NAV[1]));
            assert_eq!((first.h, second.h), (40.0, 40.0), "{name}");
            assert_pixel(&stage, left_of(first, 3.0), p.selected, &format!("{name}: the selected page"));
            assert_pixel(&stage, left_of(second, 3.0), p.rail, &format!("{name}: a page at rest"));

            // Under the pointer, CPUI shows the same fill at half strength.
            stage.ctx.input.pointer = Some((second.x + second.w / 2.0, second.y + second.h / 2.0));
            stage.frames(3);
            assert_pixel(&stage, left_of(second, 3.0), p.rail.mix(p.selected, 0.5), &format!("{name}: under the pointer"));
            stage.ctx.input.pointer = None;
            stage.frames(2);

            stage.click(Role::Link, NAV[1]);
            assert_eq!(stage.app.nav, 1, "{name}");
            assert_pixel(&stage, left_of(second, 3.0), p.selected, &format!("{name}: the page pressed"));
            assert_pixel(&stage, left_of(first, 3.0), p.rail, &format!("{name}: the page left"));
        }
    }

    #[test]
    fn the_keyboard_chooses_a_page_of_the_sidebar() {
        let mut stage = Stage::new();
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Link, NAV[0]), "the rail comes first: {:?}", stage.focused());
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Link, NAV[1]));
        assert_eq!(stage.app.nav, 0, "moving the focus chooses nothing");
        stage.key(Key::Enter);
        assert_eq!(stage.app.nav, 1);
        assert_eq!(stage.node(Role::Link, NAV[1]).aria_current(), Some(AriaCurrent::Page));
        stage.key(Key::Tab);
        stage.key(Key::Space);
        assert_eq!(stage.app.nav, 2);
        stage.shift_tab();
        assert!(stage.is_focused(Role::Link, NAV[1]));
    }

    #[test]
    fn the_combobox_is_the_field_and_lists_its_options_under_it() {
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            let field = stage.app.field;
            assert_eq!(field.h, 40.0, "{name}");
            assert_pixel(&stage, left_of(field, 0.0), p.field_border, &format!("{name}: the field's border"));
            assert_pixel(&stage, left_of(field, 4.0), p.surface, &format!("{name}: the field's fill"));

            stage.tab_to(Role::ComboBox, ENGINE_LABEL);
            stage.key(Key::Down);
            let list = rect_of(&stage.first(Role::ListBox).expect("the list"));
            assert_eq!((list.x, list.w), (field.x, field.w), "{name}: as wide as the field");
            assert!(list.y >= field.y + field.h, "{name}: under the field");
            assert_pixel(&stage, left_of(list, 0.0), p.field_border, &format!("{name}: the list's edge"));
            let (active, rest) = (stage.rect(Role::ListBoxOption, "Alpha"), stage.rect(Role::ListBoxOption, "Bravo"));
            assert_pixel(&stage, left_of(active, 3.0), p.secondary_hover, &format!("{name}: the row the keys are on"));
            assert_pixel(&stage, left_of(rest, 3.0), p.surface, &format!("{name}: a row at rest"));
        }
    }

    /// The plan of Segal's stage 2 lists the combobox with the switch as a target that UI scaling
    /// does not reach (impeccable critique P2 #13). Its field is CPUI's own and as tall as the
    /// scaled controls, so a press anywhere on it opens the list at any scaling.
    #[test]
    fn the_combobox_takes_a_press_anywhere_on_its_field_at_any_ui_scaling() {
        for percent in [100, 150, 200] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(percent).with_reduced_motion(true);
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let field = stage.app.field;
            assert_eq!(field.h, theme.to_cpui_theme().control_height, "{percent}%: the field's height");
            let expanded = |stage: &Stage| stage.first(Role::ComboBox).and_then(|n| n.is_expanded());
            assert_eq!(expanded(&stage), Some(false), "{percent}%");
            // Just inside the field's top left corner, past its edge and rounding.
            let inset = theme.radii.control.max(2.0);
            stage.click_at(field.x + inset, field.y + 2.0);
            assert_eq!(expanded(&stage), Some(true), "{percent}%: a press at the field's top left opens the list");
        }
    }

    #[test]
    fn the_keyboard_opens_filters_chooses_and_closes_the_combobox() {
        let mut stage = Stage::new();
        stage.tab_to(Role::ComboBox, ENGINE_LABEL);
        let expanded = |stage: &Stage| stage.first(Role::ComboBox).and_then(|n| n.is_expanded());
        assert_eq!(expanded(&stage), Some(false));
        stage.key(Key::Down);
        assert_eq!(expanded(&stage), Some(true));
        assert_eq!(stage.first(Role::ListBox).and_then(|n| n.size_of_set()), Some(ENGINES.len()));
        stage.key(Key::Down);
        stage.key(Key::Enter);
        assert_eq!(stage.app.engine, "b");
        assert_eq!(expanded(&stage), Some(false));
        assert_eq!(stage.first(Role::ComboBox).and_then(|n| n.value().map(str::to_owned)).as_deref(), Some("Bravo"));

        // Escape closes the list, keeps the choice and leaves the keyboard in the field.
        stage.key(Key::Down);
        stage.key(Key::Up);
        stage.key(Key::Escape);
        assert_eq!(expanded(&stage), Some(false));
        assert!(stage.first(Role::ListBox).is_none());
        assert_eq!(stage.app.engine, "b");
        assert!(stage.is_focused(Role::ComboBox, ENGINE_LABEL), "{:?}", stage.focused());

        // What is typed filters the options; tabbed into, the field is typed over.
        stage.shift_tab();
        stage.tab_to(Role::ComboBox, ENGINE_LABEL);
        stage.type_text("ch");
        assert_eq!(expanded(&stage), Some(true));
        assert_eq!(stage.first(Role::ListBox).and_then(|n| n.size_of_set()), Some(1));
        stage.key(Key::Enter);
        assert_eq!(stage.app.engine, "c");
        assert_eq!(expanded(&stage), Some(false));
    }

    #[test]
    fn a_dialog_stands_on_its_own_ground_over_the_dimmed_window() {
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            stage.click(Role::Button, OPEN);
            let panel = stage.rect(Role::Dialog, REVIEW_TITLE);
            assert_eq!(panel.w, 512.0, "{name}");
            assert!(((panel.x + panel.w / 2.0) - 450.0).abs() <= 0.5, "{name}: in the middle of the window");
            assert_pixel(&stage, left_of(panel, 0.0), p.dialog_border, &format!("{name}: the dialog's edge"));
            assert_pixel(&stage, left_of(panel, 6.0), p.dialog, &format!("{name}: the dialog's ground"));
            assert_pixel(&stage, (2.0, 590.0), on(p.rail, p.scrim), &format!("{name}: the rail is dimmed"));
            assert_pixel(&stage, (880.0, 590.0), on(p.canvas, p.scrim), &format!("{name}: and so is the page"));
            // No shadow: next to the edge, the dimmed page is as it is anywhere else.
            let beside = (panel.x + panel.w + 2.0, panel.y + panel.h / 2.0);
            assert_pixel(&stage, beside, on(p.canvas, p.scrim), &format!("{name}: no shadow beside it"));
            let under = (panel.x + panel.w / 2.0, panel.y + panel.h + 3.0);
            assert_pixel(&stage, under, on(p.canvas, p.scrim), &format!("{name}: no shadow under it"));
            // What stands in the dialog is drawn as anywhere else.
            assert_eq!(stage.app.inner_surface, Some(p.surface), "{name}");
        }
    }

    #[test]
    fn a_dialog_keeps_the_keyboard_and_gives_it_back() {
        let mut stage = Stage::new();
        stage.tab_to(Role::Button, OPEN);
        stage.key(Key::Enter);
        assert!(stage.find(Role::Dialog, REVIEW_TITLE).is_some());
        assert!(stage.is_focused(Role::Button, FETCH), "its first control has the keyboard: {:?}", stage.focused());
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Button, CLOSE));
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Button, FETCH), "Tab stays in the dialog: {:?}", stage.focused());
        stage.shift_tab();
        assert!(stage.is_focused(Role::Button, CLOSE), "and so does Shift+Tab: {:?}", stage.focused());
        // Nothing behind it takes the keyboard.
        stage.key(Key::Right);
        assert_eq!(stage.app.page, 0);

        stage.key(Key::Escape);
        assert!(stage.first(Role::Dialog).is_none(), "Escape closes it");
        assert!(stage.is_focused(Role::Button, OPEN), "the focus is back: {:?}", stage.focused());

        // Opened again, the first control takes the keyboard again; its own button closes it.
        stage.key(Key::Enter);
        assert!(stage.is_focused(Role::Button, FETCH), "{:?}", stage.focused());
        stage.key(Key::Tab);
        stage.key(Key::Space);
        assert!(stage.first(Role::Dialog).is_none());
        assert!(stage.is_focused(Role::Button, OPEN), "{:?}", stage.focused());

        // A press on the dimmed window closes it too.
        stage.key(Key::Enter);
        assert!(stage.first(Role::Dialog).is_some());
        stage.click_at(880.0, 590.0);
        assert!(stage.first(Role::Dialog).is_none());
    }

    #[test]
    fn a_question_starts_on_cancel_and_answers_from_the_keyboard() {
        let mut stage = Stage::new();
        stage.tab_to(Role::Button, REMOVE);
        stage.key(Key::Enter);
        let title = "モデルを削除しますか";
        let question = stage.node(Role::Dialog, title);
        assert!(question.is_modal());
        assert!(stage.is_focused(Role::Button, CANCEL), "what cannot be undone starts on cancel: {:?}", stage.focused());
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Button, CONFIRM));
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Button, CANCEL), "Tab stays in the question");

        // A press outside does nothing, and Escape cancels.
        stage.click_at(880.0, 590.0);
        assert!(stage.find(Role::Dialog, title).is_some());
        stage.key(Key::Escape);
        assert!(stage.first(Role::Dialog).is_none());
        assert_eq!(stage.app.confirmed, 0);
        assert!(stage.is_focused(Role::Button, REMOVE), "the focus is back: {:?}", stage.focused());

        stage.key(Key::Enter);
        stage.key(Key::Tab);
        assert!(stage.is_focused(Role::Button, CONFIRM));
        stage.key(Key::Enter);
        assert_eq!(stage.app.confirmed, 1, "confirmed once");
        assert!(stage.first(Role::Dialog).is_none());
        assert!(stage.is_focused(Role::Button, REMOVE), "{:?}", stage.focused());

        // The question is the dialogs' ground too.
        let p = stage.palette();
        stage.key(Key::Enter);
        let panel = stage.rect(Role::Dialog, title);
        assert_pixel(&stage, left_of(panel, 6.0), p.dialog, "the question's ground");
        assert_pixel(&stage, left_of(panel, 0.0), p.dialog_border, "the question's edge");

        // What cannot be undone is red words on no fill (`DESIGN.md` "Components"): the
        // confirming button rests on the question's ground and takes the surface under the
        // pointer, as CPUI's filled danger button would not.
        let confirm = stage.rect(Role::Button, CONFIRM);
        assert_pixel(&stage, left_of(confirm, 3.0), p.dialog, "the confirming button at rest");
        stage.ctx.input.pointer = Some(left_of(confirm, 3.0));
        stage.frames(3);
        assert_pixel(&stage, left_of(confirm, 3.0), p.surface, "the confirming button under the pointer");
    }

    #[test]
    fn a_notice_shows_beside_the_rail_and_closes_from_the_keyboard() {
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            stage.click(Role::Button, NOTIFY);
            let notice = stage.rect(Role::Status, NOTICE);
            assert_eq!(notice.x, 208.0 + 16.0, "{name}: beside the rail");
            // Its height follows the font's.
            assert!((notice.y + notice.h - (600.0 - 16.0)).abs() < 0.01, "{name}: at the bottom of the content: {notice:?}");
            assert_eq!(notice.w, 360.0, "{name}");
            // CPUI draws a notice with the app's theme: the surface, the field border, the
            // control radius.
            assert_pixel(&stage, left_of(notice, 6.0), p.surface, &format!("{name}: the notice's ground"));
            assert_pixel(&stage, left_of(notice, 0.0), p.field_border, &format!("{name}: the notice's edge"));
            assert_eq!(stage.ctx.theme().radius_lg, 8.0, "{name}");
        }

        let mut stage = Stage::new();
        stage.tab_to(Role::Button, NOTIFY);
        stage.key(Key::Enter);
        assert!(stage.find(Role::Status, NOTICE).is_some());
        // The notice comes after everything else in the Tab order.
        stage.key(Key::Tab);
        assert_eq!(stage.focused().map(|(role, _)| role), Some(Role::Button));
        let (_, close) = stage.focused().expect("the notice's close button");
        assert!(![OPEN, REMOVE, NOTIFY].contains(&close.as_str()), "{close}");
        stage.key(Key::Escape);
        stage.frames(2);
        assert!(stage.first(Role::Status).is_none(), "Escape closes the notice that has the keyboard");

        stage.tab_to(Role::Button, NOTIFY);
        stage.key(Key::Enter);
        stage.key(Key::Tab);
        stage.key(Key::Enter);
        stage.frames(2);
        assert!(stage.first(Role::Status).is_none(), "and so does its close button");
    }

    #[test]
    fn a_notice_slides_over_the_rail_only_in_a_window_too_narrow_for_it() {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        // Room for a readable notice beside the rail: it stays clear of the rail.
        let mut stage = Stage::with(theme, 600.0, 400.0, false);
        stage.app.rail = 200.0;
        stage.click(Role::Button, NOTIFY);
        let notice = stage.rect(Role::Status, NOTICE);
        assert_eq!((notice.x, notice.w), (216.0, 360.0));
        // Too narrow: as far over the rail as a readable notice needs, and inside the window.
        let mut stage = Stage::with(theme, 400.0, 400.0, false);
        stage.app.rail = 160.0;
        stage.click(Role::Button, NOTIFY);
        let notice = stage.rect(Role::Status, NOTICE);
        assert_eq!((notice.x, notice.w), (64.0, 320.0));
        // On the main page the notices are at the top, under the bars.
        let mut stage = Stage::with(theme, 900.0, 600.0, false);
        (stage.app.rail, stage.app.placement) = (240.0, (ToastPlacement::Conversation, 80.0));
        stage.frames(2);
        stage.click(Role::Button, NOTIFY);
        let notice = stage.rect(Role::Status, NOTICE);
        assert_eq!((notice.x, notice.y), (240.0 + 16.0, 80.0 + 16.0));
    }
    #[test]
    fn progress_fills_the_groove_in_the_tones_color() {
        for (name, theme) in themes() {
            let stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            let bar = stage.rect(Role::ProgressIndicator, DOWNLOAD_LABEL);
            assert_eq!(bar.h, 6.0, "{name}");
            let at = |part: f32| (bar.x + bar.w * part, bar.y + bar.h / 2.0);
            assert_pixel(&stage, at(0.2), p.state_active, &format!("{name}: the value"));
            assert_pixel(&stage, at(0.39), p.state_active, &format!("{name}: up to the value"));
            assert_pixel(&stage, at(0.42), p.track, &format!("{name}: the groove after it"));
            assert_pixel(&stage, at(0.9), p.track, &format!("{name}: the groove"));

            // Work of unknown length, without motion: a lit part in the middle of the groove.
            let bar = stage.rect(Role::ProgressIndicator, START_LABEL);
            assert_eq!(bar.h, 6.0, "{name}");
            let at = |part: f32| (bar.x + bar.w * part, bar.y + bar.h / 2.0);
            assert_pixel(&stage, at(0.5), p.state_warning, &format!("{name}: the lit part, in the tone's color"));
            assert_pixel(&stage, at(0.1), p.track, &format!("{name}: the groove before it"));
            assert_pixel(&stage, at(0.9), p.track, &format!("{name}: the groove after it"));
        }
    }

    #[test]
    fn keyboard_focus_shows_on_every_ground() {
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            let p = stage.palette();
            let ring = stage.ctx.theme().ring;
            assert_eq!(rgb(ring), rgb(p.focus), "{name}: the ring is the focus color");
            // CPUI draws the ring 3 px wide outside the widget.
            let outside = |r: Rect| (r.x - 2.0, r.y + r.h / 2.0);

            stage.key(Key::Tab);
            let page = stage.rect(Role::Link, NAV[0]);
            assert_pixel(&stage, outside(page), on(p.rail, ring), &format!("{name}: round a page of the rail"));
            stage.tab_to(Role::TabList, TABS_LABEL);
            assert_pixel(&stage, outside(page), p.rail, &format!("{name}: and gone from it"));
            let bar = stage.rect(Role::TabList, TABS_LABEL);
            assert_pixel(&stage, outside(bar), on(p.canvas, ring), &format!("{name}: round the tabs"));
            stage.key(Key::Tab);
            let field = stage.app.field;
            assert_pixel(&stage, outside(field), on(p.canvas, ring), &format!("{name}: round the combobox"));
            assert_pixel(&stage, left_of(field, 0.0), p.primary, &format!("{name}: whose border turns to the accent"));

            stage.tab_to(Role::Button, OPEN);
            stage.key(Key::Enter);
            let first = stage.rect(Role::Button, FETCH);
            assert_pixel(&stage, outside(first), on(p.dialog, ring), &format!("{name}: round a button in a dialog"));
        }
    }

    #[test]
    fn every_theme_keeps_the_widgets_readable() {
        let own = OWN_COLORS.map(|(base, accent)| ThemeColors::from_rgb(base, accent));
        for colors in PRESETS.iter().map(|preset| preset.colors).chain(own) {
            let theme = SegalTheme::from_colors(colors);
            let (p, name) = (theme.palette, format!("{} {}", colors.base_hex(), colors.accent_hex()));
            let reaches = |a: Color, b: Color, min: f32, what: &str| {
                assert!(contrast_ratio(a, b) >= min, "{name}: {what} {:.2}", contrast_ratio(a, b));
            };
            // Tabs: the selected tab's words on its fill; the others' on the grounds.
            reaches(p.text, p.surface_elevated, 4.5, "selected tab");
            for ground in [p.canvas, p.surface, p.rail, p.dialog] {
                reaches(p.secondary_text, ground, 4.5, "tab at rest");
            }
            // Sidebar: names and icons on the rail, on the selection, and on the selection at
            // half strength under the pointer.
            for ground in [p.rail, p.selected, p.rail.mix(p.selected, 0.5)] {
                reaches(p.text, ground, 4.5, "page name");
                reaches(p.secondary_text, ground, 4.5, "page icon and group name");
            }
            // Combobox: the value and the placeholder in the field, the rows of the list.
            reaches(p.text, p.surface, 4.5, "combobox value");
            reaches(p.description_text, p.surface, 4.5, "combobox placeholder");
            reaches(p.text, p.secondary_hover, 4.5, "combobox row under the keys");
            reaches(p.field_border, p.surface, 3.5, "combobox border");
            // Dialog: its title, its words and the fields in it.
            reaches(p.text, p.dialog, 4.5, "dialog title");
            reaches(p.description_text, p.dialog, 4.5, "dialog description");
            reaches(p.field_border, p.dialog, 3.0, "field in a dialog");
            // Toast: CPUI draws it on the surface.
            reaches(p.text, p.surface, 4.5, "notice");
            reaches(p.description_text, p.surface, 4.5, "notice's second line");
            // Progress: the value against the groove.
            for fill in [p.state_active, p.state_warning, p.state_failed] {
                reaches(fill, p.track, 3.0, "progress value");
            }
            // The focus ring, as translucent as CPUI's theme has it, on every ground a widget
            // stands on.
            let ring = theme.to_cpui_theme().ring;
            for ground in [p.canvas, p.surface, p.rail, p.dialog] {
                reaches(on(ground, ring), ground, 3.0, "focus ring");
            }
        }
    }

    #[test]
    fn nothing_overflows_or_collapses_at_any_ui_scaling_or_width() {
        for percent in [40, 70, 100, 150, 200] {
            for width in [320.0_f32, 480.0, 900.0] {
                for long in [false, true] {
                    let theme = SegalTheme::dark_studio().with_ui_scaling(percent).with_reduced_motion(true);
                    let mut stage = Stage::with(theme, width, 600.0, long);
                    let at = format!("{percent}% at {width} px, long labels: {long}");
                    let (pages, nav) = (stage.app.pages(), stage.app.nav());
                    let check = |stage: &Stage, role: Role, label: &str| {
                        let r = stage.rect(role, label);
                        assert!(r.w >= 1.0 && r.h >= 1.0, "{at}: {role:?} {label} collapsed: {r:?}");
                        assert!(r.x >= -0.5 && r.x + r.w <= width + 0.5, "{at}: {role:?} {label} leaves the window: {r:?}");
                    };
                    check(&stage, Role::Navigation, NAV_LABEL);
                    let rail = stage.rect(Role::Navigation, NAV_LABEL);
                    for name in nav {
                        check(&stage, Role::Link, name);
                        let page = stage.rect(Role::Link, name);
                        assert!(page.x + page.w <= rail.x + rail.w + 0.5, "{at}: {name} leaves the rail: {page:?}");
                        assert!(page.h >= 24.0, "{at}: {name} is too low to hit: {page:?}");
                    }
                    // Tabs too wide for the page scroll inside their bar: the bar is checked
                    // in `tabs_too_wide_for_their_container_scroll_sideways`.
                    let bar = stage.rect(Role::TabList, TABS_LABEL);
                    assert!(bar.x >= rail.x + rail.w && bar.h >= 24.0, "{at}: the tabs: {bar:?}");
                    for (_, name) in pages {
                        let tab = stage.rect(Role::Tab, name);
                        assert!(tab.w >= 1.0 && tab.h >= 24.0, "{at}: tab {name}: {tab:?}");
                    }
                    check(&stage, Role::TabPanel, pages[0].1);
                    check(&stage, Role::ComboBox, ENGINE_LABEL);
                    check(&stage, Role::ProgressIndicator, DOWNLOAD_LABEL);
                    check(&stage, Role::ProgressIndicator, START_LABEL);

                    stage.tab_to(Role::ComboBox, ENGINE_LABEL);
                    stage.key(Key::Down);
                    let list = rect_of(&stage.first(Role::ListBox).expect("list"));
                    assert!(list.h >= 1.0 && list.x + list.w <= width + 0.5, "{at}: the list: {list:?}");
                    stage.key(Key::Escape);

                    stage.click(Role::Button, NOTIFY);
                    check(&stage, Role::Status, NOTICE);
                    stage.click(Role::Button, OPEN);
                    check(&stage, Role::Dialog, REVIEW_TITLE);
                    let panel = stage.rect(Role::Dialog, REVIEW_TITLE);
                    assert!(panel.y >= -0.5 && panel.y + panel.h <= 600.5, "{at}: the dialog: {panel:?}");
                    check(&stage, Role::Button, FETCH);
                }
            }
        }
    }

    #[test]
    fn reduced_motion_stops_every_transition() {
        // Each step is one frame after what started it, and the frames after it stay the same.
        let settled = |stage: &mut Stage, what: &str| {
            let first = stage.shot();
            for frame in 0..12 {
                stage.frames(1);
                assert!(stage.shot() == first, "{what}: frame {frame} after it differs");
            }
        };
        let still = SegalTheme::dark_studio().with_reduced_motion(true);
        assert_eq!(still.to_cpui_theme().motion, 0.0);
        let mut stage = Stage::with(still, 900.0, 600.0, false);
        settled(&mut stage, "the bar of work of unknown length");

        let press = |stage: &mut Stage, label: &str| {
            let r = stage.rect(Role::Button, label);
            stage.ctx.input.pointer = Some((r.x + 4.0, r.y + 4.0));
            stage.frames(1);
            (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
            stage.frames(1);
            (stage.ctx.input.released, stage.ctx.input.down) = (true, false);
            stage.frames(2);
        };
        press(&mut stage, OPEN);
        assert!(stage.find(Role::Dialog, REVIEW_TITLE).is_some());
        settled(&mut stage, "a dialog opening");
        stage.key(Key::Escape);
        settled(&mut stage, "a dialog closing");
        press(&mut stage, NOTIFY);
        assert!(stage.find(Role::Status, NOTICE).is_some());
        settled(&mut stage, "a notice coming in");
        stage.ctx.input.pointer = None;
        stage.frames(2);
        stage.tab_to(Role::TabList, TABS_LABEL);
        stage.ctx.input.keys.push(Key::Right);
        stage.frames(1);
        settled(&mut stage, "the tabs' mark");

        let mut stage = Stage::with(SegalTheme::dark_studio(), 900.0, 600.0, false);
        let first = stage.shot();
        assert!((0..12).any(|_| {
            stage.frames(1);
            stage.shot() != first
        }), "the bar of work of unknown length does not move");

        // The progress bar keeps moving behind the dialog. Track the panel itself as it rises.
        press(&mut stage, OPEN);
        let opening = stage.rect(Role::Dialog, REVIEW_TITLE);
        stage.frames(12);
        let settled = stage.rect(Role::Dialog, REVIEW_TITLE);
        assert!(settled.y < opening.y, "the dialog did not rise: {opening:?} -> {settled:?}");
    }

    /// Not a check: with `SEGAL_WIDGETS_DUMP` set, leaves pictures of the widgets to look at.
    #[test]
    fn dumps_the_widgets_when_asked() {
        let Some(dir) = std::env::var_os("SEGAL_WIDGETS_DUMP") else { return };
        let dump = |stage: &Stage, name: &str| {
            let shot = stage.target.snapshot();
            let mut bytes = format!("P6\n{} {}\n255\n", shot.width, shot.height).into_bytes();
            for px in &shot.pixels {
                bytes.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
            }
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), bytes).expect("dump");
        };
        for (name, theme) in themes() {
            let mut stage = Stage::with(theme, 900.0, 600.0, false);
            stage.app.engine = "b";
            stage.click(Role::Button, NOTIFY);
            stage.tab_to(Role::TabList, TABS_LABEL);
            dump(&stage, &format!("{name}-page"));
            stage.key(Key::Tab);
            stage.key(Key::Down);
            dump(&stage, &format!("{name}-combobox"));
            stage.key(Key::Escape);
            stage.tab_to(Role::Button, OPEN);
            stage.key(Key::Enter);
            dump(&stage, &format!("{name}-dialog"));
            stage.key(Key::Escape);
            stage.tab_to(Role::Button, REMOVE);
            stage.key(Key::Enter);
            dump(&stage, &format!("{name}-question"));
        }
        for (percent, width) in [(40, 480.0), (200, 480.0), (150, 900.0)] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(percent).with_reduced_motion(true);
            let mut stage = Stage::with(theme, width, 600.0, true);
            stage.click(Role::Button, NOTIFY);
            dump(&stage, &format!("long-{percent}-{width}"));
        }
    }

    const TTS_NAME: &str = "テキスト読み上げ（TTS）";
    const TTS_LABEL: &str = "テキスト読み上げ";
    const MORE: &str = "ほかのページ（2）";
    const MORE_HINT: &str = "用途で選んだものでは出さないページです";
    const FOLD: &str = "詳細設定";
    const INSIDE: &str = "中の操作";

    /// A rail whose rows show less than their names, with a row that acts, beside a fold.
    struct RailAndFold {
        theme: SegalTheme,
        compact: bool,
        page: u8,
        pressed: u32,
        open: bool,
        fold_returned: Option<()>,
    }

    impl App for RailAndFold {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let compact = self.compact;
            let width = if compact { sidebar_compact_width(&theme) } else { sidebar_width(&theme) };
            ui.row().fill().bg(theme.palette.canvas).children(|ui| {
                ui.column().w(width).h_fill().p(8.0).bg(theme.palette.rail).children(|ui| {
                    let mut rows = |ui: &mut Ui<'_>| {
                        let tts = SidebarEntry { label: TTS_LABEL, name: TTS_NAME, icon: Some(IconName::Settings), compact };
                        sidebar_entry(ui, &theme, &mut self.page, 0, tts);
                        let plain = SidebarEntry { label: NAV[0], name: NAV[0], icon: Some(IconName::Settings), compact };
                        sidebar_entry(ui, &theme, &mut self.page, 1, plain);
                    };
                    if compact {
                        sidebar_group_rule(ui, &theme, "会話の基本", &mut rows);
                    } else {
                        sidebar_group(ui, &theme, "会話の基本", &mut rows);
                    }
                    let more = SidebarEntry { label: MORE, name: MORE, icon: Some(IconName::ChevronDown), compact };
                    let (_, pressed) = sidebar_action(ui, &theme, more, MORE_HINT);
                    self.pressed += u32::from(pressed);
                });
                ui.column().fill().p(16.0).gap(12.0).children(|ui| {
                    self.fold_returned = fold(ui, &theme, FOLD, &mut self.open, |ui| {
                        ui.button(INSIDE);
                    });
                    ui.button(CLOSE);
                });
            });
        }
    }

    /// Any app drawn off screen, driven by the pointer and the keys.
    struct Bench<A: App> {
        ctx: Context,
        target: Offscreen,
        app: A,
        start: Instant,
        ms: u64,
    }

    impl<A: App> Bench<A> {
        fn new(theme: SegalTheme, app: A) -> Self {
            let mut ctx = Context::new(theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let target = Offscreen::new(700.0, 400.0, 1.0).expect("offscreen");
            let mut bench = Self { ctx, target, app, start: Instant::now(), ms: 0 };
            bench.frames(3);
            bench
        }

        fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.ms += 16;
                self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
                let _ = self.ctx.frame(&mut self.target, &mut self.app);
            }
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.keys.push(key);
            self.frames(2);
        }

        fn node(&self, role: Role, label: &str) -> Node {
            let nodes = self.ctx.accessibility().nodes;
            let found = nodes.into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label));
            found.unwrap_or_else(|| panic!("no {role:?} named {label}")).1
        }

        fn has(&self, role: Role, label: &str) -> bool {
            self.ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == role && n.label() == Some(label))
        }

        fn click(&mut self, role: Role, label: &str) {
            let r = rect_of(&self.node(role, label));
            self.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
            self.frames(1);
            (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
            self.frames(1);
            (self.ctx.input.released, self.ctx.input.down) = (true, false);
            self.frames(1);
            self.ctx.input.pointer = None;
            self.frames(2);
        }

        fn click_at(&mut self, x: f32, y: f32) {
            self.press_and_release((x, y), (x, y));
        }

        /// Presses and lets go at `(x, y)` in one frame, as a tap does.
        fn tap_at(&mut self, x: f32, y: f32) {
            self.ctx.input.pointer = Some((x, y));
            self.frames(1);
            (self.ctx.input.pressed, self.ctx.input.released, self.ctx.input.down) = (true, true, false);
            self.frames(1);
            self.ctx.input.pointer = None;
            self.frames(2);
        }

        /// Presses at `from`, moves the pointer to `to` with the button held, and lets go there.
        fn press_and_release(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.ctx.input.pointer = Some(from);
            self.frames(1);
            (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
            self.frames(1);
            self.ctx.input.pointer = Some(to);
            self.frames(1);
            (self.ctx.input.released, self.ctx.input.down) = (true, false);
            self.frames(1);
            self.ctx.input.pointer = None;
            self.frames(2);
        }

        fn tab_to(&mut self, role: Role, label: &str) {
            for _ in 0..24 {
                let tree = self.ctx.accessibility();
                if tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.role() == role && n.label() == Some(label)) {
                    return;
                }
                self.key(Key::Tab);
            }
            panic!("Tab never reached {role:?} {label}");
        }
    }

    fn rail_and_fold(compact: bool, reduced_motion: bool) -> Bench<RailAndFold> {
        let theme = SegalTheme::dark_studio().with_reduced_motion(reduced_motion);
        Bench::new(theme, RailAndFold { theme, compact, page: 1, pressed: 0, open: false, fold_returned: None })
    }

    #[test]
    fn a_sidebar_entry_is_read_by_its_name_whatever_its_row_shows() {
        let full = rail_and_fold(false, true);
        let icons = rail_and_fold(true, true);
        for bench in [&full, &icons] {
            // The name carries the short name in its bracket; the row shows less.
            let tts = bench.node(Role::Link, TTS_NAME);
            assert_eq!(tts.aria_current(), None);
            assert_eq!(bench.node(Role::Link, NAV[0]).aria_current(), Some(AriaCurrent::Page));
            // The group keeps its name with or without room for it: its two pages, and in the
            // wide rail the words of its name before them.
            let parts = if bench.app.compact { 2 } else { 3 };
            assert_eq!(bench.node(Role::Group, "会話の基本").children().len(), parts);
        }
        // The icon rail's rows are as high as the wide rail's and stand where they stand there:
        // a hairline takes the place of the group's name.
        let (wide, narrow) = (rect_of(&full.node(Role::Link, TTS_NAME)), rect_of(&icons.node(Role::Link, TTS_NAME)));
        assert_eq!((wide.y, wide.h), (narrow.y, narrow.h));
        assert_eq!(wide.w, sidebar_width(&full.app.theme) - 16.0);
        assert_eq!(narrow.w, sidebar_compact_width(&icons.app.theme) - 16.0);
        assert_eq!(sidebar_compact_width(&SegalTheme::dark_studio().with_ui_scaling(100)), 56.0);
        assert_eq!(sidebar_compact_width(&SegalTheme::dark_studio().with_ui_scaling(200)), 112.0);
        // At 40% scale the rail keeps room for its padding plus CPUI's item padding and 13 px icon.
        let low = SegalTheme::dark_studio().with_ui_scaling(40);
        assert!(sidebar_compact_width(&low) >= 2.0 * low.spacing.small + 29.0);
    }

    #[test]
    fn a_sidebar_action_is_a_button_pressed_by_the_pointer_and_the_keys() {
        for compact in [false, true] {
            let mut bench = rail_and_fold(compact, true);
            assert!(!bench.has(Role::Link, MORE), "it opens no page");
            bench.click(Role::Button, MORE);
            assert_eq!(bench.app.pressed, 1, "compact: {compact}");
            bench.tab_to(Role::Button, MORE);
            bench.key(Key::Enter);
            bench.key(Key::Space);
            assert_eq!(bench.app.pressed, 3, "every press counts");
            assert_eq!(bench.app.page, 1, "and the page stays");
        }
    }

    #[test]
    fn a_fold_opens_for_a_press_a_key_and_its_caller() {
        let mut bench = rail_and_fold(false, true);
        assert_eq!(bench.node(Role::Button, FOLD).is_expanded(), Some(false));
        assert!(!bench.has(Role::Button, INSIDE));
        // The bar is as wide as its container.
        let bar = rect_of(&bench.node(Role::Button, FOLD));
        assert!(bar.w > 400.0, "{bar:?}");

        bench.click(Role::Button, FOLD);
        assert!(bench.app.open);
        assert_eq!(bench.node(Role::Button, FOLD).is_expanded(), Some(true));
        assert!(bench.has(Role::Button, INSIDE));
        // What follows the fold stands under its content.
        let (inside, after) = (rect_of(&bench.node(Role::Button, INSIDE)), rect_of(&bench.node(Role::Button, CLOSE)));
        assert!(after.y >= inside.y + inside.h, "{inside:?} {after:?}");

        bench.tab_to(Role::Button, FOLD);
        bench.key(Key::Enter);
        assert!(!bench.app.open);
        assert!(!bench.has(Role::Button, INSIDE));
        bench.key(Key::Space);
        assert!(bench.app.open);

        // The caller closes and opens it too, as a search that leads inside opens it.
        bench.app.open = false;
        bench.frames(2);
        assert_eq!(bench.node(Role::Button, FOLD).is_expanded(), Some(false));
        assert!(!bench.has(Role::Button, INSIDE));
        bench.app.open = true;
        bench.frames(2);
        assert!(bench.has(Role::Button, INSIDE));
    }

    #[test]
    fn a_fold_moves_only_without_reduced_motion() {
        let settles_at_once = |reduced: bool| {
            let mut bench = rail_and_fold(false, reduced);
            bench.app.open = true;
            bench.frames(2);
            let early = rect_of(&bench.node(Role::Button, CLOSE)).y;
            bench.frames(60);
            early == rect_of(&bench.node(Role::Button, CLOSE)).y
        };
        assert!(settles_at_once(true), "under reduced motion the fold is open in the next frame");
        assert!(!settles_at_once(false), "with motion what follows it moves down over some frames");

        // While closing with motion enabled, `fold` returns `None` at once as documented.
        let mut bench = rail_and_fold(false, false);
        bench.app.open = true;
        bench.frames(60);
        assert!(bench.app.fold_returned.is_some());
        bench.app.open = false;
        bench.frames(1);
        assert!(bench.app.fold_returned.is_none(), "closed fold must return None even while shrinking");
    }

    const AUTO: &str = "自動";
    const BARE: &str = "CPUI";
    const AFTER_BARE: &str = "CPUI の次";

    /// Segal's switch, named by its row as a settings row names it, and a button after it.
    struct ScaledSwitch {
        theme: SegalTheme,
        on: bool,
        changed: u32,
        disabled: bool,
        /// Turns the switch off when it changes, as a caller does while it saves the change.
        off_while_saving: bool,
    }

    impl App for ScaledSwitch {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            ui.column().fill().p(16.0).gap(12.0).children(|ui| {
                let options = SwitchOptions { disabled: self.disabled, name: Some(AUTO), ..SwitchOptions::default() };
                if scaled_switch(ui, &theme, &mut self.on, "", options).changed() {
                    self.changed += 1;
                    self.disabled |= self.off_while_saving;
                }
                ui.button(CLOSE);
            });
        }
    }

    /// CPUI's switch beside Segal's, each in a column with a button after it.
    struct BesideBare {
        theme: SegalTheme,
        values: [bool; 2],
    }

    impl App for BesideBare {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let [bare, segal] = &mut self.values;
            ui.row().fill().p(16.0).gap(24.0).children(|ui| {
                ui.column().w(200.0).gap(12.0).children(|ui| {
                    ui.switch(bare, "").aria_label(BARE);
                    ui.button(AFTER_BARE);
                });
                ui.column().w(200.0).gap(12.0).children(|ui| {
                    scaled_switch(ui, &theme, segal, "", SwitchOptions { name: Some(AUTO), ..SwitchOptions::default() });
                    ui.button(CLOSE);
                });
            });
        }
    }

    fn switch_bench(percent: i64, disabled: bool) -> Bench<ScaledSwitch> {
        let theme = SegalTheme::dark_studio().with_ui_scaling(percent).with_reduced_motion(true);
        Bench::new(theme, ScaledSwitch { theme, on: false, changed: 0, disabled, off_while_saving: false })
    }

    #[test]
    fn a_switch_takes_a_press_anywhere_on_the_track_it_would_have_at_the_ui_scaling() {
        for percent in [100, 150, 200] {
            let mut bench = switch_bench(percent, false);
            let own = rect_of(&bench.node(Role::Switch, AUTO));
            let factor = percent as f32 / 100.0;
            let (width, height) = (36.0 * factor, 20.0 * factor);
            // The box the track would fill at this scaling, from the switch's start and around
            // its middle. Above 100% its far corner is outside what CPUI's switch takes.
            let top = own.y + own.h / 2.0 - height / 2.0;
            let corner = (own.x + width - 1.0, top + height - 1.0);
            if percent > 100 {
                assert!(corner.0 > own.x + own.w || corner.1 > own.y + own.h, "{percent}%: {own:?}");
            }
            bench.click_at(corner.0, corner.1);
            assert!(bench.app.on, "{percent}%: a press in the box turns the switch on");
            assert_eq!(bench.app.changed, 1, "{percent}%: and says it changed once");
            // The keyboard is on the switch, as after a press on it.
            let tree = bench.ctx.accessibility();
            let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| (n.role(), n.label()));
            assert_eq!(focused, Some((Role::Switch, Some(AUTO))), "{percent}%");
            // Past the box and the switch, nothing.
            bench.click_at(own.x + own.w.max(width) + 2.0, own.y + own.h / 2.0);
            assert_eq!((bench.app.on, bench.app.changed), (true, 1), "{percent}%: a press past the box");
            // The switch itself still takes its press, once.
            bench.click(Role::Switch, AUTO);
            assert_eq!((bench.app.on, bench.app.changed), (false, 2), "{percent}%: a press on the switch");
            bench.tab_to(Role::Button, CLOSE);
        }
    }

    #[test]
    fn a_press_and_its_release_anywhere_in_the_box_toggle_the_switch_once() {
        let mut bench = switch_bench(200, false);
        let own = rect_of(&bench.node(Role::Switch, AUTO));
        let on_track = (own.x + own.w / 2.0, own.y + own.h / 2.0);
        // In the box the track would fill at 200%, past what CPUI's switch takes.
        let beside = (own.x + 72.0 - 1.0, own.y + own.h / 2.0);
        assert!(beside.0 > own.x + own.w, "{own:?}");
        let past = (own.x + 72.0 + 4.0, own.y + own.h / 2.0);
        // Across the track's edge, either way: one press of the box.
        bench.press_and_release(beside, on_track);
        assert_eq!((bench.app.on, bench.app.changed), (true, 1), "pressed beside, let go on the track");
        bench.press_and_release(on_track, beside);
        assert_eq!((bench.app.on, bench.app.changed), (false, 2), "pressed on the track, let go beside");
        // Let go outside the box: no press, as for CPUI's own switch.
        bench.press_and_release(on_track, past);
        bench.press_and_release(beside, past);
        assert_eq!((bench.app.on, bench.app.changed), (false, 2), "let go outside the box");
        // Pressed outside the box: nothing, wherever it is let go.
        bench.press_and_release(past, on_track);
        bench.press_and_release(past, beside);
        assert_eq!((bench.app.on, bench.app.changed), (false, 2), "pressed outside the box");
    }

    #[test]
    fn a_tap_beside_the_track_leaves_the_keyboard_on_the_switch() {
        let mut bench = switch_bench(200, false);
        let own = rect_of(&bench.node(Role::Switch, AUTO));
        let beside = (own.x + 72.0 - 1.0, own.y + own.h / 2.0);
        assert!(beside.0 > own.x + own.w, "{own:?}");
        // A press and its release in one frame, as a tap or a quick click gives.
        bench.tap_at(beside.0, beside.1);
        assert_eq!((bench.app.on, bench.app.changed), (true, 1), "the tap toggles the switch once");
        let tree = bench.ctx.accessibility();
        let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| (n.role(), n.label()));
        assert_eq!(focused, Some((Role::Switch, Some(AUTO))), "and the keyboard stays on the switch");
        // The next press elsewhere is not followed by the switch taking the keyboard back.
        bench.click(Role::Button, CLOSE);
        let tree = bench.ctx.accessibility();
        let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| (n.role(), n.label()));
        assert_eq!(focused, Some((Role::Button, Some(CLOSE))));
    }

    #[test]
    fn a_tapped_switch_turned_off_while_it_saves_keeps_the_keyboard_as_a_tap_on_its_track_does() {
        type Focused = Option<(Role, Option<String>)>;
        type Meanwhile = dyn Fn(&mut Bench<ScaledSwitch>);
        let focused = |bench: &Bench<ScaledSwitch>| -> Focused {
            let tree = bench.ctx.accessibility();
            tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| (n.role(), n.label().map(str::to_owned)))
        };
        // Where the keyboard is once the switch is on again, after a tap on its track or beside
        // it, a change saved with the switch off, and `meanwhile` while it is off.
        let after_saving = |on_track: bool, meanwhile: &Meanwhile| -> Focused {
            let mut bench = switch_bench(200, false);
            bench.app.off_while_saving = true;
            let own = rect_of(&bench.node(Role::Switch, AUTO));
            let x = if on_track { own.x + own.w / 2.0 } else { own.x + 72.0 - 1.0 };
            bench.tap_at(x, own.y + own.h / 2.0);
            assert_eq!((bench.app.on, bench.app.changed), (true, 1), "on its track: {on_track}");
            assert!(bench.node(Role::Switch, AUTO).is_disabled());
            meanwhile(&mut bench);
            bench.frames(3);
            bench.app.disabled = false;
            bench.frames(2);
            focused(&bench)
        };
        let switch = Some((Role::Switch, Some(AUTO.to_owned())));
        let close = Some((Role::Button, Some(CLOSE.to_owned())));
        let cases: [(&str, &Meanwhile, Option<&Focused>); 5] = [
            ("nothing", &|_| {}, Some(&switch)),
            ("a press elsewhere", &|bench| bench.click(Role::Button, CLOSE), Some(&close)),
            ("Tab", &|bench| bench.key(Key::Tab), None),
            ("typed text", &|bench| {
                bench.ctx.input.text.push('a');
                bench.frames(2);
            }, Some(&switch)),
            ("assistive technology", &|bench| {
                let tree = bench.ctx.accessibility();
                let found = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some(CLOSE));
                let request = ActionRequest {
                    action: Action::Focus,
                    target_tree: TreeId::ROOT,
                    target_node: found.expect("close button").0,
                    data: None,
                };
                assert!(bench.ctx.accessibility_action(request));
                bench.frames(2);
            }, Some(&close)),
        ];
        for (what, meanwhile, expected) in cases {
            let beside = after_saving(false, meanwhile);
            assert_eq!(beside, after_saving(true, meanwhile), "a tap beside the track and on it, then {what}");
            if let Some(expected) = expected {
                assert_eq!(&beside, expected, "after {what}");
            }
        }
        // Tab moves the keyboard on from the switch while it is off, and it stays there.
        assert_ne!(after_saving(false, &|bench| bench.key(Key::Tab)), switch, "after Tab");
    }

    #[test]
    fn a_disabled_switch_takes_no_press_on_its_box() {
        let mut bench = switch_bench(200, true);
        let own = rect_of(&bench.node(Role::Switch, AUTO));
        assert!(bench.node(Role::Switch, AUTO).is_disabled());
        bench.click_at(own.x + 70.0, own.y + own.h / 2.0);
        bench.click(Role::Switch, AUTO);
        assert_eq!((bench.app.on, bench.app.changed), (false, 0));
    }

    #[test]
    fn up_to_100_percent_the_switch_stands_where_cpuis_own_does() {
        for percent in [40, 75, 100] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(percent).with_reduced_motion(true);
            let bench = Bench::new(theme, BesideBare { theme, values: [false; 2] });
            let (bare, segal) = (rect_of(&bench.node(Role::Switch, BARE)), rect_of(&bench.node(Role::Switch, AUTO)));
            let (after_bare, after) = (rect_of(&bench.node(Role::Button, AFTER_BARE)), rect_of(&bench.node(Role::Button, CLOSE)));
            assert_eq!((segal.y, segal.w, segal.h), (bare.y, bare.w, bare.h), "{percent}%: the switch");
            assert_eq!(after.y, after_bare.y, "{percent}%: what follows it");
        }
    }

    /// CPUI's switch and Segal's, each at the end of a row after its name, as on the control
    /// panel.
    struct AtRowEnd {
        theme: SegalTheme,
        values: [bool; 2],
        changed: u32,
    }

    impl App for AtRowEnd {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            let [bare, segal] = &mut self.values;
            let mut changed = false;
            ui.column().w(320.0).p(16.0).gap(12.0).children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text(AFTER_BARE).w_fill();
                    ui.switch(bare, "").aria_label(BARE);
                });
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text(CLOSE).w_fill();
                    let options = SwitchOptions { name: Some(AUTO), at_row_end: true, ..SwitchOptions::default() };
                    changed = scaled_switch(ui, &theme, segal, "", options).changed();
                });
            });
            self.changed += u32::from(changed);
        }
    }

    #[test]
    fn at_a_rows_end_the_switch_keeps_its_place_and_its_target_grows_toward_the_name() {
        for percent in [100, 200] {
            let theme = SegalTheme::dark_studio().with_ui_scaling(percent).with_reduced_motion(true);
            let mut bench = Bench::new(theme, AtRowEnd { theme, values: [false; 2], changed: 0 });
            let (bare, own) = (rect_of(&bench.node(Role::Switch, BARE)), rect_of(&bench.node(Role::Switch, AUTO)));
            assert_eq!((own.x, own.w, own.h), (bare.x, bare.w, bare.h), "{percent}%: the switch stands where CPUI's does");
            let width = 36.0 * percent as f32 / 100.0;
            let start = own.x + own.w - width.max(own.w);
            bench.click_at(start + 1.0, own.y + own.h / 2.0);
            assert_eq!((bench.app.values[1], bench.app.changed), (true, 1), "{percent}%: a press at the target's start");
            bench.click_at(start - 2.0, own.y + own.h / 2.0);
            assert_eq!((bench.app.values[1], bench.app.changed), (true, 1), "{percent}%: a press before it");
        }
    }

    const STOP: &str = "停止";

    /// A stop that has nothing to stop, then a button after it.
    struct IdleStop {
        theme: SegalTheme,
        idle: bool,
        pressed: u32,
    }

    impl App for IdleStop {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let theme = self.theme;
            ui.column().fill().p(16.0).gap(12.0).bg(theme.palette.surface).children(|ui| {
                let stop = DangerButton { idle: self.idle, ..DangerButton::default() };
                if danger_button(ui, &theme, STOP, stop).clicked() {
                    self.pressed += 1;
                }
                ui.button(CLOSE);
            });
        }
    }

    #[test]
    fn an_idle_danger_button_is_its_look_at_half_strength() {
        for preset in PRESETS.iter().filter(|preset| preset.id != CUSTOM_PRESET) {
            let segal = SegalTheme::from_colors(preset.colors);
            let base = segal.to_cpui_theme();
            let (danger, idle) = (danger_theme(&base, &segal), idle_danger_theme(&base, &segal));
            let half = base.disabled_opacity;
            // The words, the edge and the fill are the danger button's at half strength, as
            // CPUI draws a disabled button.
            for (what, full, at_half) in [
                ("words", danger.foreground, idle.foreground),
                ("edge", danger.border_strong, idle.border_strong),
                ("fill", danger.surface, idle.surface),
            ] {
                assert_eq!(at_half, full.alpha(full.a * half), "{}: {what}", preset.id);
            }
            // Under the pointer nothing changes, and the focus ring keeps its strength.
            assert_eq!(idle.muted, idle.surface, "{}", preset.id);
            assert_eq!(idle.ring, base.ring, "{}", preset.id);
        }
    }

    #[test]
    fn an_idle_danger_button_keeps_the_keyboard_and_its_press() {
        let theme = SegalTheme::dark_studio().with_reduced_motion(true);
        let mut bench = Bench::new(theme, IdleStop { theme, idle: true, pressed: 0 });
        // Unlike a disabled button it stays in the Tab order and is not read as disabled: what
        // a press does is the caller's.
        assert!(!bench.node(Role::Button, STOP).is_disabled());
        bench.tab_to(Role::Button, STOP);
        bench.key(Key::Enter);
        bench.click(Role::Button, STOP);
        assert_eq!(bench.app.pressed, 2);
        bench.tab_to(Role::Button, CLOSE);
    }
}
