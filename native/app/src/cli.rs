//! What the command line asks the executable to do.
//!
//! The app takes one argument of its own, and only as the first one, as the Tauri shell does
//! (`src-tauri/src/lib.rs`): the Windows uninstaller's `--steamvr-unregister`
//! (`distribution/nsis/template.nsi`, #1384). Everything else starts the app as usual: a second
//! launch's arguments are never read.

use std::ffi::OsStr;

/// The argument the Windows uninstaller starts the installed binary with, before it removes the
/// files: the binary takes this install out of SteamVR's list of applications and ends, with
/// [`astarot_core::controller::steamvr::Unregistered`] as its exit code.
pub const STEAMVR_UNREGISTER: &str = "--steamvr-unregister";

/// What this run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// The app: the single-instance check, the core and the window.
    App,
    /// The uninstaller's run. Nothing of the app starts: no window, no core, no single-instance
    /// check, and the settings are neither read nor written.
    SteamVrUnregister,
}

impl Launch {
    /// Reads the arguments after the program's name.
    pub fn from_args<I, S>(arguments: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        match arguments.into_iter().next() {
            Some(first) if first.as_ref() == OsStr::new(STEAMVR_UNREGISTER) => Self::SteamVrUnregister,
            _ => Self::App,
        }
    }

    /// Reads this process's own arguments.
    pub fn from_env() -> Self {
        Self::from_args(std::env::args_os().skip(1))
    }
}

/// Takes this install out of SteamVR's list and returns the process's exit code.
pub fn steamvr_unregister() -> i32 {
    astarot_core::controller::steamvr::unregister_this_install() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_argument_selects_the_uninstallers_run() {
        assert_eq!(Launch::from_args(["--steamvr-unregister"]), Launch::SteamVrUnregister);
        assert_eq!(Launch::from_args(["--steamvr-unregister", "extra"]), Launch::SteamVrUnregister);
        assert_eq!(Launch::from_args(Vec::<&str>::new()), Launch::App);
        assert_eq!(Launch::from_args(["--other", "--steamvr-unregister"]), Launch::App);
        assert_eq!(Launch::from_args(["--STEAMVR-UNREGISTER"]), Launch::App, "matched exactly");
        assert_eq!(Launch::from_args(["--steamvr-unregister=1"]), Launch::App);
        assert_eq!(Launch::from_args([""]), Launch::App);
    }

    #[test]
    fn the_argument_is_the_one_the_installer_passes() {
        // distribution/nsis/template.nsi runs `"<binary>" --steamvr-unregister`.
        // Read when the test runs, not built into it: the crate itself needs no file of the
        // Tauri shell.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../distribution/nsis/template.nsi");
        let template = std::fs::read_to_string(path).expect("the installer's template");
        assert!(template.contains(&format!(".exe\" {STEAMVR_UNREGISTER}'")));
    }
}
