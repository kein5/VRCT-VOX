//! Explicit Japanese-first font configuration for CPUI.
//!
//! Since `cpui 0.2.0` (cpui#326), CPUI's own fallback on Windows follows
//! `FontSet::cjk_language` and draws Japanese text with Japanese typefaces. The app still passes
//! a configured [`cpui::FontSet`] through [`cpui::Options::fonts`]: the font it draws first is
//! its own choice (the packaged Noto Sans JP, or the font the user chose), with Japanese OS
//! fonts after it, and `cjk_language` is `ja` whatever the interface language.
//!
//! The adopted font strategy places the unmodified variable font `NotoSansJP[wght].ttf`
//! (weights 100–900 in a single external file) under `fonts/`, discovered at startup via
//! [`FontStrategy::discover_bundled_in`] (`FontStrategy::FontFile`), with platform Japanese OS
//! fonts (`FontStrategy::OsJapanese`) as fallback for missing glyphs and when no external font
//! folder is present.

use std::path::{Path, PathBuf};

use cpui::{FontSet, FontSpec};

/// Default Japanese UI font stack on Windows.
pub const DEFAULT_WINDOWS_UI_FONTS: &[&str] = &[
    "Yu Gothic UI",
    "BIZ UDGothic",
    "Meiryo",
    "Segoe UI",
];

/// Default Japanese UI font stack on Linux.
pub const DEFAULT_LINUX_UI_FONTS: &[&str] = &[
    "Noto Sans CJK JP",
    "IBM Plex Sans JP",
    "IPAexGothic",
    "Noto Sans",
];

/// Default Japanese UI font stack on macOS.
pub const DEFAULT_MACOS_UI_FONTS: &[&str] = &["Hiragino Sans", "YuGothic"];

/// Monospace stack matching `src-ui/views/app/_index_css/variables.css`, with `Consolas`
/// first so Windows resolves `consola.ttf` directly without scanning the Fonts directory.
pub const DEFAULT_MONO_FONTS: &[&str] = &[
    "Consolas",
    "Cascadia Mono",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Liberation Mono",
];

/// Preset Japanese-capable font choices offered in the settings UI so the strategy can be tested
/// and swapped without recompiling: the values of `FONT_FAMILY`, the empty one for the default.
/// The screen that offers them names them in the user's language.
pub const PRESET_JAPANESE_FAMILIES: &[&str] = &[
    "",
    "Yu Gothic UI",
    "BIZ UDGothic",
    "Meiryo",
    "IBM Plex Sans JP",
    "Noto Sans CJK JP",
];

/// Candidate filenames probed inside `<app_dir>/fonts/` or `<data_dir>/fonts/` when locating a
/// bundled Japanese UI typeface at startup.
///
/// The bundled variable font (`NotoSansJP[wght].ttf`, weights 100–900 in a single file) is probed
/// first, followed by alternate variable/static filenames for local overrides.
pub const BUNDLED_FONT_CANDIDATES: &[&str] = &[
    "NotoSansJP[wght].ttf",
    "NotoSansJP-VF.ttf",
    "IBMPlexSansJP-Regular.ttf",
    "IBMPlexSansJP-Regular.otf",
    "NotoSansJP-Regular.ttf",
    "NotoSansJP-Regular.otf",
    "NotoSansCJKjp-Regular.otf",
    "BIZUDPGothic-Regular.ttf",
];

/// Known Windows system font filenames (`%SystemRoot%\Fonts\<file>`) for fast direct path
/// resolution without triggering `cpui-render`'s full `C:\Windows\Fonts` family scan.
#[cfg(windows)]
const WINDOWS_KNOWN_FONT_FILES: &[(&str, &str)] = &[
    ("Yu Gothic UI", "YuGothR.ttc"),
    ("BIZ UDGothic", "BIZ-UDGothicR.ttc"),
    ("Meiryo", "meiryo.ttc"),
    ("Segoe UI", "segoeui.ttf"),
    ("Consolas", "consola.ttf"),
];

fn font_spec_for_name(name: &str, is_windows: bool) -> FontSpec {
    #[cfg(windows)]
    if is_windows
        && let Some((_, file_name)) = WINDOWS_KNOWN_FONT_FILES
            .iter()
            .find(|(family, _)| family.eq_ignore_ascii_case(name))
    {
        let root = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("windir"))
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let candidate = root.join("Fonts").join(file_name);
        if candidate.is_file() {
            return FontSpec::Path(candidate);
        }
    }
    let _ = is_windows;
    FontSpec::Name(name.to_string())
}

/// How Segal for CPUI supplies the Japanese UI typeface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontStrategy {
    /// Use platform-native Japanese system fonts (`FontSpec::Name`).
    OsJapanese,
    /// Use bundled font bytes compiled into the binary (`FontSpec::Bytes`), optionally falling
    /// back to OS Japanese fonts for missing glyphs.
    BundledBytes {
        ui: &'static [u8],
        mono: Option<&'static [u8]>,
        fallback_os: bool,
    },
    /// Load a font file from disk (`FontSpec::Path`), optionally falling back to OS Japanese
    /// fonts.
    FontFile {
        path: PathBuf,
        fallback_os: bool,
    },
}

impl FontStrategy {
    /// Probes `<dir>/fonts/<candidate>` and `<dir>/_internal/fonts/<candidate>` across
    /// `search_dirs` for a bundled Japanese typeface, falling back to [`Self::OsJapanese`] when no
    /// bundled asset is present yet.
    pub fn discover_bundled_in(search_dirs: &[&Path]) -> Self {
        for base in search_dirs {
            for fonts_dir in [base.join("fonts"), base.join("_internal").join("fonts")] {
                for &name in BUNDLED_FONT_CANDIDATES {
                    let candidate = fonts_dir.join(name);
                    if candidate.is_file() {
                        return Self::FontFile {
                            path: candidate,
                            fallback_os: true,
                        };
                    }
                }
            }
        }
        Self::OsJapanese
    }

    /// Returns the discovered or configured external font file path when using [`Self::FontFile`].
    pub fn font_file_path(&self) -> Option<&Path> {
        match self {
            Self::FontFile { path, .. } => Some(path.as_path()),
            Self::OsJapanese | Self::BundledBytes { .. } => None,
        }
    }
}

/// The font family the user chose, from the saved `FONT_FAMILY`: empty when the saved value is
/// empty or still `built_in`, the value the setting starts with.
pub fn chosen_family<'a>(saved: &'a str, built_in: &str) -> &'a str {
    let saved = saved.trim();
    if saved == built_in.trim() { "" } else { saved }
}

/// The font the app is packaged with, for the screens that name it in the user's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackagedFont {
    /// Font bytes built into the app, which carry no name.
    Embedded,
    /// A font file: its file's name alone (its folder is of no use in a status line), and the
    /// family a list of choices offers it by.
    File { file_name: String, family: String },
}

/// The font the app is packaged with, from its file's name: none with the system's fonts.
pub fn packaged_font(strategy: &FontStrategy) -> Option<PackagedFont> {
    match strategy {
        FontStrategy::OsJapanese => None,
        FontStrategy::BundledBytes { .. } => Some(PackagedFont::Embedded),
        FontStrategy::FontFile { path, .. } => {
            let file_name = path
                .file_name()
                .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
            let file = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
            // The variable font is NotoSansJP[wght].ttf; the alternates carry a weight's name.
            let family = if file.starts_with("NotoSansJP") {
                "Noto Sans JP".to_string()
            } else if file.starts_with("IBMPlexSansJP") {
                "IBM Plex Sans JP".to_string()
            } else {
                file
            };
            Some(PackagedFont::File { file_name, family })
        }
    }
}

/// Complete font selection built from persisted settings and a swappable [`FontStrategy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontConfig {
    /// Primary strategy (OS fonts, bundled font bytes, or explicit font file path).
    pub strategy: FontStrategy,
    /// Optional user-selected font family from `FONT_FAMILY` in `config.json`.
    /// When non-empty, placed ahead of the default OS Japanese fallback stack.
    pub user_family: Option<String>,
    /// The language that picks the glyph forms of Han characters (`FontSet::cjk_language`).
    pub cjk_language: String,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            strategy: FontStrategy::OsJapanese,
            user_family: None,
            cjk_language: "ja".to_string(),
        }
    }
}

impl FontConfig {
    /// Builds a [`FontConfig`] from ASTAROT's saved `FONT_FAMILY` setting.
    pub fn from_user_family(family: &str) -> Self {
        let trimmed = family.trim();
        let user_family = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        Self {
            user_family,
            ..Self::default()
        }
    }

    /// Builds a [`FontConfig`] from the saved `FONT_FAMILY`, where `built_in` is the value the
    /// setting has before the user chooses a font. A saved value equal to it is no choice of the
    /// user's: it counts as none, so the packaged font, when there is one, is drawn first.
    pub fn from_saved_family(saved: &str, built_in: &str) -> Self {
        Self::from_user_family(chosen_family(saved, built_in))
    }

    /// Overrides the underlying [`FontStrategy`] (for example to switch to bundled bytes or a
    /// custom font file).
    #[must_use]
    pub fn with_strategy(mut self, strategy: FontStrategy) -> Self {
        self.strategy = strategy;
        self
    }

    /// Produces a [`cpui::FontSet`] suitable for [`cpui::Options::fonts`].
    pub fn to_cpui_font_set(&self) -> FontSet {
        self.to_cpui_font_set_for_platform(cfg!(windows), cfg!(target_vendor = "apple"))
    }

    /// Platform-parameterized builder used both in production and in cross-platform unit tests.
    pub fn to_cpui_font_set_for_platform(&self, is_windows: bool, is_apple: bool) -> FontSet {
        let os_ui: &[&str] = if is_windows {
            DEFAULT_WINDOWS_UI_FONTS
        } else if is_apple {
            DEFAULT_MACOS_UI_FONTS
        } else {
            DEFAULT_LINUX_UI_FONTS
        };

        let mut ui_specs = Vec::new();
        let mut mono_specs = Vec::new();

        // User-selected family takes highest precedence when explicitly configured.
        if let Some(ref family) = self.user_family {
            ui_specs.push(font_spec_for_name(family, is_windows));
        }

        let include_os_fallback = match &self.strategy {
            FontStrategy::OsJapanese => true,
            FontStrategy::BundledBytes {
                ui,
                mono,
                fallback_os,
            } => {
                ui_specs.push(FontSpec::Bytes(ui));
                if let Some(mono_bytes) = mono {
                    mono_specs.push(FontSpec::Bytes(mono_bytes));
                }
                *fallback_os
            }
            FontStrategy::FontFile { path, fallback_os } => {
                ui_specs.push(FontSpec::Path(path.clone()));
                *fallback_os
            }
        };

        if include_os_fallback {
            for &name in os_ui {
                let spec = font_spec_for_name(name, is_windows);
                if !ui_specs.contains(&spec) {
                    ui_specs.push(spec);
                }
            }
        }

        for &name in DEFAULT_MONO_FONTS {
            let spec = font_spec_for_name(name, is_windows);
            if !mono_specs.contains(&spec) {
                mono_specs.push(spec);
            }
        }
        // Japanese UI fallback after Latin monospace faces, so Japanese text in paths and logs is
        // drawn with the same Japanese faces as the interface while ASCII backslashes stay.
        for &name in os_ui {
            let spec = font_spec_for_name(name, is_windows);
            if !mono_specs.contains(&spec) {
                mono_specs.push(spec);
            }
        }

        let mut set = FontSet::default();
        set.ui = ui_specs;
        set.mono = mono_specs;
        set.cjk_language = Some(self.cjk_language.clone());
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_default_puts_japanese_fonts_first_and_never_uses_simplified_chinese() {
        let set = FontConfig::default().to_cpui_font_set_for_platform(true, false);
        assert_eq!(set.cjk_language.as_deref(), Some("ja"));
        assert!(!set.ui.is_empty());
        let first_debug = format!("{:?}", set.ui[0]).to_ascii_lowercase();
        assert!(
            first_debug.contains("yu gothic ui") || first_debug.contains("yugothr.ttc"),
            "unexpected first font: {first_debug}"
        );
        assert!(set.ui.iter().any(|spec| {
            let d = format!("{spec:?}").to_ascii_lowercase();
            d.contains("biz udgothic") || d.contains("biz-udgothicr.ttc")
        }));
        for spec in &set.ui {
            let debug = format!("{spec:?}").to_ascii_lowercase();
            assert!(!debug.contains("yahei") && !debug.contains("msyh") && !debug.contains("simsun"));
        }
    }

    #[test]
    fn user_family_precedes_os_fallback_without_duplicates() {
        let cfg = FontConfig::from_user_family("BIZ UDGothic");
        let set = cfg.to_cpui_font_set_for_platform(true, false);
        let first = set.ui[0].clone();
        let first_debug = format!("{first:?}").to_ascii_lowercase();
        assert!(
            first_debug.contains("biz udgothic") || first_debug.contains("biz-udgothicr.ttc"),
            "unexpected first font: {first_debug}"
        );
        let count = set.ui.iter().filter(|s| **s == first).count();
        assert_eq!(count, 1);
    }

    #[test]
    fn bundled_bytes_and_file_strategies_are_swappable() {
        static DUMMY: &[u8] = b"font-bytes";
        let bundled = FontConfig::default()
            .with_strategy(FontStrategy::BundledBytes {
                ui: DUMMY,
                mono: None,
                fallback_os: true,
            })
            .to_cpui_font_set_for_platform(true, false);
        assert_eq!(bundled.ui[0], FontSpec::Bytes(DUMMY));
        let second_debug = format!("{:?}", bundled.ui[1]).to_ascii_lowercase();
        assert!(
            second_debug.contains("yu gothic ui") || second_debug.contains("yugothr.ttc"),
            "unexpected fallback font: {second_debug}"
        );

        let file = FontConfig::default()
            .with_strategy(FontStrategy::FontFile {
                path: PathBuf::from("fonts/IBMPlexSansJP-Regular.ttf"),
                fallback_os: false,
            })
            .to_cpui_font_set_for_platform(true, false);
        assert_eq!(
            file.ui,
            vec![FontSpec::Path(PathBuf::from("fonts/IBMPlexSansJP-Regular.ttf"))]
        );
    }

    #[test]
    fn the_fonts_come_in_the_order_they_are_used_and_a_file_is_named_without_its_folder() {
        let file = FontStrategy::FontFile {
            path: PathBuf::from("some").join("deep").join("folder").join("NotoSansJP[wght].ttf"),
            fallback_os: true,
        };
        // A saved family comes before the packaged file, as in the font set itself.
        let both = FontConfig::from_user_family("Yu Gothic UI").with_strategy(file.clone());
        let set = both.to_cpui_font_set_for_platform(false, false);
        assert_eq!(set.ui[0], FontSpec::Name("Yu Gothic UI".into()));
        assert!(matches!(&set.ui[1], FontSpec::Path(path) if path.ends_with("NotoSansJP[wght].ttf")));

        // The file is named by its name, never its folder. The words around it are the
        // screen's, in the user's language (`font_summary` in astarot-ui).
        let Some(PackagedFont::File { file_name, .. }) = packaged_font(&file) else {
            panic!("a font file is a packaged font");
        };
        assert_eq!(file_name, "NotoSansJP[wght].ttf");
        assert!(!file_name.contains("folder"));

        static DUMMY: &[u8] = b"font-bytes";
        let bytes = FontStrategy::BundledBytes { ui: DUMMY, mono: None, fallback_os: true };
        assert_eq!(packaged_font(&bytes), Some(PackagedFont::Embedded));
    }
    #[test]
    fn a_saved_family_that_is_still_the_built_in_one_is_no_choice() {
        assert_eq!(chosen_family("Yu Gothic UI", "Yu Gothic UI"), "");
        assert_eq!(chosen_family("  Yu Gothic UI ", "Yu Gothic UI"), "");
        assert_eq!(chosen_family("", "Yu Gothic UI"), "");
        assert_eq!(chosen_family("Meiryo", "Yu Gothic UI"), "Meiryo");

        let file = FontStrategy::FontFile { path: PathBuf::from("fonts").join("NotoSansJP[wght].ttf"), fallback_os: true };
        // Not chosen: the packaged file is drawn first, and the system's fonts fill in after it.
        let not_chosen = FontConfig::from_saved_family("Yu Gothic UI", "Yu Gothic UI").with_strategy(file.clone());
        assert_eq!(not_chosen.user_family, None);
        let set = not_chosen.to_cpui_font_set_for_platform(false, false);
        assert!(matches!(&set.ui[0], FontSpec::Path(path) if path.ends_with("NotoSansJP[wght].ttf")));
        // Chosen: the user's font stays in front of the packaged one.
        let chosen = FontConfig::from_saved_family("Meiryo", "Yu Gothic UI").with_strategy(file);
        assert_eq!(chosen.user_family.as_deref(), Some("Meiryo"));
        assert_eq!(chosen.to_cpui_font_set_for_platform(false, false).ui[0], FontSpec::Name("Meiryo".into()));
    }

    #[test]
    fn the_packaged_font_is_offered_by_its_family_name() {
        let file = |name: &str| FontStrategy::FontFile { path: PathBuf::from("fonts").join(name), fallback_os: true };
        let family = |name: &str| match packaged_font(&file(name)) {
            Some(PackagedFont::File { family, .. }) => family,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(family("NotoSansJP[wght].ttf"), "Noto Sans JP");
        assert_eq!(family("NotoSansJP-Regular.otf"), "Noto Sans JP");
        assert_eq!(family("IBMPlexSansJP-Regular.ttf"), "IBM Plex Sans JP");
        assert_eq!(family("BIZUDPGothic-Regular.ttf"), "BIZUDPGothic-Regular");
        assert_eq!(packaged_font(&FontStrategy::OsJapanese), None);
    }
    #[test]
    fn linux_default_sets_japanese_cjk_language_and_stack() {
        let set = FontConfig::default().to_cpui_font_set_for_platform(false, false);
        assert_eq!(set.cjk_language.as_deref(), Some("ja"));
        assert_eq!(set.ui[0], FontSpec::Name("Noto Sans CJK JP".into()));
    }

    #[test]
    fn discover_bundled_in_finds_packaged_font_or_falls_back_to_os() {
        let empty = std::env::temp_dir().join("segal-cpui-no-bundled-font-dir");
        let _ = std::fs::remove_dir_all(&empty);
        assert_eq!(
            FontStrategy::discover_bundled_in(&[empty.as_path()]),
            FontStrategy::OsJapanese
        );

        let root = std::env::temp_dir().join(format!(
            "segal-cpui-bundled-font-test-{}",
            std::process::id()
        ));
        let fonts_dir = root.join("fonts");
        std::fs::create_dir_all(&fonts_dir).expect("create fonts dir");
        let bundled = fonts_dir.join("NotoSansJP[wght].ttf");
        std::fs::write(&bundled, b"dummy").expect("write dummy font");

        let strategy = FontStrategy::discover_bundled_in(&[root.as_path()]);
        assert_eq!(
            strategy,
            FontStrategy::FontFile {
                path: bundled,
                fallback_os: true,
            }
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_bundled_in_finds_packaged_font_inside_internal_folder() {
        let root = std::env::temp_dir().join(format!(
            "segal-cpui-internal-font-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let fonts_dir = root.join("_internal").join("fonts");
        std::fs::create_dir_all(&fonts_dir).expect("create _internal/fonts");
        let bundled = fonts_dir.join("NotoSansJP[wght].ttf");
        std::fs::write(&bundled, b"dummy").expect("write dummy font");

        let strategy = FontStrategy::discover_bundled_in(&[root.as_path()]);
        assert_eq!(strategy.font_file_path(), Some(bundled.as_path()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
