//! The ten rules of color every theme keeps (`docs/design/components/segal-theme.md`), checked in
//! the presets and in the sweep of the user's own two colors. A test names the rule it checks;
//! a failure lists every theme and pair that falls short, not only the first.

use cpui::{Color, Theme};

use crate::color::{Oklch, Rgb, hue_apart, to_oklch};
use crate::themes::{PRESETS, ThemeColors, sample_themes};
use crate::tokens::{FOCUS_RING_ALPHA, KeptColors, SegalPalette, SegalScale, SegalTheme, Step, contrast_ratio, tint_over};
use crate::components::ReadoutTone;
use crate::widgets::{danger_theme, progress_fill};

/// The knob of CPUI's switch while it is off, white whatever the theme (`cpui` 0.2.0,
/// `paint.rs`). On, the knob takes `accent_foreground`.
const SWITCH_KNOB_OFF: Color = Color::hex(0xffffff);
/// How far CPUI moves the track of a switch that is off toward `muted_foreground` under the
/// pointer.
const SWITCH_TRACK_HOVER: f32 = 0.3;
/// How far CPUI moves the fill of an outline or ghost button toward its words while it is
/// pressed (`ui/button.rs`).
const OUTLINE_PRESS: f32 = 0.06;
/// How far CPUI moves the default button's fill toward its words under the pointer and pressed.
const SECONDARY_HOVER: f32 = 0.05;
const SECONDARY_PRESS: f32 = 0.1;

fn rgb(color: Color) -> Rgb {
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u8)
}

fn oklch(color: Color) -> Oklch {
    to_oklch(rgb(color))
}

fn opaque(color: Color) -> Color {
    color.alpha(1.0)
}

fn luminance(color: Color) -> f32 {
    // The contrast against black grows with the luminance alone.
    contrast_ratio(color, Color::hex(0x000000))
}

/// A theme the rules are checked in.
struct Case {
    name: String,
    colors: ThemeColors,
    theme: SegalTheme,
    preset: bool,
}

/// The presets, then the sweep of the user's own colors.
fn cases() -> Vec<Case> {
    let case = |name: String, colors: ThemeColors, preset: bool| Case { name, colors, theme: SegalTheme::from_colors(colors), preset };
    let presets = PRESETS.iter().map(|preset| case(preset.id.to_owned(), preset.colors, true));
    let sweep = sample_themes().into_iter().map(|colors| case(format!("{} {}", colors.base_hex(), colors.accent_hex()), colors, false));
    presets.chain(sweep).collect()
}

/// What a rule finds short.
#[derive(Default)]
struct Findings(Vec<String>);

impl Findings {
    fn expect(&mut self, holds: bool, what: impl FnOnce() -> String) {
        if !holds {
            self.0.push(what());
        }
    }

    fn reaches(&mut self, case: &str, what: &str, (ink, ground): (Color, Color), min: f32) {
        let ratio = contrast_ratio(ink, ground);
        self.expect(ratio >= min, || format!("{case}: {what} {ratio:.2}, short of {min}"));
    }

    fn assert_none(self) {
        let shown: Vec<&str> = self.0.iter().take(40).map(String::as_str).collect();
        assert!(self.0.is_empty(), "{} found:\n{}", self.0.len(), shown.join("\n"));
    }
}

/// Where a role of the palette takes its color from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Brand,
    Neutral,
    /// A color that keeps its meaning in every theme (`KeptColors`).
    Kept,
    /// Text on the brand fills: neutral 700, or darker in its hue where a theme's fills need it.
    OnPrimary,
}

/// Every role of the palette, with where it comes from. The pattern names every field, so a new
/// role does not compile until it is placed here.
fn roles(p: &SegalPalette) -> Vec<(&'static str, Color, Origin)> {
    use Origin::*;
    let SegalPalette {
        brand: _,
        neutral: _,
        canvas,
        rail,
        surface,
        surface_elevated,
        dialog,
        track,
        border,
        dialog_border,
        field_border,
        primary,
        primary_hover,
        primary_active,
        selected,
        on_primary,
        focus,
        text,
        secondary_text,
        description_text,
        state_active,
        state_warning,
        state_failed,
        danger,
        danger_active,
        on_danger,
        success,
        on_success,
        speaker_a,
        speaker_b,
        speaker_c,
        speaker_d,
        readout_rule,
        secondary_hover,
        highlight_tint,
        warning_tint,
        failed_tint,
        shadow,
        scrim,
        selection,
    } = *p;
    vec![
        ("canvas", canvas, Neutral),
        ("rail", rail, Neutral),
        ("surface", surface, Neutral),
        ("surface_elevated", surface_elevated, Neutral),
        ("dialog", dialog, Neutral),
        ("track", track, Neutral),
        ("border", border, Neutral),
        ("dialog_border", dialog_border, Neutral),
        ("field_border", field_border, Neutral),
        ("primary", primary, Brand),
        ("primary_hover", primary_hover, Brand),
        ("primary_active", primary_active, Brand),
        ("selected", selected, Brand),
        ("on_primary", on_primary, OnPrimary),
        ("focus", focus, Brand),
        ("text", text, Neutral),
        ("secondary_text", secondary_text, Neutral),
        ("description_text", description_text, Neutral),
        ("state_active", state_active, Brand),
        ("state_warning", state_warning, Kept),
        ("state_failed", state_failed, Kept),
        ("danger", danger, Kept),
        ("danger_active", danger_active, Kept),
        ("on_danger", on_danger, Neutral),
        ("success", success, Kept),
        ("on_success", on_success, Neutral),
        ("speaker_a", speaker_a, Kept),
        ("speaker_b", speaker_b, Kept),
        ("speaker_c", speaker_c, Kept),
        ("speaker_d", speaker_d, Kept),
        ("readout_rule", readout_rule, Brand),
        ("secondary_hover", secondary_hover, Neutral),
        ("highlight_tint", highlight_tint, Brand),
        ("warning_tint", warning_tint, Kept),
        ("failed_tint", failed_tint, Kept),
        ("shadow", shadow, Neutral),
        ("scrim", scrim, Neutral),
        ("selection", selection, Brand),
    ]
}

/// Every color of CPUI's theme. The pattern names every field, so a color CPUI adds does not
/// compile until it is given a role.
fn projected(t: &Theme) -> Vec<(&'static str, Color)> {
    let Theme {
        background,
        foreground,
        surface,
        muted,
        muted_foreground,
        border,
        border_strong,
        accent,
        accent_hover,
        accent_active,
        accent_foreground,
        secondary,
        secondary_foreground,
        danger,
        danger_hover,
        danger_active,
        danger_foreground,
        success,
        success_foreground,
        warning,
        warning_foreground,
        ring,
        shadow,
        scrim,
        tooltip,
        tooltip_foreground,
        selection,
        font_size: _,
        font_size_sm: _,
        font_size_heading: _,
        font_size_title: _,
        text_scale: _,
        radius_sm: _,
        radius: _,
        radius_lg: _,
        control_height_sm: _,
        control_height: _,
        control_height_lg: _,
        row_height: _,
        spacing: _,
        motion: _,
        disabled_opacity: _,
    } = *t;
    vec![
        ("background", background),
        ("foreground", foreground),
        ("surface", surface),
        ("muted", muted),
        ("muted_foreground", muted_foreground),
        ("border", border),
        ("border_strong", border_strong),
        ("accent", accent),
        ("accent_hover", accent_hover),
        ("accent_active", accent_active),
        ("accent_foreground", accent_foreground),
        ("secondary", secondary),
        ("secondary_foreground", secondary_foreground),
        ("danger", danger),
        ("danger_hover", danger_hover),
        ("danger_active", danger_active),
        ("danger_foreground", danger_foreground),
        ("success", success),
        ("success_foreground", success_foreground),
        ("warning", warning),
        ("warning_foreground", warning_foreground),
        ("ring", ring),
        ("shadow", shadow),
        ("scrim", scrim),
        ("tooltip", tooltip),
        ("tooltip_foreground", tooltip_foreground),
        ("selection", selection),
    ]
}

fn in_scale(scale: SegalScale, color: Color) -> bool {
    scale.steps().contains(&opaque(color))
}

/// Rule 3: ten steps from 50 to 900, the lightest first, in every theme.
#[test]
fn every_scale_has_ten_steps_from_light_to_dark() {
    let mut found = Findings::default();
    for case in cases() {
        let p = case.theme.palette;
        for (scale_name, scale) in [("brand", p.brand), ("neutral", p.neutral)] {
            let steps = scale.steps();
            for (at, pair) in steps.windows(2).enumerate() {
                let (lighter, darker) = (Step::ALL[at], Step::ALL[at + 1]);
                found.expect(oklch(pair[1]).lightness < oklch(pair[0]).lightness, || {
                    format!("{}: {scale_name} {} is not darker than {}", case.name, darker.number(), lighter.number())
                });
            }
        }
    }
    found.assert_none();
    // The default theme's brand colors stand where `DESIGN.md` names them.
    let p = SegalPalette::dark_studio();
    assert_eq!(p.neutral.get(Step::S700), ThemeColors::DEFAULT.base(), "Dark Plum");
    assert_eq!(p.brand.get(Step::S500), ThemeColors::DEFAULT.accent(), "Lilac");
    assert_eq!(p.neutral.get(Step::S50), Color::hex(0xfafafc), "Off-White");
    assert_eq!(Step::ALL.map(Step::number), [50, 100, 200, 300, 400, 500, 600, 700, 800, 900]);
}

/// Rule 3: no color is made on the spot. Every role is a step of a scale, drawn whole or at a
/// fixed alpha, or a color that keeps its meaning in every theme.
#[test]
fn every_role_is_a_step_of_a_scale_or_a_kept_color() {
    let mut found = Findings::default();
    for case in cases() {
        let p = case.theme.palette;
        let kept = [p.state_warning, p.state_failed, p.danger, p.danger_active, p.speaker_a, p.speaker_b, p.speaker_c, p.speaker_d];
        for (name, color, origin) in roles(&p) {
            let holds = match origin {
                Origin::Brand => in_scale(p.brand, color),
                Origin::Neutral => in_scale(p.neutral, color),
                Origin::Kept => kept.contains(&opaque(color)),
                Origin::OnPrimary => {
                    let (on, base) = (oklch(color), oklch(p.neutral.get(Step::S700)));
                    color == p.neutral.get(Step::S700)
                        || (on.lightness < base.lightness
                            && on.chroma <= base.chroma + 0.002
                            && (on.chroma <= 0.02 || hue_apart(on.hue, base.hue) <= 3.0))
                }
            };
            found.expect(holds, || format!("{}: {name} is not a {origin:?} color", case.name));
        }
        // The warning, failed and destructive colors are the same in every theme; a speaker's
        // color keeps its hue, and only its lightness moves.
        let same = KeptColors::DARK_STUDIO;
        let fixed = [p.state_warning, p.state_failed, p.danger, p.danger_active];
        found.expect(fixed == [same.state_warning, same.state_failed, same.danger, same.danger_active], || {
            format!("{}: a kept color moved", case.name)
        });
        for (speaker, default) in [p.speaker_a, p.speaker_b, p.speaker_c, p.speaker_d].into_iter().zip([
            same.speaker_a,
            same.speaker_b,
            same.speaker_c,
            same.speaker_d,
        ]) {
            found.expect(hue_apart(oklch(speaker).hue, oklch(default).hue) <= 3.0, || format!("{}: a speaker's hue", case.name));
        }
    }
    found.assert_none();
}

/// Rule 3: CPUI draws only the roles. Every color of the projection is one, the focus ring at its
/// fixed alpha.
#[test]
fn every_color_cpui_draws_is_a_role() {
    let mut found = Findings::default();
    for case in cases() {
        let p = case.theme.palette;
        let roles = roles(&p);
        for (name, color) in projected(&case.theme.to_cpui_theme()) {
            let holds = if name == "ring" {
                color == p.focus.alpha(FOCUS_RING_ALPHA)
            } else {
                roles.iter().any(|&(_, role, _)| role == color)
            };
            found.expect(holds, || format!("{}: CPUI's {name} is no role", case.name));
        }
    }
    found.assert_none();
}

/// Rules 1 and 5: one brand color, and it is the one that is clicked. In CPUI's theme only the
/// primary action's fills, the focus ring and the text selection take a step of the brand scale.
/// In the palette the brand also marks the selected page, the active state and its readout
/// (`DESIGN.md` "Colors"), which are not clicked; the list below is the whole of its uses.
#[test]
fn the_brand_color_is_one_and_it_is_the_one_clicked() {
    const CPUI_BRAND: [&str; 5] = ["accent", "accent_hover", "accent_active", "ring", "selection"];
    const PALETTE_BRAND: [&str; 9] =
        ["primary", "primary_hover", "primary_active", "selected", "focus", "state_active", "readout_rule", "highlight_tint", "selection"];
    let mut found = Findings::default();
    for case in cases() {
        let p = case.theme.palette;
        for (name, color) in projected(&case.theme.to_cpui_theme()) {
            let brand = in_scale(p.brand, color);
            found.expect(brand == CPUI_BRAND.contains(&name), || format!("{}: CPUI's {name} brand {brand}", case.name));
        }
        let brand_roles: Vec<&str> =
            roles(&p).into_iter().filter(|&(_, _, origin)| origin == Origin::Brand).map(|(name, ..)| name).collect();
        found.expect(brand_roles == PALETTE_BRAND, || format!("{}: the brand's roles {brand_roles:?}", case.name));
        if case.preset {
            // One hue: every step that has a hue has the accent's, and none is more vivid.
            let accent = oklch(case.colors.accent());
            for step in p.brand.steps().map(oklch) {
                found.expect(step.chroma <= accent.chroma + 0.002, || format!("{}: a brand step is more vivid", case.name));
                found.expect(step.chroma <= 0.02 || hue_apart(step.hue, accent.hue) <= 3.0, || {
                    format!("{}: a brand step's hue {:.0}", case.name, step.hue)
                });
            }
        }
    }
    found.assert_none();
}

/// Rule 2: 60-30-10. The grounds that cover most of a screen are quiet beside the accent, so the
/// accent stays the 10 that is seen. The shares themselves are measured on the screens
/// (`docs/design/components/segal-theme.md`).
#[test]
fn the_grounds_are_quiet_beside_the_accent() {
    let mut found = Findings::default();
    for case in cases().into_iter().filter(|case| case.preset) {
        let p = case.theme.palette;
        let accent = oklch(p.primary).chroma;
        for (name, ground) in [("canvas", p.canvas), ("rail", p.rail), ("surface", p.surface), ("surface_elevated", p.surface_elevated)] {
            let chroma = oklch(ground).chroma;
            found.expect(chroma <= accent / 2.0, || format!("{}: {name} chroma {chroma:.3} beside {accent:.3}", case.name));
        }
    }
    found.assert_none();
}

/// Rule 4: names say what a color is for. No role of the palette is named for how it looks.
#[test]
fn every_role_is_named_for_what_it_does() {
    const LOOKS: [&str; 16] = [
        "lilac", "plum", "white", "black", "red", "green", "blue", "amber", "purple", "violet", "pink", "grey", "gray", "salmon",
        "dark", "light",
    ];
    let names: Vec<&str> = roles(&SegalPalette::dark_studio()).into_iter().map(|(name, ..)| name).collect();
    for name in &names {
        for look in LOOKS {
            assert!(!name.split('_').any(|word| word == look), "{name} is named for its look");
        }
    }
    // The palette's fields are the roles above and the two scales.
    let source = include_str!("tokens.rs");
    let body = source.split("pub struct SegalPalette {").nth(1).and_then(|rest| rest.split("\n}").next()).expect("SegalPalette");
    let fields: Vec<&str> = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub ")?.split(':').next())
        .filter(|field| !["brand", "neutral"].contains(field))
        .collect();
    assert_eq!(fields, names);
}

/// Rule 6: every state has its own look. The primary fill lightens under the pointer and darkens
/// when pressed; the grounds, the raised fill (a toggle that is on) and the fill under the pointer
/// are four looks; the focus ring is not the fill. The danger colors of CPUI's theme are one
/// color on purpose: ASTAROT draws no filled danger button, and `widgets::danger_theme` and the
/// destructive confirmation give the buttons that remove something their own states.
#[test]
fn every_state_has_its_own_look() {
    let mut found = Findings::default();
    for case in cases() {
        let (p, t) = (case.theme.palette, case.theme.to_cpui_theme());
        let lighter = |what: &str, a: Color, b: Color| (luminance(a) > luminance(b), format!("{}: {what}", case.name));
        let danger = danger_theme(&t, &case.theme);
        let danger_pressed = danger.muted.mix(danger.foreground, OUTLINE_PRESS);
        for (holds, what) in [
            lighter("hover over the primary fill", t.accent_hover, t.accent),
            lighter("the primary fill over its pressed look", t.accent, t.accent_active),
            lighter("the surface over the canvas", t.surface, t.background),
            lighter("the raised fill over the surface", t.secondary, t.surface),
            lighter("the fill under the pointer over the raised fill", t.muted, t.secondary),
            // The danger button sinks under the pointer, as the destructive confirmation does, and
            // CPUI lightens it toward its words when it is pressed.
            lighter("the danger button at rest over its look under the pointer", t.surface, danger.muted),
            lighter("the danger button pressed over its look under the pointer", danger_pressed, danger.muted),
            lighter("the focus over the primary fill", p.focus, p.primary),
        ] {
            found.expect(holds, || what);
        }
        found.expect(t.danger == t.danger_hover && t.danger == t.danger_active, || format!("{}: the danger trio", case.name));
        // The destructive confirmation: at rest on the dialog, the surface under the pointer, the
        // canvas pressed.
        found.expect(p.dialog != p.surface && p.surface != p.canvas, || format!("{}: the confirmation's states", case.name));
        found.expect(t.disabled_opacity == 0.5, || format!("{}: disabled", case.name));
    }
    found.assert_none();
}

/// Rule 7: dark is not the light theme turned over. Every theme is dark; a layer nearer the user
/// is lighter, as light falls on it, and the shadow under it darker than every ground. The canvas
/// is not black, and the text of the presets is not pure white.
#[test]
fn every_theme_is_dark_and_its_layers_rise_toward_the_light() {
    let mut found = Findings::default();
    for case in cases() {
        let (p, t) = (case.theme.palette, case.theme.to_cpui_theme());
        found.expect(t.is_dark(), || format!("{}: not dark", case.name));
        let layers = [("rail", p.rail), ("canvas", p.canvas), ("surface", p.surface), ("raised", p.surface_elevated)];
        for pair in layers.windows(2) {
            found.expect(luminance(pair[1].1) > luminance(pair[0].1), || format!("{}: {} under {}", case.name, pair[1].0, pair[0].0));
        }
        found.expect(luminance(p.dialog) >= luminance(p.surface), || format!("{}: the dialog under the surface", case.name));
        found.expect(luminance(opaque(p.shadow)) < luminance(p.rail), || format!("{}: the shadow is not the darkest", case.name));
        found.expect(rgb(p.canvas) != [0, 0, 0], || format!("{}: a black canvas", case.name));
        if case.preset {
            found.expect(rgb(p.text) != [255, 255, 255], || format!("{}: pure white text", case.name));
        }
    }
    found.assert_none();
}

/// Rule 8: text reaches 4.5:1 on every ground CPUI and the kit draw it on.
///
/// One pair is left out on purpose: `muted_foreground` on `muted` (3.9:1 in the default theme).
/// CPUI draws it only for a menu item's description and shortcut and for a chosen value of a
/// combobox that takes several, which ASTAROT does not use; a fold and the sidebar scope `muted`
/// and `muted_foreground` to a pair that reaches it.
#[test]
fn text_reaches_4_5_on_every_ground_it_stands_on() {
    let mut found = Findings::default();
    for case in cases() {
        let (p, t) = (case.theme.palette, case.theme.to_cpui_theme());
        let name = case.name.as_str();
        let pressed = t.muted.mix(t.foreground, OUTLINE_PRESS);
        for (what, ground) in
            [("canvas", t.background), ("surface", t.surface), ("raised fill", t.secondary), ("hover", t.muted), ("pressed fill", pressed)]
        {
            found.reaches(name, &format!("text on the {what}"), (t.foreground, ground), 4.5);
        }
        for (what, ground) in [("canvas", t.background), ("surface", t.surface), ("raised fill", t.secondary), ("dialog", p.dialog)] {
            found.reaches(name, &format!("descriptions on the {what}"), (t.muted_foreground, ground), 4.5);
            found.reaches(name, &format!("errors on the {what}"), (t.danger, ground), 4.5);
        }
        for (what, strength) in [("rest", 0.0), ("hover", SECONDARY_HOVER), ("pressed", SECONDARY_PRESS)] {
            let fill = t.secondary.mix(t.secondary_foreground, strength);
            found.reaches(name, &format!("the raised fill's text at {what}"), (t.secondary_foreground, fill), 4.5);
        }
        found.reaches(name, "a tooltip", (t.tooltip_foreground, t.tooltip), 4.5);
        for (what, fill) in [("rest", t.accent), ("hover", t.accent_hover), ("pressed", t.accent_active)] {
            found.reaches(name, &format!("text on the primary fill at {what}"), (t.accent_foreground, fill), 4.5);
        }
        found.reaches(name, "the app's badge", (t.danger_foreground, t.danger), 4.5);
        found.reaches(name, "text on success", (t.success_foreground, t.success), 4.5);
        found.reaches(name, "text on warning", (t.warning_foreground, t.warning), 4.5);
        // The kit's own pairs: the sidebar, the dialog, the tinted readouts and the buttons that
        // remove something.
        for (what, ground) in [("the selected page", p.selected), ("the dialog", p.dialog)] {
            found.reaches(name, &format!("text on {what}"), (p.text, ground), 4.5);
            found.reaches(name, &format!("secondary text on {what}"), (p.secondary_text, ground), 4.5);
        }
        for (what, ink, tint) in [
            ("active", p.state_active, p.highlight_tint),
            ("warning", p.state_warning, p.warning_tint),
            ("failed", p.state_failed, p.failed_tint),
        ] {
            found.reaches(name, &format!("a {what} readout on its tint"), (ink, tint_over(tint, p.surface)), 4.5);
        }
        let danger = danger_theme(&t, &case.theme);
        let danger_pressed = danger.muted.mix(danger.foreground, OUTLINE_PRESS);
        for (what, ground) in [
            ("rest", danger.surface),
            ("hover", danger.muted),
            ("pressed", danger_pressed),
            ("confirm hover", p.surface),
            ("confirm press", p.canvas),
        ] {
            found.reaches(name, &format!("red words at {what}"), (danger.foreground, ground), 4.5);
        }
    }
    found.assert_none();
}

/// Rules 8 and 9: what tells a control's edge, its state or the focus reaches 3:1 on what is
/// beside it, so no state is told by a hue alone.
#[test]
fn edges_marks_and_the_focus_reach_3_on_what_is_beside_them() {
    let mut found = Findings::default();
    for case in cases() {
        let (p, t) = (case.theme.palette, case.theme.to_cpui_theme());
        let name = case.name.as_str();
        for (what, ground) in [("canvas", t.background), ("surface", t.surface), ("raised fill", t.secondary), ("rail", p.rail)] {
            found.reaches(name, &format!("a field's edge on the {what}"), (t.border, ground), 3.0);
            found.reaches(name, &format!("an outline's edge on the {what}"), (t.border_strong, ground), 3.0);
            found.reaches(name, &format!("the focus ring on the {what}"), (tint_over(t.ring, ground), ground), 3.0);
        }
        found.reaches(name, "a field's edge on the surface", (t.border, t.surface), 3.5);
        found.reaches(name, "the focus ring on the dialog", (tint_over(t.ring, p.dialog), p.dialog), 3.0);
        // A switch that is off: CPUI's white knob on the track, at rest and under the pointer.
        let hovered = t.border_strong.mix(t.muted_foreground, SWITCH_TRACK_HOVER);
        found.reaches(name, "an off switch's knob on its track", (SWITCH_KNOB_OFF, t.border_strong), 3.0);
        found.reaches(name, "an off switch's knob on its track under the pointer", (SWITCH_KNOB_OFF, hovered), 3.0);
        // A switch that is on: the knob in the accent's text color on the accent.
        found.reaches(name, "an on switch's knob on its track", (t.accent_foreground, t.accent), 3.0);
        found.reaches(name, "an on switch's knob on its track under the pointer", (t.accent_foreground, t.accent_hover), 3.0);
        found.reaches(name, "a check on the primary fill", (t.accent_foreground, t.accent), 3.0);
        for tone in [ReadoutTone::Info, ReadoutTone::Active, ReadoutTone::Warning, ReadoutTone::Failed] {
            found.reaches(name, &format!("a {tone:?} progress bar's value on its groove"), (progress_fill(&case.theme, tone), p.track), 3.0);
        }
    }
    found.assert_none();
}

/// Rule 10: the greys and the shadows carry the base color's hue. A neutral step that has a hue
/// has the base color's, the shadow and the scrim are its darkest step, not black, and the base
/// color of a preset leans toward its accent.
#[test]
fn the_greys_and_the_shadows_carry_the_base_hue() {
    let mut found = Findings::default();
    for case in cases() {
        let p = case.theme.palette;
        for (what, color) in [("shadow", p.shadow), ("scrim", p.scrim)] {
            found.expect(opaque(color) == p.neutral.get(Step::S900), || format!("{}: the {what} is not neutral 900", case.name));
        }
        if case.preset {
            let base = oklch(case.colors.base());
            for (at, step) in p.neutral.steps().map(oklch).into_iter().enumerate() {
                // The default theme's steps are the stylesheet's own, within 5 degrees.
                found.expect(step.chroma <= 0.02 || hue_apart(step.hue, base.hue) <= 6.0, || {
                    format!("{}: neutral {} hue {:.0} beside {:.0}", case.name, Step::ALL[at].number(), step.hue, base.hue)
                });
            }
            let accent = oklch(case.colors.accent());
            found.expect(base.chroma <= 0.02 || hue_apart(base.hue, accent.hue) <= 20.0, || {
                format!("{}: the base hue {:.0} is far from the accent's {:.0}", case.name, base.hue, accent.hue)
            });
        }
    }
    found.assert_none();
}

/// Rule 3 in the code: the kit's widgets draw roles and make no color of their own. Outside the
/// tokens, a color is blended only between two roles as a hover eases in.
#[test]
fn the_widgets_make_no_color_of_their_own() {
    for (file, source) in [
        ("components.rs", include_str!("components.rs")),
        ("widgets.rs", include_str!("widgets.rs")),
        ("title_bar.rs", include_str!("title_bar.rs")),
    ] {
        let source = source.replace("\r\n", "\n");
        let (code, _) = source.split_once("#[cfg(test)]\nmod tests").expect("test module");
        assert!(!code.contains("Color::hex("), "{file} writes a color of its own");
        for line in code.lines().filter(|line| line.contains(".mix(")) {
            assert!(line.contains("strength)"), "{file} mixes a color: {}", line.trim());
        }
    }
}
