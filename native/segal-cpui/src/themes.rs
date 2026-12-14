//! The app's themes: a few presets and the user's own, each made of two colors.
//!
//! A port of `src-ui/logics/theme/themes.ts` and `palette.ts`, so a saved `THEME` setting gives
//! the same colors here as in the shipping UI. The base color gives the grounds, the greys and
//! the text their hue; the accent color gives the primary actions, the selection, the active
//! state and the keyboard focus theirs. Every derived step keeps the lightness it has in the
//! default theme (`DESIGN.md` "Colors"), so a theme changes hues, never what is light or dark: no
//! theme is a light one. A step that misses a contrast `DESIGN.md` asks for is then made lighter
//! or darker within its hue until it reaches it. Warning, failed and the destructive fills keep
//! their colors in every theme: they carry a meaning, not the theme's look.
//!
//! The tokens keep the names of the CSS variables in
//! `src-ui/views/app/_index_css/variables.css`. `tests/data/theme_tokens.txt` holds what the
//! TypeScript code derives (its `themes.test.ts` writes and checks the file), and the tests here
//! compare against it.

use cpui::Color;

use crate::color::{
    Oklch, Rgb, contrast, from_oklch, from_oklch_keeping_hue, from_u32, luminance, parse_hex, to_oklch, to_u32,
};
use crate::tokens::{KeptColors, SegalPalette, SegalScale, SegalTheme};

/// The preset name of the user's own two colors.
pub const CUSTOM_PRESET: &str = "custom";
/// The preset a new installation starts with: Dark Plum and Lilac.
pub const DEFAULT_PRESET: &str = "dark_plum";

/// The two colors a theme is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    base: Rgb,
    accent: Rgb,
}

impl ThemeColors {
    /// The brand colors the default palette is derived from (`DESIGN.md` "Colors").
    pub const DEFAULT: Self = Self::from_rgb(0x261633, 0xa47af5);

    /// Two colors as `0xrrggbb`.
    pub const fn from_rgb(base: u32, accent: u32) -> Self {
        Self { base: from_u32(base), accent: from_u32(accent) }
    }

    /// Two colors as `#rrggbb`, in either case; `None` when either is anything else.
    pub fn from_hex(base: &str, accent: &str) -> Option<Self> {
        Some(Self { base: parse_hex(base)?, accent: parse_hex(accent)? })
    }

    /// The colors of the theme a saved `THEME` setting names: its preset and the user's own two
    /// colors. A preset this version does not know (one a newer version saved) is the default,
    /// and so is a setting whose own colors are not `#rrggbb`, whichever preset it names.
    pub fn for_setting(preset: &str, custom_base: &str, custom_accent: &str) -> Self {
        let Some(custom) = Self::from_hex(custom_base, custom_accent) else {
            return Self::DEFAULT;
        };
        if preset == CUSTOM_PRESET {
            return custom;
        }
        PRESETS.iter().find(|known| known.id == preset).map_or(Self::DEFAULT, |known| known.colors)
    }

    /// The color of the grounds, the greys and the text.
    pub const fn base(self) -> Color {
        Color::hex(to_u32(self.base))
    }

    /// The color of the primary actions, the selection, the active state and the focus.
    pub const fn accent(self) -> Color {
        Color::hex(to_u32(self.accent))
    }

    /// The base color as the setting saves it: `#rrggbb` in lower case.
    pub fn base_hex(self) -> String {
        format!("#{:06x}", to_u32(self.base))
    }

    /// The accent color as the setting saves it: `#rrggbb` in lower case.
    pub fn accent_hex(self) -> String {
        format!("#{:06x}", to_u32(self.accent))
    }
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A theme the app offers by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePreset {
    /// The name the `THEME` setting saves.
    pub id: &'static str,
    pub colors: ThemeColors,
}

/// The presets, in the order the settings show them. The default first.
pub const PRESETS: [ThemePreset; 6] = [
    ThemePreset { id: DEFAULT_PRESET, colors: ThemeColors::DEFAULT },
    ThemePreset { id: "midnight", colors: ThemeColors::from_rgb(0x14203a, 0x6ea8fe) },
    ThemePreset { id: "lagoon", colors: ThemeColors::from_rgb(0x10272b, 0x3fc8c2) },
    ThemePreset { id: "forest", colors: ThemeColors::from_rgb(0x15261c, 0x62c98c) },
    ThemePreset { id: "rose", colors: ThemeColors::from_rgb(0x2a1523, 0xec7fc0) },
    ThemePreset { id: "graphite", colors: ThemeColors::from_rgb(0x1f1f22, 0x9aa8f0) },
];

/// Where a token's color comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// From the base color: the grounds, the greys and the text.
    Base,
    /// From the accent color.
    Accent,
    /// Its own hue in every theme; only its lightness may move, so it stays readable on the
    /// theme's grounds: the log's sent and received colors and the four speakers' colors.
    Kept,
}

/// The color tokens a theme sets, with their values in the default theme: `KEPT_HUE_TOKENS` of
/// `themes.ts`, then `DERIVED_TOKENS` of `palette.ts`, in their order. The last two digits of an
/// eight-digit value are its alpha, which a theme leaves as it is.
#[rustfmt::skip]
const TOKENS: &[(&str, u32, Option<u8>, Source)] = &[
    ("--sent_400_color", 0x6197b4, None, Source::Kept),
    ("--received_300_color", 0xc084cc, None, Source::Kept),
    ("--vox_speaker_a", 0xcf86e6, None, Source::Kept),
    ("--vox_speaker_b", 0xe6a84a, None, Source::Kept),
    ("--vox_speaker_c", 0x5fcf8c, None, Source::Kept),
    ("--vox_speaker_d", 0xee7f95, None, Source::Kept),
    ("--primary_100_color", 0xeee8fe, None, Source::Accent),
    ("--primary_150_color", 0xe2d9fe, None, Source::Accent),
    ("--primary_200_color", 0xd9c8fc, None, Source::Accent),
    ("--primary_250_color", 0xc8b0fa, None, Source::Accent),
    ("--primary_300_color", 0xb797f8, None, Source::Accent),
    ("--primary_350_color", 0xad88f6, None, Source::Accent),
    ("--primary_400_color", 0xa47af5, None, Source::Accent),
    ("--primary_450_color", 0xac85f6, None, Source::Accent),
    ("--primary_500_color", 0xb08bf6, None, Source::Accent),
    ("--primary_550_color", 0xb897f7, None, Source::Accent),
    ("--primary_600_color", 0xa47af5, None, Source::Accent),
    ("--primary_650_color", 0x9f75ef, None, Source::Accent),
    ("--primary_700_color", 0x9a70ea, None, Source::Accent),
    ("--primary_750_color", 0x7551be, None, Source::Accent),
    ("--primary_800_color", 0x6644ad, None, Source::Accent),
    ("--primary_900_color", 0x4e2888, None, Source::Accent),
    ("--primary_600_color_44", 0xa47af5, Some(0x44), Source::Accent),
    ("--vox_on_primary", 0x261633, None, Source::Base),
    ("--vox_focus", 0xd9c8fc, None, Source::Accent),
    ("--dark_basic_text_color", 0xfafafc, None, Source::Base),
    ("--dark_100_color", 0xfafafc, None, Source::Base),
    ("--dark_200_color", 0xeeebf1, None, Source::Base),
    ("--dark_300_color", 0xe0dbe6, None, Source::Base),
    ("--dark_350_color", 0xdad4e2, None, Source::Base),
    ("--dark_400_color", 0xd4ccdc, None, Source::Base),
    ("--dark_450_color", 0xcfc4d6, None, Source::Base),
    ("--dark_500_color", 0xbcb2c6, None, Source::Base),
    ("--dark_550_color", 0xaba0b5, None, Source::Base),
    ("--dark_600_color", 0x988ba5, None, Source::Base),
    ("--dark_650_color", 0x787081, None, Source::Base),
    ("--dark_700_color", 0x746284, None, Source::Base),
    ("--dark_725_color", 0x6a597b, None, Source::Base),
    ("--dark_750_color", 0x614f70, None, Source::Base),
    ("--dark_775_color", 0x584767, None, Source::Base),
    ("--dark_800_color", 0x4e3d5d, None, Source::Base),
    ("--dark_825_color", 0x463655, None, Source::Base),
    ("--dark_850_color", 0x3f2f4e, None, Source::Base),
    ("--dark_863_color", 0x3b2b49, None, Source::Base),
    ("--dark_875_color", 0x382745, None, Source::Base),
    ("--dark_888_color", 0x332341, None, Source::Base),
    ("--dark_900_color", 0x2f1f3c, None, Source::Base),
    ("--dark_925_color", 0x261633, None, Source::Base),
    ("--dark_950_color", 0x1c0f27, None, Source::Base),
    ("--dark_975_color", 0x170b20, None, Source::Base),
    ("--dark_1000_color", 0x12081a, None, Source::Base),
    ("--dark_550_color_22", 0xaba0b5, Some(0x22), Source::Base),
    ("--dark_825_color_cc", 0x463655, Some(0xcc), Source::Base),
    ("--dark_1000_color_66", 0x12081a, Some(0x66), Source::Base),
    ("--dark_1000_color_aa", 0x12081a, Some(0xaa), Source::Base),
    ("--dark_1000_color_dd", 0x12081a, Some(0xdd), Source::Base),
    ("--vox_canvas", 0x261633, None, Source::Base),
    ("--vox_rail", 0x1c0f27, None, Source::Base),
    ("--vox_surface", 0x332341, None, Source::Base),
    ("--vox_border", 0x4e3d5d, None, Source::Base),
    ("--vox_field_border", 0x877a94, None, Source::Base),
    ("--vox_secondary_text", 0xcfc4d6, None, Source::Base),
    ("--vox_description_text", 0xaba0b5, None, Source::Base),
    ("--vox_state_active", 0xb797f8, None, Source::Accent),
    ("--vox_readout_rule", 0xa47af5, None, Source::Accent),
    ("--vox_highlight_tint", 0xa47af5, Some(0x29), Source::Accent),
];

/// A contrast `DESIGN.md` "Colors" asks for: the token moved and the grounds it must stand out
/// from.
struct ContrastRule {
    adjust: &'static str,
    against: &'static [&'static str],
    min: f64,
}

const GROUNDS: &[&str] = &["--vox_canvas", "--vox_surface", "--vox_rail"];
const TEXTS: &[&str] = &["--dark_basic_text_color", "--dark_100_color"];

/// The contrasts every theme reaches (`CONTRAST_RULES` of `themes.ts`). The order matters: the
/// text is settled before the deep fills that carry it.
#[rustfmt::skip]
const CONTRAST_RULES: &[ContrastRule] = &[
    ContrastRule { adjust: "--dark_basic_text_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--dark_100_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_secondary_text", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_description_text", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_state_active", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--sent_400_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--received_300_color", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_a", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_b", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_c", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--vox_speaker_d", against: GROUNDS, min: 4.5 },
    ContrastRule { adjust: "--primary_600_color", against: &["--vox_surface"], min: 4.5 },
    ContrastRule {
        adjust: "--vox_on_primary",
        against: &["--primary_450_color", "--primary_500_color", "--primary_550_color", "--primary_600_color",
            "--primary_650_color", "--primary_700_color"],
        min: 4.5,
    },
    ContrastRule { adjust: "--primary_750_color", against: TEXTS, min: 4.5 },
    ContrastRule { adjust: "--primary_800_color", against: TEXTS, min: 4.5 },
    ContrastRule { adjust: "--primary_900_color", against: TEXTS, min: 4.5 },
    ContrastRule { adjust: "--vox_field_border", against: &["--vox_surface"], min: 3.5 },
    ContrastRule {
        adjust: "--vox_field_border",
        against: &["--vox_canvas", "--vox_surface", "--vox_rail", "--dark_875_color", "--dark_850_color",
            "--dark_925_color"],
        min: 3.0,
    },
    ContrastRule { adjust: "--vox_focus", against: GROUNDS, min: 3.0 },
];

/// The colors of every token of one theme, in the order of [`TOKENS`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct ThemeTokens(Vec<Rgb>);

impl ThemeTokens {
    /// The default theme: the stylesheet's values as they are.
    fn stylesheet() -> Self {
        Self(TOKENS.iter().map(|&(_, value, _, _)| from_u32(value)).collect())
    }

    /// The tokens of a theme. The default theme's two colors give the stylesheet's values, which
    /// are the brand's own and are not derived again.
    fn of(colors: ThemeColors) -> Self {
        if colors == ThemeColors::DEFAULT { Self::stylesheet() } else { Self::derived(colors) }
    }

    /// Every token derived from a theme's two colors, its contrasts reached.
    fn derived(colors: ThemeColors) -> Self {
        let mut tokens = Self::moved_to(colors);
        for rule in CONTRAST_RULES {
            tokens.reach(rule);
        }
        tokens
    }

    /// Every token moved to a theme's two colors, before its contrasts are reached.
    fn moved_to(colors: ThemeColors) -> Self {
        let mut tokens = Self(TOKENS.iter().map(|&(_, value, _, source)| derive(from_u32(value), source, colors)).collect());
        // Text on a fill is the canvas, as Dark Plum is on Lilac.
        let canvas = tokens.rgb("--vox_canvas");
        tokens.0[index("--vox_on_primary")] = canvas;
        tokens
    }

    fn rgb(&self, token: &str) -> Rgb {
        self.0[index(token)]
    }

    /// A token's color, with the alpha its default value carries.
    fn color(&self, token: &str) -> Color {
        let at = index(token);
        let color = Color::hex(to_u32(self.0[at]));
        match TOKENS[at].2 {
            Some(alpha) => color.alpha(f32::from(alpha) / 255.0),
            None => color,
        }
    }

    /// Lighter or darker within its hue until the token reaches the contrast against every
    /// ground: away from the grounds, which in every theme are darker than what stands on them
    /// except for the dark text on a fill.
    fn reach(&mut self, rule: &ContrastRule) {
        let at = index(rule.adjust);
        let against: Vec<Rgb> = rule.against.iter().map(|token| self.rgb(token)).collect();
        let highest = against.iter().map(|&ground| luminance(ground)).fold(f64::NEG_INFINITY, f64::max);
        let direction = if luminance(self.0[at]) >= highest { 1.0 } else { -1.0 };
        let start = to_oklch(self.0[at]);
        let mut color = self.0[at];
        let mut step = 1;
        while step <= 200 && against.iter().any(|&ground| contrast(color, ground) < rule.min) {
            color = from_oklch(Oklch { lightness: start.lightness + direction * f64::from(step) * 0.005, ..start });
            step += 1;
        }
        self.0[at] = color;
    }
}

fn index(token: &str) -> usize {
    TOKENS.iter().position(|&(name, ..)| name == token).unwrap_or_else(|| panic!("{token} is not a theme token"))
}

/// A step of the default palette moved to another color: the same lightness, the new hue, and
/// the chroma in the same proportion to the new color's as the step's is to its brand color's.
fn derive(value: Rgb, source: Source, colors: ThemeColors) -> Rgb {
    let (from, to) = match source {
        Source::Base => (ThemeColors::DEFAULT.base, colors.base),
        Source::Accent => (ThemeColors::DEFAULT.accent, colors.accent),
        Source::Kept => return value,
    };
    let (step, from, to) = (to_oklch(value), to_oklch(from), to_oklch(to));
    // Both brand colors have a chroma above 0.
    let share = (step.chroma / from.chroma).min(1.0);
    from_oklch_keeping_hue(Oklch { lightness: step.lightness, chroma: share * to.chroma, hue: to.hue })
}

impl SegalPalette {
    /// The palette of a theme's two colors. The default theme's colors give
    /// [`SegalPalette::dark_studio`].
    pub fn from_colors(colors: ThemeColors) -> Self {
        Self::from_tokens(&ThemeTokens::of(colors))
    }

    fn from_tokens(tokens: &ThemeTokens) -> Self {
        let scale = |names: [&str; 10]| SegalScale::new(names.map(|token| tokens.color(token)));
        let brand = scale(BRAND_STEPS);
        let neutral = scale(NEUTRAL_STEPS);
        let kept = KeptColors {
            speaker_a: tokens.color("--vox_speaker_a"),
            speaker_b: tokens.color("--vox_speaker_b"),
            speaker_c: tokens.color("--vox_speaker_c"),
            speaker_d: tokens.color("--vox_speaker_d"),
            // Warning, failed and the destructive fills are the same in every theme.
            ..KeptColors::DARK_STUDIO
        };
        Self::from_scales(brand, neutral, tokens.color("--vox_on_primary"), kept)
    }
}

/// The tokens the ten steps of the brand scale take, the lightest first. Each is a step the
/// shipping UI derives from the accent color, its contrasts reached ([`CONTRAST_RULES`]).
const BRAND_STEPS: [&str; 10] = [
    "--primary_100_color",
    "--primary_150_color",
    "--vox_focus",
    "--primary_250_color",
    "--vox_state_active",
    "--primary_600_color",
    "--primary_700_color",
    "--primary_750_color",
    "--primary_800_color",
    "--primary_900_color",
];

/// The tokens the ten steps of the neutral scale take, the lightest first, from the base color.
const NEUTRAL_STEPS: [&str; 10] = [
    "--dark_basic_text_color",
    "--vox_secondary_text",
    "--vox_description_text",
    "--vox_field_border",
    "--vox_border",
    "--dark_850_color",
    "--vox_surface",
    "--vox_canvas",
    "--vox_rail",
    "--dark_1000_color",
];

impl SegalTheme {
    /// The theme of two colors at 100% UI scaling.
    pub fn from_colors(colors: ThemeColors) -> Self {
        Self { palette: SegalPalette::from_colors(colors), ..Self::dark_studio() }
    }

    /// The theme a saved `THEME` setting names, at 100% UI scaling; see
    /// [`ThemeColors::for_setting`].
    pub fn for_setting(preset: &str, custom_base: &str, custom_accent: &str) -> Self {
        Self::from_colors(ThemeColors::for_setting(preset, custom_base, custom_accent))
    }
}

/// The colors of the Vitest sweep (`themes.test.ts`): greys, the corners of the sRGB cube and
/// eight hues at three lightnesses.
#[cfg(test)]
pub(crate) fn sample_seeds() -> Vec<Rgb> {
    let mut seeds: Vec<Rgb> =
        [0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x00ffff, 0xff00ff, 0x808080].map(from_u32).to_vec();
    for hue in (0..360).step_by(45) {
        for lightness in [0.2, 0.5, 0.85] {
            seeds.push(from_oklch(Oklch { lightness, chroma: 0.2, hue: f64::from(hue) }));
        }
    }
    seeds
}

/// Every pair of [`sample_seeds`] as a theme: the sweep of the user's own colors.
#[cfg(test)]
pub(crate) fn sample_themes() -> Vec<ThemeColors> {
    let seeds = sample_seeds();
    seeds.iter().flat_map(|&base| seeds.iter().map(move |&accent| ThemeColors { base, accent })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::hue_apart;
    use crate::tokens::{SegalMotion, SegalSpacing, SegalTypography, contrast_ratio};

    /// What `src-ui/logics/theme` derives, written by its `themes.test.ts`.
    const FROM_TYPESCRIPT: &str = include_str!("../tests/data/theme_tokens.txt");

    fn lines(kind: &str) -> Vec<Vec<&'static str>> {
        FROM_TYPESCRIPT
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>())
            .filter(|words| words.first() == Some(&kind))
            .collect()
    }

    fn hex(rgb: Rgb, alpha: Option<u8>) -> String {
        let alpha = alpha.map(|alpha| format!("{alpha:02x}")).unwrap_or_default();
        format!("#{:06x}{alpha}", to_u32(rgb))
    }

    fn colors(base: &str, accent: &str) -> ThemeColors {
        ThemeColors::from_hex(base, accent).unwrap_or_else(|| panic!("{base} {accent}"))
    }

    fn seeds() -> Vec<Rgb> {
        sample_seeds()
    }

    fn sweep() -> Vec<ThemeColors> {
        sample_themes()
    }

    /// The contrasts of the palette that `DESIGN.md` "Colors" asks for: those of
    /// `dark_studio_palette_meets_design_md_contrast_targets`, and the rest of the ones a theme
    /// reaches.
    fn assert_design_md_contrasts(p: &SegalPalette, theme: &str) {
        let reaches = |a: Color, b: Color, min: f32, what: &str| {
            assert!(contrast_ratio(a, b) >= min, "{theme}: {what} {:.2}", contrast_ratio(a, b));
        };
        for ground in [p.canvas, p.surface, p.rail] {
            reaches(p.text, ground, 4.5, "text");
            reaches(p.secondary_text, ground, 4.5, "secondary text");
            reaches(p.description_text, ground, 4.5, "description text");
            reaches(p.state_active, ground, 4.5, "active");
            reaches(p.state_warning, ground, 4.5, "warning");
            reaches(p.state_failed, ground, 4.5, "failed");
            reaches(p.speaker_a, ground, 4.5, "speaker a");
            reaches(p.speaker_b, ground, 4.5, "speaker b");
            reaches(p.speaker_c, ground, 4.5, "speaker c");
            reaches(p.speaker_d, ground, 4.5, "speaker d");
            reaches(p.field_border, ground, 3.0, "field border");
            reaches(p.focus, ground, 3.0, "focus");
        }
        reaches(p.primary, p.surface, 4.5, "primary on the surface");
        for fill in [p.primary, p.primary_hover, p.primary_active] {
            reaches(p.on_primary, fill, 4.5, "text on a primary fill");
        }
        reaches(p.field_border, p.surface, 3.5, "field border on the surface");
        reaches(p.field_border, p.surface_elevated, 3.0, "field border on a switch's track");
    }

    #[test]
    fn the_presets_and_the_default_values_are_the_shipping_uis() {
        let expected = lines("preset");
        assert_eq!(PRESETS.len(), expected.len());
        for (preset, expected) in PRESETS.iter().zip(&expected) {
            assert_eq!(preset.id, expected[1]);
            assert_eq!(preset.colors, colors(expected[2], expected[3]), "{}", preset.id);
        }
        assert_eq!(PRESETS[0].id, DEFAULT_PRESET);
        assert_eq!(PRESETS[0].colors, ThemeColors::DEFAULT);

        let table = lines("table");
        assert_eq!(TOKENS.len(), table.len());
        for (&(name, value, alpha, source), expected) in TOKENS.iter().zip(&table) {
            assert_eq!(name, expected[1]);
            assert_eq!(hex(from_u32(value), alpha), expected[2], "{name}");
            let source = match source {
                Source::Base => "base",
                Source::Accent => "accent",
                Source::Kept => "kept",
            };
            assert_eq!(source, expected[3], "{name}");
        }
    }

    #[test]
    fn every_token_of_the_presets_and_of_sample_colors_is_what_the_shipping_ui_derives() {
        let mut themes = 0;
        let mut current: Option<(String, ThemeTokens)> = None;
        let mut at = 0;
        for words in FROM_TYPESCRIPT.lines().map(|line| line.split_whitespace().collect::<Vec<_>>()) {
            match words.as_slice() {
                ["theme", base, accent] => {
                    assert!(current.is_none() || at == TOKENS.len(), "a theme of the file is short of tokens");
                    current = Some((format!("{base} {accent}"), ThemeTokens::derived(colors(base, accent))));
                    themes += 1;
                    at = 0;
                }
                ["token", name, value] => {
                    let (theme, tokens) = current.as_ref().expect("a token follows its theme");
                    assert_eq!(TOKENS[at].0, *name, "{theme}");
                    assert_eq!(hex(tokens.0[at], TOKENS[at].2), *value, "{theme}: {name}");
                    at += 1;
                }
                _ => {}
            }
        }
        assert_eq!(at, TOKENS.len());
        // The six presets and eight pairs of the user's own colors.
        assert_eq!(themes, 14);
    }

    #[test]
    fn the_sweep_of_the_users_own_colors_is_what_the_shipping_ui_derives() {
        let expected: Vec<Rgb> = lines("seed").iter().map(|words| parse_hex(words[1]).unwrap()).collect();
        assert_eq!(seeds(), expected);
        // FNV-1a, 32 bits, over the tokens of every pair of seeds, as the generator computes it.
        let mut hash: u32 = 0x811c_9dc5;
        for theme in sweep() {
            let tokens = ThemeTokens::derived(theme);
            for (at, &(_, _, alpha, _)) in TOKENS.iter().enumerate() {
                for byte in hex(tokens.0[at], alpha).bytes() {
                    hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
                }
            }
        }
        assert_eq!(format!("{hash:08x}"), lines("sweep")[0][1]);
    }

    #[test]
    fn the_default_theme_is_dark_studio_as_it_was() {
        let dark_studio = SegalPalette::dark_studio();
        assert_eq!(SegalPalette::from_colors(ThemeColors::DEFAULT), dark_studio);
        assert_eq!(SegalPalette::from_colors(PRESETS[0].colors), dark_studio);
        assert_eq!(SegalTheme::from_colors(ThemeColors::DEFAULT), SegalTheme::dark_studio());
        assert_eq!(SegalTheme::for_setting(DEFAULT_PRESET, "#261633", "#a47af5"), SegalTheme::dark_studio());
        // The user's own colors set to the brand's are the default too.
        assert_eq!(SegalTheme::for_setting(CUSTOM_PRESET, "#261633", "#A47AF5"), SegalTheme::dark_studio());
        assert_eq!(ThemeColors::default(), ThemeColors::DEFAULT);
    }

    #[test]
    fn every_preset_meets_design_md_contrast_targets() {
        for preset in PRESETS {
            let p = SegalPalette::from_colors(preset.colors);
            assert_design_md_contrasts(&p, preset.id);
            // Dark Plum on Lilac is 5.4:1, and every preset's canvas on its accent reaches 5:1.
            assert!(contrast_ratio(p.on_primary, p.primary) >= 5.0, "{}", preset.id);
            // Text on a fill is the theme's canvas, as Dark Plum is on Lilac.
            assert_eq!(p.on_primary, p.canvas, "{}", preset.id);
            // The fills that keep their colors carry the theme's text and canvas.
            assert!(contrast_ratio(p.on_danger, p.danger) >= 4.5, "{}", preset.id);
            assert!(contrast_ratio(p.on_success, p.success) >= 4.5, "{}", preset.id);
            assert!(contrast_ratio(p.on_primary, p.state_warning) >= 4.5, "{}", preset.id);
        }
    }

    #[test]
    fn every_preset_keeps_its_hues_and_its_order_of_lightness() {
        for preset in PRESETS {
            // Derived, the default theme too: the stylesheet keeps the brand's own greys as they are.
            let tokens = ThemeTokens::derived(preset.colors);
            let mut greys: Vec<(u32, f64)> = Vec::new();
            for (at, &(name, default, _, source)) in TOKENS.iter().enumerate() {
                let step = to_oklch(tokens.0[at]);
                let from = match source {
                    Source::Base => to_oklch(preset.colors.base),
                    Source::Accent => to_oklch(preset.colors.accent),
                    // Only the lightness of a kept color moves.
                    Source::Kept => {
                        assert!(hue_apart(step.hue, to_oklch(from_u32(default)).hue) <= 3.0, "{}: {name}", preset.id);
                        continue;
                    }
                };
                assert!(step.chroma <= from.chroma + 0.002, "{}: {name} is more vivid than its color", preset.id);
                // A step with almost no chroma has no hue to speak of.
                if step.chroma > 0.02 {
                    assert!(hue_apart(step.hue, from.hue) <= 3.0, "{}: {name} hue {:.1}", preset.id, step.hue);
                }
                let number = name.strip_prefix("--dark_").and_then(|rest| rest.strip_suffix("_color"));
                if let Some(number) = number.and_then(|number| number.parse::<u32>().ok()) {
                    greys.push((number, step.lightness));
                }
            }
            // The greys get darker as their number grows, as in the default theme.
            greys.sort_by_key(|&(number, _)| number);
            assert_eq!(greys.len(), 25);
            for pair in greys.windows(2) {
                assert!(pair[1].1 < pair[0].1, "{}: dark_{}", preset.id, pair[1].0);
            }
        }
    }

    #[test]
    fn the_users_own_colors_reach_the_contrasts_whatever_the_two_colors_are() {
        let themes = sweep();
        assert_eq!(themes.len(), 33 * 33);
        for theme in themes {
            let name = format!("{} {}", theme.base_hex(), theme.accent_hex());
            let tokens = ThemeTokens::derived(theme);
            for rule in CONTRAST_RULES {
                for ground in rule.against {
                    let ratio = contrast(tokens.rgb(rule.adjust), tokens.rgb(ground));
                    assert!(ratio >= rule.min, "{name}: {} on {ground} {ratio:.2}", rule.adjust);
                }
            }
            let palette = SegalPalette::from_tokens(&tokens);
            assert_design_md_contrasts(&palette, &name);
            // No theme is a light one: CPUI keeps its dark appearance.
            assert!(SegalTheme { palette, ..SegalTheme::dark_studio() }.to_cpui_theme().is_dark(), "{name}");
        }
    }

    #[test]
    fn two_colors_short_of_contrast_are_moved_within_their_hues() {
        // A red accent on the grounds of a green base: at the lightness Lilac has, red is too dark
        // to read on the surface, and the canvas is too light to read on the red fills.
        let theme = colors("#00ff00", "#ff0000");
        let before = ThemeTokens::moved_to(theme);
        let primary = before.rgb("--primary_600_color");
        assert_eq!(before.rgb("--vox_on_primary"), before.rgb("--vox_canvas"));
        assert!(contrast(primary, before.rgb("--vox_surface")) < 4.5);
        let fills = ["--primary_650_color", "--primary_700_color"];
        assert!(fills.iter().any(|fill| contrast(before.rgb("--vox_on_primary"), before.rgb(fill)) < 4.5));

        // The fill is made lighter and the text on it darker, each within its hue, and the rest
        // stays where it was.
        let after = ThemeTokens::derived(theme);
        let palette = SegalPalette::from_colors(theme);
        assert_design_md_contrasts(&palette, "green and red");
        assert_eq!(palette.primary, Color::hex(0xff5e4d));
        assert_eq!(palette.on_primary, Color::hex(0x002300));
        assert_eq!(palette.canvas, Color::hex(0x002700));
        assert_eq!(after.rgb("--vox_canvas"), before.rgb("--vox_canvas"));
        assert_eq!(after.rgb("--vox_surface"), before.rgb("--vox_surface"));
        let (was, is) = (to_oklch(primary), to_oklch(after.rgb("--primary_600_color")));
        assert!(is.lightness > was.lightness);
        assert!(hue_apart(is.hue, to_oklch(theme.accent).hue) <= 3.0, "{:.1}", is.hue);
        let (was, is) = (to_oklch(before.rgb("--vox_on_primary")), to_oklch(after.rgb("--vox_on_primary")));
        assert!(is.lightness < was.lightness);
        assert!(hue_apart(is.hue, to_oklch(theme.base).hue) <= 3.0, "{:.1}", is.hue);
    }

    #[test]
    fn a_setting_names_its_colors_and_one_that_is_not_a_theme_is_the_default() {
        let midnight = PRESETS[1].colors;
        assert_eq!(PRESETS[1].id, "midnight");
        assert_eq!(ThemeColors::for_setting("midnight", "#10272B", "#3fc8c2"), midnight);
        assert_eq!(ThemeColors::for_setting(CUSTOM_PRESET, "#10272B", "#3fc8c2"), ThemeColors::from_rgb(0x10272b, 0x3fc8c2));
        // A preset a newer version saved.
        assert_eq!(ThemeColors::for_setting("a_newer_preset", "#10272b", "#3fc8c2"), ThemeColors::DEFAULT);
        assert_eq!(ThemeColors::for_setting("", "#10272b", "#3fc8c2"), ThemeColors::DEFAULT);
        // The user's own colors must be two "#rrggbb", whichever preset is in use.
        for (base, accent) in [("teal", "#3fc8c2"), ("#10272b", "#3fc8c2ff"), ("#10272b", ""), ("10272b", "#3fc8c2")] {
            assert_eq!(ThemeColors::for_setting(CUSTOM_PRESET, base, accent), ThemeColors::DEFAULT, "{base} {accent}");
            assert_eq!(ThemeColors::for_setting("midnight", base, accent), ThemeColors::DEFAULT, "{base} {accent}");
            assert_eq!(ThemeColors::from_hex(base, accent), None);
        }
        let custom = ThemeColors::from_rgb(0x10272b, 0x3fc8c2);
        assert_eq!((custom.base_hex().as_str(), custom.accent_hex().as_str()), ("#10272b", "#3fc8c2"));
        assert_eq!((custom.base(), custom.accent()), (Color::hex(0x10272b), Color::hex(0x3fc8c2)));
    }

    #[test]
    fn a_theme_keeps_its_colors_under_ui_scaling_and_reduced_motion() {
        for preset in PRESETS {
            let plain = SegalTheme::from_colors(preset.colors);
            assert_eq!(plain.ui_scaling_percent, 100);
            assert_eq!(plain.motion, SegalMotion::default_motion());
            let scaled = plain.with_ui_scaling(150).with_reduced_motion(true);
            assert_eq!(scaled.palette, plain.palette, "{}", preset.id);
            assert_eq!(scaled.ui_scaling_percent, 150);
            assert!(scaled.typography.body > SegalTypography::default_scale().body);
            assert!(scaled.spacing.small > SegalSpacing::default_scale().small);

            let cpui = scaled.to_cpui_theme();
            assert!(cpui.is_dark(), "{}", preset.id);
            assert_eq!(cpui.motion, 0.0);
            assert_eq!(cpui.background, plain.palette.canvas);
            assert_eq!(cpui.accent, plain.palette.primary);
            assert_eq!(cpui.accent_foreground, plain.palette.on_primary);
            assert_eq!(cpui.border_strong, plain.palette.field_border);
            // The colors are the same at every size.
            let colors_at = |percent: i64| {
                let theme = plain.with_ui_scaling(percent).to_cpui_theme();
                (theme.background, theme.surface, theme.border, theme.accent, theme.ring, theme.selection)
            };
            assert_eq!(colors_at(40), colors_at(200), "{}", preset.id);
        }
        // Each preset has grounds and an accent of its own.
        for (i, a) in PRESETS.iter().enumerate() {
            for b in &PRESETS[i + 1..] {
                let (a, b) = (SegalPalette::from_colors(a.colors), SegalPalette::from_colors(b.colors));
                assert_ne!(a.canvas, b.canvas);
                assert_ne!(a.primary, b.primary);
            }
        }
    }
}
