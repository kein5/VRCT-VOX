//! Where the settings, the logs and the models live, settled once at the start.
//!
//! Keep the storage layout and migrations of 0.8.x so existing profiles remain usable.
//!
//! - A folder named by `ASTAROT_CONFIG_DIR` or `ASTAROT_DATA_DIR` (or the `VRCT_` names 0.5.x
//!   documented) is used as it is. A relative one is taken from the folder the app was started
//!   in, once, at the start.
//! - A Linux package keeps the settings in `$XDG_CONFIG_HOME/astarot` and the data in
//!   `$XDG_DATA_HOME/astarot`. The folders of 0.5.x, named `vrct-vox`, move to the new name
//!   here (ADR-014, 2.4; `astarot_core::storage::linux`).
//! - Everywhere else the folder of the executable holds them, unless a variable names one. On Windows the installer may have
//!   moved that folder from VRCT-VOX to ASTAROT: the paths saved under the old folder are
//!   rewritten here, before anything reads the settings (ADR-014, 2.5;
//!   `astarot_core::storage::installer`).
//!
//! The Microsoft Store package's own folders are not handled: that package is on hold.

use std::path::{Path, PathBuf};

use crate::AppFolders;

/// Whether this build is a Linux package's (`tools/build_linux.py` sets the variable for the
/// build). A development build keeps everything beside the executable.
#[cfg(target_os = "linux")]
const LINUX_BUNDLE: bool = match option_env!("ASTAROT_LINUX_BUNDLE") {
    Some(value) => matches!(value.as_bytes(), [b'1']),
    None => false,
};

/// Settles the folders for `executable` and answers them with the line for the start-up log:
/// result codes only, never a path. `None` when nothing was looked at or moved.
///
/// Call it once, at the start, before anything reads the folders. On a Linux package it first
/// asks the session bus whether another ASTAROT or VRCT-VOX runs, which starts a thread: call it
/// after the start has set its environment variables.
pub fn settle_folders(executable: &Path, started_in: Option<&Path>) -> (AppFolders, Option<String>) {
    use astarot_app_identity::env::{CONFIG_DIR, DATA_DIR};
    let from_start = |dir| from_start_folder(PathBuf::from(dir), started_in);
    settle_with(
        executable,
        CONFIG_DIR.value_os().map(from_start),
        #[cfg(target_os = "linux")]
        LINUX_BUNDLE,
        DATA_DIR.value_os().map(from_start),
        #[cfg(target_os = "linux")]
        std::env::var_os,
        #[cfg(target_os = "linux")]
        astarot_core::storage::linux::other_instance,
        cfg!(windows),
    )
}

/// The folders for `executable` as they are, moving and rewriting nothing: beside the
/// executable, or where the variables say. For tests and tools; the app's start uses
/// [`settle_folders`].
pub fn folders_in_place(executable: &Path) -> AppFolders {
    use astarot_app_identity::env::{CONFIG_DIR, DATA_DIR};
    settle_with(
        executable,
        CONFIG_DIR.value_os().map(PathBuf::from),
        #[cfg(target_os = "linux")]
        false,
        DATA_DIR.value_os().map(PathBuf::from),
        #[cfg(target_os = "linux")]
        |_| None,
        #[cfg(target_os = "linux")]
        || astarot_core::storage::linux::Others::Unknown,
        false,
    )
    .0
}

/// [`settle_folders`] with everything it reads from the process handed in.
pub(crate) fn settle_with(
    executable: &Path,
    config_dir: Option<PathBuf>,
    #[cfg(target_os = "linux")] linux_bundle: bool,
    data_dir: Option<PathBuf>,
    #[cfg(target_os = "linux")] env: impl Fn(&'static str) -> Option<std::ffi::OsString>,
    #[cfg(target_os = "linux")] other_instance: impl FnOnce() -> astarot_core::storage::linux::Others,
    check_installer_move: bool,
) -> (AppFolders, Option<String>) {
    // A folder a variable names relative to the folder the app was started in stays that folder
    // for the whole run. Another run's update of the tar.gz may trade away the folder this run
    // was started in, and a relative path read later would lead into the one moved aside.
    let (config_dir, data_dir) = (config_dir.map(fixed_at_start), data_dir.map(fixed_at_start));
    let app_dir = executable.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    // An executable named without a folder runs from the current one.
    let app_dir = if app_dir.as_os_str().is_empty() { PathBuf::from(".") } else { app_dir };
    #[cfg(target_os = "linux")]
    if linux_bundle {
        use astarot_core::storage::linux::{Location, settle};
        let home = PathBuf::from(env("HOME").unwrap_or_default());
        // A folder named by a variable is used as it is. Otherwise the XDG folder, under its old
        // and new names; a relative XDG path is ignored, as the XDG specification says.
        let location = |configured: Option<PathBuf>, variable: &'static str, fallback: &str| match configured {
            Some(dir) => Location::Given(dir),
            None => {
                let base = env(variable)
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
                    .unwrap_or_else(|| home.join(fallback));
                let name = astarot_app_identity::LINUX_FOLDER;
                Location::Default { legacy: base.join(name.legacy), current: base.join(name.current()) }
            }
        };
        let settled = settle(
            location(config_dir, "XDG_CONFIG_HOME", ".config"),
            location(data_dir, "XDG_DATA_HOME", ".local/share"),
            other_instance,
        );
        let line = settled.summary();
        return (AppFolders { state_dir: settled.state_dir, app_dir, data_dir: settled.data_dir }, Some(line));
    }
    let state_dir = config_dir.unwrap_or_else(|| app_dir.clone());
    let line = check_installer_move
        .then(|| astarot_core::storage::installer::take_installer_move(&app_dir, &state_dir))
        .flatten()
        .map(|taken| taken.summary());
    // Outside a Linux package the data stays beside the executable unless a variable names its
    // folder, as this app has done from its first version.
    (AppFolders { state_dir, data_dir: data_dir.unwrap_or_else(|| app_dir.clone()), app_dir }, line)
}

fn from_start_folder(dir: PathBuf, started_in: Option<&Path>) -> PathBuf {
    match started_in {
        Some(base) if dir.is_relative() => base.join(dir),
        _ => dir,
    }
}

/// `dir` from the folder the process is in now, when it is relative: the path is not resolved
/// further, nor looked up. Left as it is when the current folder cannot be read.
fn fixed_at_start(dir: PathBuf) -> PathBuf {
    std::path::absolute(&dir).unwrap_or(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn portable(executable: &Path, config: Option<PathBuf>, installer: bool) -> (AppFolders, Option<String>) {
        portable_with_data(executable, config, None, installer)
    }

    fn portable_with_data(
        executable: &Path,
        config: Option<PathBuf>,
        data: Option<PathBuf>,
        installer: bool,
    ) -> (AppFolders, Option<String>) {
        #[cfg(target_os = "linux")]
        {
            settle_with(executable, config, false, data, |_| None, || unreachable!("no move outside a package"), installer)
        }
        #[cfg(not(target_os = "linux"))]
        {
            settle_with(executable, config, data, installer)
        }
    }

    #[test]
    fn folders_are_beside_the_executable_or_in_the_configured_folder() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("astarot-app");

        let (folders, summary) = portable(&exe, None, false);
        assert_eq!(
            folders,
            AppFolders { state_dir: dir.path().into(), app_dir: dir.path().into(), data_dir: dir.path().into() }
        );
        assert_eq!(summary, None);

        let custom = dir.path().join("custom-state");
        let (folders, summary) = portable(&exe, Some(custom.clone()), false);
        assert_eq!(folders, AppFolders { state_dir: custom, app_dir: dir.path().into(), data_dir: dir.path().into() });
        assert_eq!(summary, None);

        // A data folder named by its variable is used as it is.
        let data = dir.path().join("custom-data");
        let (folders, _) = portable_with_data(&exe, None, Some(data.clone()), false);
        assert_eq!(folders, AppFolders { state_dir: dir.path().into(), app_dir: dir.path().into(), data_dir: data });

        // A relative folder is taken from the folder the app was started in, once.
        assert_eq!(from_start_folder("profile".into(), Some(dir.path())), dir.path().join("profile"));
        let start = std::env::current_dir().unwrap();
        let (folders, _) = portable_with_data(&exe, Some(PathBuf::from("profile-b")), Some(PathBuf::from("profile-b-data")), false);
        assert_eq!(folders.state_dir, start.join("profile-b"));
        assert_eq!(folders.data_dir, start.join("profile-b-data"));

        // An executable path without a folder falls back to `.`.
        let (folders, _) = portable(Path::new(""), None, false);
        assert_eq!(folders.app_dir, PathBuf::from("."));
        let (folders, _) = portable(Path::new("astarot-app"), None, false);
        assert_eq!(folders.app_dir, PathBuf::from("."));
    }

    #[test]
    fn the_installers_move_is_taken_once_and_reported_by_code() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("astarot-app");
        let marker = dir.path().join(astarot_core::storage::installer::MOVED_FROM);

        // No file from the installer: nothing to say.
        assert_eq!(portable(&exe, None, true).1, None);

        let old = dir.path().join("old-install");
        std::fs::write(&marker, old.to_string_lossy().as_bytes()).unwrap();
        // Not asked to look (not Windows): the file stays.
        assert_eq!(portable(&exe, None, false).1, None);
        assert!(marker.exists());

        let (_, summary) = portable(&exe, None, true);
        assert_eq!(summary.as_deref(), Some("installer_move=unchanged"));
        assert!(!marker.exists(), "taken once");
        assert_eq!(portable(&exe, None, true).1, None);
    }

    #[test]
    fn saved_paths_under_the_old_install_folder_follow_the_move() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("VRCT-VOX");
        let new = dir.path().join("ASTAROT");
        std::fs::create_dir_all(&new).unwrap();
        let saved = old.join("weights").join("model.bin");
        let config = serde_json::json!({ "LOG_DIRECTORY": old.join("logs"), "MODEL": saved });
        std::fs::write(new.join("config.json"), serde_json::to_vec(&config).unwrap()).unwrap();
        std::fs::write(new.join(astarot_core::storage::installer::MOVED_FROM), old.to_string_lossy().as_bytes()).unwrap();

        let (folders, summary) = portable(&new.join("astarot-app.exe"), None, true);
        assert_eq!(folders.state_dir, new);
        // The line carries codes only.
        let line = summary.expect("the move is reported");
        assert!(line.starts_with("installer_move="), "{line}");
        assert!(!line.contains("VRCT-VOX") && !line.contains("ASTAROT"), "{line}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_linux_package_uses_given_or_xdg_folders() {
        use astarot_core::storage::linux::Others;
        use std::ffi::OsString;

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("bin").join("astarot-app");
        let home = dir.path().join("home");
        let xdg_cfg = dir.path().join("xdg-cfg");
        let xdg_data = dir.path().join("xdg-data");

        // Folders named by the variables are used as given.
        let given_cfg = dir.path().join("given-cfg");
        let given_data = dir.path().join("given-data");
        let (folders, summary) =
            settle_with(&exe, Some(given_cfg.clone()), true, Some(given_data.clone()), |_| None, || Others::None, false);
        assert_eq!(folders, AppFolders { state_dir: given_cfg, app_dir: dir.path().join("bin"), data_dir: given_data });
        assert_eq!(summary.as_deref(), Some("settings=given data=given"));

        // Absolute XDG paths place the folders under the new name.
        let name = astarot_app_identity::LINUX_FOLDER.current();
        let (folders, summary) = settle_with(
            &exe,
            None,
            true,
            None,
            |var| match var {
                "HOME" => Some(OsString::from(&home)),
                "XDG_CONFIG_HOME" => Some(OsString::from(&xdg_cfg)),
                "XDG_DATA_HOME" => Some(OsString::from(&xdg_data)),
                _ => None,
            },
            || Others::None,
            false,
        );
        assert_eq!(folders.state_dir, xdg_cfg.join(name));
        assert_eq!(folders.data_dir, xdg_data.join(name));
        assert_eq!(summary.as_deref(), Some("settings=created data=created"));

        // Relative XDG paths are ignored: $HOME/.config and $HOME/.local/share.
        let (folders, _) = settle_with(
            &exe,
            None,
            true,
            None,
            |var| match var {
                "HOME" => Some(OsString::from(&home)),
                "XDG_CONFIG_HOME" => Some(OsString::from("relative/cfg")),
                "XDG_DATA_HOME" => Some(OsString::from("relative/data")),
                _ => None,
            },
            || Others::None,
            false,
        );
        assert_eq!(folders.state_dir, home.join(".config").join(name));
        assert_eq!(folders.data_dir, home.join(".local/share").join(name));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_folders_of_0_5_move_to_the_new_name_in_a_linux_package() {
        use astarot_core::storage::linux::Others;
        use std::ffi::OsString;

        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("bin").join("astarot-app");
        let xdg_cfg = dir.path().join("cfg");
        let xdg_data = dir.path().join("data");
        let name = astarot_app_identity::LINUX_FOLDER;
        std::fs::create_dir_all(xdg_cfg.join(name.legacy)).unwrap();
        std::fs::write(xdg_cfg.join(name.legacy).join("config.json"), b"{}").unwrap();
        std::fs::create_dir_all(xdg_data.join(name.legacy)).unwrap();
        let env = |var: &'static str| match var {
            "XDG_CONFIG_HOME" => Some(OsString::from(&xdg_cfg)),
            "XDG_DATA_HOME" => Some(OsString::from(&xdg_data)),
            _ => None,
        };

        // Another ASTAROT or VRCT-VOX runs: the old folders are used where they are.
        let (folders, summary) = settle_with(&exe, None, true, None, env, || Others::Running, false);
        assert_eq!(folders.state_dir, xdg_cfg.join(name.legacy));
        assert!(summary.unwrap().contains("kept_old"));

        // Nothing else runs: they move, and the settings are found under the new name.
        let (folders, summary) = settle_with(&exe, None, true, None, env, || Others::None, false);
        assert_eq!(folders.state_dir, xdg_cfg.join(name.current()));
        assert_eq!(folders.data_dir, xdg_data.join(name.current()));
        assert!(folders.state_dir.join("config.json").is_file());
        assert!(summary.unwrap().starts_with("settings=moved data=moved"));
    }
}
