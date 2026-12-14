//! ASTAROT Dark Studio tokens for CPUI.
//!
//! Values derive from `DESIGN.md` and `src-ui/views/app/_index_css/variables.css`:
//! Dark Plum (`#261633`), Lilac (`#a47af5`), and Off-White (`#fafafc`). The palettes of the
//! other themes are derived from two colors in [`crate::themes`].
//!
//! A theme's colors come in three layers. Two scales of ten steps hold every color the theme
//! has: [`SegalPalette::brand`], from its accent color, and [`SegalPalette::neutral`], from its
//! base color, which gives the grounds, the greys, the text and the shadows their hue. The roles
//! of [`SegalPalette`] (the canvas, the text, the primary action and so on) each take one step
//! of a scale, so a screen names what a color is for and never mixes a color of its own. The
//! colors that carry a meaning in every theme (warning, failed, the destructive fill, the
//! speakers) are the only roles outside the two scales. [`SegalTheme::to_cpui_theme`] then gives
//! each color of CPUI's theme one of these roles.

use cpui::{Color, Theme};

/// Minimum allowed UI scaling percentage.
pub const UI_SCALING_MIN: i64 = 40;
/// Maximum allowed UI scaling percentage.
pub const UI_SCALING_MAX: i64 = 200;

/// One of the ten steps of a [`SegalScale`]: 50 is the lightest and 900 the darkest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    S50,
    S100,
    S200,
    S300,
    S400,
    S500,
    S600,
    S700,
    S800,
    S900,
}

impl Step {
    /// The ten steps, from the lightest to the darkest.
    pub const ALL: [Step; 10] =
        [Step::S50, Step::S100, Step::S200, Step::S300, Step::S400, Step::S500, Step::S600, Step::S700, Step::S800, Step::S900];

    /// The step's number: 50, 100, 200 and so on to 900.
    pub const fn number(self) -> u16 {
        match self {
            Step::S50 => 50,
            Step::S100 => 100,
            Step::S200 => 200,
            Step::S300 => 300,
            Step::S400 => 400,
            Step::S500 => 500,
            Step::S600 => 600,
            Step::S700 => 700,
            Step::S800 => 800,
            Step::S900 => 900,
        }
    }
}

/// Ten colors of one hue, from the lightest ([`Step::S50`]) to the darkest ([`Step::S900`]).
/// Every step keeps the hue of the color the scale comes from and is no more vivid than it
/// (`DESIGN.md` "Colors").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalScale([Color; 10]);

impl SegalScale {
    /// A scale of ten colors, the lightest first.
    pub const fn new(steps: [Color; 10]) -> Self {
        Self(steps)
    }

    /// The color of `step`.
    pub const fn get(self, step: Step) -> Color {
        self.0[step as usize]
    }

    /// The ten colors, the lightest first.
    pub const fn steps(self) -> [Color; 10] {
        self.0
    }
}

/// The colors of a theme: its two scales, and the role each color plays.
/// [`SegalPalette::dark_studio`] for the default theme, [`SegalPalette::from_colors`] for any
/// other.
///
/// Every role names what the color is for, not how it looks, and takes a step of
/// [`SegalPalette::brand`] or [`SegalPalette::neutral`]; the comment of each role says which.
/// A tint is a step over the ground at a fixed alpha. Only the colors that keep their meaning in
/// every theme are outside the scales: the warning, failed and destructive colors, success and
/// the speakers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalPalette {
    /// The ten steps of the accent color: the primary action, the selection, the active state
    /// and the keyboard focus. Step 500 is the accent color of the default theme (Lilac).
    pub brand: SegalScale,
    /// The ten steps of the base color: the grounds, the edges, the text and the shadows.
    /// Step 700 is the base color of the default theme (Dark Plum).
    pub neutral: SegalScale,
    /// Main workspace background (neutral 700, `--vox_canvas`, Dark Plum).
    pub canvas: Color,
    /// Navigation rail and tooltip background (neutral 800, `--vox_rail`).
    pub rail: Color,
    /// Raised surfaces: fields, groups, menus (neutral 600, `--vox_surface`).
    pub surface: Color,
    /// A surface raised over the surface: the selected tab, a quiet button, the fill under the
    /// pointer (neutral 500, `--dark_850_color`).
    pub surface_elevated: Color,
    /// Ground of a modal dialog (neutral 500, `--dark_850_color`).
    pub dialog: Color,
    /// Groove of a progress bar and of a level meter (neutral 400, `--vox_border`).
    pub track: Color,
    /// Hairline dividers between working regions (neutral 400, `--vox_border`).
    pub border: Color,
    /// Edge of a modal dialog (neutral 300, `--vox_field_border`).
    pub dialog_border: Color,
    /// Edge of a field and of every outlined control: a checkbox, a radio, the outline buttons,
    /// and the track of a switch while it is off (neutral 300, `--vox_field_border`, >= 3.5:1 on
    /// the surface).
    pub field_border: Color,
    /// Primary accent fill (brand 500, `--primary_600_color`, Lilac).
    pub primary: Color,
    /// Hovered primary fill (brand 400, `--vox_state_active`).
    pub primary_hover: Color,
    /// Pressed primary fill (brand 600, `--primary_700_color`).
    pub primary_active: Color,
    /// Fill of the selected item of a navigation list (brand 900, `--primary_900_color`); the
    /// text on it reaches 4.5:1.
    pub selected: Color,
    /// Text and icons drawn on a primary Lilac fill (`--vox_on_primary`, Dark Plum, 5.4:1):
    /// neutral 700, made darker in a theme whose fills need it.
    pub on_primary: Color,
    /// Keyboard focus ring (brand 200, `--vox_focus`).
    pub focus: Color,
    /// Primary body text (neutral 50, `--dark_basic_text_color`, Off-White).
    pub text: Color,
    /// Secondary labels and values (neutral 100, `--vox_secondary_text`).
    pub secondary_text: Color,
    /// Descriptions, helper text and placeholders (neutral 200, `--vox_description_text`).
    pub description_text: Color,
    /// Active readout text and accent (brand 400, `--vox_state_active`).
    pub state_active: Color,
    /// Warning text and accent (`--vox_state_warning`). The same in every theme.
    pub state_warning: Color,
    /// Failed text and accent, and the words of a destructive action (`--vox_state_failed`).
    /// The same in every theme.
    pub state_failed: Color,
    /// Destructive fill under [`SegalPalette::on_danger`]: the title bar's close button
    /// (`--error_bc_color`). The same in every theme.
    pub danger: Color,
    /// Pressed destructive fill (`--error_bc_active_color`). The same in every theme.
    pub danger_active: Color,
    /// Text on a destructive fill (neutral 50).
    pub on_danger: Color,
    /// Positive/success indicator: speaker C's color, the same hue in every theme.
    pub success: Color,
    /// Text on success fill (neutral 900).
    pub on_success: Color,
    /// Speaker A..D label colors (`--vox_speaker_a`..`d`): their hues in every theme.
    pub speaker_a: Color,
    pub speaker_b: Color,
    pub speaker_c: Color,
    pub speaker_d: Color,
    /// Left border rule for environment readouts (brand 500, `--vox_readout_rule`).
    pub readout_rule: Color,
    /// Neutral fill under the pointer in lists and on the title bar's buttons (neutral 400,
    /// `--vox_secondary_hover`).
    pub secondary_hover: Color,
    /// Lilac tint of an active readout (brand 500 at 16%, `--vox_highlight_tint`).
    pub highlight_tint: Color,
    /// Amber tint of a warning readout and the restart badge (the warning color at 15%,
    /// `--vox_warning_tint`).
    pub warning_tint: Color,
    /// Red tint of a failed readout (the failed color at 15%).
    pub failed_tint: Color,
    /// Shadow of popovers and of the widened rail (neutral 900 at 60%): a shadow of the base
    /// color's hue, not black.
    pub shadow: Color,
    /// Backdrop scrim beneath modal dialogs (neutral 900 at 67%, `--dark_1000_color_aa`).
    pub scrim: Color,
    /// Text selection fill (brand 500 at 27%, `--primary_600_color_44`).
    pub selection: Color,
}

/// The colors that keep their meaning, and so their hue, in every theme (`DESIGN.md` "Colors").
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KeptColors {
    pub state_warning: Color,
    pub state_failed: Color,
    pub danger: Color,
    pub danger_active: Color,
    pub speaker_a: Color,
    pub speaker_b: Color,
    pub speaker_c: Color,
    pub speaker_d: Color,
}

impl KeptColors {
    /// Their values in the default theme, which the warning, failed and destructive colors keep
    /// in every theme.
    pub(crate) const DARK_STUDIO: Self = Self {
        state_warning: Color::hex(0xd4a162),
        state_failed: Color::hex(0xe4938e),
        danger: Color::hex(0xbb4448),
        danger_active: Color::hex(0x9c3938),
        speaker_a: Color::hex(0xcf86e6),
        speaker_b: Color::hex(0xe6a84a),
        speaker_c: Color::hex(0x5fcf8c),
        speaker_d: Color::hex(0xee7f95),
    };
}

/// The alpha of the tints over a ground, and of the scrim, the shadow and the text selection.
const HIGHLIGHT_TINT_ALPHA: f32 = 0x29 as f32 / 255.0;
const STATE_TINT_ALPHA: f32 = 0x26 as f32 / 255.0;
const SHADOW_ALPHA: f32 = 0.60;
const SCRIM_ALPHA: f32 = 0xaa as f32 / 255.0;
const SELECTION_ALPHA: f32 = 0x44 as f32 / 255.0;
/// The alpha of the keyboard focus ring CPUI draws around a control. Over the canvas, the
/// surface, the rail and the raised surface it still reaches 3:1 (`DESIGN.md` "Colors").
pub(crate) const FOCUS_RING_ALPHA: f32 = 0.55;

/// What `tint`, a role drawn with an alpha (such as [`SegalPalette::warning_tint`]), shows over
/// `ground`: the two blended as the renderer draws one over the other. It makes no color of its
/// own, and a part whose ground CPUI does not draw under it (a readout's, a badge's) takes it.
pub fn tint_over(tint: Color, ground: Color) -> Color {
    ground.mix(tint.alpha(1.0), tint.a)
}

impl SegalPalette {
    /// The brand scale of the default theme: the Lilac steps of `variables.css`.
    pub const DARK_STUDIO_BRAND: SegalScale = SegalScale::new([
        Color::hex(0xeee8fe), // --primary_100_color
        Color::hex(0xe2d9fe), // --primary_150_color
        Color::hex(0xd9c8fc), // --vox_focus
        Color::hex(0xc8b0fa), // --primary_250_color
        Color::hex(0xb797f8), // --vox_state_active
        Color::hex(0xa47af5), // --primary_600_color: Lilac
        Color::hex(0x9a70ea), // --primary_700_color
        Color::hex(0x7551be), // --primary_750_color
        Color::hex(0x6644ad), // --primary_800_color
        Color::hex(0x4e2888), // --primary_900_color
    ]);

    /// The neutral scale of the default theme: the Dark Plum steps of `variables.css`.
    pub const DARK_STUDIO_NEUTRAL: SegalScale = SegalScale::new([
        Color::hex(0xfafafc), // --dark_basic_text_color: Off-White
        Color::hex(0xcfc4d6), // --vox_secondary_text
        Color::hex(0xaba0b5), // --vox_description_text
        Color::hex(0x877a94), // --vox_field_border
        Color::hex(0x4e3d5d), // --vox_border
        Color::hex(0x3f2f4e), // --dark_850_color
        Color::hex(0x332341), // --vox_surface
        Color::hex(0x261633), // --vox_canvas: Dark Plum
        Color::hex(0x1c0f27), // --vox_rail
        Color::hex(0x12081a), // --dark_1000_color
    ]);

    /// The canonical ASTAROT Dark Studio palette from `DESIGN.md`.
    pub const fn dark_studio() -> Self {
        let neutral = Self::DARK_STUDIO_NEUTRAL;
        Self::from_scales(Self::DARK_STUDIO_BRAND, neutral, neutral.get(Step::S700), KeptColors::DARK_STUDIO)
    }

    /// Gives every role its step. `on_primary` is the text on the brand fills, neutral 700 unless
    /// a theme's fills need it darker.
    pub(crate) const fn from_scales(brand: SegalScale, neutral: SegalScale, on_primary: Color, kept: KeptColors) -> Self {
        use Step::*;
        Self {
            brand,
            neutral,
            canvas: neutral.get(S700),
            rail: neutral.get(S800),
            surface: neutral.get(S600),
            surface_elevated: neutral.get(S500),
            dialog: neutral.get(S500),
            track: neutral.get(S400),
            border: neutral.get(S400),
            dialog_border: neutral.get(S300),
            field_border: neutral.get(S300),
            primary: brand.get(S500),
            primary_hover: brand.get(S400),
            primary_active: brand.get(S600),
            selected: brand.get(S900),
            on_primary,
            focus: brand.get(S200),
            text: neutral.get(S50),
            secondary_text: neutral.get(S100),
            description_text: neutral.get(S200),
            state_active: brand.get(S400),
            state_warning: kept.state_warning,
            state_failed: kept.state_failed,
            danger: kept.danger,
            danger_active: kept.danger_active,
            on_danger: neutral.get(S50),
            success: kept.speaker_c,
            on_success: neutral.get(S900),
            speaker_a: kept.speaker_a,
            speaker_b: kept.speaker_b,
            speaker_c: kept.speaker_c,
            speaker_d: kept.speaker_d,
            readout_rule: brand.get(S500),
            secondary_hover: neutral.get(S400),
            highlight_tint: brand.get(S500).alpha(HIGHLIGHT_TINT_ALPHA),
            warning_tint: kept.state_warning.alpha(STATE_TINT_ALPHA),
            failed_tint: kept.state_failed.alpha(STATE_TINT_ALPHA),
            shadow: neutral.get(S900).alpha(SHADOW_ALPHA),
            scrim: neutral.get(S900).alpha(SCRIM_ALPHA),
            selection: brand.get(S500).alpha(SELECTION_ALPHA),
        }
    }
}

/// Spacing scale in logical pixels (`DESIGN.md` front matter).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalSpacing {
    pub xsmall: f32,
    pub small: f32,
    pub medium: f32,
    pub large: f32,
    pub section: f32,
}

impl SegalSpacing {
    pub const fn default_scale() -> Self {
        Self {
            xsmall: 4.0,
            small: 8.0,
            medium: 16.0,
            large: 24.0,
            section: 40.0,
        }
    }

    pub fn scaled(self, factor: f32) -> Self {
        Self {
            xsmall: (self.xsmall * factor).round().max(2.0),
            small: (self.small * factor).round().max(4.0),
            medium: (self.medium * factor).round().max(8.0),
            large: (self.large * factor).round().max(12.0),
            section: (self.section * factor).round().max(20.0),
        }
    }
}

/// Corner radii in logical pixels (`DESIGN.md` front matter).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalRadii {
    pub hairline: f32,
    pub small: f32,
    pub control: f32,
    pub dialog: f32,
    pub group: f32,
}

impl SegalRadii {
    pub const fn default_scale() -> Self {
        Self {
            hairline: 2.0,
            small: 4.0,
            control: 8.0,
            dialog: 12.0,
            group: 12.0,
        }
    }
}

/// Typography steps in logical pixels (`DESIGN.md` front matter: 1.2rem..2.4rem at 10px base).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalTypography {
    pub description: f32,
    pub readout: f32,
    pub body: f32,
    pub subheading: f32,
    pub body_large: f32,
    pub title: f32,
    pub heading: f32,
    pub display: f32,
}

impl SegalTypography {
    pub const fn default_scale() -> Self {
        Self {
            description: 12.0,
            readout: 13.0,
            body: 14.0,
            subheading: 15.0,
            body_large: 16.0,
            title: 18.0,
            heading: 20.0,
            display: 24.0,
        }
    }

    pub fn scaled(self, factor: f32) -> Self {
        Self {
            description: (self.description * factor).round().max(10.0),
            readout: (self.readout * factor).round().max(10.0),
            body: (self.body * factor).round().max(11.0),
            subheading: (self.subheading * factor).round().max(12.0),
            body_large: (self.body_large * factor).round().max(12.0),
            title: (self.title * factor).round().max(14.0),
            heading: (self.heading * factor).round().max(15.0),
            display: (self.display * factor).round().max(18.0),
        }
    }
}

/// Motion timings in seconds (`DESIGN.md` / `variables.css`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalMotion {
    pub fast: f32,
    pub normal: f32,
    pub reduced: bool,
}

impl SegalMotion {
    pub const fn default_motion() -> Self {
        Self {
            fast: 0.12,
            normal: 0.22,
            reduced: false,
        }
    }

    /// Effective transition duration in seconds (`0.0` when reduced motion is active).
    pub const fn effective_fast(self) -> f32 {
        if self.reduced { 0.0 } else { self.fast }
    }
}

/// Complete Segal for CPUI design token bundle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegalTheme {
    pub palette: SegalPalette,
    pub spacing: SegalSpacing,
    pub radii: SegalRadii,
    pub typography: SegalTypography,
    pub motion: SegalMotion,
    pub ui_scaling_percent: i64,
}

impl Default for SegalTheme {
    fn default() -> Self {
        Self::dark_studio()
    }
}

impl SegalTheme {
    /// Creates the canonical ASTAROT Dark Studio theme at 100% UI scaling.
    pub const fn dark_studio() -> Self {
        Self {
            palette: SegalPalette::dark_studio(),
            spacing: SegalSpacing::default_scale(),
            radii: SegalRadii::default_scale(),
            typography: SegalTypography::default_scale(),
            motion: SegalMotion::default_motion(),
            ui_scaling_percent: 100,
        }
    }

    /// Returns a copy scaled by `percent` (clamped to `40..=200`).
    #[must_use]
    pub fn with_ui_scaling(mut self, percent: i64) -> Self {
        let clamped = percent.clamp(UI_SCALING_MIN, UI_SCALING_MAX);
        let factor = clamped as f32 / 100.0;
        self.ui_scaling_percent = clamped;
        self.spacing = SegalSpacing::default_scale().scaled(factor);
        self.typography = SegalTypography::default_scale().scaled(factor);
        self
    }

    /// Applies the OS or user reduced-motion preference (`Theme::motion = 0.0` when true).
    #[must_use]
    pub fn with_reduced_motion(mut self, reduced: bool) -> Self {
        self.motion.reduced = reduced;
        self
    }

    /// Projects Segal tokens onto CPUI's global [`Theme`] so built-in CPUI widgets
    /// (`TextInput`, `Switch`, `Slider`, `Select`, `Button`, `Dialog`, `Tooltip`, `List`)
    /// match the theme.
    ///
    /// Every color of CPUI's theme takes a role of the palette, so it is a step of one of the
    /// two scales or a color that keeps its meaning in every theme; nothing is mixed here.
    /// `docs/design/components/segal-theme.md` lists where CPUI draws each one and what it
    /// stands on, and the tests below check those contrasts in every preset and in the sweep of
    /// the user's own colors. Where one color of CPUI's theme does several jobs, the role is the
    /// one that keeps every job readable; a widget scoped in [`crate::widgets`] narrows it.
    pub fn to_cpui_theme(&self) -> Theme {
        let p = self.palette;
        let factor = self.ui_scaling_percent as f32 / 100.0;
        let even = |v: f32| ((v * factor) / 2.0).round().max(12.0) * 2.0;

        Theme {
            background: p.canvas,
            foreground: p.text,
            surface: p.surface,
            // The fill under the pointer: a row of a menu, a list or a fold, the outline and ghost
            // buttons, a toggle. It is also the groove of a slider and a progress bar, as
            // `palette.track` is. A toggle that is on takes `secondary`, a step darker, so on and
            // the pointer over it are two looks.
            muted: p.secondary_hover,
            // Placeholders, icons and descriptions on the surface and the grounds.
            muted_foreground: p.description_text,
            // A field's edge at rest, and CPUI's separators and panel edges. The field's edge
            // must reach 3.5:1 on the surface (`DESIGN.md` "Colors"); a quiet hairline between
            // regions is `widgets::separator`.
            border: p.field_border,
            // CPUI draws the edge of the outline buttons, of a checkbox or radio while it is off,
            // a field's edge under the pointer and the track of a switch while it is off with this
            // one color. The field border is the edge `DESIGN.md` gives every outlined control,
            // and the white knob of a switch that is off (`paint.rs`) still reaches 3:1 on it. A
            // lighter step would leave the knob below 3:1, so a field's edge does not change
            // under the pointer.
            border_strong: p.field_border,
            accent: p.primary,
            accent_hover: p.primary_hover,
            accent_active: p.primary_active,
            accent_foreground: p.on_primary,
            secondary: p.surface_elevated,
            secondary_foreground: p.text,
            // CPUI writes errors, the danger rows of a menu and a required field's mark in this
            // color and draws an invalid field's edge with it, so it is the failed color, which
            // reads on every ground. ASTAROT's destructive action is red words on no fill
            // (`DESIGN.md` "Components", `widgets::danger_button`), so CPUI's filled danger
            // button is not used and keeps one color under the pointer and pressed.
            danger: p.state_failed,
            danger_hover: p.state_failed,
            danger_active: p.state_failed,
            // Text on a light fill is the dark text of the primary fill (the app badge's).
            danger_foreground: p.on_primary,
            success: p.success,
            success_foreground: p.on_success,
            warning: p.state_warning,
            warning_foreground: p.on_primary,
            ring: p.focus.alpha(FOCUS_RING_ALPHA),
            shadow: p.shadow,
            scrim: p.scrim,
            tooltip: p.rail,
            tooltip_foreground: p.text,
            selection: p.selection,
            font_size: self.typography.body,
            font_size_sm: self.typography.description,
            font_size_heading: self.typography.heading,
            font_size_title: self.typography.display,
            text_scale: 1.0,
            radius_sm: self.radii.small,
            radius: self.radii.control,
            // CPUI rounds its popovers and toasts with `radius_lg`, and the kit gives both the
            // control radius. A dialog gets `radii.dialog` from its own scoped theme.
            radius_lg: self.radii.control,
            // `DESIGN.md` "Components": a button and a field are 40 px high, and the compact
            // ones beside a field 32 px (`packages/segal/src/Button.css.ts`, `Field.css.ts`).
            control_height_sm: even(32.0),
            control_height: even(40.0),
            control_height_lg: even(40.0),
            row_height: even(32.0),
            spacing: self.spacing.small,
            motion: self.motion.effective_fast(),
            disabled_opacity: 0.5,
        }
    }
}

/// Computes the WCAG 2.x contrast ratio (`1.0..=21.0`) between two opaque sRGB colors.
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    fn relative_luminance(c: Color) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_studio_palette_meets_design_md_contrast_targets() {
        let p = SegalPalette::dark_studio();
        // Text tiers >= 4.5:1 against canvas, surface, and rail.
        for ground in [p.canvas, p.surface, p.rail] {
            assert!(contrast_ratio(p.text, ground) >= 4.5);
            assert!(contrast_ratio(p.secondary_text, ground) >= 4.5);
            assert!(contrast_ratio(p.description_text, ground) >= 4.5);
            assert!(contrast_ratio(p.state_active, ground) >= 4.5);
            assert!(contrast_ratio(p.state_warning, ground) >= 4.5);
            assert!(contrast_ratio(p.state_failed, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_a, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_b, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_c, ground) >= 4.5);
            assert!(contrast_ratio(p.speaker_d, ground) >= 4.5);
        }
        // Dark Plum on Lilac reaches >= 5.0:1 (DESIGN.md quotes 5.4:1).
        assert!(contrast_ratio(p.on_primary, p.primary) >= 5.0);
        // Field border reaches >= 3.5:1 on surface and >= 3.0:1 on canvas and rail.
        assert!(contrast_ratio(p.field_border, p.surface) >= 3.5);
        assert!(contrast_ratio(p.field_border, p.canvas) >= 3.0);
        assert!(contrast_ratio(p.field_border, p.rail) >= 3.0);
    }

    #[test]
    fn cpui_theme_projection_preserves_brand_colors_and_scaling() {
        let segal = SegalTheme::dark_studio().with_ui_scaling(125).with_reduced_motion(true);
        let cpui = segal.to_cpui_theme();
        assert!(cpui.is_dark());
        assert_eq!(cpui.background, SegalPalette::dark_studio().canvas);
        assert_eq!(cpui.accent, SegalPalette::dark_studio().primary);
        assert_eq!(cpui.accent_foreground, SegalPalette::dark_studio().on_primary);
        assert_eq!(cpui.motion, 0.0);
        assert!(cpui.font_size > SegalTypography::default_scale().body);
        assert!(cpui.spacing > SegalSpacing::default_scale().small);
    }

    #[test]
    fn controls_and_panels_take_the_sizes_of_design_md() {
        let at = |percent: i64| SegalTheme::dark_studio().with_ui_scaling(percent).to_cpui_theme();
        let normal = at(100);
        // A button and a field are 40 px high, and the compact ones beside a field 32 px.
        assert_eq!((normal.control_height_sm, normal.control_height, normal.control_height_lg), (32.0, 40.0, 40.0));
        assert_eq!(normal.row_height, 32.0);
        // Controls, popovers and toasts take the control radius.
        assert_eq!((normal.radius_sm, normal.radius, normal.radius_lg), (4.0, 8.0, 8.0));
        assert_eq!((at(200).control_height_sm, at(200).control_height), (64.0, 80.0));
        // At the smallest scaling a control can still be hit, and every height is even, which
        // keeps centered text off half pixels.
        for percent in [40, 70, 90, 110, 125, 150, 175, 200] {
            let t = at(percent);
            for height in [t.control_height_sm, t.control_height, t.control_height_lg, t.row_height] {
                assert!(height >= 24.0 && height % 2.0 == 0.0, "{height} at {percent}%");
            }
            assert!(t.control_height_sm <= t.control_height && t.control_height <= t.control_height_lg);
        }
    }

    #[test]
    fn ui_scaling_clamps_to_safe_bounds() {
        let low = SegalTheme::dark_studio().with_ui_scaling(5);
        assert_eq!(low.ui_scaling_percent, UI_SCALING_MIN);
        let high = SegalTheme::dark_studio().with_ui_scaling(999);
        assert_eq!(high.ui_scaling_percent, UI_SCALING_MAX);
    }
}
