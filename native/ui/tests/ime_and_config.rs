//! Mechanical verification of Japanese IME handling and real `astarot-core` config persistence
//! for the CPUI Settings screen.
//!
//! Matches the mechanical verification scope from the Windows UI framework PoC report:
//! 1. Focus moves to the Japanese text input (`output.ime == true`, `output.ime_area.is_some()`).
//! 2. Preedit (`"にほんごにゅうりょく"`) draws inline without leaking into `Config`.
//! 3. Clause conversion (`"日本語入力"` with target clause `"日本語"`) updates pixels and keeps a
//!    valid `ime_area` without leaking into `Config`.
//! 4. Commit (`"日本語入力"`) updates the field, writes directly to `astarot-core::config::Config`,
//!    advances `ime_area.x` by the committed text width, and persists to `config.json`.

use std::path::Path;
use std::sync::Arc;

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{Config, Environment, Platform as CorePlatform, SaveOutcome, keys};
use astarot_platform::Platform;
use astarot_ui::settings::{
    font_summary, format_save_failure_message, format_scaling_label, packaged_font_label,
    theme_from_config,
};
use astarot_ui::settings_frame::PageId;
use astarot_ui::SettingsApp;
use cpui::{App, Color, Context, FontWeight, FrameOutput, Key, Offscreen};
use segal_cpui::{FontConfig, FontStrategy, PRESETS, ReadoutTone, SegalPalette, SegalTheme, ThemeColors};
use serde_json::json;

fn open_temp_config(dir: &Path) -> Arc<Config> {
    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![Environment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

/// Opens a page of the settings and draws it. The groups that stood on one page are on the pages
/// the Tauri app has them on: translation on Translation, the display group on Appearance.
fn open_page(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, page: PageId) {
    app.settings_frame_mut().open_page(page);
    let _ = ctx.frame(target, app);
    let _ = ctx.frame(target, app);
}

/// Presses Tab until the control named `name` has the keyboard, past the search, the uses and the
/// menu of pages, and returns the frame that focused it.
fn tab_to(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, name: &str) -> FrameOutput {
    for _ in 0..60 {
        ctx.input.push_key(Key::Tab);
        let output = ctx.frame(target, app);
        let tree = ctx.accessibility();
        if tree.nodes.iter().any(|(id, node)| *id == tree.focus && node.label() == Some(name)) {
            return output;
        }
    }
    panic!("Tab never reached {name}");
}

fn pixel_diff_count(a: &[u32], b: &[u32]) -> usize {
    a.iter().zip(b.iter()).filter(|(x, y)| x != y).count()
}

fn maybe_dump_ppm(name: &str, target: &Offscreen) {
    let Ok(dir) = std::env::var("ASTAROT_CPUI_IME_SHOTS_DIR") else {
        return;
    };
    let snap = target.snapshot();
    if snap.width == 0 || snap.height == 0 {
        return;
    }
    let out_dir = Path::new(&dir);
    let _ = std::fs::create_dir_all(out_dir);
    let path = out_dir.join(format!("{name}.ppm"));
    let mut bytes = format!("P6\n{} {}\n255\n", snap.width, snap.height).into_bytes();
    bytes.reserve((snap.width * snap.height * 3) as usize);
    for &argb in &snap.pixels {
        bytes.push(((argb >> 16) & 0xff) as u8);
        bytes.push(((argb >> 8) & 0xff) as u8);
        bytes.push((argb & 0xff) as u8);
    }
    let _ = std::fs::write(path, bytes);
}

#[test]
fn ime_preedit_clause_commit_and_ime_area_work_with_real_core_config() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let platform = Platform::noop("0.8.0-cpui-test", true);
    // The underline is clipped to the input line. Keep its baseline and descent consistent
    // across runners by using the same Japanese font as the packaged app.
    let font_config = FontConfig::default().with_strategy(FontStrategy::FontFile {
        path: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fonts/NotoSansJP[wght].ttf"),
        fallback_os: false,
    });
    let font_set = font_config.to_cpui_font_set();
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);

    let mut target =
        Offscreen::with_fonts(860.0, 640.0, 1.25, &font_set).expect("offscreen target");
    let mut ctx = Context::new(theme.to_cpui_theme());
    let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    // Frame 1: initial render (no focus yet).
    let out_initial = ctx.frame(&mut target, &mut app);
    assert!(out_initial.drawn);
    assert!(!out_initial.ime);
    maybe_dump_ppm("ime_01_initial", &target);

    // Frame 2: Tab 1 focuses the page heading's info mark; after the search, the uses and the
    // menu of pages, Tab reaches the first setting control (Japanese IME TextInput).
    ctx.input.push_key(Key::Tab);
    let out_heading_info = ctx.frame(&mut target, &mut app);
    assert!(!out_heading_info.ime, "heading info mark must not enable IME");
    let out_focused = tab_to(&mut ctx, &mut target, &mut app, "追加の指示");
    assert!(out_focused.ime, "focusing the text input must enable IME");
    let area_empty = out_focused
        .ime_area
        .expect("focused text input must report ime_area");
    assert!(area_empty.x > 0.0 && area_empty.y > 0.0 && area_empty.h > 0.0);
    let pixels_focused = target.snapshot().pixels.clone();
    maybe_dump_ppm("ime_02_focused", &target);

    // Frame 3: Preedit (uncommitted hiragana) draws inline and does not leak into Config.
    ctx.input.preedit = "にほんごにゅうりょく".to_string();
    ctx.input.preedit_cursor = None;
    let out_preedit = ctx.frame(&mut target, &mut app);
    assert!(out_preedit.ime);
    let area_preedit = out_preedit
        .ime_area
        .expect("ime_area must remain present during preedit");
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "",
        "uncommitted preedit must not be written to core Config"
    );
    let pixels_preedit = target.snapshot().pixels.clone();
    assert!(
        pixel_diff_count(&pixels_focused, &pixels_preedit) > 100,
        "preedit text and underline must render inside the text input"
    );
    maybe_dump_ppm("ime_03_preedit", &target);

    // Frame 4: Clause conversion — target clause "日本語" gets thick underline, "入力" thin underline.
    ctx.input.preedit = "日本語入力".to_string();
    ctx.input.preedit_cursor = Some((0, "日本語".len()));
    let out_clause = ctx.frame(&mut target, &mut app);
    assert!(out_clause.ime);
    let area_clause = out_clause
        .ime_area
        .expect("ime_area must remain present during clause conversion");
    assert!(area_clause.x > 0.0 && area_clause.y > 0.0 && area_clause.h > 0.0);
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "",
        "uncommitted clause conversion must not be written to core Config"
    );
    let pixels_clause = target.snapshot().pixels.clone();
    assert!(
        pixel_diff_count(&pixels_preedit, &pixels_clause) > 50,
        "clause conversion must update rendered glyphs/underlines"
    );
    maybe_dump_ppm("ime_04_clause", &target);

    // Frame 5: Commit "日本語入力" -> writes to Config and advances ime_area.x.
    ctx.input.preedit.clear();
    ctx.input.preedit_cursor = None;
    ctx.input.text = "日本語入力".to_string();
    let out_commit = ctx.frame(&mut target, &mut app);
    assert!(out_commit.ime);
    let area_commit = out_commit
        .ime_area
        .expect("ime_area must remain present after commit");
    assert_eq!(app.snapshot().llm_instructions, "日本語入力");
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "",
        "typing alone saves nothing: the field saves on Enter or when it is left"
    );
    assert!(
        area_commit.x > area_empty.x + 20.0,
        "ime_area.x should advance right after commit: before={}, after={}",
        area_empty.x,
        area_commit.x
    );
    let pixels_commit = target.snapshot().pixels.clone();
    assert!(
        pixel_diff_count(&pixels_clause, &pixels_commit) > 50,
        "commit must clear composition underline and settle text"
    );
    maybe_dump_ppm("ime_05_commit", &target);

    // Frame 6: Enter saves what is typed, as in the Tauri app's field.
    ctx.input.push_key(Key::Enter);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "日本語入力",
        "committed Japanese text must be written to astarot-core Config on Enter"
    );

    if let Ok(shot_dir) = std::env::var("ASTAROT_CPUI_IME_SHOTS_DIR") {
        let report = format!(
            concat!(
                "{{\n",
                "  \"window\": [860.0, 640.0],\n",
                "  \"scale\": 1.25,\n",
                "  \"ime_area_empty\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"ime_area_preedit\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"ime_area_clause\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"ime_area_commit\": {{\"x\": {:.2}, \"y\": {:.2}, \"w\": {:.2}, \"h\": {:.2}}},\n",
                "  \"committed_value_in_config\": \"{}\"\n",
                "}}\n"
            ),
            area_empty.x,
            area_empty.y,
            area_empty.w,
            area_empty.h,
            area_preedit.x,
            area_preedit.y,
            area_preedit.w,
            area_preedit.h,
            area_clause.x,
            area_clause.y,
            area_clause.w,
            area_clause.h,
            area_commit.x,
            area_commit.y,
            area_commit.w,
            area_commit.h,
            config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        );
        let _ = std::fs::write(Path::new(&shot_dir).join("ime_mechanical_report.json"), report);
    }

    // Persist to disk and verify a fresh Config instance reloads the value from config.json.
    config.save_now();
    config.close();

    let reloaded = open_temp_config(dir.path());
    assert_eq!(reloaded.read(keys::LLM_TRANSLATION_INSTRUCTIONS), "日本語入力");
    reloaded.close();
}

#[test]
fn settings_screen_reads_and_renders_real_persisted_values_including_narrow_layout() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    config
        .write(keys::FONT_FAMILY, "BIZ UDGothic".to_string())
        .expect("font");
    config.write(keys::UI_SCALING, 115).expect("scaling");
    config.write(keys::ENABLE_FOREGROUND, true).expect("foreground");
    config
        .write(keys::AUTO_CLEAR_MESSAGE_BOX, false)
        .expect("auto clear");

    let platform = Platform::noop("0.8.0-cpui-test", true);
    let font_config = FontConfig::from_user_family("BIZ UDGothic");
    let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    let snap = app.snapshot();
    assert_eq!(snap.font_family, "BIZ UDGothic");
    assert_eq!(snap.ui_scaling, 115);
    assert!(snap.foreground);
    assert!(!snap.auto_clear_message_box);

    // Narrow layout (< 700 logical px) stacks labels above controls cleanly.
    let mut narrow_target = Offscreen::new(500.0, 640.0, 1.0).expect("narrow offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let out = ctx.frame(&mut narrow_target, &mut app);
    assert!(out.drawn);

    // Minimum window size (400×300) keeps the scrollable form and pinned Save/Reload footer intact.
    let font_set = FontConfig::default().to_cpui_font_set();
    let mut min_target =
        Offscreen::with_fonts(400.0, 300.0, 1.0, &font_set).expect("min-size offscreen");
    let out_min = ctx.frame(&mut min_target, &mut app);
    assert!(out_min.drawn);
    maybe_dump_ppm("ime_06_min_400x300", &min_target);

    config.close();
}

#[test]
fn secret_keys_including_papago_client_id_are_redacted_and_high_ui_scaling_is_preserved() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    config
        .write(keys::PAPAGO_CLIENT_ID, "secret-papago-client-id-xyz".to_string())
        .expect("write papago id");
    config.write(keys::UI_SCALING, 175).expect("write ui_scaling=175");

    let platform = Platform::noop("0.8.0-cpui-test", true);
    let mut app = SettingsApp::new(Arc::clone(&config), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    // Every core secret setting (including PAPAGO_CLIENT_ID) and UI sensitive token must be redacted.
    for key in [
        "PAPAGO_CLIENT_ID",
        "AUTH_KEYS",
        "TRANSCRIPTION_AUTH_KEYS",
        "WEBSOCKET_AUTH_TOKEN",
        "OCR_PORTAL_RESTORE_TOKEN",
    ] {
        if let Some(display) = app.config_row_display(key) {
            assert_eq!(
                display,
                format!("{key} = <redacted>"),
                "sensitive key {key} must be redacted in settings inventory"
            );
        }
    }
    assert_eq!(
        app.config_row_display("PAPAGO_CLIENT_ID"),
        Some("PAPAGO_CLIENT_ID = <redacted>")
    );

    // Saved UI_SCALING=175 must stay 175 in state, theme, and persisted Config after rendering frames.
    assert_eq!(app.snapshot().ui_scaling, 175);
    assert_eq!(app.theme().ui_scaling_percent, 175);

    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    assert_eq!(app.snapshot().ui_scaling, 175);
    assert_eq!(app.theme().ui_scaling_percent, 175);
    assert_eq!(config.read(keys::UI_SCALING), 175);

    config.close();
}

#[test]
fn layout_keeps_usable_body_height_at_400x300_200_percent_and_860x640_100_percent() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let platform = Platform::noop("0.8.0-cpui-test", true);

    // 860×640 @ 100%: split layout keeps spacious body AND footer inside viewport.
    let mut app_normal = SettingsApp::new(Arc::clone(&config), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut normal_target = Offscreen::new(860.0, 640.0, 1.0).expect("860x640");
    let mut ctx_normal = Context::new(app_normal.theme().to_cpui_theme());
    assert!(app_normal.last_layout().is_none(), "no layout metrics before first frame");
    assert!(ctx_normal.frame(&mut normal_target, &mut app_normal).drawn);
    let _ = ctx_normal.frame(&mut normal_target, &mut app_normal);
    let normal_layout = app_normal.last_layout().expect("settled 860x640 layout");
    assert!(!normal_layout.unified_scroll);
    assert!(
        normal_layout.body_rect.h >= 200.0,
        "860x640 body_rect.h too small: {:?}",
        normal_layout.body_rect
    );
    assert_eq!(
        normal_layout.footer_rect.h, 0.0,
        "860x640 diagnostic footer stays hidden without errors or developer tools: {:?}",
        normal_layout.footer_rect
    );

    // 400×300 @ 200% (plus saved out-of-range 225%): unified root scroll keeps full body height
    // and distinguishes applied 200% from saved 225% without mutating Config.
    config.write(keys::UI_SCALING, 225).expect("write 225");
    let mut app_high = SettingsApp::new(
        Arc::clone(&config),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled();
    assert_eq!(app_high.snapshot().ui_scaling, 225);
    assert_eq!(app_high.theme().ui_scaling_percent, 200);
    assert_eq!(format_scaling_label(225, 200), "適用 200%（保存 225%）");
    assert_eq!(format_scaling_label(175, 175), "175%");

    let mut min_target = Offscreen::new(400.0, 300.0, 1.0).expect("400x300");
    let mut ctx_high = Context::new(app_high.theme().to_cpui_theme());
    assert!(app_high.last_layout().is_none(), "no layout metrics before first frame");
    assert!(ctx_high.frame(&mut min_target, &mut app_high).drawn);
    let _ = ctx_high.frame(&mut min_target, &mut app_high);
    let min_layout = app_high.last_layout().expect("settled 400x300 layout");
    assert!(min_layout.unified_scroll);
    assert!(
        min_layout.body_rect.h >= 250.0,
        "400x300 @ 200% body scroll must not collapse: {:?}",
        min_layout.body_rect
    );
    assert_eq!(min_layout.footer_rect.h, 0.0);
    assert_eq!(config.read(keys::UI_SCALING), 225);

    config.close();
}

#[test]
fn load_failed_warning_persists_without_retry_claim_and_distinguishes_write_failure() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    // A directory at `config.json` causes an unreadable I/O error on both Windows and Linux,
    // triggering core's startup `load_failed` callback without scheduling retries.
    std::fs::create_dir(dir.path().join("config.json")).expect("create blocking config.json dir");

    let config = open_temp_config(dir.path());
    let mut app = SettingsApp::new(
        Arc::clone(&config),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled();

    let (tone, msg) = app.effective_status();
    assert_eq!(tone, ReadoutTone::Failed);
    assert!(msg.contains("再起動"), "load_failed should advise restart: {msg}");
    assert!(
        !msg.contains("再試行"),
        "load_failed must not claim automatic retry: {msg}"
    );

    // An in-memory edit (committed via IME) must NOT clear the active load_failed warning.
    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let _ = ctx.frame(&mut target, &mut app);
    // Tab goes past the heading info mark, the search and the menu to the Japanese IME TextInput.
    let _ = tab_to(&mut ctx, &mut target, &mut app, "追加の指示");
    ctx.input.text = "変更テスト".to_string();
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.push_key(Key::Enter);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(
        config.read(keys::LLM_TRANSLATION_INSTRUCTIONS),
        "変更テスト",
        "in-memory edit must reach core Config before asserting warning persistence"
    );

    let (tone_after, msg_after) = app.effective_status();
    assert_eq!(tone_after, ReadoutTone::Failed);
    assert!(msg_after.contains("再起動"));
    assert!(app.snapshot().last_error.is_some());

    let write_err = format_save_failure_message("permission_denied");
    assert!(write_err.contains("自動で再試行"));
    assert!(format_save_failure_message("load_failed").contains("再起動"));
    assert_eq!(app.save_now(), SaveOutcome::LoadBlocked);
    assert_eq!(app.snapshot().save_count, 0);

    config.close();
}

#[test]
fn delayed_failure_callback_cannot_resurrect_warning_after_recovery() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let mut app = SettingsApp::new(
        Arc::clone(&config),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled();

    // Induce a real write failure (which also spawns core's background `on_failed` thread).
    let cfg_path = dir.path().join("config.json");
    if cfg_path.is_file() {
        std::fs::remove_file(&cfg_path).expect("remove config.json");
    }
    std::fs::create_dir(&cfg_path).expect("block config.json with dir");

    let failed_outcome = app.save_now();
    assert!(
        matches!(failed_outcome, SaveOutcome::Failed { .. }),
        "expected write failure, got {failed_outcome:?}"
    );
    assert_eq!(app.effective_status().0, ReadoutTone::Failed);
    assert_eq!(app.snapshot().save_count, 0);

    // Immediately recover before/while the spawned failure thread executes.
    std::fs::remove_dir(&cfg_path).expect("unblock config.json");
    assert_eq!(app.save_now(), SaveOutcome::Saved);
    assert_eq!(app.snapshot().save_count, 1);

    // Give any spawned failure notification thread time to finish, then re-poll and render.
    std::thread::sleep(std::time::Duration::from_millis(80));
    app.poll_persistence_status();
    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);

    let (tone, msg) = app.effective_status();
    assert_eq!(tone, ReadoutTone::Active, "recovered status must stay healthy: {msg}");
    assert!(app.snapshot().last_error.is_none());

    config.close();
}

#[test]
fn malformed_config_backup_path_is_surfaced_to_ui() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("config.json"), "{ invalid json").expect("write malformed");

    let config = open_temp_config(dir.path());
    let mut app = SettingsApp::new(
        Arc::clone(&config),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled();

    let backup = app
        .unreadable_backup()
        .expect("backup path must be surfaced when malformed config.json is moved aside")
        .to_path_buf();
    assert!(backup.is_file());
    let (tone, msg) = app.effective_status();
    assert_eq!(tone, ReadoutTone::Warning);
    assert!(
        msg.contains(&backup.display().to_string()),
        "warning must include backup path: {msg}"
    );

    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);

    config.close();
}

#[test]
fn settings_compute_device_selector_binds_to_enumerated_devices_and_reconciles_compute_type() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let gpu = serde_json::json!({
        "device": "directml",
        "device_index": 0,
        "device_name": "DirectML GPU 0",
        "compute_types": ["auto", "float16", "int8"],
        "restart_required": true
    });
    let env = Environment {
        version: "0.8.0-cpui-test".to_string(),
        state_dir: dir.path().to_path_buf(),
        app_dir: dir.path().to_path_buf(),
        data_dir: dir.path().to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![Environment::cpu_device(), gpu],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    let config = Config::open_with(env, MemoryStore::new());
    config
        .write(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, "float32".to_string())
        .expect("write float32 on cpu");

    let mut app = SettingsApp::new(
        Arc::clone(&config),
        Platform::noop("0.8.0-cpui-test", true),
        FontConfig::default(),
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled();

    // Enumerated devices must populate SettingsApp directly (not hardcoded).
    assert_eq!(app.compute_devices().len(), 2);
    assert_eq!(app.compute_devices()[0].device, "cpu");
    assert_eq!(app.compute_devices()[1].device, "directml");
    assert!(app.compute_devices()[1].restart_required);

    // Selecting DirectML (which does not list float32) reconciles compute type to "auto".
    assert!(app.select_compute_device("directml", 0));
    let stored = config.read(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE);
    assert_eq!(stored.device, "directml");
    assert_eq!(stored.device_name, "DirectML GPU 0");
    assert_eq!(config.read(keys::SELECTED_TRANSLATION_COMPUTE_TYPE), "auto");

    // Selecting a supported compute type for DirectML persists cleanly; unsupported type is rejected.
    assert!(app.select_compute_type("float16"));
    assert_eq!(config.read(keys::SELECTED_TRANSLATION_COMPUTE_TYPE), "float16");
    assert!(!app.select_compute_type("float32"));

    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);

    config.close();
}

#[test]
fn bundled_noto_sans_jp_renders_settings_screen_and_distinguishes_heading_bold_from_body_regular() {
    let _language = astarot_i18n::testing::use_language("ja");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repository root");
    let expected_font = repo_root.join("fonts").join("NotoSansJP[wght].ttf");
    assert!(
        expected_font.is_file(),
        "bundled variable font must exist at {}",
        expected_font.display()
    );

    let strategy = FontStrategy::discover_bundled_in(&[repo_root]);
    assert_eq!(
        strategy,
        FontStrategy::FontFile {
            path: expected_font.clone(),
            fallback_os: true,
        },
        "discover_bundled_in must select fonts/NotoSansJP[wght].ttf"
    );

    // 1. Render SettingsApp with bundled Noto Sans JP under the exact Phase 2 sample conditions
    //    (860x640 logical px, 1.25 scale, Dark Studio, reduced motion).
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let platform = Platform::noop("0.8.0-cpui-test", true);
    let font_config = FontConfig::default().with_strategy(strategy);
    let font_set = font_config.to_cpui_font_set();
    assert!(
        font_summary(&font_config).contains("NotoSansJP[wght].ttf"),
        "summary must report bundled font: {}",
        font_summary(&font_config)
    );
    let theme = SegalTheme::dark_studio().with_reduced_motion(true);

    let mut bundled_target =
        Offscreen::with_fonts(860.0, 640.0, 1.25, &font_set).expect("offscreen with bundled font");
    let mut ctx = Context::new(theme.to_cpui_theme());
    let mut app = SettingsApp::new(Arc::clone(&config), platform, font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let out = ctx.frame(&mut bundled_target, &mut app);
    assert!(out.drawn, "settings screen must draw with bundled Noto Sans JP");
    let bundled_snap = bundled_target.snapshot();
    let bg_pixel = bundled_snap.pixels[0];
    let non_bg_pixels = bundled_snap
        .pixels
        .iter()
        .filter(|&&px| px != bg_pixel)
        .count();
    assert!(
        non_bg_pixels > 10_000,
        "settings screen must render substantive UI pixels, got {non_bg_pixels}"
    );
    maybe_dump_ppm("font_01_settings_noto_sans_jp", &bundled_target);

    // 2. Measure ink coverage of identical Japanese text across Thin (100), Regular (400 / body),
    //    and Bold (700 / heading) using ONLY fonts/NotoSansJP[wght].ttf (`fallback_os: false`).
    struct TextSampleApp {
        text: &'static str,
        weight: FontWeight,
    }
    impl App for TextSampleApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            ui.text(self.text)
                .text_size(24.0)
                .font_weight(self.weight)
                .text_color(Color::hex(0xffffff));
        }
    }

    let font_only_set = FontConfig::default()
        .with_strategy(FontStrategy::FontFile {
            path: expected_font,
            fallback_os: false,
        })
        .to_cpui_font_set();

    let sample_text = "設定・音声認識・翻訳・字幕オーバーレイ";
    let measure_ink = |weight: FontWeight, dump_name: &str| -> (u64, usize) {
        let mut target =
            Offscreen::with_fonts(640.0, 96.0, 1.25, &font_only_set).expect("sample offscreen");
        let mut sample_ctx = Context::new(theme.to_cpui_theme());
        let mut sample_app = TextSampleApp {
            text: sample_text,
            weight,
        };
        assert!(sample_ctx.frame(&mut target, &mut sample_app).drawn);
        maybe_dump_ppm(dump_name, &target);
        let snap = target.snapshot();
        let bg = snap.pixels[0];
        let bg_r = i32::try_from((bg >> 16) & 0xff).unwrap_or(0);
        let bg_g = i32::try_from((bg >> 8) & 0xff).unwrap_or(0);
        let bg_b = i32::try_from(bg & 0xff).unwrap_or(0);
        let mut ink_sum: u64 = 0;
        let mut lit_pixels: usize = 0;
        for &argb in &snap.pixels {
            if argb == bg {
                continue;
            }
            let r = i32::try_from((argb >> 16) & 0xff).unwrap_or(0);
            let g = i32::try_from((argb >> 8) & 0xff).unwrap_or(0);
            let b = i32::try_from(argb & 0xff).unwrap_or(0);
            let delta = ((r - bg_r).abs() + (g - bg_g).abs() + (b - bg_b).abs()) as u64;
            if delta > 0 {
                ink_sum += delta;
                lit_pixels += 1;
            }
        }
        (ink_sum, lit_pixels)
    };

    let (ink_thin, px_thin) = measure_ink(FontWeight::THIN, "font_02_weight_100_thin");
    let (ink_regular, px_regular) = measure_ink(FontWeight::NORMAL, "font_03_weight_400_regular");
    let (ink_bold, px_bold) = measure_ink(FontWeight::BOLD, "font_04_weight_700_bold");

    assert!(
        ink_thin > 0 && px_thin > 500,
        "Thin (100) Japanese glyphs must render from NotoSansJP[wght].ttf: ink={ink_thin}, px={px_thin}"
    );
    assert!(
        ink_regular > ink_thin * 13 / 10,
        "Regular (400 / body) must be clearly heavier than Thin (100), confirming cpui pins wght=400 instead of the font's 100 default: regular={ink_regular}, thin={ink_thin}"
    );
    assert!(
        ink_bold > ink_regular * 12 / 10,
        "Bold (700 / heading) must be clearly heavier than Regular (400 / body): bold={ink_bold}, regular={ink_regular}"
    );

    if let Ok(shot_dir) = std::env::var("ASTAROT_CPUI_IME_SHOTS_DIR") {
        let report = format!(
            concat!(
                "{{\n",
                "  \"window\": [860.0, 640.0],\n",
                "  \"scale\": 1.25,\n",
                "  \"settings_non_bg_pixels\": {},\n",
                "  \"sample_text\": \"{}\",\n",
                "  \"thin_100\": {{\"ink_sum\": {}, \"lit_pixels\": {}}},\n",
                "  \"regular_400\": {{\"ink_sum\": {}, \"lit_pixels\": {}}},\n",
                "  \"bold_700\": {{\"ink_sum\": {}, \"lit_pixels\": {}}},\n",
                "  \"regular_to_thin_ratio\": {:.3},\n",
                "  \"bold_to_regular_ratio\": {:.3}\n",
                "}}\n"
            ),
            non_bg_pixels,
            sample_text,
            ink_thin,
            px_thin,
            ink_regular,
            px_regular,
            ink_bold,
            px_bold,
            ink_regular as f64 / ink_thin as f64,
            ink_bold as f64 / ink_regular as f64,
        );
        let _ = std::fs::write(Path::new(&shot_dir).join("font_mechanical_report.json"), report);
    }

    config.close();
}

/// The read-aloud volume is no setting of a settings page (`docs/spec/data-and-persistence.md`,
/// "No settings page shows them"): the VR UI's route window changes it. The screen neither shows
/// it nor touches the saved value.
#[test]
fn settings_screen_leaves_the_read_aloud_volume_to_the_route_window() {
    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    config.write(keys::TTS_OUTPUT_VOLUME, 200).expect("volume");
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    // Tall enough for every group to be laid out.
    let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    let said = |ctx: &mut Context, needle: &str| {
        ctx.accessibility().nodes.iter().any(|(_, n)| {
            [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(needle))
        })
    };
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);
    assert!(said(&mut ctx, "UIサイズ"), "the display group is drawn");
    assert!(!said(&mut ctx, "読み上げの音量"));
    for page in [PageId::Translation, PageId::Transcription] {
        open_page(&mut ctx, &mut target, &mut app, page);
        assert!(!said(&mut ctx, "読み上げの音量"), "{page:?}");
    }
    assert_eq!(config.read(keys::TTS_OUTPUT_VOLUME), 200);
}

/// What a screen reader says for each control: the item's name alone, as in the Tauri app, and
/// for the slider its value. The row's description is the control's description, not part of its
/// name.
#[test]
fn settings_controls_are_named_by_their_items_and_the_slider_says_its_value() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    config.write(keys::UI_SCALING, 120).expect("scaling");
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    let _ = ctx.frame(&mut target, &mut app);

    let named = |nodes: &[(cpui::accesskit::NodeId, cpui::accesskit::Node)], role: Role| -> Vec<String> {
        nodes.iter().filter(|(_, n)| n.role() == role).filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
    };
    // The translation page, then the appearance page, which the rest of the test reads.
    let translation = ctx.accessibility().nodes;
    assert_eq!(
        named(&translation, Role::ComboBox),
        ["翻訳モデル", "AI翻訳の処理デバイス", "処理タイプ", "Plamoモデルを選択", "Geminiモデルを選択", "OpenAIモデルを選択", "Groqモデルを選択", "OpenRouterモデルを選択", "LM Studioモデルを選択", "Ollamaモデルを選択", "サーバーのモデル"]
    );
    let fields = named(&translation, Role::TextInput);
    assert_eq!(fields.first().map(String::as_str), Some("設定を検索"));
    for field in ["追加の指示", "LM Studio の URL", "サーバーの URL"] {
        assert!(fields.iter().any(|name| name == field), "{field}: {fields:?}");
    }
    // A key is typed into a field that hides it.
    assert!(named(&translation, Role::PasswordInput).iter().any(|name| name == "DeepL APIキー" || name.starts_with("DeepL")), "{:?}", named(&translation, Role::PasswordInput));
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);
    let nodes = ctx.accessibility().nodes;
    assert_eq!(named(&nodes, Role::ComboBox), ["UIの言語", "テーマ", "使用フォント"]);

    let (_, slider) = nodes.iter().find(|(_, n)| n.role() == Role::Slider).expect("the UI size slider");
    assert_eq!(slider.label(), Some("UIサイズ"));
    assert_eq!(slider.value(), Some("120 %"));
    assert_eq!(slider.numeric_value(), Some(120.0));

    // Stepped by a screen reader: once the change is drawn, the words follow the number.
    let slider_id = nodes.iter().find(|(_, n)| n.role() == Role::Slider).map(|(id, _)| *id).expect("slider id");
    assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
        action: cpui::accesskit::Action::Increment,
        target_tree: cpui::accesskit::TreeId::ROOT,
        target_node: slider_id,
        data: None,
    }));
    // The frame that takes the step, and the one it asks for.
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let after = ctx.accessibility().nodes;
    let (_, slider) = after.iter().find(|(_, n)| n.role() == Role::Slider).expect("the UI size slider");
    // One step is 10%, as on the Tauri app's slider.
    assert_eq!(slider.numeric_value(), Some(130.0));
    assert_eq!(slider.value(), Some("130 %"));
    assert_eq!(slider.numeric_value_step(), Some(10.0));
    assert_eq!(config.read(keys::UI_SCALING), 130);

    // A size saved between two steps (the slider stepped by 5% before) stays as it is until the
    // user moves the slider, and then goes onto the steps.
    config.write(keys::UI_SCALING, 115).expect("scaling");
    let mut between = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut ctx = Context::new(between.theme().to_cpui_theme());
    open_page(&mut ctx, &mut target, &mut between, PageId::Appearance);
    assert_eq!(config.read(keys::UI_SCALING), 115, "drawing the slider changes nothing");
    let shown = ctx.accessibility().nodes;
    let slider_id = shown.iter().find(|(_, n)| n.role() == Role::Slider).map(|(id, _)| *id).expect("slider id");
    assert!(ctx.accessibility_action(cpui::accesskit::ActionRequest {
        action: cpui::accesskit::Action::Increment,
        target_tree: cpui::accesskit::TreeId::ROOT,
        target_node: slider_id,
        data: None,
    }));
    let _ = ctx.frame(&mut target, &mut between);
    let _ = ctx.frame(&mut target, &mut between);
    let moved: i64 = config.read(keys::UI_SCALING);
    assert_eq!(moved, 120, "onto the next step up");
    use astarot_ui::settings::onto_ui_scaling_steps;
    assert_eq!(onto_ui_scaling_steps(115, 105), 110, "and the next step down");
    assert_eq!(onto_ui_scaling_steps(115, 155), 150, "a drag ends on a step too");
    assert_eq!(onto_ui_scaling_steps(120, 130), 130, "from a step, a step");
    assert_eq!((onto_ui_scaling_steps(45, 40), onto_ui_scaling_steps(195, 200)), (40, 200), "the ends are steps");

    // No control's name carries a description or a setting's key.
    for (_, node) in nodes.iter().filter(|(_, n)| !matches!(n.role(), Role::Note | Role::Button | Role::Label)) {
        let name = node.label().unwrap_or_default();
        assert!(!name.contains(" — ") && !name.contains("UI_SCALING") && !name.contains("FONT_FAMILY"), "{name}");
    }
    config.close();
}
/// The four switches under the display settings stand one to a row, named by their rows, and
/// the two that need a word of explanation have it as their description.
#[test]
fn settings_switches_stand_one_to_a_row_with_their_names() {
    let _language = astarot_i18n::testing::use_language("ja");
    use cpui::accesskit::Role;

    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);

    let nodes = ctx.accessibility().nodes;
    let switches: Vec<(String, f64)> = nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Switch)
        .map(|(_, n)| (n.label().unwrap_or_default().to_owned(), n.bounds().map_or(0.0, |b| b.y0)))
        .collect();
    let names: Vec<&str> = switches.iter().map(|(name, _)| name.as_str()).collect();
    // In the order of the Tauri app's pages.
    // The check for updates at start is on the Updater page, as in the Tauri app.
    assert_eq!(names, ["常に手前に表示", "再送信ボタンを表示する", "送信後はメッセージ入力欄を空にする"]);
    // One row each: every switch is below the one before it.
    for pair in switches.windows(2) {
        assert!(pair[1].1 > pair[0].1 + 1.0, "{pair:?}");
    }
    // What one of them does is said as its description.
    let said = |name: &str, description: &str| nodes.iter().any(|(_, n)| n.label() == Some(name) && n.description() == Some(description));
    assert!(said("再送信ボタンを表示する", "送信したメッセージにポインターを重ねると、再送信ボタンが出ます"));

    // Every switch has its name drawn beside it, with or without a description: level with
    // the switch, to its left (this window is wide enough for two columns), and in ink.
    let snap = target.snapshot();
    for (_, switch) in nodes.iter().filter(|(_, n)| n.role() == Role::Switch) {
        let name = switch.label().expect("a switch's name");
        let at = switch.bounds().expect("a switch's place");
        let label = nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label && n.value() == Some(name))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("no name is drawn for the switch {name:?}"));
        assert!(label.x1 <= at.x0, "{name}: the name stands left of its switch: {label:?}, switch {at:?}");
        let (label_middle, switch_middle) = ((label.y0 + label.y1) / 2.0, (at.y0 + at.y1) / 2.0);
        assert!(
            (label_middle - switch_middle).abs() <= 1.5,
            "{name}: the name is level with its switch: {label:?}, switch {at:?}"
        );
        let first = snap.pixels[(label.y0 as u32 * snap.width + label.x0 as u32) as usize];
        let inked = (label.y0 as u32..label.y1 as u32)
            .any(|y| (label.x0 as u32..label.x1 as u32).any(|x| snap.pixels[(y * snap.width + x) as usize] != first));
        assert!(inked, "{name}: the name is drawn: {label:?}");
    }
    config.close();
}

/// The extra instructions for translation save as the Tauri app's field saves them: on Enter
/// and when the field is left, not while typing; Escape puts the saved text back; text the
/// core would refuse is not sent, and what is wrong is said under the field.
#[test]
fn instructions_are_saved_on_enter_or_on_leaving_the_field_and_escape_puts_them_back() {
    let _language = astarot_i18n::testing::use_language("ja");
    const SAVED: &str = "敬語を使わない";
    let font_set = FontConfig::default().to_cpui_font_set();
    // A screen with saved instructions and keyboard focus in their field.
    let open = || {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_temp_config(dir.path());
        config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, SAVED.to_string()).expect("instructions");
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        let _ = ctx.frame(&mut target, &mut app);
        // Move focus past the frame's search, uses and menu to the instructions' field.
        let _ = tab_to(&mut ctx, &mut target, &mut app, "追加の指示");
        (dir, config, app, target, ctx)
    };
    let saved = |config: &Config| -> String { config.read(keys::LLM_TRANSLATION_INSTRUCTIONS) };
    let type_text = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, text: &str| {
        ctx.input.text = text.to_string();
        let _ = ctx.frame(target, app);
        app.snapshot().llm_instructions
    };
    let press = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, key: Key| {
        ctx.input.push_key(key);
        let _ = ctx.frame(target, app);
        let _ = ctx.frame(target, app);
    };

    // Typing changes the field, not the setting; Escape puts the saved text back.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let typed = type_text(&mut ctx, &mut target, &mut app, "短く訳す");
    assert!(typed.ends_with("短く訳す") && typed != SAVED, "{typed}");
    assert_eq!(saved(&config), SAVED);
    // The text put back is drawn without another input: by the frame that takes the key, or by
    // the next one, which that frame then asks for itself.
    ctx.input.push_key(Key::Escape);
    let repaint = ctx.frame(&mut target, &mut app).repaint;
    let shown = ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.role() == cpui::accesskit::Role::TextInput && n.label() == Some("追加の指示") && n.value() == Some(SAVED)
    });
    assert!(repaint || shown, "Escape shows the saved text or asks for the frame that does");
    press(&mut ctx, &mut target, &mut app, Key::Escape);
    assert_eq!(app.snapshot().llm_instructions, SAVED);
    assert_eq!(saved(&config), SAVED);
    config.close();

    // Enter saves.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let typed = type_text(&mut ctx, &mut target, &mut app, "短く訳す");
    press(&mut ctx, &mut target, &mut app, Key::Enter);
    assert_eq!(saved(&config), typed);
    assert_eq!(app.llm_instructions_problem(), None);
    config.close();

    // Leaving the field saves, as Enter does.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let typed = type_text(&mut ctx, &mut target, &mut app, "用語は英語のまま");
    assert_eq!(saved(&config), SAVED);
    press(&mut ctx, &mut target, &mut app, Key::Tab);
    assert_eq!(saved(&config), typed);
    config.close();

    // Closing the window leaves the field too.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let typed = type_text(&mut ctx, &mut target, &mut app, "丁寧に");
    assert_eq!(saved(&config), SAVED);
    assert!(app.close_requested(cpui::Window::MAIN));
    assert_eq!(saved(&config), typed);
    config.close();

    // A tab pasted in: refused too, and the field says that, not that the text is too long.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let pasted = type_text(&mut ctx, &mut target, &mut app, "A\tB");
    if pasted.contains('\t') {
        press(&mut ctx, &mut target, &mut app, Key::Enter);
        assert_eq!(saved(&config), SAVED);
        assert_eq!(app.llm_instructions_problem(), Some("追加の指示にタブなどの制御文字は使えません。取り除いてください。"));
    } else {
        // The field took the tab out itself: then there is nothing to refuse.
        press(&mut ctx, &mut target, &mut app, Key::Enter);
        assert_eq!(app.llm_instructions_problem(), None);
    }
    config.close();

    // A command to quit or to start again ends the screen as closing does: saved first.
    for command in [astarot_platform::AppCommand::Quit, astarot_platform::AppCommand::Restart] {
        let (_dir, config, mut app, mut target, mut ctx) = open();
        let typed = type_text(&mut ctx, &mut target, &mut app, "固有名詞は訳さない");
        assert_eq!(saved(&config), SAVED);
        let _ = app.apply_command(command.clone());
        assert_eq!(saved(&config), typed, "{command:?}");
        config.close();
    }

    // Instructions saved by another writer after the text was typed are newer than it: leaving
    // the screen does not write the older text over them.
    for command in [None, Some(astarot_platform::AppCommand::Quit), Some(astarot_platform::AppCommand::Restart)] {
        let (_dir, config, mut app, mut target, mut ctx) = open();
        let typed = type_text(&mut ctx, &mut target, &mut app, "固有名詞は訳さない");
        config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
        match command.clone() {
            Some(command) => drop(app.apply_command(command)),
            None => drop(app.close_requested(cpui::Window::MAIN)),
        }
        assert_eq!(saved(&config), "です・ます調で訳す", "{command:?}: {typed} is not written over it");
        // The text is not taken from the field: a window hidden to the tray shows it again, and
        // Escape there puts the newer instructions in.
        assert_eq!(app.snapshot().llm_instructions, typed, "{command:?}: the text stays in the field");
        if command.is_none() {
            // A window made anew has focus nowhere: showing it is not leaving the field, and
            // saves nothing.
            let mut again = Context::new(app.theme().to_cpui_theme());
            let _ = again.frame(&mut target, &mut app);
            let _ = again.frame(&mut target, &mut app);
            assert_eq!(saved(&config), "です・ます調で訳す", "showing the window again saves nothing");
            assert_eq!(app.snapshot().llm_instructions, typed);
            press(&mut ctx, &mut target, &mut app, Key::Escape);
            assert_eq!(app.snapshot().llm_instructions, "です・ます調で訳す", "Escape shows what is saved now");
            assert_eq!(saved(&config), "です・ます調で訳す");
        }
        config.close();
    }

    // Instructions another writer saved before the typing began are older than the text: it is
    // saved over them.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
    let typed = type_text(&mut ctx, &mut target, &mut app, "固有名詞は訳さない");
    assert!(app.close_requested(cpui::Window::MAIN));
    assert_eq!(saved(&config), typed, "typed after the other save, so the newer of the two");
    config.close();
    // Enter and Escape go by what is saved now, not by what the screen once read: text typed
    // back to an older save is written, and Escape shows the newest save.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
    let _ = type_text(&mut ctx, &mut target, &mut app, "x");
    press(&mut ctx, &mut target, &mut app, Key::Escape);
    assert_eq!(app.snapshot().llm_instructions, "です・ます調で訳す", "Escape shows the newest save");
    config.close();
    let (_dir, config, mut app, mut target, mut ctx) = open();
    config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
    // Tab focus selects the whole text: typing the older save replaces it with the same text.
    let typed = type_text(&mut ctx, &mut target, &mut app, SAVED);
    assert_eq!(typed, SAVED);
    press(&mut ctx, &mut target, &mut app, Key::Enter);
    assert_eq!(saved(&config), SAVED, "Enter writes what the field shows");
    config.close();

    // Text too long to save stays typed against what was saved then: instructions saved
    // elsewhere after it are still the newer ones when the screen is left again.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let _ = type_text(&mut ctx, &mut target, &mut app, &"あ".repeat(501));
    assert!(app.close_requested(cpui::Window::MAIN));
    assert_eq!(saved(&config), SAVED, "refused");
    config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
    press(&mut ctx, &mut target, &mut app, Key::Backspace);
    assert_eq!(app.snapshot().llm_instructions.chars().count(), 500, "short enough to save before the second close");
    assert!(app.close_requested(cpui::Window::MAIN));
    assert_eq!(saved(&config), "です・ます調で訳す", "the shortened text is older than the other save");
    config.close();

    // A field nobody typed in is left without a save: the text it shows is not written over
    // instructions saved elsewhere since.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
    press(&mut ctx, &mut target, &mut app, Key::Tab);
    assert_eq!(saved(&config), "です・ます調で訳す", "tabbing through writes nothing");
    config.close();
    // Enter there is the user's word for "save this": what the field shows is written.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, "です・ます調で訳す".to_string()).expect("another writer");
    press(&mut ctx, &mut target, &mut app, Key::Enter);
    assert_eq!(saved(&config), SAVED, "Enter writes what the field shows");
    config.close();

    // More than 500 characters: not saved, and the field says why, with the count.
    let (_dir, config, mut app, mut target, mut ctx) = open();
    let long = type_text(&mut ctx, &mut target, &mut app, &"あ".repeat(501));
    let count = long.chars().count();
    assert!(count > 500, "{count}");
    press(&mut ctx, &mut target, &mut app, Key::Enter);
    assert_eq!(saved(&config), SAVED, "the core is not asked to save what it would refuse");
    let problem = app.llm_instructions_problem().expect("a problem is said").to_string();
    assert_eq!(problem, format!("追加の指示は1行で500文字までです。いまは{count}文字なので、短くしてください。"));
    let nodes = ctx.accessibility().nodes;
    assert!(
        nodes.iter().any(|(_, n)| n.value() == Some(problem.as_str()) || n.label() == Some(problem.as_str())),
        "the problem is drawn under the field"
    );
    // The problem is about that text: it goes when the text changes.
    press(&mut ctx, &mut target, &mut app, Key::Backspace);
    assert_eq!(app.llm_instructions_problem(), None);
    config.close();
}

/// The list of every core setting and the buttons that save now and read the settings again
/// are tools for work on the app: a user's screen is without them, and keeps the line that says
/// what was changed last or that a save failed.
#[test]
fn settings_screen_shows_the_developer_tools_only_when_asked() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    let said = |developer_tools: bool| {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_temp_config(dir.path());
        let font_config = FontConfig::default();
        let font_set = font_config.to_cpui_font_set();
        let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
            .with_close_config_on_exit(false)
            .with_bench_disabled()
            .with_developer_tools(developer_tools);
        assert_eq!(app.shows_developer_tools(), developer_tools);
        // Tall enough for everything under the settings to be laid out.
        let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        assert!(ctx.frame(&mut target, &mut app).drawn);
        let _ = ctx.frame(&mut target, &mut app);
        let nodes = ctx.accessibility().nodes;
        let buttons: Vec<String> = nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        let texts: Vec<String> = nodes
            .iter()
            .flat_map(|(_, n)| [n.label(), n.value(), n.description()])
            .flatten()
            .map(str::to_owned)
            .collect();
        config.close();
        (buttons, texts)
    };
    let has = |texts: &[String], needle: &str| texts.iter().any(|text| text.contains(needle));

    let (buttons, texts) = said(false);
    assert!(!buttons.iter().any(|name| name == "今すぐ保存" || name == "コアから再読み込み" || name.ends_with("を選択")), "{buttons:?}");
    assert!(!has(&texts, "コア設定一覧"));
    assert!(!has(&texts, "AUTH_KEYS ="), "no saved value is listed");
    assert!(!has(&texts, "設定を読み込みました"), "diagnostic footer stays hidden without developer tools or errors");
    assert!(buttons.iter().any(|name| name == "読み上げを停止"), "top bar stop stays visible: {buttons:?}");
    assert!(has(&texts, "このページの変更はすぐに反映されます"), "top bar immediate-apply notice stays visible");

    let (buttons, texts) = said(true);
    for name in ["今すぐ保存", "コアから再読み込み", "AUTH_KEYSを選択"] {
        assert!(buttons.iter().any(|button| button == name), "{name} in {buttons:?}");
    }
    assert!(has(&texts, "コア設定一覧"));
    assert!(has(&texts, "AUTH_KEYS = <redacted>"));
    assert!(has(&texts, "設定を読み込みました"));
}

/// With `UI_LANGUAGE` at English the screen says everything in English: its headings, the names
/// and descriptions of its controls, the choices, the status line and the developer tools.
#[test]
fn settings_screen_is_in_english_when_the_ui_language_is_english() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("en");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled()
        .with_developer_tools(true);
    let mut target = Offscreen::with_fonts(860.0, 1400.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    let _ = ctx.frame(&mut target, &mut app);

    // The translation page, then the appearance page.
    let mut nodes = ctx.accessibility().nodes;
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);
    nodes.extend(ctx.accessibility().nodes);
    let texts: Vec<String> = nodes
        .iter()
        .flat_map(|(_, n)| [n.label(), n.value(), n.description()])
        .flatten()
        .map(str::to_owned)
        .collect();
    let has = |needle: &str| texts.iter().any(|text| text.contains(needle));
    for words in [
        "Settings",
        "Translation",
        "Additional instructions",
        "Processing device for AI translation",
        "Processing type",
        "Font family",
        "Settings file: ",
        "Display",
        "UI size",
        "Always on top",
        "Default (system Japanese fonts)",
        "Settings loaded | Font: System Japanese fonts (default stack) | Reduce motion: on",
        "Saves: 0 | Scale: 100% | Settings: ",
        "Core settings: ",
        "Selected: none",
    ] {
        assert!(has(words), "{words} in {texts:?}");
    }
    let buttons: Vec<&str> = nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label())
        .collect();
    for name in ["Save now", "Reload from the core", "Select AUTH_KEYS"] {
        assert!(buttons.contains(&name), "{name} in {buttons:?}");
    }
    let japanese = |c: char| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}');
    let left: Vec<&String> = texts.iter().filter(|text| text.chars().any(japanese)).collect();
    assert!(left.is_empty(), "text still in Japanese: {left:?}");
    // The closed select shows only the font in use; the other choices are named in English too.
    let fonts: Vec<&str> = app.font_options().iter().map(|(_, name)| name.as_str()).collect();
    assert!(fonts.contains(&"BIZ UDGothic (Windows UD)"), "{fonts:?}");

    assert_eq!(format_scaling_label(225, 200), "Applied 200% (saved 225%)");
    assert!(format_save_failure_message("permission_denied").contains("permission_denied"));

    // Over-long instructions say why in English too.
    open_page(&mut ctx, &mut target, &mut app, PageId::Translation);
    let _ = tab_to(&mut ctx, &mut target, &mut app, "Additional instructions");
    ctx.input.text = "a".repeat(501);
    let _ = ctx.frame(&mut target, &mut app);
    ctx.input.push_key(Key::Enter);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(
        app.llm_instructions_problem(),
        Some("Additional instructions are one line of up to 500 characters, and this is 501. Shorten it.")
    );
    config.close();
}

/// A saved font that is still the core's default is no choice of the user's: the app's packaged
/// font is drawn first and is what the select shows, and nothing is written for it.
#[test]
fn a_font_never_chosen_gives_way_to_the_packaged_font() {
    use astarot_core::config::schema::FONT_FAMILY_DEFAULT;

    let _language = astarot_i18n::testing::use_language("ja");
    let packaged = FontStrategy::FontFile {
        path: Path::new("fonts").join("NotoSansJP[wght].ttf"),
        fallback_os: true,
    };
    let open = |saved: Option<&str>| {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = open_temp_config(dir.path());
        if let Some(saved) = saved {
            config.write(keys::FONT_FAMILY, saved.to_string()).expect("font");
        }
        let font_config = FontConfig::from_saved_family(&config.read(keys::FONT_FAMILY), FONT_FAMILY_DEFAULT)
            .with_strategy(packaged.clone());
        let app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        (dir, config, app)
    };

    // A new profile: the setting holds the core's default.
    let (_dir, config, app) = open(None);
    assert_eq!(config.read(keys::FONT_FAMILY), FONT_FAMILY_DEFAULT);
    assert_eq!(app.snapshot().font_family, "", "shown as not chosen");
    let options = app.font_options();
    assert_eq!(options[0], (String::new(), "同梱（Noto Sans JP）".to_string()));
    assert!(options.iter().all(|(saved, _)| saved != FONT_FAMILY_DEFAULT), "a font that cannot be picked is not offered");
    assert_eq!(config.read(keys::FONT_FAMILY), FONT_FAMILY_DEFAULT, "reading the setting writes nothing");
    config.close();

    // A font the user chose stays chosen.
    let (_dir, config, app) = open(Some("Meiryo"));
    assert_eq!(app.snapshot().font_family, "Meiryo");
    assert!(app.font_options().iter().any(|(saved, _)| saved == "Meiryo"));
    config.close();
}

/// The status line names the fonts in the order they are used, and a font file by its name
/// without its folder. The words are those of the UI language.
#[test]
fn the_font_summary_and_the_packaged_font_are_named_in_the_ui_language() {
    let file = FontStrategy::FontFile {
        path: Path::new("some").join("deep").join("folder").join("NotoSansJP[wght].ttf"),
        fallback_os: true,
    };
    static DUMMY: &[u8] = b"font-bytes";
    let bytes = FontStrategy::BundledBytes { ui: DUMMY, mono: None, fallback_os: true };
    let shown = || {
        [
            font_summary(&FontConfig::from_user_family("Yu Gothic UI").with_strategy(file.clone())),
            font_summary(&FontConfig::default().with_strategy(file.clone())),
            font_summary(&FontConfig::default().with_strategy(bytes.clone())),
            font_summary(&FontConfig::from_user_family("Meiryo").with_strategy(bytes.clone())),
            font_summary(&FontConfig::from_user_family("Meiryo")),
            font_summary(&FontConfig::default()),
            packaged_font_label(&bytes).expect("built-in bytes are a packaged font"),
            packaged_font_label(&file).expect("a font file is a packaged font"),
        ]
    };
    assert_eq!(packaged_font_label(&FontStrategy::OsJapanese), None);

    let language = astarot_i18n::testing::use_language("ja");
    assert_eq!(
        shown(),
        [
            "Yu Gothic UI、次に NotoSansJP[wght].ttf",
            "NotoSansJP[wght].ttf",
            "同梱フォント",
            "Meiryo、次に 同梱フォント",
            "OS フォント（優先: Meiryo）",
            "OS 日本語フォント（既定スタック）",
            "同梱",
            "同梱（Noto Sans JP）",
        ]
    );
    drop(language);

    let _language = astarot_i18n::testing::use_language("en");
    assert_eq!(
        shown(),
        [
            "Yu Gothic UI, then NotoSansJP[wght].ttf",
            "NotoSansJP[wght].ttf",
            "Bundled font",
            "Meiryo, then Bundled font",
            "System font (preferred: Meiryo)",
            "System Japanese fonts (default stack)",
            "Bundled",
            "Bundled (Noto Sans JP)",
        ]
    );
}

#[test]
fn settings_screen_moves_inline_descriptions_to_tooltips() {
    use cpui::accesskit::Role;
    use std::time::{Duration, Instant};

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(
        Arc::clone(&config),
        Platform::noop("0.8.0-cpui-test", true),
        font_config,
    )
    .with_close_config_on_exit(false)
    .with_bench_disabled();

    let mut target = Offscreen::with_fonts(860.0, 720.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let t0 = Instant::now();
    let frame_at = |ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, ms: u64| {
        ctx.input.time = Some(t0 + Duration::from_millis(ms));
        ctx.frame(target, app)
    };
    assert!(frame_at(&mut ctx, &mut target, &mut app, 0).drawn);
    let _ = frame_at(&mut ctx, &mut target, &mut app, 16);

    // The top bar shows the immediate-apply notice directly (DESIGN.md), while row descriptions
    // stay out of sight in tooltips.
    let nodes = ctx.accessibility().nodes;
    assert!(
        nodes.iter().any(|(_, n)| n.value() == Some("このページの変更はすぐに反映されます")),
        "top bar immediate-apply notice should be visible"
    );
    let hidden_descriptions = [
        "LLM で翻訳するときに添える指示",
        "翻訳の処理に使うデバイス",
        "選んだデバイスで使える処理タイプ",
    ];
    for desc in hidden_descriptions {
        assert!(
            !nodes
                .iter()
                .any(|(_, n)| n.role() == Role::Label && n.value() == Some(desc)),
            "description should not appear as inline text before hover: {desc}"
        );
        assert!(
            nodes.iter().any(|(_, n)| {
                n.role() != Role::Tooltip
                    && (n.label().is_some_and(|l| l.contains(desc))
                        || n.description().is_some_and(|d| d.contains(desc)))
            }),
            "description must remain available in accessibility metadata before hover: {desc}"
        );
    }

    let label_center = |needle: &str| -> (f32, f32) {
        let (_, node) = nodes
            .iter()
            .find(|(_, n)| n.value() == Some(needle) || n.label() == Some(needle))
            .unwrap_or_else(|| panic!("label node not found: {needle}"));
        let b = node.bounds().expect("label bounds");
        (((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    };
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

    assert_eq!(tooltip_text(&mut ctx), None, "no tooltip should be open initially");

    // Keyboard focus path: Tab 1 focuses the top bar's Stop speech button (revealing its tooltip);
    // past the search, the uses and the menu, Tab focuses the first setting control (TextInput),
    // then the compute-device Select.
    ctx.input.push_key(Key::Tab);
    let _ = frame_at(&mut ctx, &mut target, &mut app, 20);
    assert_eq!(
        tooltip_text(&mut ctx).as_deref(),
        Some("いま止めるものはありません。読み上げている間や、読み上げを待っている間に押せます。"),
        "focusing top bar stop button must reveal its scope tooltip"
    );
    let _ = tab_to(&mut ctx, &mut target, &mut app, "追加の指示");
    assert_eq!(
        tooltip_text(&mut ctx).as_deref(),
        Some("LLM で翻訳するときに添える指示"),
        "focusing text input must reveal row description tooltip"
    );
    ctx.input.push_key(Key::Tab);
    let _ = frame_at(&mut ctx, &mut target, &mut app, 28);
    assert_eq!(
        tooltip_text(&mut ctx).as_deref(),
        Some("翻訳の処理に使うデバイス"),
        "focusing compute-device Select must reveal row description tooltip"
    );

    // Clear keyboard focus by clicking neutral background, then verify pointer hover path.
    ctx.input.pointer = Some((4.0, 4.0));
    ctx.input.pressed = true;
    ctx.input.down = true;
    let _ = frame_at(&mut ctx, &mut target, &mut app, 32);
    ctx.input.pressed = false;
    ctx.input.down = false;
    ctx.input.released = true;
    let _ = frame_at(&mut ctx, &mut target, &mut app, 36);
    ctx.input.released = false;
    let _ = frame_at(&mut ctx, &mut target, &mut app, 40);
    assert_eq!(tooltip_text(&mut ctx), None);

    // Hovering the compute-device label displays its exact description in a CPUI tooltip. CPUI
    // shows the next tooltip at once for a while after one was shown, as for the keyboard
    // above: that while is over first.
    let _ = frame_at(&mut ctx, &mut target, &mut app, 1000);
    ctx.input.pointer = Some(label_center("AI翻訳の処理デバイス"));
    let _ = frame_at(&mut ctx, &mut target, &mut app, 1048);
    let _ = frame_at(&mut ctx, &mut target, &mut app, 1064);
    assert_eq!(tooltip_text(&mut ctx), None, "tooltip should wait for hover delay");
    let _ = frame_at(&mut ctx, &mut target, &mut app, 1260);
    assert_eq!(
        tooltip_text(&mut ctx).as_deref(),
        Some("翻訳の処理に使うデバイス")
    );
    maybe_dump_ppm("tooltip_01_hover_compute_device", &target);

    // The appearance page keeps its descriptions out of sight in the same way.
    ctx.input.pointer = None;
    open_page(&mut ctx, &mut target, &mut app, PageId::Appearance);
    let nodes = ctx.accessibility().nodes;
    for desc in ["画面の文字に使うフォント", "文字と余白の倍率（40〜200%）"] {
        assert!(!nodes.iter().any(|(_, n)| n.role() == Role::Label && n.value() == Some(desc)), "{desc}");
        assert!(
            nodes.iter().any(|(_, n)| {
                n.role() != Role::Tooltip
                    && (n.label().is_some_and(|l| l.contains(desc)) || n.description().is_some_and(|d| d.contains(desc)))
            }),
            "{desc}"
        );
    }

    config.close();
}

#[test]
fn saved_theme_colors_the_screen_and_a_reload_applies_a_changed_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let brand = json!({ "base": "#261633", "accent": "#a47af5" });
    config
        .write(keys::THEME, json!({ "preset": "midnight", "custom": brand }))
        .expect("write midnight");
    config.write(keys::UI_SCALING, 125).expect("write ui_scaling=125");

    let platform = Platform::noop("0.8.0-cpui-test", true);
    let mut app = SettingsApp::new(Arc::clone(&config), platform, FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let midnight = PRESETS
        .iter()
        .find(|preset| preset.id == "midnight")
        .expect("midnight preset")
        .colors;
    assert_eq!(app.theme().palette, SegalPalette::from_colors(midnight));
    assert_ne!(app.theme().palette, SegalPalette::dark_studio());
    // The theme's colors come with the saved size and the reduced-motion preference.
    assert_eq!(app.theme().ui_scaling_percent, 125);
    assert!(app.theme().motion.reduced);
    assert_eq!(*app.theme(), theme_from_config(&config, true));

    // The window starts on another theme: the first frame puts the saved one in place.
    let mut target = Offscreen::new(860.0, 640.0, 1.0).expect("offscreen");
    let mut ctx = Context::new(SegalTheme::dark_studio().to_cpui_theme());
    assert!(ctx.frame(&mut target, &mut app).drawn);
    let _ = ctx.frame(&mut target, &mut app);
    let argb = |color: Color| {
        let byte = |channel: f32| (channel * 255.0).round() as u32;
        0xff00_0000 | byte(color.r) << 16 | byte(color.g) << 8 | byte(color.b)
    };
    let count = |pixels: &[u32], color: Color| pixels.iter().filter(|&&pixel| pixel == argb(color)).count();
    let pixels = target.snapshot().pixels.clone();
    assert!(
        count(&pixels, app.theme().palette.canvas) > pixels.len() / 20,
        "the saved theme's canvas must fill part of the window"
    );
    assert_eq!(count(&pixels, SegalPalette::dark_studio().canvas), 0);

    // The user's own two colors, picked up when the settings are read again.
    config
        .write(
            keys::THEME,
            json!({ "preset": "custom", "custom": { "base": "#10272b", "accent": "#3fc8c2" } }),
        )
        .expect("write custom");
    app.sync_from_config();
    let custom = ThemeColors::from_rgb(0x10272b, 0x3fc8c2);
    assert_eq!(app.theme().palette, SegalPalette::from_colors(custom));
    assert_eq!(app.theme().ui_scaling_percent, 125);
    assert!(app.theme().motion.reduced);

    // A preset this version does not know is the default theme.
    config
        .write(
            keys::THEME,
            json!({ "preset": "a_newer_preset", "custom": { "base": "#10272b", "accent": "#3fc8c2" } }),
        )
        .expect("write unknown preset");
    app.sync_from_config();
    assert_eq!(app.theme().palette, SegalPalette::dark_studio());
    assert_eq!(app.theme().ui_scaling_percent, 125);

    config.close();
}
/// Each settings row with a description gives it to its controls as their accessible description,
/// on every page and in every page's "More settings" (DESIGN.md: the words stay the control's
/// accessible description): a screen reader says them about the control, where the row's tooltip
/// shows them while the control has the keyboard. The row's info mark is not read, as the Tauri
/// app's is not. `a_rows_description_is_told_by_its_control_and_not_by_its_mark` in
/// `settings_frame.rs` checks each row the search knows.
#[test]
fn the_controls_of_a_row_with_a_description_carry_it() {
    use astarot_ui::settings_frame::{PAGES, SETTINGS};
    use cpui::accesskit::Role;

    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    // Every use, and the experimental pages, so that every page is in the settings.
    config.write(keys::USAGE_PRESETS, vec!["all".to_string()]).expect("uses");
    config
        .write_json(keys::EXPERIMENTAL_FEATURES, json!({ "saved_phrases": true, "talk_ai_proxy": true, "avatar_parameters": true }))
        .expect("features");
    let font_config = FontConfig::default();
    let font_set = font_config.to_cpui_font_set();
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), font_config)
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut target = Offscreen::with_fonts(860.0, 2800.0, 1.0, &font_set).expect("offscreen");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    assert!(ctx.frame(&mut target, &mut app).drawn);

    let mut focused_rows = 0;
    for spec in PAGES {
        // The page with its "More settings" open, as a search result inside the fold opens it.
        match SETTINGS.iter().find(|entry| entry.page == spec.id && entry.advanced) {
            Some(entry) => {
                assert!(app.settings_frame_mut().open_setting(entry.id), "{}", entry.id);
            }
            None => app.settings_frame_mut().open_page(spec.id),
        }
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }

        // No row's info mark is read: its controls say the row's description.
        let nodes = ctx.accessibility().nodes;
        let notes: Vec<&str> = nodes.iter().filter(|(_, n)| n.role() == Role::Note).map(|(_, n)| n.label().unwrap_or_default()).collect();
        assert!(notes.is_empty(), "{:?}: the marks of {notes:?} are read", spec.id);

        // A control whose keyboard focus opens its row's tooltip is described by its words.
        let mut first = None;
        for _ in 0..200 {
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(&mut target, &mut app);
            let tree = ctx.accessibility();
            if first == Some(tree.focus) {
                break;
            }
            first.get_or_insert(tree.focus);
            // The row's own bubble carries its words as its value; CPUI's tooltips have none.
            let Some(shown) = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).find_map(|(_, n)| n.value()) else {
                continue;
            };
            let (_, focused) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).expect("the focused node");
            assert!(
                focused.description().is_some_and(|said| said.contains(shown)),
                "{:?}: {:?} {:?} opens the tooltip {shown:?} but is described as {:?}",
                spec.id,
                focused.role(),
                focused.label(),
                focused.description()
            );
            focused_rows += 1;
        }
    }
    // Some controls of the rows with a description take the keyboard with no core running.
    assert!(focused_rows >= 10, "only {focused_rows} focused controls opened their row's tooltip");

    config.close();
}

#[test]
fn settings_top_bar_shows_stop_mute_and_applies_now_and_hides_diagnostic_footer_without_errors() {
    use cpui::accesskit::Role;

    let _language = astarot_i18n::testing::use_language("ja");
    let dir = tempfile::tempdir().expect("tempdir");
    let config = open_temp_config(dir.path());
    let mut app = SettingsApp::new(Arc::clone(&config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();

    // At 870x654: Stop speech, short Mute, and "Changes on this page apply at once" are visible;
    // diagnostic footer stays hidden.
    let mut target = Offscreen::new(870.0, 654.0, 1.0).expect("870x654");
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    let nodes = ctx.accessibility().nodes;
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some("読み上げを停止")));
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Button && n.label() == Some("ASTAROTの音声出力をミュート")));
    assert!(nodes.iter().any(|(_, n)| n.value() == Some("このページの変更はすぐに反映されます")));
    assert!(!nodes.iter().any(|(_, n)| n.value().is_some_and(|v| v.contains("設定を読み込みました"))));

    // On About without pending restarts, the immediate-apply notice is omitted.
    open_page(&mut ctx, &mut target, &mut app, PageId::AboutVrct);
    let nodes = ctx.accessibility().nodes;
    assert!(!nodes.iter().any(|(_, n)| n.value() == Some("このページの変更はすぐに反映されます")));

    // Only preview builds allow navigation to Talk AI.
    app.settings_frame_mut().open_page(PageId::TalkAi);
    let _ = ctx.frame(&mut target, &mut app);
    let _ = ctx.frame(&mut target, &mut app);
    assert_eq!(app.settings_frame().page(), if cfg!(feature = "talk-preview") { PageId::TalkAi } else { PageId::Translation });

    // When a save/load error exists, the footer appears with the failure readout.
    let err_dir = tempfile::tempdir().expect("err tempdir");
    std::fs::create_dir(err_dir.path().join("config.json")).expect("blocking dir");
    let err_config = open_temp_config(err_dir.path());
    let mut err_app = SettingsApp::new(Arc::clone(&err_config), Platform::noop("0.8.0-cpui-test", true), FontConfig::default())
        .with_close_config_on_exit(false)
        .with_bench_disabled();
    let mut err_ctx = Context::new(err_app.theme().to_cpui_theme());
    let _ = err_ctx.frame(&mut target, &mut err_app);
    let _ = err_ctx.frame(&mut target, &mut err_app);
    assert!(err_app.last_layout().expect("settled error layout").footer_rect.h > 0.0);

    config.close();
    err_config.close();
}
