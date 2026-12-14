//! Color arithmetic for the themes: 8-bit sRGB, OKLCH as CSS Color 4 converts it, and the WCAG
//! 2.x contrast ratio `DESIGN.md` "Colors" measures with.
//!
//! A port of `src-ui/logics/theme/color.ts`, kept step for step in `f64` so that a theme has the
//! same colors here as in the shipping UI.

/// An opaque sRGB color, one byte for each of red, green and blue.
pub(crate) type Rgb = [u8; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Oklch {
    pub lightness: f64,
    pub chroma: f64,
    /// Degrees, 0 to 360.
    pub hue: f64,
}

/// `#rrggbb` in either case, and nothing else: a setting's colors carry no alpha.
pub(crate) fn parse_hex(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some(from_u32(value))
}

pub(crate) const fn from_u32(value: u32) -> Rgb {
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

pub(crate) const fn to_u32(rgb: Rgb) -> u32 {
    ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32
}

fn to_linear(channel: f64) -> f64 {
    if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(channel: f64) -> f64 {
    if channel <= 0.0031308 { channel * 12.92 } else { 1.055 * channel.powf(1.0 / 2.4) - 0.055 }
}

fn linear_rgb(rgb: Rgb) -> [f64; 3] {
    rgb.map(|channel| to_linear(f64::from(channel) / 255.0))
}

/// The relative luminance WCAG 2.x defines.
pub(crate) fn luminance(rgb: Rgb) -> f64 {
    let [r, g, b] = linear_rgb(rgb);
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

pub(crate) fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub(crate) fn to_oklch(rgb: Rgb) -> Oklch {
    let [r, g, b] = linear_rgb(rgb);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    Oklch {
        lightness: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        chroma: a.hypot(bb),
        hue: (bb.atan2(a) * 180.0 / std::f64::consts::PI + 360.0) % 360.0,
    }
}

/// Linear sRGB of an OKLCH color, which may lie outside 0..1 when the color is out of gamut.
fn oklch_to_linear(Oklch { lightness, chroma, hue }: Oklch) -> [f64; 3] {
    let a = chroma * (hue * std::f64::consts::PI / 180.0).cos();
    let b = chroma * (hue * std::f64::consts::PI / 180.0).sin();
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powf(3.0);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powf(3.0);
    let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powf(3.0);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> bool {
    rgb.iter().all(|&channel| (-1e-6..=1.0 + 1e-6).contains(&channel))
}

/// The sRGB color of an OKLCH color. Out of the sRGB gamut, the chroma is lowered until it
/// fits; the lightness and the hue stay, so a derived step keeps its place in the scale and its
/// hue.
pub(crate) fn from_oklch(color: Oklch) -> Rgb {
    let lightness = color.lightness.clamp(0.0, 1.0);
    let mut chroma = color.chroma.max(0.0);
    let hue = color.hue;
    if !in_gamut(oklch_to_linear(Oklch { lightness, chroma, hue })) {
        let (mut low, mut high) = (0.0, chroma);
        for _ in 0..24 {
            let mid = (low + high) / 2.0;
            if in_gamut(oklch_to_linear(Oklch { lightness, chroma: mid, hue })) {
                low = mid;
            } else {
                high = mid;
            }
        }
        chroma = low;
    }
    oklch_to_linear(Oklch { lightness, chroma, hue })
        .map(|channel| (from_linear(channel.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The sRGB color of a derived color. 8-bit rounding can turn a dark, nearly grey color a few
/// degrees off its hue, or make a vivid one a little more vivid than asked. Of the rounded color
/// and its neighbours (one step on each channel), those as light as asked (to within .003) and no
/// more vivid than asked (to within .001) are kept, and the one with the hue closest to the asked
/// one is taken.
pub(crate) fn from_oklch_keeping_hue(color: Oklch) -> Rgb {
    let rounded = from_oklch(color);
    let got = to_oklch(rounded);
    let limit = color.chroma.min(got.chroma + 0.002) + 0.001;
    let mut best: Option<Rgb> = None;
    let mut best_hue = f64::INFINITY;
    for dr in [0, -1, 1] {
        for dg in [0, -1, 1] {
            for db in [0, -1, 1] {
                let steps: [i16; 3] = [dr, dg, db];
                let next = [0, 1, 2].map(|i| i16::from(rounded[i]) + steps[i]);
                if next.iter().any(|channel| !(0..=255).contains(channel)) {
                    continue;
                }
                let candidate = next.map(|channel| channel as u8);
                let near = to_oklch(candidate);
                if (near.lightness - got.lightness).abs() > 0.003 || near.chroma > limit {
                    continue;
                }
                // A color with almost no chroma has no hue to keep.
                let off = if near.chroma < 0.005 { 0.0 } else { hue_apart(near.hue, color.hue) };
                if off < best_hue - 1e-9 {
                    best = Some(candidate);
                    best_hue = off;
                }
            }
        }
    }
    best.unwrap_or(rounded)
}

/// How far apart two hues are, in degrees (0 to 180).
pub(crate) fn hue_apart(x: f64, y: f64) -> f64 {
    let turn = (x - y).abs() % 360.0;
    turn.min(360.0 - turn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_read_as_six_hex_digits_only() {
        assert_eq!(parse_hex("#10272B"), Some([0x10, 0x27, 0x2b]));
        assert_eq!(to_u32([0x10, 0x27, 0x2b]), 0x10272b);
        assert_eq!(from_u32(0x10272b), [0x10, 0x27, 0x2b]);
        for bad in ["", "#", "10272b", "#10272", "#10272b0", "#10272bff", "#1027zz", "teal", "#１０２７２b"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn contrast_is_the_wcag_ratio_in_either_order() {
        let (black, white) = ([0, 0, 0], [255, 255, 255]);
        assert!((contrast(black, white) - 21.0).abs() < 1e-9);
        assert_eq!(contrast(black, white), contrast(white, black));
        assert_eq!(contrast(white, white), 1.0);
        // DESIGN.md "Colors": Dark Plum on Lilac is 5.4:1, white on Lilac only 3.1:1.
        let lilac = from_u32(0xa47af5);
        assert!((contrast(from_u32(0x261633), lilac) - 5.4).abs() < 0.05);
        assert!((contrast(white, lilac) - 3.1).abs() < 0.05);
    }

    #[test]
    fn oklch_goes_there_and_back_and_holds_the_brand_hues() {
        // DESIGN.md "Colors": Dark Plum 308°, Lilac 297°.
        assert!((to_oklch(from_u32(0x261633)).hue - 308.0).abs() < 0.5);
        assert!((to_oklch(from_u32(0xa47af5)).hue - 297.0).abs() < 0.5);
        for value in [0x261633, 0xa47af5, 0xfafafc, 0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0x808080] {
            assert_eq!(from_oklch(to_oklch(from_u32(value))), from_u32(value), "{value:06x}");
        }
    }

    #[test]
    fn a_color_out_of_gamut_loses_chroma_and_keeps_its_lightness_and_hue() {
        let asked = Oklch { lightness: 0.5, chroma: 0.4, hue: 150.0 };
        let got = to_oklch(from_oklch(asked));
        assert!(got.chroma < 0.2);
        assert!((got.lightness - asked.lightness).abs() < 0.01);
        assert!(hue_apart(got.hue, asked.hue) < 3.0);
        // The lightness is kept within 0..1.
        assert_eq!(from_oklch(Oklch { lightness: 1.4, chroma: 0.1, hue: 20.0 }), [255, 255, 255]);
        assert_eq!(from_oklch(Oklch { lightness: -0.2, chroma: 0.1, hue: 20.0 }), [0, 0, 0]);
    }

    #[test]
    fn hues_are_apart_by_the_short_way_round() {
        assert_eq!(hue_apart(10.0, 350.0), 20.0);
        assert_eq!(hue_apart(350.0, 10.0), 20.0);
        assert_eq!(hue_apart(0.0, 180.0), 180.0);
        assert_eq!(hue_apart(90.0, 90.0), 0.0);
    }
}
