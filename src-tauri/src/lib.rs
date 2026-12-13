#[cfg(not(target_os = "linux"))]
use tauri::PhysicalPosition;
use tauri::{Manager, RunEvent, Runtime, WebviewUrl, WindowEvent};
use std::fs::{create_dir_all, OpenOptions};
use std::io::{Error, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use code::{Code, failed};
mod backend_host;
mod app_update;
mod avatar_overlay;
mod caption_overlay;
mod code;
mod companion;
mod key_menu;
mod main_window_sight;
mod path_picker;
mod settings_window;
mod quick_chat;
mod single_instance;
mod startup_theme;
mod ui_state;
mod vr_panel_state;
mod webview_environment;
mod window_placement;
#[cfg(test)]
mod opener_scope_tests;
#[cfg(target_os = "linux")]
mod portal_shortcuts;
// The portal worker's policy depends on neither Tauri nor D-Bus: its tests run on every platform
// (on Linux through portal_shortcuts, which includes it).
#[cfg(all(test, not(target_os = "linux")))]
#[path = "portal_shortcut_worker.rs"]
#[allow(dead_code)]
mod portal_shortcut_worker;
#[cfg(target_os = "linux")]
mod portal_screencast;
#[cfg(target_os = "linux")]
mod vr_panel_surface;
#[cfg(target_os = "linux")]
mod whole_repaint;
#[cfg(not(target_os = "linux"))]
mod portal_screencast {
    //! Sharing a window through the XDG ScreenCast portal exists only on Linux desktops.
    #[derive(Default)]
    pub struct Screencast;
    #[tauri::command]
    pub fn screencast_support() -> serde_json::Value {
        serde_json::json!({ "supported": false, "active": false })
    }
    #[tauri::command]
    pub fn screencast_start() -> Result<(), crate::Code> {
        Err(crate::Code::ScreencastUnavailable)
    }
    #[tauri::command]
    pub fn screencast_stop() -> Result<(), crate::Code> {
        Ok(())
    }
    pub fn shutdown<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}
}
#[cfg(not(target_os = "linux"))]
mod portal_shortcuts {
    //! The XDG GlobalShortcuts portal exists only on Linux desktops.
    #[derive(Default)]
    pub struct PortalShortcuts;
    #[tauri::command]
    pub fn portal_shortcuts_bind() -> Result<(), crate::Code> {
        Err(crate::Code::PortalShortcutsUnsupported)
    }
}

// WebView2は同じプロセス内の全ウィンドウで起動引数が一致している必要があるため、
// tauri.conf.json の main ウィンドウと同じ値にする (テストで確かめる)。Tauri既定の --disable-features
// から msSmartScreenProtection を外し、WebView2 の SmartScreen を既定どおり動かす (第2回セキュリティ監査
// SEC-03)。隠れたウィンドウの描画停止は無効にする (VRパネルは画面外に置いて撮影するため)。
// --disable-background-networking は、画面と関係なくMicrosoftへ出る通信 (Edgeの実験の設定の取得
// config.edge.skype.com と、コンポーネント更新の繰り返し) を止める暫定対策。WebView2の公式の一覧に
// ないChromiumのスイッチなので、Runtimeの更新で効かなくなることがある (docs/spec/external-interfaces.md)。
// Windows では、全ウィンドウが共有する WebView2 の環境をアプリが作るときにも、この値を使う
// (webview_environment.rs。クラッシュダンプを Microsoft へ送らない設定とあわせて渡す)。
pub(crate) const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --disable-background-networking";

/// The VR panel window's first size, in logical px: the atlas at the default log size, which
/// `tests/contracts/vr_layout.json` holds too (a test in `native/vr-overlay` compares the two). It
/// is only the start: the core asks for the atlas of the log's size as it changes (`resize` in
/// `native/vr-overlay/src/surface.rs`, which on Windows scales it by the window's DPI).
const VR_PANEL_FIRST_SIZE: (f64, f64) = (
    astarot_core::vr_overlay::layout::DEFAULT.atlas.0 as f64,
    astarot_core::vr_overlay::layout::DEFAULT.atlas.1 as f64,
);

/// Where the VR panel window waits on Windows, in physical px. The core captures the window only
/// while it is shown, so it stays shown, out of every monitor's reach. Windows gives the monitors
/// left of or above the main one negative coordinates, and this point lies far beyond the usual
/// arrangements. A desktop that reached this far up or left would show the window; no such
/// arrangement has been reported or tried.
#[cfg(not(target_os = "linux"))]
const VR_PANEL_OFF_SCREEN: PhysicalPosition<i32> = PhysicalPosition::new(-10_000, -10_000);

// VRオーバーレイに映す画面。中核 (native/vr-overlay) が撮影・入力する。ウィンドウ (Windows) か描いた絵 (Linux) を
// 作ったときに VrPanelPage で中核に渡す (#1491。名前では探さない)。
// VR UI が ON の間だけ作る (set_vr_panel_window)。OFF の間も動かしておくと、使わない人にも負荷がかかる
fn create_vr_panel_window<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<tauri::WebviewWindow<R>> {
    let window = webview_environment::window(manager, "vr_panel", WebviewUrl::App("vr.html".into()))
        .title("ASTAROT VR Panel")
        .inner_size(VR_PANEL_FIRST_SIZE.0, VR_PANEL_FIRST_SIZE.1)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .build()?;
    // 画面外に置く。Windows ではビルダーの .position() が効かず既定の位置 (画面内) に出るため、
    // 作ってから動かし、動かした後で表示する (撮影のため、表示状態で画面外に置いておく)。
    // Linux ではウィンドウを表示せず、中のページだけを画面に出ない場所へ移す (vr_panel_surface)。
    #[cfg(not(target_os = "linux"))]
    {
        window.set_position(VR_PANEL_OFF_SCREEN)?;
        window.show()?;
    }
    Ok(window)
}

/// The VR panel's page as the core sees it (#1491): the app hands it the page's window (Windows)
/// or each picture of the page (Linux), and the core captures and points at the page through it.
/// One for the app's whole life, so a core started again finds the page that is open.
#[derive(Default)]
pub(crate) struct VrPanelPage(pub(crate) std::sync::Arc<astarot_core::vr_overlay::surface::Native>);

/// `logs/startup.log` in the settings folder the backend uses.
fn startup_log_path(executable_path: &Path) -> PathBuf {
    backend_host::state_dir(executable_path).join("logs").join("startup.log")
}

/// Writes one line to the start-up log. A log that cannot be written never stops the app.
pub(crate) fn startup_log(message: &str) {
    let log_path = std::env::current_exe().map(|executable_path| startup_log_path(&executable_path));
    log_or_echo(log_path, message, &mut std::io::stderr());
}

/// Appends `message` to the log at `log_path`, or, when that fails at any step, writes it once to
/// `fallback` (the standard error) so that a settings folder the app cannot write to still leaves
/// the line somewhere. The standard error reaches a terminal or the desktop's journal on Linux and
/// in debug builds; a Windows release has no console (`windows_subsystem`), so the line is lost
/// there. The fallback's own failure is ignored as well, where `eprintln!` would panic.
fn log_or_echo(log_path: std::io::Result<PathBuf>, message: &str, fallback: &mut impl Write) {
    if log_path.and_then(|log_path| append_line(&log_path, message)).is_err() {
        let _ = writeln!(fallback, "[startup] {message}");
    }
}

/// One line with the time in seconds, in a log whose folder is made first.
fn append_line(log_path: &Path, message: &str) -> std::io::Result<()> {
    if let Some(log_directory) = log_path.parent() {
        create_dir_all(log_directory)?;
    }
    let mut log_file = OpenOptions::new().create(true).append(true).open(log_path)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    writeln!(log_file, "[{timestamp}] {message}")
}

/// Writes a window's failed `hide()` to the start-up log. The callers go on as before: a close
/// they stopped stays stopped, so a window that could not hide stays shown, and this line is the
/// only trace of why.
pub(crate) fn log_hide_failure(label: &str, hidden: tauri::Result<()>) {
    report_hide_failure(label, hidden, startup_log);
}

fn report_hide_failure(label: &str, hidden: tauri::Result<()>, log: impl FnOnce(&str)) {
    if let Err(error) = hidden {
        log(&format!("Window {label} could not hide: {error}"));
    }
}

/// The argument the Windows uninstaller starts the installed binary with, before it removes the
/// files (`distribution/nsis/template.nsi`, #1384): the binary takes this install out of SteamVR's
/// list of applications and ends, with [`astarot_core::controller::steamvr::Unregistered`] as its
/// exit code. Nothing of the app starts: no window, no backend, no single-instance check.
const STEAMVR_UNREGISTER: &str = "--steamvr-unregister";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // SAFETY: before Tauri, the backend or any other thread starts. ONNX Runtime reads the
    // variable when chat reading or translation first loads it; the RVC worker inherits it.
    unsafe { astarot_core::shipped_libraries::disable_onnx_runtime_telemetry() };
    if std::env::args_os().nth(1).is_some_and(|argument| argument == STEAMVR_UNREGISTER) {
        std::process::exit(astarot_core::controller::steamvr::unregister_this_install() as i32);
    }
    // Before the backend starts: it learns from its environment where a shared window's frames are.
    #[cfg(target_os = "linux")]
    let private_directory = portal_screencast::prepare();
    // The folders, before anything reads them (the log below is in one of them) and after the
    // environment above is set: on Linux the folders of 0.5.x move to their new names here.
    let storage = std::env::current_exe().ok().and_then(|executable| backend_host::settle_folders(&executable));
    startup_log("ASTAROT startup began");
    if let Some(line) = storage {
        // Result codes only: no path, no setting.
        startup_log(&format!("Storage folders: {line}"));
    }
    #[cfg(target_os = "linux")]
    if private_directory.is_none() {
        startup_log("Window sharing unavailable: no runtime directory");
    }
    let context = tauri::generate_context!();
    #[cfg(target_os = "linux")]
    let context = {
        let mut context = context;
        // NVIDIA's WebKit shared-memory fallback can leave transparent X11
        // surfaces unpainted until hovered. WebDriver screenshots missed this
        // failure; ordinary-window capture reproduces it.
        if std::env::var_os("APPIMAGE").is_some()
            && Path::new("/sys/module/nvidia").is_dir()
            && std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").as_deref() == Ok("1")
        {
            if let Some(main) = context.config_mut().app.windows.iter_mut().find(|w| w.label == "main") {
                main.transparent = false;
                startup_log("Opaque main window enabled for NVIDIA AppImage shared-memory rendering");
            }
        }
        context
    };
    // What the windows show of the settings, read once from the saved file before any window is
    // made; once the core runs, from the core (ui_state, #1352).
    let saved = std::env::current_exe()
        .map(|executable| astarot_core::config::bootstrap::BootstrapConfig::load(&backend_host::state_dir(&executable)))
        .unwrap_or_default();
    // The app lives in the tray (#355): the main window starts hidden, in every run, and still runs
    // the backend and the caption overlay. Hidden, it must not hold the focus either. Whether the
    // hexagram is on is read from the saved settings before the backend answers.
    let hexagram = saved.hexagram();
    let mut context = context;
    if let Some(main) = context.config_mut().app.windows.iter_mut().find(|w| w.label == "main") {
        main.visible = false;
        main.focus = false;
    }
    let mut builder = tauri::Builder::default();
    if single_instance::single_instance_enabled(
        cfg!(debug_assertions),
        astarot_app_identity::env::CONFIG_DIR.value_os().as_deref(),
    ) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let Some(window) = app.get_webview_window("main") else {
                return;
            };
            startup_log("Second launch requested; restoring main window");
            if let Err(error) = window.show() {
                startup_log(&format!("Main window show failed: {error}"));
            }
            if let Err(error) = window.unminimize() {
                startup_log(&format!("Main window unminimize failed: {error}"));
            }
            if let Err(error) = window.set_focus() {
                startup_log(&format!("Main window focus failed: {error}"));
            }
            main_window_sight::follow(app);
        }));
    }
    let result = builder
        .setup(move |app| {
            // The WebView2 environment every window shares comes first (Windows; #564). The main
            // window is made here, not by Tauri ("create": false), so that it gets it too.
            webview_environment::prepare(app);
            // An AppImage update that stopped before its rename left a file beside it (#517).
            app_update::clean_up_after_updates(app.handle());
            let main_config = app.config().app.windows.iter().find(|window| window.label == "main").cloned()
                .ok_or_else(|| Error::other("main webview window has no configuration"))?;
            let main_window = webview_environment::main_window(app, &main_config)?;
            // Made hidden (tauri.conf.json): it goes to its saved place before it is first shown,
            // so it does not show centred and then jump there once the engine is ready.
            window_placement::apply(&main_window);
            // The tray icon's Title (the name tray settings list it by) is the application name,
            // which GLib takes from the program's file name when none is set: "AppRun.wrapped"
            // in the AppImage. The program name itself stays, as the desktop entry matches it.
            #[cfg(target_os = "linux")]
            gtk::glib::set_application_name(MAIN_TITLE);
            // The app's one tray icon, there in every run, with its menu and the control panel. The
            // panel's window is made now, hidden, so that it opens at once.
            if let Err(error) = companion::install_tray(app.handle()) {
                startup_log(&format!("Tray icon could not be made: {error}"));
            }
            if let Err(error) = companion::prepare_panel(app.handle()) {
                startup_log(&format!("Tray companion panel could not be made: {error}"));
            }
            // The hexagram's thread, and the hexagram when its switch was on. From now on it follows
            // the setting as the core holds it (ui_state).
            companion::start(app.handle(), hexagram);
            if companion::may_start_hidden(app.handle()) {
                startup_log("Tray companion: the main window stays hidden in the tray");
                return Ok(());
            }
            // Nothing could bring a hidden window back (Issue #455): start as usual.
            startup_log("Tray companion: no tray icon, so the main window shows");
            main_window.show()?;
            main_window_sight::follow(app.handle());
            if let Err(error) = main_window.set_focus() {
                startup_log(&format!("Main window focus failed: {error}"));
            }
            startup_log("Main window is ready");

            #[cfg(debug_assertions)]
            { main_window.open_devtools(); }

            Ok(())
        })
        // 画面外の vr_panel ウィンドウが残ることがあるため「最後のウィンドウが閉じたら終了」に頼れない。
        // main が閉じたらアプリを終了する。
        .on_window_event(|window, event| {
            companion::on_window_event(window, event);
            main_window_sight::on_window_event(window, event);
            if window.label() == "quick_chat" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    log_hide_failure(window.label(), window.hide());
                }
            }
            if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
            // The settings window closes as any window does; nothing is left to save (#1111, #1236).
            if window.label() == settings_window::LABEL && matches!(event, WindowEvent::Destroyed) {
                settings_window::closed(window.app_handle());
            }
        })
        // Only the plugins the windows use. The UI reads and writes no files and makes no HTTP
        // requests of its own, so the fs and http plugins are gone (security audit SEC-05). It starts
        // no programs either: the backend runs inside the app (backend_host.rs), so the shell plugin
        // went with the Python sidecar.
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        // Windows: a bare Alt or F10 does not freeze a window in an unseen menu (Issue #2144).
        .plugin(key_menu::plugin())
        // In-app updates (app_update.rs). No window gets updater permission: the UI goes
        // through the app_update_* commands, which only the main and settings windows may call.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(app_update::AppUpdateState::default())
        .manage(quick_chat::QuickChatState::default())
        .manage(caption_overlay::CaptionOverlayState::default())
        .manage(avatar_overlay::AvatarOverlayState::default())
        .manage(portal_shortcuts::PortalShortcuts::default())
        .manage(portal_screencast::Screencast::default())
        .manage(vr_panel_state::VrPanelState::default())
        .manage(VrPanelPage::default())
        .manage(backend_host::BackendHost::default())
        .manage(ui_state::UiState::from_saved(&saved))
        .manage(companion::Companion::default())
        .manage(main_window_sight::Told::default())
        .manage(settings_window::SettingsWindowState::default())
        .invoke_handler(tauri::generate_handler![get_font_list, set_vr_panel_window, main_window_restore,
            main_window_sight::main_window_in_sight,
            path_picker::pick_folder,
            path_picker::pick_file,
            backend_host::backend_start, backend_host::backend_write,
            backend_host::backend_kill,
            settings_window::settings_window_open, settings_window::settings_view_open, settings_window::settings_window_take_navigation,
            settings_window::settings_window_is_open, settings_window::settings_window_close,
            settings_window::settings_window_hand_over,
            quick_chat::quick_chat_context, quick_chat::quick_chat_submit,
            quick_chat::quick_chat_take, quick_chat::quick_chat_finish, quick_chat::quick_chat_hide,
            quick_chat::quick_chat_show, quick_chat::quick_chat_shortcut_platform,
            caption_overlay::caption_overlay_supported, caption_overlay::caption_overlay_set,
            caption_overlay::caption_overlay_update, caption_overlay::caption_overlay_snapshot,
            avatar_overlay::avatar_overlay_set, avatar_overlay::avatar_overlay_cue,
            avatar_overlay::avatar_overlay_snapshot, avatar_overlay::avatar_overlay_model, avatar_overlay::avatar_overlay_report,
            portal_shortcuts::portal_shortcuts_bind,
            portal_screencast::screencast_support, portal_screencast::screencast_start,
            portal_screencast::screencast_stop,
            vr_panel_state::vr_panel_state_subscribe, vr_panel_state::vr_panel_state_push,
            vr_panel_state::vr_panel_send,
            app_update::app_update_info, app_update::app_update_check, app_update::app_update_install,
            app_restart,
            companion::companion_publish, companion::companion_publish_resources, companion::companion_resources, companion::companion_take,
            companion::companion_show_main, companion::companion_hide_main, companion::companion_close_hides, companion::companion_status, companion::companion_request,
            companion::companion_panel_hide, companion::companion_panel_toggle, companion::companion_handle_layout,
            companion::companion_handle_retracted, companion::companion_peek, companion::companion_hexagram_supported,
            companion::companion_monitors])
        .build(context);
    let app = match result {
        Ok(app) => app,
        Err(error) => {
            startup_log(&format!("ASTAROT startup failed: {error}"));
            #[cfg(target_os = "linux")]
            portal_screencast::cleanup();
            panic!("error while running tauri application: {error}");
        }
    };
    // `run` never returns: Tauri ends the process once the loop exits, so whatever must happen at
    // the end happens on `Exit` (Issue #425).
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // A shared window must not stay shared after the app is gone.
            portal_screencast::shutdown(app);
            app.state::<backend_host::BackendHost>().shutdown();
            // The shared window's last frame (it can show the conversation) must not outlive the app.
            #[cfg(target_os = "linux")]
            portal_screencast::cleanup();
            // The causes still waiting to be written (code.rs), before the process ends.
            code::flush(std::time::Duration::from_secs(1));
            startup_log("ASTAROT event loop ended");
        }
    });
}


/// The windows that may start the app again: those that show the settings (#1533).
fn restart_allowed(label: &str) -> bool {
    label == "main" || label == settings_window::LABEL
}

/// Starts ASTAROT again, for a change that applies only from the next start (#1533): the
/// settings' "Restart now". The run ends as a quit does: [`RunEvent::Exit`] stops the core, whose
/// settings are written then if a save was still waiting (`Config::close`). Tauri releases the
/// single-instance lock before the new process starts, so the new one is not taken for a second
/// copy.
#[tauri::command]
fn app_restart(window: tauri::WebviewWindow) -> Result<(), Code> {
    if !restart_allowed(window.label()) {
        return Err(Code::AppRestartForbidden);
    }
    startup_log("ASTAROT restarts: a setting applies from the next start");
    window.app_handle().request_restart();
    Ok(())
}

/// Brings the minimized main window back for the "minimize or restore" hotkey.
///
/// On native Wayland a client cannot raise itself without an activation token, and
/// the portal that reports the hotkey gives none; KWin can do it on the user's behalf.
#[tauri::command]
async fn main_window_restore(window: tauri::WebviewWindow) -> Result<(), Code> {
    if window.label() != "main" {
        return Err(Code::MainWindowForbidden);
    }
    window.unminimize().map_err(failed(Code::MainWindowUnavailable, MAIN_ORIGIN, "unminimize"))?;
    window.set_focus().map_err(failed(Code::MainWindowUnavailable, MAIN_ORIGIN, "set_focus"))?;
    main_window_sight::follow(window.app_handle());
    #[cfg(target_os = "linux")]
    if quick_chat::native_wayland() {
        portal_shortcuts::raise_with_kwin(MAIN_TITLE);
    }
    Ok(())
}
#[cfg(target_os = "linux")]
const MAIN_TITLE: &str = "ASTAROT";
/// Where the main window's and the VR panel's failures happen, in the app's log.
const MAIN_ORIGIN: &str = "app.main_window";
const VR_PANEL_ORIGIN: &str = "app.vr_panel";

// VR UI の ON/OFF に合わせて、VR画面のウィンドウを作る・消す (メイン画面が設定に合わせて呼ぶ)。
// ウィンドウを作るので async にする (同期コマンドから作ると Windows で固まることがある)
//
// OFF→ON を素早く繰り返すと、destroy を頼んだ直後はラベルが残っていて、ON が「もうある」と見なされて
// 何もせず、そのあとウィンドウが消えて無い状態になる。呼び出しを1つずつにし (VR_PANEL_LOCK)、
// destroy はウィンドウが消えるのを待ってから戻る。
static VR_PANEL_LOCK: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

#[tauri::command]
async fn set_vr_panel_window(window: tauri::WebviewWindow, app: tauri::AppHandle, open: bool) -> Result<(), Code> {
    if window.label() != "main" {
        return Err(Code::VrPanelForbidden);
    }
    let _guard = VR_PANEL_LOCK.lock().await;
    match (open, app.get_webview_window("vr_panel")) {
        (true, None) => {
            let created = create_vr_panel_window(&app).map_err(failed(Code::VrPanelUnavailable, VR_PANEL_ORIGIN, "create_window"))?;
            #[cfg(target_os = "linux")]
            if let Err(error) = vr_panel_surface::attach(&created, std::sync::Arc::clone(&app.state::<VrPanelPage>().0)).await {
                startup_log(&format!("VR panel surface failed: {error}"));
                vr_panel_surface::detach(&app).await;
                let _ = created.destroy();
                return Err(error);
            }
            #[cfg(windows)]
            match created.hwnd() {
                Ok(window) => app.state::<VrPanelPage>().0.attach(window.0 as usize as u64),
                Err(error) => {
                    let code = failed(Code::VrPanelUnavailable, VR_PANEL_ORIGIN, "window_handle")(error);
                    let _ = created.destroy();
                    return Err(code);
                }
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            let _ = created;
            Ok(())
        }
        (false, Some(window)) => {
            // The closed panel's channel must not keep receiving the state.
            app.state::<vr_panel_state::VrPanelState>().clear();
            #[cfg(target_os = "linux")]
            vr_panel_surface::detach(&app).await;
            #[cfg(windows)]
            if let Ok(handle) = window.hwnd() {
                app.state::<VrPanelPage>().0.detach(handle.0 as usize as u64);
            }
            window.destroy().map_err(failed(Code::VrPanelUnavailable, VR_PANEL_ORIGIN, "destroy"))?;
            // 消えるのを待つ (最大2秒)。待たずに戻ると、次の ON がまだ残っているウィンドウを見てしまう
            for _ in 0..40 {
                if app.get_webview_window("vr_panel").is_none() {
                    break;
                }
                tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(50)))
                    .await
                    .map_err(failed(Code::VrPanelUnavailable, VR_PANEL_ORIGIN, "wait_destroyed"))?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}


use font_kit::{source::SystemSource};
use std::collections::HashSet;

#[tauri::command]
async fn get_font_list() -> Vec<String> {
    let source = SystemSource::new();
    let mut font_families = HashSet::new();

    if let Ok(fonts) = source.all_fonts() {
        for font in fonts {
            if let Ok(info) = font.load() {
                font_families.insert(info.family_name().to_string());
            }
        }
    }

    font_families.into_iter().collect()
}


#[cfg(test)]
mod tests {
    use super::{
        log_or_echo, report_hide_failure, restart_allowed, startup_log_path, BROWSER_ARGS, STEAMVR_UNREGISTER,
    };
    use std::io::Write;
    use std::path::Path;

    #[test]
    fn only_the_windows_that_show_the_settings_restart_the_app() {
        assert!(restart_allowed("main"));
        assert!(restart_allowed(crate::settings_window::LABEL));
        for label in ["vr_panel", "quick_chat", "caption_overlay", "avatar_overlay", "companion_panel", ""] {
            assert!(!restart_allowed(label), "{label}");
        }
    }

    #[test]
    fn every_window_starts_webview2_with_the_main_windows_arguments() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        // A window without a label is "main".
        let main = config["app"]["windows"].as_array().unwrap().iter()
            .find(|window| window.get("label").map_or(true, |label| label == "main")).expect("the main window");
        assert_eq!(main["additionalBrowserArgs"], BROWSER_ARGS);
    }

    #[test]
    fn every_window_is_made_with_the_shared_webview2_environment() {
        // #564: a window made with Tauri's own builder would get a WebView2 environment of its own,
        // without the crash report option; WebView2 refuses that next to the shared one, so the
        // window would not open. Windows are made only in webview_environment.rs.
        let builders = [concat!("WebviewWindowBuilder", "::new("), concat!("WebviewWindowBuilder", "::from_config(")];
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut read = 0;
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|extension| extension != "rs") || path.ends_with("webview_environment.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            read += 1;
            for builder in builders {
                assert!(!source.contains(builder), "{} calls {builder}", path.display());
            }
        }
        assert!(read > 5, "the sources were not found in {}", folder.display());
        // The main window is made in `setup`, after the environment; Tauri must not make it first.
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let windows = config["app"]["windows"].as_array().unwrap();
        assert!(windows.iter().all(|window| window["create"] == false), "{windows:?}");
    }

    #[test]
    fn smartscreen_stays_on() {
        // Second security audit SEC-03: WebView2's SmartScreen must not be switched off.
        let disabled = BROWSER_ARGS.split_whitespace()
            .filter_map(|argument| argument.strip_prefix("--disable-features="))
            .flat_map(|features| features.split(','));
        for feature in disabled {
            assert!(!feature.contains("SmartScreen"), "{feature} is disabled");
        }
    }

    #[test]
    fn webview2_background_networking_stays_off() {
        // WebView2 fetches Edge's experiment settings and repeats component updates on its own.
        // Keep that off for every window (docs/spec/external-interfaces.md, "WebView2の通信").
        assert!(BROWSER_ARGS.split_whitespace().any(|argument| argument == "--disable-background-networking"));
    }

    #[test]
    fn a_release_has_no_web_inspector() {
        // Tauri's `devtools` feature turns the inspector on in a release for every window that does
        // not turn it off itself (Issue #456). A debug build has it without the feature.
        let manifest = include_str!("../Cargo.toml");
        let tauri = manifest.lines().find(|line| line.starts_with("tauri = ")).expect("the tauri dependency");
        assert!(!tauri.contains("devtools"), "{tauri}");
    }

    #[test]
    fn no_window_may_make_a_tray_icon_or_a_menu() {
        // The tray and its menu are made in Rust; no page uses the menu, tray or image API, and
        // `core:default` would bring them all (Issue #456).
        let unused = ["core:default", "core:menu:", "core:tray:", "core:image:", "core:resources:", "core:path:", "core:app:"];
        for text in [
            include_str!("../capabilities/default.json"),
            include_str!("../capabilities/vrct_capability.json"),
            include_str!("../capabilities/quick-chat.json"),
            include_str!("../capabilities/caption-overlay.json"),
            include_str!("../capabilities/avatar-overlay.json"),
            include_str!("../capabilities/vr-panel.json"),
            include_str!("../capabilities/companion.json"),
        ] {
            let capability: serde_json::Value = serde_json::from_str(text).unwrap();
            for permission in capability["permissions"].as_array().unwrap() {
                let name = permission.as_str().or_else(|| permission["identifier"].as_str()).unwrap();
                assert!(!unused.iter().any(|prefix| name.starts_with(prefix)), "{} grants {name}", capability["identifier"]);
            }
        }
    }

    #[test]
    fn the_uninstaller_asks_for_the_steamvr_removal_by_the_argument_the_binary_knows() {
        let template = include_str!("../../distribution/nsis/template.nsi");
        assert!(template.contains(&format!("\" {STEAMVR_UNREGISTER}'")), "the uninstaller does not pass {STEAMVR_UNREGISTER}");
        // The manifest the uninstaller looks for is the one the package ships beside the binary.
        assert!(template.contains(&format!("!define STEAMVRMANIFEST \"{}\"", astarot_app_identity::steamvr::MANIFEST)));
    }

    /// The start-up log is `logs/startup.log` in the folder the settings are read from: beside
    /// the binary in a build that is not a Linux package, or the folder ASTAROT_CONFIG_DIR names.
    /// The folders are settled once per process, so this asks with the running binary, as every
    /// other caller does. Not on Windows, where the test below settles them from a path of its own.
    #[test]
    #[cfg(not(windows))]
    fn startup_log_is_stored_in_the_logs_folder_of_the_settings() {
        let executable = std::env::current_exe().unwrap();
        let settings = astarot_app_identity::env::CONFIG_DIR
            .value_os()
            .map_or_else(|| executable.parent().unwrap().to_path_buf(), std::path::PathBuf::from);
        assert_eq!(startup_log_path(&executable), settings.join("logs").join("startup.log"));
    }

    #[test]
    #[cfg(windows)]
    fn startup_log_is_stored_next_to_the_application() {
        assert_eq!(
            startup_log_path(Path::new(r"C:\VRCT\VRCT.exe")),
            Path::new(r"C:\VRCT\logs\startup.log")
        );
    }

    #[test]
    fn a_line_the_log_takes_does_not_go_to_the_standard_error() {
        let folder = tempfile::tempdir().unwrap();
        let log_path = folder.path().join("logs").join("startup.log");
        let mut fallback = Vec::new();
        log_or_echo(Ok(log_path.clone()), "Main window is ready", &mut fallback);
        log_or_echo(Ok(log_path.clone()), "ASTAROT event loop ended", &mut fallback);
        let written = std::fs::read_to_string(&log_path).unwrap();
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(lines.len(), 2, "{written:?}");
        assert!(lines[0].starts_with('[') && lines[0].ends_with("] Main window is ready"), "{written:?}");
        assert!(lines[1].ends_with("] ASTAROT event loop ended"), "{written:?}");
        assert!(fallback.is_empty(), "{:?}", String::from_utf8_lossy(&fallback));
    }

    /// A settings folder the app cannot write to: here a file stands where the logs folder goes.
    #[test]
    fn a_line_the_log_cannot_take_goes_once_to_the_standard_error() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("logs"), "").unwrap();
        let mut fallback = Vec::new();
        log_or_echo(Ok(folder.path().join("logs").join("startup.log")), "Tray icon could not be made", &mut fallback);
        assert_eq!(String::from_utf8(fallback).unwrap(), "[startup] Tray icon could not be made\n");
    }

    #[test]
    fn without_the_binarys_path_the_line_goes_to_the_standard_error() {
        let mut fallback = Vec::new();
        log_or_echo(Err(std::io::Error::other("no path")), "ASTAROT startup began", &mut fallback);
        assert_eq!(String::from_utf8(fallback).unwrap(), "[startup] ASTAROT startup began\n");
    }

    /// A closed pipe, for one: `eprintln!` would panic here.
    #[test]
    fn a_standard_error_that_fails_too_is_ignored() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
        }
        log_or_echo(Err(std::io::Error::other("no path")), "ASTAROT startup began", &mut Broken);
    }

    #[test]
    fn a_window_that_could_not_hide_is_written_to_the_log() {
        let mut lines = Vec::new();
        report_hide_failure("quick_chat", Ok(()), |line| lines.push(line.to_owned()));
        assert!(lines.is_empty(), "{lines:?}");
        report_hide_failure("quick_chat", Err(tauri::Error::WindowNotFound), |line| lines.push(line.to_owned()));
        assert_eq!(lines, [format!("Window quick_chat could not hide: {}", tauri::Error::WindowNotFound)]);
    }
}
