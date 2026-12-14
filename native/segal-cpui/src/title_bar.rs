//! Segal title bar for a window without the system's decorations.
//!
//! [`window_frame`] draws the window's border, the title bar and the content below it. The
//! title bar is 34 logical px high at 100% UI scaling with three 44 px window buttons flush
//! right (minimize, maximize or restore, close), as the Tauri title bar is
//! (`WindowTitleBar.css.ts`). What differs from it is on purpose: title and icons dim while the
//! window is not the active one, minimize and maximize show a press, a hairline closes the bar,
//! and its sizes stay within bounds at any UI scaling. The icons are drawn on whole pixels.
//!
//! The window buttons are declared after the content, so they come last in the Tab order. Their
//! keyboard focus is CPUI's own ring, which CPUI draws inside a button where the edge of the
//! window would cut it.
//!
//! One tooltip serves the pointer and the keyboard. It closes on a press, on Escape and when the
//! window loses the keyboard, and it is drawn, not declared as text: each button already carries
//! the same words as its name, so assistive technology hears them once.

use std::time::Duration;

use cpui::accesskit::Role;
use cpui::{Align, Color, Font, FontWeight, Key, Motion, Painter, Place, Rect, Side, Ui};

use crate::tokens::SegalTheme;

/// Title bar height in logical px at 100% UI scaling (Tauri: `--title_bar_height: 3.4rem`).
pub const TITLE_BAR_HEIGHT_BASE: f32 = 34.0;
/// Window button width in logical px at 100% UI scaling (Tauri: `4.4rem`).
pub const TITLE_BAR_BUTTON_WIDTH_BASE: f32 = 44.0;
/// The hairline under the title bar and the border around the window, in logical px.
const HAIRLINE: f32 = 1.0;
/// Side of the window button icons, in logical px, as the system's caption glyphs are.
const ICON_SIZE: f32 = 10.0;
/// How far the back square of the restore icon stands out behind the front one, in logical px.
const ICON_RESTORE_OFFSET: f32 = 2.0;
/// How long the pointer rests on a button before its tooltip shows, as CPUI's tooltips wait.
const TOOLTIP_DELAY: Duration = Duration::from_millis(100);
/// After a tooltip, how long the next one shows without that wait.
const TOOLTIP_WARM: Duration = Duration::from_millis(500);

/// One of the three window buttons, in the order they are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TitleBarButton {
    Minimize,
    Maximize,
    Close,
}

impl TitleBarButton {
    const ALL: [TitleBarButton; 3] = [Self::Minimize, Self::Maximize, Self::Close];

    fn index(self) -> usize {
        match self {
            Self::Minimize => 0,
            Self::Maximize => 1,
            Self::Close => 2,
        }
    }
}

/// The names of the window buttons, which are also their tooltips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleBarLabels<'a> {
    pub minimize: &'a str,
    /// One name for both states: the icon tells which one pressing it brings.
    pub maximize: &'a str,
    pub close: &'a str,
}

impl TitleBarLabels<'_> {
    fn of(&self, button: TitleBarButton) -> &str {
        match button {
            TitleBarButton::Minimize => self.minimize,
            TitleBarButton::Maximize => self.maximize,
            TitleBarButton::Close => self.close,
        }
    }
}

/// Hover and press on the window buttons as the OS reports them, where it and not CPUI gets the
/// pointer there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TitleBarPointer {
    pub hovered: Option<TitleBarButton>,
    pub pressed: Option<TitleBarButton>,
}

#[derive(Debug, Clone, Copy)]
pub struct TitleBarConfig<'a> {
    pub title: &'a str,
    pub labels: TitleBarLabels<'a>,
    /// `None`: CPUI's own pointer drives the buttons.
    pub native_pointer: Option<TitleBarPointer>,
    /// The radius the system rounds the window's corners with, in logical px; 0 where it does
    /// not. The border follows it, so the line is not cut off at the corners.
    pub corner_radius: f32,
}

/// What the user asked of the window this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TitleBarActions {
    pub minimize: bool,
    pub toggle_maximize: bool,
    pub close: bool,
}

/// Sizes of the title bar in logical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarMetrics {
    pub bar_height: f32,
    pub button_width: f32,
    /// The border around the window: none while it is maximized.
    pub frame_inset: f32,
    /// The line under the bar.
    pub hairline: f32,
}

impl TitleBarMetrics {
    /// Sizes for a window `window_width` wide.
    ///
    /// Height and button width follow the UI scaling within bounds, so that 40% leaves a bar
    /// that can be hit and 200% leaves room to work. In a window too narrow for them, the buttons
    /// shrink to a fifth of the width each, and not below 32 px.
    ///
    /// `pixels` is the display's scale, physical pixels per logical one. Every size is a whole
    /// number of physical pixels, so the bar's edges and its buttons' lie on pixels at 125% or
    /// 150% too: fills and lines stay sharp, and CPUI's focus ring inside each button lies on
    /// whole pixels.
    pub fn new(theme: &SegalTheme, window_width: f32, maximized: bool, pixels: f32) -> Self {
        let pixels = pixels.max(0.25);
        let whole = |logical: f32| (logical * pixels).round().max(1.0) / pixels;
        let scale = theme.ui_scaling_percent as f32 / 100.0;
        let bar_height = (TITLE_BAR_HEIGHT_BASE * scale).round().clamp(32.0, 48.0);
        let button_width = (TITLE_BAR_BUTTON_WIDTH_BASE * scale).round().clamp(40.0, 56.0);
        let button_width = (window_width * 0.2).floor().clamp(32.0, button_width);
        Self {
            bar_height: whole(bar_height),
            button_width: whole(button_width),
            frame_inset: if maximized { 0.0 } else { whole(HAIRLINE) },
            hairline: whole(HAIRLINE),
        }
    }

    /// The bottom edge of the title bar from the top of the window, the border included. The
    /// hairline under the bar belongs to the content.
    pub fn bar_bottom(&self) -> f32 {
        self.frame_inset + self.bar_height
    }

    /// The height the title bar and its hairline take from the content.
    pub fn content_top(&self) -> f32 {
        self.bar_height + self.hairline
    }
}

/// What the title bar keeps between frames.
#[derive(Debug, Clone, Default)]
pub struct TitleBarState {
    /// Under the pointer last frame, to ease the fill in and out.
    hovered: [bool; 3],
    /// The button under the pointer, and since when.
    hover_since: Option<(TitleBarButton, Duration)>,
    /// The button the tooltip is for, shown or not.
    target: Option<TitleBarButton>,
    /// The tooltip of this button was closed, until the pointer and the keyboard leave it.
    dismissed: Option<TitleBarButton>,
    /// When a tooltip last showed.
    shown_at: Option<Duration>,
    /// The tooltip drawn last frame.
    tooltip: Option<TitleBarButton>,
}

impl TitleBarState {
    /// The button whose tooltip was drawn last frame.
    pub fn tooltip(&self) -> Option<TitleBarButton> {
        self.tooltip
    }
}

/// What one window button reports back.
#[derive(Debug, Clone, Copy, Default)]
struct ButtonResult {
    rect: Rect,
    hovered: bool,
    pressed: bool,
    keyboard: bool,
    activated: bool,
}

/// The color of the border around the window: quieter while the window is not the active one.
/// Where the system draws a border of its own over a rounded window, it is given this color.
pub fn window_border_color(theme: &SegalTheme, window_focused: bool) -> Color {
    if window_focused { theme.palette.border } else { theme.palette.surface }
}

/// Draws the window: its border, `content`, and the title bar over the top of it.
///
/// Fills its parent, so call it at the root of the window. `content` gets the area below the
/// title bar and is declared first: Tab reaches the window buttons after everything in it.
pub fn window_frame<R>(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: TitleBarConfig<'_>,
    state: &mut TitleBarState,
    content: impl FnOnce(&mut Ui<'_>) -> R,
) -> (R, TitleBarActions) {
    let p = theme.palette;
    let window_focused = ui.window_focused();
    let (window_width, _) = ui.window_size();
    let metrics = TitleBarMetrics::new(theme, window_width, ui.window_maximized(), ui.scale_factor());

    let mut result = None;
    let mut actions = TitleBarActions::default();
    let mut shell = ui.stack().fill().bg(p.canvas);
    if metrics.frame_inset > 0.0 {
        // The window is opaque and dark: the border tells it from a dark desktop.
        let border = window_border_color(theme, window_focused);
        shell = shell.p(metrics.frame_inset).border(metrics.frame_inset, border);
        if config.corner_radius > 0.0 {
            // The system cuts the corners round: the border bends with them, and the bar's
            // fill stays inside it.
            shell = shell.rounded(config.corner_radius).overflow_hidden();
        }
    }
    shell.children(|ui| {
        ui.column().fill().pt(metrics.content_top()).children(|ui| {
            result = Some(content(ui));
        });
        actions = title_bar(ui, theme, config, state, metrics, window_focused);
    });
    let result = result.expect("the frame declares its content");
    (result, actions)
}

fn title_bar(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: TitleBarConfig<'_>,
    state: &mut TitleBarState,
    metrics: TitleBarMetrics,
    window_focused: bool,
) -> TitleBarActions {
    let p = theme.palette;
    let maximized = ui.window_maximized();
    let resting = if window_focused { p.secondary_text } else { p.field_border };
    let scale = theme.ui_scaling_percent as f32 / 100.0;
    let title_size = (theme.typography.description.max(12.0 * scale)).round().clamp(11.0, 16.0);
    let fade = Motion::new(theme.motion.effective_fast());

    let mut buttons = [ButtonResult::default(); 3];
    ui.column().w_fill().children(|ui| {
        ui.row().w_fill().h(metrics.bar_height).bg(p.rail).children(|ui| {
            // Title and the free space move the window. The buttons are outside it, so a press
            // on one never starts a move.
            ui.row()
                .w_fill()
                .h_fill()
                .pl(theme.spacing.medium)
                .pr(theme.spacing.small)
                .items_center()
                .drag_window()
                .children(|ui| {
                    ui.text(config.title)
                        .text_size(title_size)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(resting)
                        .truncate();
                });
            for button in TitleBarButton::ALL {
                let i = button.index();
                let target = if state.hovered[i] { 1.0 } else { 0.0 };
                let hover = ui.animate_with(("segal-title-bar", i), target, fade);
                buttons[i] = window_button(
                    ui,
                    theme,
                    ButtonSpec {
                        button,
                        label: config.labels.of(button),
                        width: metrics.button_width,
                        height: metrics.bar_height,
                        maximized,
                        resting,
                        hover,
                        native_pointer: config.native_pointer,
                        window_focused,
                    },
                );
                if buttons[i].hovered != state.hovered[i] {
                    state.hovered[i] = buttons[i].hovered;
                    // The fill eases from the next frame on.
                    ui.request_repaint();
                }
            }
        });
        // `rail` over `canvas`: the same quiet line as the settings groups.
        ui.row().w_fill().h(metrics.hairline).bg(p.border).children(|_| {});
    });

    show_tooltip(ui, theme, &config, state, &buttons, window_focused);

    let activated = |button: TitleBarButton| buttons[button.index()].activated;
    TitleBarActions {
        minimize: activated(TitleBarButton::Minimize),
        toggle_maximize: activated(TitleBarButton::Maximize),
        close: activated(TitleBarButton::Close),
    }
}

struct ButtonSpec<'a> {
    button: TitleBarButton,
    label: &'a str,
    width: f32,
    height: f32,
    maximized: bool,
    /// Icon color while nothing happens on the button.
    resting: cpui::Color,
    /// How far the hover fill has eased in, 0 to 1.
    hover: f32,
    native_pointer: Option<TitleBarPointer>,
    window_focused: bool,
}

/// Draws a window button's icon in `ink`, centered in a `w` by `h` canvas whose top left is at
/// `origin` in the window.
///
/// Every edge is put on a whole physical pixel and every stroke is a whole number of them, so the
/// lines are sharp at any display scale: an icon font's 1 px strokes fall between pixels at 100%.
fn draw_icon(
    painter: &mut Painter<'_>,
    button: TitleBarButton,
    maximized: bool,
    origin: (f32, f32),
    (w, h): (f32, f32),
    pixels: f32,
    ink: Color,
) {
    let stroke = pixels.round().max(1.0);
    let side = (ICON_SIZE * pixels).round();
    // The box's top left, in physical pixels of the window.
    let left = ((origin.0 + (w - ICON_SIZE) * 0.5) * pixels).round();
    let top = ((origin.1 + (h - ICON_SIZE) * 0.5) * pixels).round();
    // A rectangle given in physical pixels of the window, drawn in the canvas's own units.
    let mut fill = |x: f32, y: f32, width: f32, height: f32| {
        let rect = Rect::new(x / pixels - origin.0, y / pixels - origin.1, width / pixels, height / pixels);
        painter.rect(rect, ink);
    };
    let frame = |fill: &mut dyn FnMut(f32, f32, f32, f32), x: f32, y: f32, size: f32| {
        fill(x, y, size, stroke);
        fill(x, y + size - stroke, size, stroke);
        fill(x, y + stroke, stroke, size - 2.0 * stroke);
        fill(x + size - stroke, y + stroke, stroke, size - 2.0 * stroke);
    };
    match button {
        TitleBarButton::Minimize => fill(left, top + ((side - stroke) * 0.5).floor(), side, stroke),
        TitleBarButton::Maximize if !maximized => frame(&mut fill, left, top, side),
        TitleBarButton::Maximize => {
            // Two squares: the front one whole, and of the back one what shows behind it.
            let offset = (ICON_RESTORE_OFFSET * pixels).round();
            let size = side - offset;
            frame(&mut fill, left, top + offset, size);
            fill(left + offset, top, size, stroke);
            fill(left + offset + size - stroke, top + stroke, stroke, size - stroke);
            fill(left + offset, top + stroke, stroke, offset - stroke);
            fill(left + size, top + size - stroke, offset - stroke, stroke);
        }
        TitleBarButton::Close => {
            // Diagonals cannot sit on pixels: they run between the centers of the corner pixels.
            let at = |x: f32, y: f32| (x / pixels - origin.0, y / pixels - origin.1);
            let (near, far) = (0.5, side - 0.5);
            let width = stroke / pixels;
            painter.line(at(left + near, top + near), at(left + far, top + far), width, ink);
            painter.line(at(left + far, top + near), at(left + near, top + far), width, ink);
        }
    }
}

fn window_button(ui: &mut Ui<'_>, theme: &SegalTheme, spec: ButtonSpec<'_>) -> ButtonResult {
    let p = theme.palette;
    let ButtonSpec {
        button,
        label,
        width: w,
        height: h,
        maximized,
        resting,
        hover,
        native_pointer,
        window_focused,
    } = spec;
    let pixels = ui.scale_factor().max(0.25);
    let close = button == TitleBarButton::Close;
    let mut result = ButtonResult::default();

    // The box keeps CPUI's focus ring within the button: see the module comment.
    ui.row().w(w).h(h).overflow_hidden().children(|ui| {
        let response = ui
            .canvas(w, h)
            .keys(&[Key::Enter, Key::Space])
            .aria_role(Role::Button)
            .aria_label(label)
            .paint(|painter| {
                let r = painter.response();
                let (hovered, pressed) = match native_pointer {
                    Some(pointer) => (pointer.hovered == Some(button), pointer.pressed == Some(button)),
                    None => (r.hovered(), r.pressed()),
                };
                // A press answers at once; hover eases in.
                let (fill, strength) = match (pressed, close) {
                    (true, true) => (p.danger_active, 1.0),
                    (true, false) => (p.surface, 1.0),
                    (false, true) => (p.danger, hover),
                    (false, false) => (p.secondary_hover, hover),
                };
                // The pointer is on it this frame and the fill starts next frame: no flash of
                // bright ink on the bar's own color in between.
                let strength = if hovered && !pressed { strength.max(0.001) } else { strength };
                if strength > 0.0 {
                    painter.rect(Rect::new(0.0, 0.0, w, h), p.rail.mix(fill, strength));
                }
                let lit = if close { p.on_danger } else { p.text };
                let ink = resting.mix(lit, strength);
                let origin = (r.rect().x, r.rect().y);
                draw_icon(painter, button, maximized, origin, (w, h), pixels, ink);
            });
        let (hovered, pressed) = match native_pointer {
            Some(pointer) => (pointer.hovered == Some(button), pointer.pressed == Some(button)),
            None => (response.hovered(), response.pressed()),
        };
        let key = ui.key_pressed_on(&response, Key::Enter) || ui.key_pressed_on(&response, Key::Space);
        result = ButtonResult {
            rect: response.rect(),
            hovered,
            pressed,
            // The ring fades out after focus has left: only the button that has it counts.
            keyboard: window_focused && response.focused() && response.focus_ring() > 0.0,
            activated: response.clicked() || key,
        };
    });
    result
}

/// Shows the name of the button the keyboard is on or the pointer rests on, below the bar.
fn show_tooltip(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    config: &TitleBarConfig<'_>,
    state: &mut TitleBarState,
    buttons: &[ButtonResult; 3],
    window_focused: bool,
) {
    let now = ui.elapsed();
    let find = |test: fn(&ButtonResult) -> bool| {
        TitleBarButton::ALL.into_iter().find(|button| test(&buttons[button.index()]))
    };
    let hovered = find(|b| b.hovered);
    let keyboard = find(|b| b.keyboard);

    match hovered {
        Some(button) if state.hover_since.is_none_or(|(since, _)| since != button) => {
            state.hover_since = Some((button, now));
        }
        Some(_) => {}
        None => state.hover_since = None,
    }
    let target = keyboard.or(hovered);
    if target != state.target {
        (state.target, state.dismissed) = (target, None);
    }
    let was_shown = state.tooltip.take();
    let acted = buttons.iter().any(|b| b.pressed || b.activated);
    if acted || (was_shown.is_some() && ui.key_pressed(Key::Escape)) {
        state.dismissed = target;
    }
    let Some(button) = target.filter(|&t| window_focused && state.dismissed != Some(t)) else {
        return;
    };
    if keyboard != Some(button) {
        // The pointer has to rest first, unless a tooltip was just up: moving along the three
        // buttons names each at once.
        let rested = state.hover_since.is_some_and(|(_, since)| now >= since + TOOLTIP_DELAY);
        let warm = state.shown_at.is_some_and(|shown| now < shown + TOOLTIP_WARM);
        if !rested && !warm {
            ui.request_repaint();
            return;
        }
    }
    let anchor = buttons[button.index()].rect;
    if anchor.w <= 0.0 || anchor.h <= 0.0 {
        return;
    }
    (state.tooltip, state.shown_at) = (Some(button), Some(now));

    let p = theme.palette;
    let text = config.labels.of(button);
    let size = theme.typography.description;
    let font = Font::ui(size);
    let width = ui.font_system().measure(font, text).ceil();
    let height = (size * 1.5).ceil();
    // Ends where the button ends: the close button's stays inside the window.
    let place = Place::Anchored {
        anchor,
        side: Side::Bottom,
        align: Align::End,
    };
    ui.overlay(place)
        .px(theme.spacing.small)
        .py(theme.spacing.xsmall)
        .bg(p.rail)
        // Without the line, `rail` is lost on `canvas`.
        .border(HAIRLINE, p.border)
        .rounded(theme.radii.small)
        .children(|ui| {
            ui.canvas(width, height).paint(|painter| {
                painter.text(font, (0.0, ((height - size * 1.25) * 0.5).max(0.0)), text, p.text);
            });
        });
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use cpui::accesskit::{Action, ActionRequest, TreeId};
    use cpui::{App, Color, Context, Offscreen};

    use super::*;

    const LABELS: TitleBarLabels<'static> = TitleBarLabels {
        minimize: "Minimize window",
        maximize: "Maximize or restore window",
        close: "Close application",
    };

    struct Harness {
        theme: SegalTheme,
        state: TitleBarState,
        native_pointer: Option<TitleBarPointer>,
        corner_radius: f32,
        actions: TitleBarActions,
        content_clicks: u32,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                theme: SegalTheme::dark_studio().with_reduced_motion(true),
                state: TitleBarState::default(),
                native_pointer: None,
                corner_radius: 0.0,
                actions: TitleBarActions::default(),
                content_clicks: 0,
            }
        }
    }

    impl App for Harness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let config = TitleBarConfig {
                title: "ASTAROT",
                labels: LABELS,
                native_pointer: self.native_pointer,
                corner_radius: self.corner_radius,
            };
            let theme = self.theme;
            let (clicked, actions) = window_frame(ui, &theme, config, &mut self.state, |ui| {
                ui.button("Content").clicked()
            });
            self.content_clicks += u32::from(clicked);
            // A frame may declare the interface more than once: keep what any pass reported.
            self.actions.minimize |= actions.minimize;
            self.actions.toggle_maximize |= actions.toggle_maximize;
            self.actions.close |= actions.close;
        }
    }

    struct Stage {
        ctx: Context,
        target: Offscreen,
        app: Harness,
        start: Instant,
        ms: u64,
    }

    impl Stage {
        fn new(width: f32, height: f32) -> Self {
            Self::at_scale(width, height, 1.0)
        }

        fn at_scale(width: f32, height: f32, scale: f32) -> Self {
            let app = Harness::new();
            let mut ctx = Context::new(app.theme.to_cpui_theme());
            ctx.set_window_focused(true);
            let mut stage = Self {
                ctx,
                target: Offscreen::new(width, height, scale).expect("offscreen"),
                app,
                start: Instant::now(),
                ms: 0,
            };
            stage.frames(2);
            stage
        }

        /// Draws `count` frames, 16 ms apart, and forgets the actions of earlier frames.
        fn frames(&mut self, count: u32) {
            for _ in 0..count {
                self.app.actions = TitleBarActions::default();
                self.ms += 16;
                self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
                let _ = self.ctx.frame(&mut self.target, &mut self.app);
            }
        }

        fn wait(&mut self, ms: u64) {
            self.ms += ms;
            self.frames(2);
        }

        fn key(&mut self, key: Key) {
            self.ctx.input.keys.push(key);
            self.frames(1);
            self.frames(1);
        }

        fn pixel(&self, x: u32, y: u32) -> u32 {
            let shot = self.target.snapshot();
            shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff
        }

        /// The names of the buttons, in the order Tab reaches them.
        fn focused_label(&self) -> Option<String> {
            let tree = self.ctx.accessibility();
            let focus = tree.focus;
            tree.nodes.iter().find(|(id, _)| *id == focus).and_then(|(_, n)| n.label().map(str::to_owned))
        }
    }

    /// Writes the last frame as a PPM into `SEGAL_TITLE_BAR_DUMP`, when that names a folder.
    fn dump(stage: &Stage, name: &str) {
        let Some(dir) = std::env::var_os("SEGAL_TITLE_BAR_DUMP") else { return };
        let shot = stage.target.snapshot();
        let mut bytes = format!("P6\n{} {}\n255\n", shot.width, shot.height).into_bytes();
        for px in &shot.pixels {
            bytes.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), bytes).expect("dump");
    }

    fn rgb(color: Color) -> u32 {
        let channel = |v: f32| (v * 255.0).round() as u32;
        (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
    }

    /// The middle of a window button in an 860 px wide, unmaximized window.
    fn middle(button: TitleBarButton) -> (f32, f32) {
        let right = 860.0 - 1.0 - 44.0 * (2 - button.index()) as f32;
        (right - 22.0, 1.0 + 17.0)
    }

    #[test]
    fn sizes_follow_the_scaling_within_bounds() {
        let at = |percent: i64, width: f32| {
            TitleBarMetrics::new(&SegalTheme::dark_studio().with_ui_scaling(percent), width, false, 1.0)
        };
        let normal = at(100, 860.0);
        assert_eq!((normal.bar_height, normal.button_width, normal.frame_inset), (34.0, 44.0, 1.0));
        assert_eq!((normal.bar_bottom(), normal.content_top()), (35.0, 35.0));
        assert_eq!((at(40, 860.0).bar_height, at(40, 860.0).button_width), (32.0, 40.0));
        assert_eq!((at(200, 860.0).bar_height, at(200, 860.0).button_width), (48.0, 56.0));
        // The smallest window keeps full buttons at 100%; a narrower or more scaled one shrinks them.
        assert_eq!(at(100, 400.0).button_width, 44.0);
        assert_eq!(at(200, 200.0).button_width, 40.0);
        assert_eq!(at(200, 120.0).button_width, 32.0);
        let maximized = TitleBarMetrics::new(&SegalTheme::dark_studio(), 860.0, true, 1.0);
        assert_eq!((maximized.frame_inset, maximized.bar_bottom()), (0.0, 34.0));

        // On a display that is not at 100%, each size is a whole number of physical pixels.
        for pixels in [1.25_f32, 1.5, 1.75, 2.0, 2.25] {
            let m = TitleBarMetrics::new(&SegalTheme::dark_studio(), 860.0, false, pixels);
            for size in [m.bar_height, m.button_width, m.frame_inset, m.hairline, m.bar_bottom(), m.content_top()] {
                let physical = size * pixels;
                assert!((physical - physical.round()).abs() < 1e-3, "{size} at {pixels}: {physical} px");
            }
            assert!((m.bar_height - 34.0).abs() <= 0.5 && (m.button_width - 44.0).abs() <= 0.5, "{m:?}");
        }
        let m = TitleBarMetrics::new(&SegalTheme::dark_studio(), 860.0, false, 1.25);
        assert_eq!((m.frame_inset * 1.25, m.bar_height * 1.25, m.button_width * 1.25), (1.0, 43.0, 55.0));
    }

    #[test]
    fn bar_is_rail_colored_with_a_hairline_and_a_border() {
        let stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        assert_eq!(stage.pixel(0, 300), rgb(p.border), "focused window border");
        assert_eq!(stage.pixel(400, 10), rgb(p.rail), "bar fill");
        assert_eq!(stage.pixel(400, 35), rgb(p.border), "hairline");
        assert_eq!(stage.pixel(400, 300), rgb(p.canvas), "content");
    }

    #[test]
    fn border_and_ink_dim_while_the_window_is_not_active() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        // The icon is antialiased, so its lines are measured by their brightest pixel.
        let ink = |stage: &Stage| {
            let (x, y) = middle(TitleBarButton::Minimize);
            let (x, y) = (x as u32, y as u32);
            let green = |x, y| (stage.pixel(x, y) >> 8) & 0xff;
            (x - 6..x + 6).flat_map(|x| (y - 6..y + 6).map(move |y| (x, y))).map(|(x, y)| green(x, y)).max().unwrap_or(0)
        };
        let active = ink(&stage);
        assert!(active > (rgb(p.rail) >> 8) & 0xff, "the icon shows on the bar");
        stage.ctx.set_window_focused(false);
        stage.frames(2);
        assert_eq!(stage.pixel(0, 300), rgb(p.surface));
        assert!(ink(&stage) < active, "the icon dims");
        assert!(ink(&stage) <= (rgb(p.field_border) >> 8) & 0xff);
    }

    #[test]
    fn window_buttons_come_last_in_the_tab_order() {
        let mut stage = Stage::new(860.0, 640.0);
        let mut order = Vec::new();
        for _ in 0..5 {
            stage.key(Key::Tab);
            order.push(stage.focused_label().unwrap_or_default());
        }
        assert_eq!(
            order,
            ["Content", LABELS.minimize, LABELS.maximize, LABELS.close, "Content"],
            "content first, then the three window buttons, then around again"
        );
    }

    #[test]
    fn keyboard_and_pointer_activate_each_button() {
        let mut stage = Stage::new(860.0, 640.0);
        stage.key(Key::Tab);
        stage.key(Key::Tab);
        stage.ctx.input.keys.push(Key::Space);
        stage.frames(1);
        assert_eq!(stage.app.actions, TitleBarActions { minimize: true, ..Default::default() });
        stage.frames(1);
        stage.key(Key::Tab);
        stage.ctx.input.keys.push(Key::Enter);
        stage.frames(1);
        assert_eq!(stage.app.actions, TitleBarActions { toggle_maximize: true, ..Default::default() });
        stage.frames(1);
        assert_eq!(stage.app.actions, TitleBarActions::default(), "one action for one key");

        let mut stage = Stage::new(860.0, 640.0);
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Close));
        stage.frames(2);
        (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
        stage.frames(1);
        stage.ctx.input.pressed = false;
        (stage.ctx.input.released, stage.ctx.input.down) = (true, false);
        stage.frames(1);
        assert_eq!(stage.app.actions, TitleBarActions { close: true, ..Default::default() });
        assert_eq!(stage.app.content_clicks, 0);
    }

    /// CPUI's focus ring as it shows on the bar's fill.
    fn ring_on_rail(stage: &Stage) -> u32 {
        let (p, ring) = (stage.app.theme.palette, stage.ctx.theme().ring);
        rgb(p.rail.mix(ring.alpha(1.0), ring.a))
    }

    #[test]
    fn keyboard_focus_is_cpuis_ring_inside_the_button() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        for _ in 0..3 {
            stage.key(Key::Tab);
        }
        assert_eq!(stage.focused_label().as_deref(), Some(LABELS.maximize));
        // The maximize button spans x 771..815, y 1..35.
        let (left, top) = (860 - 1 - 88, 1);
        let ring = ring_on_rail(&stage);
        assert_eq!(stage.pixel(left + 1, top + 17), ring, "the ring, inside the button");
        assert_eq!(stage.pixel(left + 22, top + 1), ring, "the ring's top edge");
        assert_eq!(stage.pixel(left + 22, top + 17), rgb(p.rail), "and none in the middle");
        // Nothing of CPUI's ring spills over the neighbors, the hairline or the border.
        assert_eq!(stage.pixel(left - 2, top + 17), rgb(p.rail), "left neighbor");
        assert_eq!(stage.pixel(left + 44 + 1, top + 17), rgb(p.rail), "right neighbor");
        assert_eq!(stage.pixel(left + 22, 35), rgb(p.border), "hairline");
        assert_eq!(stage.pixel(left + 22, 0), rgb(p.border), "window border");
        assert_eq!(stage.pixel(left + 22, 37), rgb(p.canvas), "no ring below the bar either");
    }

    #[test]
    fn hover_and_press_fill_the_buttons() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        let corner = |stage: &Stage, button: TitleBarButton| {
            let (x, y) = middle(button);
            stage.pixel(x as u32 - 18, y as u32 - 13)
        };
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Maximize));
        stage.frames(3);
        assert_eq!(corner(&stage, TitleBarButton::Maximize), rgb(p.secondary_hover));
        assert_eq!(corner(&stage, TitleBarButton::Close), rgb(p.rail));
        (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
        stage.frames(1);
        stage.ctx.input.pressed = false;
        stage.frames(1);
        assert_eq!(corner(&stage, TitleBarButton::Maximize), rgb(p.surface), "pressed");
        (stage.ctx.input.released, stage.ctx.input.down) = (true, false);
        stage.frames(1);
        stage.ctx.input.released = false;

        stage.ctx.input.pointer = Some(middle(TitleBarButton::Close));
        stage.frames(3);
        assert_eq!(corner(&stage, TitleBarButton::Close), rgb(p.danger));
        (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
        stage.frames(1);
        stage.ctx.input.pressed = false;
        stage.frames(1);
        assert_eq!(corner(&stage, TitleBarButton::Close), rgb(p.danger_active), "pressed");
    }

    #[test]
    fn os_pointer_drives_the_buttons_when_given() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        let corner = |stage: &Stage, button: TitleBarButton| {
            let (x, y) = middle(button);
            stage.pixel(x as u32 - 18, y as u32 - 13)
        };
        stage.app.native_pointer = Some(TitleBarPointer {
            hovered: Some(TitleBarButton::Close),
            pressed: None,
        });
        stage.frames(3);
        assert_eq!(corner(&stage, TitleBarButton::Close), rgb(p.danger));
        stage.app.native_pointer = Some(TitleBarPointer {
            hovered: Some(TitleBarButton::Minimize),
            pressed: Some(TitleBarButton::Minimize),
        });
        stage.frames(3);
        assert_eq!(corner(&stage, TitleBarButton::Minimize), rgb(p.surface));
        assert_eq!(corner(&stage, TitleBarButton::Close), rgb(p.rail));
        // CPUI's own pointer is ignored then.
        stage.app.native_pointer = Some(TitleBarPointer::default());
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Maximize));
        stage.frames(3);
        assert_eq!(corner(&stage, TitleBarButton::Maximize), rgb(p.rail));
    }

    #[test]
    fn tooltip_waits_for_the_pointer_and_closes_on_escape_press_and_lost_focus() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Close));
        stage.frames(2);
        assert_eq!(stage.app.state.tooltip(), None, "not before the pointer has rested");
        stage.wait(120);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Close));
        // Its line, below the bar and inside the window on the right. Row 44 is in the padding
        // above the words: straight sides, and no glyph of whatever font is installed.
        let row = |stage: &Stage, color: Color| (600..859).filter(|&x| stage.pixel(x, 44) == rgb(color)).count();
        assert_eq!(row(&stage, p.border), 2, "the tooltip has a line on its left and right");
        assert!(row(&stage, p.rail) > 60, "and the bar's fill between them");
        let right = (600..859).rev().find(|&x| stage.pixel(x, 44) == rgb(p.border)).unwrap_or(0);
        assert!((845..=858).contains(&right), "it ends near the close button's end, inside the window: {right}");

        stage.key(Key::Escape);
        assert_eq!(stage.app.state.tooltip(), None, "Escape closes it");
        stage.wait(600);
        assert_eq!(stage.app.state.tooltip(), None, "and it stays closed while the pointer rests");

        // Much later, another button waits again; the one after it names itself at once.
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Minimize));
        stage.frames(2);
        assert_eq!(stage.app.state.tooltip(), None);
        stage.wait(120);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Minimize));
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Maximize));
        stage.frames(2);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Maximize));

        stage.ctx.set_window_focused(false);
        stage.frames(2);
        assert_eq!(stage.app.state.tooltip(), None, "not on a window that is not active");
        stage.ctx.set_window_focused(true);
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Maximize));
        stage.frames(2);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Maximize));

        (stage.ctx.input.pressed, stage.ctx.input.down) = (true, true);
        stage.frames(1);
        stage.ctx.input.pressed = false;
        stage.frames(1);
        assert_eq!(stage.app.state.tooltip(), None, "a press closes it");
    }

    #[test]
    fn tooltip_names_the_focused_button_while_the_last_ring_fades() {
        // With motion on, the ring of the button focus has left is still fading.
        let mut stage = Stage::new(860.0, 640.0);
        let moving = SegalTheme::dark_studio().to_cpui_theme();
        stage.app.theme = SegalTheme::dark_studio();
        stage.ctx.set_themes(moving, moving);
        stage.frames(2);
        stage.key(Key::Tab);
        stage.key(Key::Tab);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Minimize));
        stage.ctx.input.keys.push(Key::Tab);
        stage.frames(1);
        stage.frames(1);
        assert_eq!(stage.focused_label().as_deref(), Some(LABELS.maximize));
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Maximize), "not the button just left");

        // Escape while the ring of the button just left still fades: closed, and not back
        // once that ring is gone.
        stage.ctx.input.keys.push(Key::Tab);
        stage.frames(1);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Close));
        stage.ctx.input.keys.push(Key::Escape);
        stage.frames(1);
        assert_eq!(stage.app.state.tooltip(), None, "Escape closes it");
        for _ in 0..40 {
            stage.frames(1);
            assert_eq!(stage.app.state.tooltip(), None, "and it stays closed while and after the fade");
        }
        assert_eq!(stage.focused_label().as_deref(), Some(LABELS.close), "focus stays");
    }

    #[test]
    fn tooltip_follows_the_keyboard_at_once() {
        let mut stage = Stage::new(860.0, 640.0);
        stage.key(Key::Tab);
        assert_eq!(stage.app.state.tooltip(), None, "the content has none");
        stage.key(Key::Tab);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Minimize));
        stage.key(Key::Tab);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Maximize));
        stage.key(Key::Escape);
        assert_eq!(stage.app.state.tooltip(), None);
        assert_eq!(stage.focused_label().as_deref(), Some(LABELS.maximize), "focus stays");
        stage.key(Key::Tab);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Close), "the next one shows");
    }

    #[test]
    fn assistive_technology_gets_three_buttons_and_no_tooltip_node() {
        let mut stage = Stage::new(860.0, 640.0);
        stage.key(Key::Tab);
        stage.key(Key::Tab);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Minimize));
        let tree = stage.ctx.accessibility();
        let named = |label: &str| {
            let mut nodes = tree.nodes.iter().filter(|(_, n)| n.label() == Some(label));
            let node = nodes.next().map(|(id, n)| (*id, n.role()));
            assert!(nodes.next().is_none(), "{label} is named once");
            node
        };
        for label in [LABELS.minimize, LABELS.maximize, LABELS.close] {
            assert_eq!(named(label).map(|(_, role)| role), Some(Role::Button), "{label}");
        }
        assert!(tree.nodes.iter().all(|(_, n)| n.role() != Role::Tooltip));
        assert!(
            tree.nodes.iter().all(|(_, n)| n.value() != Some(LABELS.minimize)),
            "the tooltip's words are not offered as a value to set"
        );

        // A screen reader's default action presses the button.
        let (close, _) = named(LABELS.close).expect("close button");
        let request = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: close,
            data: None,
        };
        assert!(stage.ctx.accessibility_action(request));
        stage.frames(1);
        assert!(stage.app.actions.close);
    }

    #[test]
    fn icons_are_drawn_on_whole_pixels_at_every_display_scale() {
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            for maximized in [false, true] {
                let mut stage = Stage::at_scale(860.0, 640.0, scale);
                stage.ctx.set_window_maximized(maximized);
                stage.frames(2);
                let p = stage.app.theme.palette;
                // Minimize and maximize, inside the border and above the hairline: nothing but
                // the bar's fill and the ink, so no line lies between two pixels.
                let inset = if maximized { 0.0 } else { 1.0 };
                let x = ((860.0 - inset - 132.0 + 1.0) * scale).ceil() as u32..((860.0 - inset - 44.0 - 1.0) * scale) as u32;
                let y = ((inset + 2.0) * scale).ceil() as u32..((inset + 32.0) * scale) as u32;
                let mut inked = 0;
                for (x, y) in x.flat_map(|x| y.clone().map(move |y| (x, y))) {
                    let pixel = stage.pixel(x, y);
                    if pixel == rgb(p.secondary_text) {
                        inked += 1;
                    } else {
                        assert_eq!(pixel, rgb(p.rail), "a blurred pixel at ({x}, {y}), scale {scale}");
                    }
                }
                assert!(inked > 30, "both icons are drawn at scale {scale}: {inked} px");
            }
        }
    }

    #[test]
    fn focus_ring_of_cpui_never_shows_beside_a_button_at_any_display_scale() {
        // At 125% a button's edge used to fall between two pixels, and the box that cuts
        // CPUI's outer ring off let one column of it through.
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let mut stage = Stage::at_scale(860.0, 640.0, scale);
            let p = stage.app.theme.palette;
            let (inset, button, bar) = (scale.round() as u32, (44.0 * scale).round() as u32, (34.0 * scale).round() as u32);
            let width = (860.0 * scale).round() as u32;
            stage.key(Key::Tab);
            for from_right in [3, 2, 1] {
                stage.key(Key::Tab);
                stage.frames(2);
                let left = width - inset - from_right * button;
                let right = left + button;
                let rows = [inset + 2, inset + bar / 2, inset + bar - 3];
                for y in rows {
                    assert_eq!(stage.pixel(left + inset, y), ring_on_rail(&stage), "the ring inside, scale {scale}");
                    for x in [left - 1, left - 2, left - 3] {
                        assert_eq!(stage.pixel(x, y), rgb(p.rail), "ring left of button {from_right} at ({x}, {y}), scale {scale}");
                    }
                    if from_right > 1 {
                        for x in [right, right + 1, right + 2] {
                            assert_eq!(stage.pixel(x, y), rgb(p.rail), "ring right of button {from_right} at ({x}, {y}), scale {scale}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn window_that_is_not_active_shows_no_tooltip_and_keeps_the_focus() {
        let mut stage = Stage::new(860.0, 640.0);
        for _ in 0..3 {
            stage.key(Key::Tab);
        }
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Maximize));
        stage.ctx.set_window_focused(false);
        stage.frames(2);
        // CPUI's ring stays on the button, as it does on every other widget of the window.
        assert_eq!(stage.app.state.tooltip(), None, "no tooltip while another window has the keyboard");
        stage.ctx.set_window_focused(true);
        stage.frames(2);
        assert_eq!(stage.app.state.tooltip(), Some(TitleBarButton::Maximize), "and it is back with the window");
        assert_eq!(stage.focused_label().as_deref(), Some(LABELS.maximize), "focus never moved");
    }

    #[test]
    fn border_follows_the_corners_the_system_rounds() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        assert_eq!(stage.pixel(0, 0), rgb(p.border), "square: the line reaches the corner");
        stage.app.corner_radius = 8.0;
        stage.frames(2);
        assert_ne!(stage.pixel(0, 0), rgb(p.border), "round: the corner pixel is outside the line");
        assert_ne!(stage.pixel(859, 0), rgb(p.border));
        assert_ne!(stage.pixel(1, 1), rgb(p.rail), "and the bar's fill does not stick out of it");
        assert_eq!(stage.pixel(0, 300), rgb(p.border), "the sides are straight as before");
        assert_eq!(stage.pixel(400, 0), rgb(p.border));
        assert_eq!(stage.pixel(400, 10), rgb(p.rail));
        // Maximized, the system rounds nothing and there is no border to bend.
        stage.ctx.set_window_maximized(true);
        stage.frames(2);
        assert_eq!(stage.pixel(0, 0), rgb(p.rail));
    }

    /// Not a check: with `SEGAL_TITLE_BAR_DUMP` set, leaves pictures of the states to look at.
    #[test]
    fn dumps_states_when_asked() {
        for (scale, tag) in [(1.0, "100"), (1.25, "125"), (1.5, "150")] {
            let mut stage = Stage::at_scale(860.0, 640.0, scale);
            stage.app.corner_radius = 8.0;
            stage.frames(2);
            dump(&stage, &format!("normal-{tag}"));
            stage.ctx.set_window_maximized(true);
            stage.frames(2);
            dump(&stage, &format!("maximized-{tag}"));
        }
        let mut stage = Stage::new(860.0, 640.0);
        stage.ctx.input.pointer = Some(middle(TitleBarButton::Close));
        stage.frames(2);
        stage.wait(120);
        dump(&stage, "hover-close");
        stage.ctx.input.pointer = None;
        for _ in 0..3 {
            stage.key(Key::Tab);
        }
        dump(&stage, "keyboard-maximize");
        stage.ctx.set_window_focused(false);
        stage.frames(2);
        dump(&stage, "inactive");
    }

    #[test]
    fn maximized_window_has_no_border_and_buttons_reach_the_corner() {
        let mut stage = Stage::new(860.0, 640.0);
        let p = stage.app.theme.palette;
        stage.ctx.set_window_maximized(true);
        stage.frames(2);
        assert_eq!(stage.pixel(0, 300), rgb(p.canvas));
        stage.ctx.input.pointer = Some((859.0, 0.0));
        stage.frames(3);
        assert_eq!(stage.pixel(859, 0), rgb(p.danger), "the corner pixel is the close button");
    }
}
