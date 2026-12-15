//! CPUI desktop entry point for ASTAROT.
// A Windows release opens no console, as the Tauri app's does not. A debug build keeps one, so
// `eprintln!` and a panic's message can be read.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use astarot_app::cli::{Launch, steamvr_unregister};
use astarot_app::folders::settle_folders;
use astarot_app::hotkeys::{bind_saved_hotkeys, install_hotkeys};
use astarot_app::restart::{self, Relaunch};
use astarot_app::single_instance::{
    APP_IDENTIFIER, SecondInstanceCallback, SingleInstance, acquire, focus_window_by_title,
    single_instance_enabled,
};
use astarot_app::tray::{TrayError, command_for, default_labels, install_tray};
use astarot_app::update::{AppUpdater, Finish, StartedFrom};
use astarot_core::controller::Services;
use astarot_core::controller::updates::SoftwareUpdates;
use astarot_app::window_chrome::{CUSTOM_TITLE_BAR, main_window_chrome};
use astarot_app::window_geometry::{open_at, startup_opening};
use astarot_app::{
    startup_log, MAIN_WINDOW_TITLE, build_environment, build_window_options,
    resolve_font_strategy,
};
use astarot_error_codes::{Detail, DiagnosticCause};
use astarot_overlay::default_overlay_backend;
use astarot_platform::{
    AppCommand, AppCommands, HotkeyError, Platform, QueuedDialogs, TrayHandler, TrayOutcome,
};
use astarot_ui::SettingsApp;

mod vr_panel;
mod avatar;

fn main() -> Result<(), cpui::Error> {
    // SAFETY: invoked at process start before any threads or ONNX Runtime initialization,
    // so ONNX Runtime never sends usage telemetry.
    unsafe { astarot_core::shipped_libraries::disable_onnx_runtime_telemetry() };
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--talk-avatar")) {
        std::process::exit(avatar::run().err().map_or(0, |e| e as i32));
    }
    // Whether the run before could not put an update in place: this run says so. The mark goes
    // out of the environment, so that nothing this run starts carries it.
    // SAFETY: as above, before any other thread starts.
    let update_not_installed = unsafe { restart::take_update_not_installed() };
    // What an update of this run replaces, read before anything else: another run started
    // from the same place, with settings of its own, may put a version there meanwhile.
    let started_from = StartedFrom::now();
    // The uninstaller's run (#1384): nothing of the app starts, and the settings stay unread.
    if Launch::from_env() == Launch::SteamVrUnregister {
        std::process::exit(steamvr_unregister());
    }

    let executable = started_from.executable().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    // What a restart starts, and the folder it starts in, as read at the start: an update of the
    // tar.gz moves this run's folder aside before the restart, and both would then be read where
    // the old one went. They are the paths an update of this run looks at, too.
    let relaunch = Relaunch::for_this_process(started_from.executable(), started_from.started_in().map(Path::to_path_buf));
    // The folders, before anything reads them (the log below is in one of them): the Linux
    // packages' folders of 0.5.x move to their new names here, and the paths saved under a
    // folder the Windows installer moved are rewritten.
    let (folders, storage) = settle_folders(&executable, started_from.started_in());
    // The app's own log, from before the core starts until after it ends.
    startup_log::init(&folders.state_dir);
    startup_log::line("ASTAROT startup began");
    if let Some(line) = storage {
        // Result codes only: no path, no setting.
        startup_log::line(&format!("Storage folders: {line}"));
    }

    // What the OS side asks of the running app, for the UI thread to carry out.
    let commands = Arc::new(AppCommands::new());
    let second_launch = Arc::clone(&commands);

    // Acquire the single-instance guard before opening `config.json` so two launches
    // cannot race and overwrite the same profile.
    let instance_guard = if single_instance_enabled(
        cfg!(debug_assertions),
        astarot_app_identity::env::CONFIG_DIR.value_os().as_deref(),
    ) {
        let on_second_launch: SecondInstanceCallback = Arc::new(move |_args, _cwd| {
                // Windows raises the window by its handle from this thread. Elsewhere this is a
                // D-Bus thread with no window to reach: the UI thread raises it through CPUI.
                // The UI thread is told on Windows too: it takes back a minimize the visibility
                // hotkey asked for and the next frame would still carry out.
                focus_window_by_title(MAIN_WINDOW_TITLE);
                second_launch.send(AppCommand::ShowMainWindow);
                // After the window was asked: a slow disk must not hold up its coming back.
                startup_log::line("Second launch requested; restoring main window");
        });
        // A process a restart started may find the run it replaces still letting go of the
        // lock: it asks again for a while instead of ending as a second copy.
        let mut attempts = restart::acquire_attempts(restart::started_by_restart());
        loop {
            match acquire(APP_IDENTIFIER, &folders.state_dir, Arc::clone(&on_second_launch)) {
            Ok(SingleInstance::Primary(guard)) => break Some(guard),
            Ok(SingleInstance::Secondary { .. }) if attempts > 1 => {
                attempts -= 1;
                std::thread::sleep(restart::ACQUIRE_RETRY_EVERY);
            }
            Ok(SingleInstance::Secondary { notified }) => {
                startup_log::line(if notified {
                    "ASTAROT already runs; its main window was asked to show"
                } else {
                    "ASTAROT already runs; it did not answer the request to show its main window"
                });
                return Ok(());
            }
            Err(error) => {
                // The cause, not the error's text, which may name the settings folder.
                let cause = DiagnosticCause::new("app.single_instance", "acquire");
                let cause = match error.raw_os_error() {
                    Some(code) => cause.with(Detail::OsError(code)),
                    None => cause,
                };
                startup_log::report("single_instance_unavailable", &cause);
                break None;
            }
            }
        }
    } else {
        None
    };

    let version = env!("CARGO_PKG_VERSION");
    let use_memory_secrets = std::env::var("ASTAROT_CPUI_MEMORY_SECRETS").as_deref() == Ok("1");
    // The list of every core setting and the save and reload buttons, for work on the app.
    let developer_tools = std::env::var("ASTAROT_CPUI_DEV_TOOLS").as_deref() == Ok("1");

    // Before the core opens the settings: it may save them again as soon as it starts.
    let opening = startup_opening(&folders.state_dir);
    let font_strategy = resolve_font_strategy(&folders);
    // One updater for the screen and for the core: the core's check at start, which it runs
    // only while "Check for updates at start" is on, asks it, and the Updater page shows what
    // it found. A fetched update is kept in a folder of the updater's own, beside the settings.
    // An install never replaces a folder that holds the settings or the data.
    let updater = Arc::new(
        AppUpdater::for_this_process(version, started_from)
            .with_folder(folders.state_dir.join("updates"))
            .with_kept_folders(vec![folders.state_dir.clone(), folders.data_dir.clone()]),
    );
    // What updates of an earlier run left goes, on a thread of its own: an old folder a tar.gz
    // install moved aside is as large as the app.
    let tidied = Arc::clone(&updater);
    let _ = std::thread::Builder::new().name("astarot-update-clean-up".to_owned()).spawn(move || tidied.clean_up());
    // The install an update leaves for the app's end is finished after the core has stopped.
    let installer = Arc::clone(&updater);
    let services = Services { software_updates: Arc::clone(&updater) as Arc<dyn SoftwareUpdates>, ..Services::default() };
    #[cfg(target_os = "linux")]
    let services = astarot_app::talk_screen::install(services, &folders.app_dir);
    let (realtime, vr_panel_worker) = vr_panel::start(
        build_environment(&folders, version),
        use_memory_secrets,
        services,
        default_overlay_backend(),
        font_strategy.clone(),
    );
    realtime.set_caption_font_path(font_strategy.font_file_path().map(std::path::Path::to_path_buf));
    let config = realtime.config();
    let mut platform = Platform::detect(version);
    platform.commands = Arc::clone(&commands);
    if CUSTOM_TITLE_BAR {
        platform.chrome = main_window_chrome(MAIN_WINDOW_TITLE, opening.map(|at| at.rect()));
    }

    // Global hotkeys: a press leaves its action in the inbox for the UI thread. Only the
    // actions the screen can carry out are bound, from the keys the settings hold.
    let pressed = Arc::clone(&platform.commands);
    let link = Arc::downgrade(realtime.link());
    platform.hotkeys = install_hotkeys(Arc::new(move |id| {
        if let Some(link) = link.upgrade() {
            pressed.send(astarot_app::hotkeys::command_for(id, &link));
        }
    }));
    #[cfg(target_os = "linux")]
    if astarot_platform::hotkey_x11::this_hotkey_session() == astarot_platform::hotkey_x11::HotkeySession::WaylandPortal {
        // Said once, so that keys that do nothing here are not taken for a fault.
        startup_log::line("Hotkeys: none on a Wayland session yet (the shortcut portal is not used)");
    }
    if platform.hotkeys.is_supported() {
        let saved = config.hotkeys().hotkeys;
        for (action, error) in bind_saved_hotkeys(platform.hotkeys.as_ref(), &saved, &astarot_ui::hotkeys_page::served_actions(&config)) {
            // The action's name and the kind of failure: neither names a key the user typed.
            let reason = match error {
                HotkeyError::AlreadyRegistered(_) => "already_registered",
                HotkeyError::InvalidAccelerator(_) => "invalid_keys",
                HotkeyError::Unsupported => "unsupported",
                HotkeyError::BackendFailure(_) => "backend",
            };
            startup_log::line(&format!("Hotkey not bound: {action} ({reason})"));
        }
    }

    // The tray icon. With it, closing the window hides it and the app keeps running; the icon
    // and its menu bring the window back, open the settings and quit. Without it the window
    // closes the app, so it is never left with no way back.
    let for_tray = platform.clone();
    let tray_handler: TrayHandler = Arc::new(move |action| match for_tray.tray_action(action) {
        TrayOutcome::ForApp(action) => for_tray.commands.send(command_for(action)),
        // The window was asked to show itself. The UI thread is told as well: it takes back a
        // minimize the visibility hotkey asked for and the next frame would still carry out.
        // Told only: asking again would bring back a window the user closed meanwhile.
        TrayOutcome::Done => for_tray.commands.send(AppCommand::MainWindowShown),
    });
    match install_tray(MAIN_WINDOW_TITLE, default_labels(), tray_handler) {
        Ok(tray) => {
            if !tray.is_available() {
                startup_log::line("Tray icon is not shown yet: closing the window quits until it is");
            }
            platform.tray = tray;
        }
        Err(TrayError::Unsupported) => {}
        Err(TrayError::Failed(code)) => {
            let cause = DiagnosticCause::new("app.tray", "install");
            let cause = match code {
                Some(code) => cause.with(Detail::OsError(code)),
                None => cause,
            };
            startup_log::report("tray_unavailable", &cause);
        }
    }

    // The settings window shows the pickers queued here with CPUI's file dialogs.
    platform.dialogs = Arc::new(QueuedDialogs::new());
    // The update check and the fetch, for the Updater page.
    platform.updater = updater;
    let (options, _theme, font_config) = build_window_options(&config, &platform, font_strategy);
    let options = open_at(options, opening);
    let mut app = SettingsApp::new(config, platform, font_config)
        .with_avatar_renderer(std::env::current_exe().unwrap_or_default())
        .with_realtime(Arc::clone(&realtime))
        .with_developer_tools(developer_tools)
        // To open the window again where closing to the tray closes it.
        .with_main_window_options(options.clone());
    if CUSTOM_TITLE_BAR {
        app = app.with_custom_title_bar(MAIN_WINDOW_TITLE);
    }
    if update_not_installed {
        app = app.with_update_not_installed();
    }
    startup_log::line("Main window is ready");
    let run_result = cpui::run(options, app);
    vr_panel_worker.stop();
    realtime.shutdown();
    if run_result.is_err() {
        // Which kind of failure is in the process's exit; the text may name a file.
        startup_log::report("window_loop_failed", &DiagnosticCause::new("app.window", "run"));
    }
    // The causes still waiting to be written, before the process ends.
    startup_log::flush(std::time::Duration::from_secs(1));
    startup_log::line("ASTAROT event loop ended");
    let restarting = run_result.is_ok() && commands.restart_marked();
    let core_stopped = realtime.shutdown_completed();
    // An update that waited for the app's end is put in place first, now that the core has
    // stopped, and while this run still holds the single-instance lock: a copy started meanwhile
    // would take what the update put aside for an earlier run's leftovers. The Windows installer
    // starts, or the tar.gz's new folder takes the old one's place. The installer starts the app
    // again itself when it is done, as the shipping updater's does.
    let finished = if restarting && core_stopped {
        let arguments = relaunch.as_ref().map(|relaunch| relaunch.arguments.clone()).unwrap_or_default();
        Some(installer.finish_install(&arguments))
    } else {
        None
    };
    // What an update put aside goes when the app ends without the restart it waited for, also
    // while the lock is held.
    let dropped = finished.is_none() && installer.discard_pending();
    // A restart is a quit followed by a new process. The single-instance lock goes before the new
    // process starts, so that it is not taken for a second copy.
    drop(instance_guard);
    if restarting && !core_stopped {
        // The core is still stopping, so the settings may not be written yet: a new run now
        // could read the old ones. The app ends without starting again, and an update that
        // waited for the restart is dropped with it: the app stays the version that ran.
        startup_log::report("restart_skipped", &DiagnosticCause::new("app.restart", "core_still_stopping"));
        if dropped {
            startup_log::report("update_install_skipped", &DiagnosticCause::new("app.update", "core_still_stopping"));
        }
        startup_log::flush(std::time::Duration::from_secs(1));
    } else if let Some(finished) = finished {
        if finished == Finish::InstallerStarted {
            startup_log::line("ASTAROT ends: the update's installer runs and starts it again");
        } else {
            let failed = matches!(finished, Finish::Failed { .. });
            startup_log::line(match finished {
                Finish::Restart => "ASTAROT restarts: the update is in place",
                Finish::Failed { .. } => "ASTAROT restarts as the version that ran: the update was not put in place",
                _ => "ASTAROT restarts: a setting applies from the next start",
            });
            let started = relaunch.and_then(|relaunch| if failed { relaunch.start_after_failed_update() } else { relaunch.start() });
            if let Err(error) = started {
                let cause = DiagnosticCause::new("app.restart", "start");
                let cause = match error.raw_os_error() {
                    Some(code) => cause.with(Detail::OsError(code)),
                    None => cause,
                };
                startup_log::report("restart_failed", &cause);
            }
        }
        startup_log::flush(std::time::Duration::from_secs(1));
    } else if dropped {
        // The app ended without the restart an update waited for: what was put aside for it went.
        startup_log::line("An update that waited for the restart was dropped: the app ended without one");
    }
    run_result
}
