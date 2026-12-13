//! Bootstrap helpers for the CPUI ASTAROT desktop application (`astarot-app`).
//!
//! Resolves the application's configuration folders using `astarot-app-identity`, opens
//! `astarot-core`'s settings store directly in-process, configures Segal for CPUI with explicit
//! Japanese fonts via [`cpui::Options::fonts`], and builds the main window options.

pub mod cli;
pub mod folders;
pub mod hotkeys;
pub mod restart;
pub mod single_instance;
pub mod startup_log;
pub mod tray;
pub mod update;
pub mod window_chrome;
pub mod window_geometry;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use astarot_core::Options as CoreOptions;
use astarot_core::config::bootstrap::BUILT_IN_GEOMETRY;
use astarot_core::config::schema::FONT_FAMILY_DEFAULT;
use astarot_core::config::secrets::{MemoryStore, SECRET_SETTINGS};
use astarot_core::config::{Config, Environment, Platform as CorePlatform};
use astarot_core::controller::translation::Translated;
use astarot_core::controller::{Core, Services};
use astarot_core::dispatch::Output;
use astarot_core::log::Log;
use astarot_overlay::{OverlayBackend, OverlayError};
use astarot_platform::Platform;
use astarot_ui::RealtimeController;
use cpui::{Appearance, Bitmap, Options, TextScale};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};
use serde_json::{Map, Value};

/// Main window title: what the taskbar and the custom title bar show. Single-instance window
/// activation and the window chrome find the window by it, so they all use this constant.
pub const MAIN_WINDOW_TITLE: &str = "ASTAROT";
/// Taskbar and Alt+Tab icon. The title bar itself shows no icon.
pub(crate) const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../docs/brand/astarot/icon-32.png");
/// The window's size until it is resized, in logical pixels: the core's default of
/// `MAIN_WINDOW_GEOMETRY` (870×654), which the Tauri app's window opens with too.
pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (BUILT_IN_GEOMETRY.width as f32, BUILT_IN_GEOMETRY.height as f32);
/// The smallest size the window can be given, in logical pixels: the Tauri app's main window's
/// (`minWidth` and `minHeight` in `src-tauri/tauri.conf.json`).
pub const MIN_WINDOW_SIZE: (f32, f32) = (400.0, 200.0);

/// Resolved directories used by [`astarot_core::config::Config`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppFolders {
    pub state_dir: PathBuf,
    pub app_dir: PathBuf,
    pub data_dir: PathBuf,
}

/// Resolves `state_dir`, `app_dir`, and `data_dir` following the same environment variable
/// precedence (`ASTAROT_CONFIG_DIR` / `VRCT_CONFIG_DIR`, `ASTAROT_DATA_DIR` / `VRCT_DATA_DIR`)
/// as the shipping Tauri host, without moving or rewriting anything. The app's start settles
/// the folders with [`folders::settle_folders`] instead, which also carries out the moves.
pub fn resolve_folders(executable: &Path) -> AppFolders {
    folders::folders_in_place(executable)
}

/// Builds an [`Environment`] using the same shipped-library registration and real ONNX Runtime
/// compute device enumeration (`use_libraries` + `compute_devices_for`) as the shipping Tauri host.
pub fn build_environment(folders: &AppFolders, version: impl Into<String>) -> Environment {
    astarot_core::shipped_libraries::use_libraries(&folders.app_dir, &folders.state_dir);
    let compute_devices =
        astarot_core::controller::translation::compute_devices_for(&folders.state_dir);
    Environment {
        version: version.into(),
        state_dir: folders.state_dir.clone(),
        app_dir: folders.app_dir.clone(),
        data_dir: folders.data_dir.clone(),
        platform: CorePlatform::current(),
        compute_devices,
        devices: None,
        websocket_token: None,
    }
}

/// Minimal in-process [`Output`] sink used when invoking `astarot-core` directly without stdio IPC.
struct HeadlessOutput;

impl Output for HeadlessOutput {
    fn answer(&self, _status: u16, _endpoint: Option<&str>, _result: &Value) {}
    fn received(&self, _endpoint: &str, _data: &Value) {}
    fn note(&self, _text: &str) {}
}

/// Instantiates [`astarot_core::controller::Core`] directly in-process over `config` and `services`
/// without WebView IPC. The core writes `process.log` and `error.log` in the `logs` folder
/// beside `config.json`, after what an earlier run of this process wrote there.
pub fn open_core(config: Arc<Config>, services: Services) -> Arc<Core> {
    let log = match config.path().parent() {
        Some(state_dir) => Log::continuing(&state_dir.join("logs")),
        // A settings file with no folder: nowhere to write.
        None => Log::disabled(),
    };
    Core::new(
        config,
        Arc::new(log),
        Arc::new(HeadlessOutput),
        services,
    )
}

/// Executes a single in-process text translation through [`Core::translate_text`] using the
/// active weight from `core.config()`.
pub fn translate_text_in_process(
    core: &Core,
    engine: &str,
    source: Option<&str>,
    target: &str,
    country: &str,
    text: &str,
) -> Result<Translated, String> {
    let weight = core
        .config()
        .read(astarot_core::config::keys::CTRANSLATE2_WEIGHT_TYPE);
    core.translate_text(engine, &weight, source, target, country, text)
}

/// Returns `true` when `state_dir/config.json` still contains non-empty legacy inline values
/// for any key in [`SECRET_SETTINGS`].
///
/// Using [`MemoryStore`] on such a profile could let core migrate the inline credential into
/// volatile memory and strip it from `config.json` on startup save, causing data loss on exit.
pub fn has_legacy_inline_secrets(state_dir: &Path) -> bool {
    let Some(saved) = read_saved_config_object(state_dir) else {
        return false;
    };
    SECRET_SETTINGS
        .iter()
        .any(|&key| saved.get(key).is_some_and(value_has_non_empty_secret))
}

fn value_has_non_empty_secret(value: &Value) -> bool {
    match value {
        Value::String(s) => !s.trim().is_empty(),
        Value::Object(map) => map.values().any(value_has_non_empty_secret),
        _ => false,
    }
}

fn read_saved_config_object(state_dir: &Path) -> Option<Map<String, Value>> {
    let raw = std::fs::read_to_string(state_dir.join("config.json")).ok()?;
    serde_json::from_str::<Value>(&raw).ok()?.as_object().cloned()
}

/// Opens `astarot_core::config::Config` directly in-process.
///
/// When `use_memory_secrets` is `true` (used by tests and isolated benchmarks), API secrets use
/// an in-memory store instead of touching the OS credential manager — unless `state_dir/config.json`
/// contains legacy inline credentials, in which case the OS store is used so credentials are never
/// migrated into volatile memory and removed from disk.
pub fn open_config(env: Environment, use_memory_secrets: bool) -> Arc<Config> {
    if use_memory_secrets && !has_legacy_inline_secrets(&env.state_dir) {
        Config::open_with(env, MemoryStore::new())
    } else {
        Config::open(env)
    }
}

/// Starts the full in-process `astarot-core` realtime backend (`Backend::start`) wrapped in a
/// [`RealtimeController`] with an attached `astarot-overlay` Caption backend.
///
/// Mirrors `src-tauri/src/backend_host.rs` without modifying the shipping Tauri host or
/// auto-enabling the microphone at launch.
pub fn start_realtime_controller(
    env: Environment,
    use_memory_secrets: bool,
    services: Option<Services>,
    overlay_backend: Result<Box<dyn OverlayBackend>, OverlayError>,
) -> Arc<RealtimeController> {
    let mut core_options = CoreOptions::new(env);
    // In-process desktop host shares the same OS process lifetime, so the sidecar watchdog timer
    // is disabled (shutdown is driven explicitly on window close / Drop).
    core_options.watchdog = None;
    if let Some(custom_services) = services {
        core_options.services = custom_services;
    }
    if use_memory_secrets && !has_legacy_inline_secrets(&core_options.env.state_dir) {
        core_options.services.secret_store = Arc::new(|_| MemoryStore::new());
    }
    RealtimeController::start(core_options, overlay_backend)
}

/// Resolves the active [`FontStrategy`] for the bundled-font policy:
///
/// 1. Explicit override from `ASTAROT_CPUI_FONT_FILE` (when non-empty).
/// 2. Bundled Japanese typeface discovered under `<app_dir>/fonts/`,
///    `<app_dir>/_internal/fonts/`, packaged Linux resource folders
///    (`usr/lib/astarot/_internal/fonts/`), or `<data_dir>/fonts/`.
/// 3. OS Japanese font stack fallback (`FontStrategy::OsJapanese`) when no bundled asset is
///    packaged yet.
pub fn resolve_font_strategy(folders: &AppFolders) -> FontStrategy {
    let env_override = std::env::var("ASTAROT_CPUI_FONT_FILE").ok();
    resolve_font_strategy_with_override(folders, env_override.as_deref())
}

/// Deterministic helper behind [`resolve_font_strategy`].
pub fn resolve_font_strategy_with_override(
    folders: &AppFolders,
    override_path: Option<&str>,
) -> FontStrategy {
    if let Some(path) = override_path {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return FontStrategy::FontFile {
                path: PathBuf::from(trimmed),
                fallback_os: true,
            };
        }
    }
    let mut search_owned = vec![folders.app_dir.clone()];
    search_owned.extend(astarot_core::resources::folders(&folders.app_dir));
    search_owned.push(folders.data_dir.clone());
    let search_refs: Vec<&Path> = search_owned.iter().map(PathBuf::as_path).collect();
    FontStrategy::discover_bundled_in(&search_refs)
}

/// Shows the UI's text in the saved language (`UI_LANGUAGE`) and returns the language shown.
///
/// Call it before the first window opens: cpui's translations would otherwise follow the system's
/// language. A value that is no language of the UI is shown in English, the setting's default.
pub fn install_ui_language(config: &Config) -> &'static str {
    astarot_i18n::install(&config.read(astarot_core::config::keys::UI_LANGUAGE))
}

/// Builds CPUI [`Options`] configured with the saved theme and explicit Japanese fonts.
pub fn build_window_options(
    config: &Config,
    platform: &Platform,
    font_strategy: FontStrategy,
) -> (Options, SegalTheme, FontConfig) {
    let appearance = config.appearance();
    // A saved font that is still the core's default is no choice: the packaged font goes first.
    let font_config =
        FontConfig::from_saved_family(&appearance.font_family, FONT_FAMILY_DEFAULT).with_strategy(font_strategy);
    let theme = astarot_ui::settings::theme_from_config(config, platform.accessibility.prefers_reduced_motion());
    let cpui_theme = theme.to_cpui_theme();

    let mut options = Options::new(MAIN_WINDOW_TITLE)
        .size(DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
        .min_size(MIN_WINDOW_SIZE.0, MIN_WINDOW_SIZE.1)
        // Windows draws the Segal title bar itself; Linux keeps the system's decorations.
        .decorations(!window_chrome::CUSTOM_TITLE_BAR)
        // Never transparent: on Windows CPUI would then draw through a layered bitmap, and the
        // window would lose its shadow, its rounded corners and fast opaque drawing.
        .transparent(false)
        // The same identity as the Tauri app, so the taskbar groups and pins them as one.
        .app_id(single_instance::APP_IDENTIFIER)
        .always_on_top(appearance.foreground)
        .appearance(Appearance::Dark)
        // Pin to 1.0 to match cpui 0.1.3 behavior (SegalTheme applies `UI_SCALING` explicitly;
        // opting into OS text scaling would double-scale or alter the default appearance).
        .text_scale(TextScale::Fixed(1.0))
        .themes(cpui_theme, cpui_theme)
        .fonts(font_config.to_cpui_font_set());
    if let Ok(icon) = Bitmap::from_png(WINDOW_ICON_PNG) {
        options = options.icon(icon);
    }

    (options, theme, font_config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::keys;

    #[test]
    fn build_window_options_reads_real_config_and_sets_japanese_fonts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let env = build_environment(&folders, "0.8.0-cpui");
        let config = open_config(env, true);
        config
            .write(keys::FONT_FAMILY, "BIZ UDGothic".to_string())
            .expect("write font");
        config.write(keys::UI_SCALING, 120).expect("write scaling");
        config.write(keys::ENABLE_FOREGROUND, true).expect("write foreground");

        let platform = Platform::noop("0.8.0-cpui", true);
        let (options, theme, font_config) =
            build_window_options(&config, &platform, FontStrategy::OsJapanese);

        assert_eq!(options.size, DEFAULT_WINDOW_SIZE);
        assert_eq!(options.min_size, Some(MIN_WINDOW_SIZE));
        assert_eq!(options.appearance, Appearance::Dark);
        assert_eq!(options.text_scale, TextScale::Fixed(1.0));
        assert!(options.always_on_top);
        assert_eq!(theme.ui_scaling_percent, 120);
        assert_eq!(options.themes.1.motion, 0.0);
        let first_debug = format!("{:?}", options.fonts.ui.first()).to_ascii_lowercase();
        assert!(
            first_debug.contains("biz udgothic") || first_debug.contains("biz-udgothicr.ttc"),
            "unexpected first font: {first_debug}"
        );
        assert_eq!(font_config.user_family.as_deref(), Some("BIZ UDGothic"));

        config.close();
    }

    #[test]
    fn the_saved_ui_language_is_the_language_of_the_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let config = open_config(build_environment(&folders, "0.8.0-cpui"), true);
        // The languages the setting accepts are the ones the text is written in.
        assert_eq!(
            config.read(keys::SELECTABLE_UI_LANGUAGE_LIST),
            astarot_i18n::LANGUAGES
        );
        assert_eq!(config.read(keys::UI_LANGUAGE), astarot_i18n::DEFAULT_LANGUAGE);

        // The language is one for the process: the test takes its turn.
        let _language = astarot_i18n::testing::use_language("en");
        assert_eq!(install_ui_language(&config), "en");
        let minimize = astarot_i18n::keys::studio::MINIMIZE;
        assert_eq!(minimize.to_string(), "Minimize window");

        config
            .write(keys::UI_LANGUAGE, "ja".to_string())
            .expect("write language");
        assert_eq!(install_ui_language(&config), "ja");
        assert_eq!(minimize.to_string(), "ウィンドウを最小化");
        config.close();
    }

    #[test]
    fn window_draws_with_the_packaged_font_until_the_user_chooses_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let config = open_config(build_environment(&folders, "0.8.0-cpui"), true);
        let platform = Platform::noop("0.8.0-cpui", true);
        let packaged = || FontStrategy::FontFile {
            path: dir.path().join("fonts").join("NotoSansJP[wght].ttf"),
            fallback_os: true,
        };
        let first_font = |options: &Options| format!("{:?}", options.fonts.ui.first()).to_ascii_lowercase();

        // A new profile holds the core's default family, which nobody chose.
        assert_eq!(config.read(keys::FONT_FAMILY), FONT_FAMILY_DEFAULT);
        let (options, _, font_config) = build_window_options(&config, &platform, packaged());
        assert_eq!(font_config.user_family, None);
        assert!(first_font(&options).contains("notosansjp[wght].ttf"), "{}", first_font(&options));

        // A family the user chose comes before the packaged font.
        config.write(keys::FONT_FAMILY, "BIZ UDGothic".to_string()).expect("write font");
        let (options, _, font_config) = build_window_options(&config, &platform, packaged());
        assert_eq!(font_config.user_family.as_deref(), Some("BIZ UDGothic"));
        assert!(first_font(&options).contains("biz"), "{}", first_font(&options));
        config.close();
    }

    #[test]
    fn resolve_font_strategy_discovers_bundled_font_under_app_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let fonts_dir = dir.path().join("fonts");
        std::fs::create_dir_all(&fonts_dir).expect("create fonts dir");
        let bundled = fonts_dir.join("IBMPlexSansJP-Regular.ttf");
        std::fs::write(&bundled, b"dummy").expect("write dummy font");

        let strategy = resolve_font_strategy_with_override(&folders, None);
        assert_eq!(
            strategy,
            FontStrategy::FontFile {
                path: bundled,
                fallback_os: true,
            }
        );

        let overridden = resolve_font_strategy_with_override(&folders, Some("/custom/font.ttf"));
        assert_eq!(
            overridden,
            FontStrategy::FontFile {
                path: PathBuf::from("/custom/font.ttf"),
                fallback_os: true,
            }
        );
    }

    #[test]
    fn build_environment_enumerates_real_compute_devices_and_binds_settings_app() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let env = build_environment(&folders, "0.8.0-cpui");
        assert!(
            env.compute_devices.iter().any(|d| d["device"] == "cpu"),
            "compute_devices_for must always include at least CPU"
        );

        let config = open_config(env, true);
        let listed = config.read(keys::SELECTABLE_COMPUTE_DEVICE_LIST);
        assert!(!listed.is_empty());

        let app = astarot_ui::SettingsApp::new(
            Arc::clone(&config),
            Platform::noop("0.8.0-cpui", true),
            FontConfig::default(),
        )
        .with_close_config_on_exit(false)
        .with_bench_disabled();

        assert_eq!(app.compute_devices().len(), listed.len());
        assert!(app.compute_devices().iter().any(|d| d.device == "cpu"));
        config.close();
    }

    #[test]
    fn in_process_text_translation_executes_via_local_and_http_providers() {
        use astarot_core::controller::translation::{LocalError, LocalSetup, LocalTranslation};
        use astarot_translation::fake::FakeProviders;
        use astarot_translation::providers::Endpoints;
        use std::sync::Mutex;

        struct StubLocal {
            loaded: Mutex<Option<LocalSetup>>,
        }
        impl LocalTranslation for StubLocal {
            fn load(&self, setup: &LocalSetup) -> Result<(), LocalError> {
                *self.loaded.lock().unwrap() = Some(setup.clone());
                Ok(())
            }
            fn loaded(&self) -> Option<LocalSetup> {
                self.loaded.lock().unwrap().clone()
            }
            fn translate(
                &self,
                text: &str,
                source: &str,
                target: &str,
            ) -> Result<String, LocalError> {
                Ok(format!("[local:{source}->{target}] {text}"))
            }
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let fake = FakeProviders::start();
        let deepl_key = "fake-deepl-test-key";
        fake.key("/deepl", deepl_key);

        let env = build_environment(&folders, "0.8.0-cpui");
        let config = open_config(env, true);
        let mut auth = config.read(keys::AUTH_KEYS);
        auth.set("DeepL_API", Some(deepl_key));
        config.write(keys::AUTH_KEYS, auth).expect("write auth key");

        let stub_local: Arc<dyn LocalTranslation> = Arc::new(StubLocal {
            loaded: Mutex::new(None),
        });
        let local_for_port = Arc::clone(&stub_local);
        let mut services = Services::default();
        services.translation.endpoints = Endpoints::all_at(&fake.url());
        services.translation.weight_available = Arc::new(|_| true);
        services.translation.local = Arc::new(move |_| Arc::clone(&local_for_port));

        let core = open_core(Arc::clone(&config), services);
        let engine_status = core.prepare_translation();
        assert_eq!(engine_status.get("DeepL_API"), Some(&Value::Bool(true)));
        assert_eq!(engine_status.get("CTranslate2"), Some(&Value::Bool(true)));
        let loaded_setup = stub_local
            .loaded()
            .expect("prepare_translation must load local backend with enumerated compute device");
        assert_eq!(
            loaded_setup.device,
            config.read(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE)
        );

        // 1. Real HTTP provider round-trip (DeepL_API -> loopback FakeProviders -> Core::translate).
        let http_reply = translate_text_in_process(
            &core,
            "DeepL_API",
            Some("Japanese"),
            "English",
            "United States",
            "こんにちは世界",
        )
        .expect("HTTP provider translation must succeed");
        assert!(http_reply.success, "expected success: {http_reply:?}");
        assert_eq!(http_reply.provenance, "translated");
        assert_eq!(
            http_reply.text, "deepl:EN-US:こんにちは世界",
            "HTTP provider translation must return the DeepL response without falling back to local"
        );

        // 2. In-process local translation round-trip (CTranslate2 -> LocalTranslation).
        let local_reply = translate_text_in_process(
            &core,
            "CTranslate2",
            Some("Japanese"),
            "English",
            "United States",
            "テスト翻訳",
        )
        .expect("local translation must succeed");
        assert!(local_reply.success, "expected success: {local_reply:?}");
        assert_eq!(local_reply.provenance, "translated");
        assert_eq!(local_reply.text, "[local:ja->en] テスト翻訳");

        config.close();
    }

    #[test]
    fn has_legacy_inline_secrets_detects_inline_keys_in_config_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!has_legacy_inline_secrets(dir.path()));

        std::fs::write(
            dir.path().join("config.json"),
            r#"{"PAPAGO_CLIENT_ID": "legacy-id-123"}"#,
        )
        .expect("write legacy config");
        assert!(has_legacy_inline_secrets(dir.path()));

        std::fs::write(
            dir.path().join("config.json"),
            r#"{"AUTH_KEYS": {"DeepL_API": ""}, "PAPAGO_CLIENT_ID": ""}"#,
        )
        .expect("write empty secrets config");
        assert!(!has_legacy_inline_secrets(dir.path()));
    }

    #[test]
    fn resolve_font_strategy_discovers_packaged_internal_noto_sans_jp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let internal_fonts = dir.path().join("_internal").join("fonts");
        std::fs::create_dir_all(&internal_fonts).expect("create _internal/fonts");
        let packaged_font = internal_fonts.join("NotoSansJP[wght].ttf");
        std::fs::write(&packaged_font, b"font-bytes").expect("write dummy font");

        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let strategy = resolve_font_strategy_with_override(&folders, None);
        assert_eq!(strategy.font_file_path(), Some(packaged_font.as_path()));
    }

    #[test]
    fn resolve_font_strategy_falls_back_to_os_japanese_when_packaged_internal_has_no_fonts() {
        // Default current Tauri releases omit `_internal/fonts/NotoSansJP[wght].ttf` until the
        // CPUI switch (`--include-cpui-fonts` / `ASTAROT_INCLUDE_CPUI_FONTS=1` is off by default).
        // Verify CPUI cleanly falls back to the OS Japanese font stack without errors.
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("_internal").join("build").join("speechcpp"))
            .expect("create default _internal without fonts");

        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let strategy = resolve_font_strategy_with_override(&folders, None);
        assert_eq!(strategy, FontStrategy::OsJapanese);
        assert_eq!(strategy.font_file_path(), None);

        let env = build_environment(&folders, "0.8.0-cpui");
        let config = open_config(env, true);
        let platform = Platform::noop("0.8.0-cpui", true);
        let (options, _, font_config) = build_window_options(&config, &platform, strategy);
        assert_eq!(font_config.strategy, FontStrategy::OsJapanese);
        assert!(
            !options.fonts.ui.is_empty(),
            "OS Japanese fallback must populate a non-empty UI font stack"
        );
        config.close();
    }

    #[test]
    fn main_window_is_named_astarot_and_draws_its_own_title_bar_on_windows_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folders = AppFolders {
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
        };
        let config = open_config(build_environment(&folders, "0.8.0-cpui"), true);
        let platform = Platform::noop("0.8.0-cpui", true);
        let (options, _, _) = build_window_options(&config, &platform, FontStrategy::OsJapanese);

        // One name for the taskbar, the title bar and the second launch that looks for the window.
        assert_eq!(MAIN_WINDOW_TITLE, "ASTAROT");
        assert_eq!(options.title, MAIN_WINDOW_TITLE);
        assert_eq!(options.decorations, !cfg!(windows), "Linux keeps the system's title bar");
        assert_eq!(window_chrome::CUSTOM_TITLE_BAR, cfg!(windows));
        assert!(!options.transparent, "a transparent window loses its shadow and corners on Windows");
        assert_eq!(options.app_id.as_deref(), Some("io.github.kein5.astarot"));
        assert!(options.icon.is_some(), "the taskbar icon is built in");
        assert_eq!(options.size, (870.0, 654.0));
        assert_eq!(options.min_size, Some((400.0, 200.0)));
        let saved = config.read(keys::MAIN_WINDOW_GEOMETRY);
        assert_eq!((saved["width"].as_f64(), saved["height"].as_f64()), (Some(870.0), Some(654.0)));
        config.close();
    }

    #[test]
    fn cpui_014_overlay_window_options_are_configurable_without_changing_defaults() {
        // Default main window options must keep standard decorations and non-transparent behavior.
        let defaults = Options::new(MAIN_WINDOW_TITLE);
        assert!(defaults.decorations);
        assert!(!defaults.transparent);
        assert!(!defaults.click_through);
        assert!(!defaults.skip_taskbar);
        assert!(defaults.focused);

        // New cpui 0.1.4 overlay window builders must be callable from ASTAROT.
        let overlay = Options::new("ASTAROT Caption Overlay")
            .decorations(false)
            .transparent(true)
            .click_through(true)
            .skip_taskbar(true)
            .focused(false);
        assert!(!overlay.decorations);
        assert!(overlay.transparent);
        assert!(overlay.click_through);
        assert!(overlay.skip_taskbar);
        assert!(!overlay.focused);
    }
}
