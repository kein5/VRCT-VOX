use super::{APP_ID, Error};
use astarot_error_codes::DiagnosticCause;
use std::path::{Path, PathBuf};

const ORIGIN: &str = "app.portal";

fn failed(reason: &'static str) -> impl FnOnce(std::io::Error) -> Error {
    move |error| Error::Desktop(DiagnosticCause::io(ORIGIN, reason, &error))
}

fn quote(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The line that marks a desktop file as this app's: only such a file is rewritten.
fn desktop_marker() -> String {
    format!(
        "{}=true",
        astarot_app_identity::DESKTOP_FILE_MARKER.current()
    )
}

/// Whether `content` is a desktop file an earlier version wrote under the old app ID: it carries
/// that version's marker line (ADR-014, 2.6).
fn written_by_an_earlier_version(content: &str) -> bool {
    let marker = format!("{}=true", astarot_app_identity::DESKTOP_FILE_MARKER.legacy);
    content.lines().any(|line| line.trim() == marker)
}

/// The desktop file for the portals, starting `executable`.
fn desktop_entry(executable: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=ASTAROT\n\
         Comment=Speech, voice conversion and translated chat\nExec={}\nIcon={}\n\
         Terminal=false\nCategories=AudioVideo;Audio;Network;\nStartupWMClass={}\n{}\n",
        quote(executable),
        astarot_app_identity::LINUX_PACKAGE.current(),
        astarot_app_identity::EXECUTABLE.current(),
        desktop_marker(),
    )
}

/// The portal identifies a host app only by an installed desktop file. Write
/// one for this executable unless a packager or the user already provides it.
pub(super) fn ensure_desktop_file() -> Result<(), Error> {
    static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| Error::Desktop(DiagnosticCause::new(ORIGIN, "data_folder_unknown")))?;
    let current = std::env::current_exe().map_err(failed("current_exe"))?;
    // APPIMAGE is inherited by children of any AppImage; trust it only when
    // this executable runs from that image's own mount (APPDIR).
    let mounted =
        std::env::var_os("APPDIR").is_some_and(|directory| current.starts_with(directory));
    let executable = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| mounted && path.is_absolute())
        .unwrap_or(current);
    let executable = executable
        .to_str()
        .ok_or_else(|| Error::Desktop(DiagnosticCause::new(ORIGIN, "executable_path_not_utf8")))?;
    write_desktop_file(&data.join("applications"), executable)
}

/// Writes the desktop file into `directory` (`$XDG_DATA_HOME/applications`), then removes the one
/// an earlier version wrote under the old app ID. A file without that version's marker is the
/// user's or a packager's and stays. Removing is tidying only: a failure there is not one of the
/// portal's.
fn write_desktop_file(directory: &Path, executable: &str) -> Result<(), Error> {
    write_current_desktop_file(directory, executable)?;
    let old = directory.join(format!("{}.desktop", astarot_app_identity::APP_ID.legacy));
    if std::fs::read_to_string(&old).is_ok_and(|content| written_by_an_earlier_version(&content)) {
        let _ = std::fs::remove_file(&old);
    }
    Ok(())
}

fn write_current_desktop_file(directory: &Path, executable: &str) -> Result<(), Error> {
    let path = directory.join(format!("{APP_ID}.desktop"));
    let (content, marker) = (desktop_entry(executable), desktop_marker());
    match std::fs::read_to_string(&path) {
        Ok(existing) if existing == content || !existing.contains(&marker) => return Ok(()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed("read_desktop_file")(error)),
    }
    std::fs::create_dir_all(directory).map_err(failed("create_folder"))?;
    let temporary = directory.join(format!(".{APP_ID}.desktop.tmp"));
    std::fs::write(&temporary, content)
        .map_err(|error| ("write_desktop_file", error))
        .and_then(|()| {
            std::fs::rename(&temporary, &path).map_err(|error| ("rename_desktop_file", error))
        })
        .map_err(|(reason, error)| {
            let _ = std::fs::remove_file(&temporary);
            failed(reason)(error)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The file for the new app ID (ADR-014, 2.6). The window class follows the executable and
    /// the icon the Linux package's (2.7), both astarot from 0.7.0.
    #[test]
    fn the_desktop_file_is_named_and_marked_for_astarot() {
        assert_eq!(APP_ID, "io.github.kein5.astarot");
        assert_eq!(
            desktop_entry("/opt/astarot/astarot"),
            "[Desktop Entry]\nType=Application\nName=ASTAROT\n\
             Comment=Speech, voice conversion and translated chat\nExec=\"/opt/astarot/astarot\"\nIcon=astarot\n\
             Terminal=false\nCategories=AudioVideo;Audio;Network;\nStartupWMClass=astarot\nX-ASTAROT-Generated=true\n"
        );
        assert_eq!(desktop_marker(), "X-ASTAROT-Generated=true");
    }

    /// The file 0.6.x and earlier wrote under the old app ID.
    const EARLIER: &str = "[Desktop Entry]\nType=Application\nName=ASTAROT\n\
        Comment=Speech, voice conversion and translated chat\nExec=\"/opt/vrct-vox/vrct-vox\"\nIcon=vrct-vox\n\
        Terminal=false\nCategories=AudioVideo;Audio;Network;\nStartupWMClass=vrct-vox\nX-VRCT-VOX-Generated=true\n";

    fn applications() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    // CT-03 (docs/spec/contracts.md): the desktop file of the old app ID moves to the new one.
    #[test]
    fn the_file_an_earlier_version_wrote_goes_once_the_new_one_is_there() {
        let directory = applications();
        let (old, new) = (
            directory.path().join("io.github.kein5.vrct-vox.desktop"),
            directory.path().join("io.github.kein5.astarot.desktop"),
        );
        std::fs::write(&old, EARLIER).unwrap();
        write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
        assert_eq!(
            std::fs::read_to_string(&new).unwrap(),
            desktop_entry("/opt/astarot/astarot")
        );
        assert!(!old.exists(), "the old app ID's file is gone");
        // Nothing else is left behind, and running again changes nothing.
        write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
        let names: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["io.github.kein5.astarot.desktop"]);
    }

    // CT-03 (docs/spec/contracts.md): the move takes only the file ASTAROT wrote under the old app ID.
    #[test]
    fn a_file_under_the_old_app_id_without_the_marker_is_left_alone() {
        // A packager's or the user's own file: no marker, or the marker only as part of a line.
        for content in [
            "[Desktop Entry]\nType=Application\nName=ASTAROT\nExec=vrct-vox\n".to_owned(),
            EARLIER.replace("X-VRCT-VOX-Generated=true", "X-VRCT-VOX-Generated=false"),
            EARLIER.replace(
                "X-VRCT-VOX-Generated=true",
                "# X-VRCT-VOX-Generated=true is not ours",
            ),
        ] {
            let directory = applications();
            let old = directory.path().join("io.github.kein5.vrct-vox.desktop");
            std::fs::write(&old, &content).unwrap();
            write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
            assert_eq!(std::fs::read_to_string(&old).unwrap(), content);
        }
    }

    // CT-03 (docs/spec/contracts.md): the old file stays until the new one is in place.
    #[test]
    fn the_old_file_stays_when_the_new_one_cannot_be_written() {
        let directory = applications();
        let old = directory.path().join("io.github.kein5.vrct-vox.desktop");
        std::fs::write(&old, EARLIER).unwrap();
        // The new name is taken by a folder: the portal has no desktop file of its own.
        std::fs::create_dir(directory.path().join("io.github.kein5.astarot.desktop")).unwrap();
        assert!(matches!(
            write_desktop_file(directory.path(), "/opt/astarot/astarot"),
            Err(Error::Desktop(_))
        ));
        assert_eq!(
            std::fs::read_to_string(&old).unwrap(),
            EARLIER,
            "nothing is removed before the new file is in place"
        );
    }

    #[test]
    fn this_apps_own_file_follows_the_binary_and_anyone_elses_stays() {
        let directory = applications();
        let file = directory.path().join("io.github.kein5.astarot.desktop");
        // The AppImage moved: the file this app wrote names the new place.
        std::fs::write(
            &file,
            desktop_entry("/home/user/Downloads/ASTAROT.AppImage"),
        )
        .unwrap();
        write_desktop_file(directory.path(), "/home/user/Applications/ASTAROT.AppImage").unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            desktop_entry("/home/user/Applications/ASTAROT.AppImage")
        );
        // A packager's or the user's file under the same name, without the marker, is theirs.
        let theirs = "[Desktop Entry]\nType=Application\nName=ASTAROT\nExec=astarot %U\n";
        std::fs::write(&file, theirs).unwrap();
        write_desktop_file(directory.path(), "/opt/astarot/astarot").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    }

    /// A file under the name that cannot be read may be anyone's: it is not replaced.
    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let directory = applications();
        let file = directory.path().join("io.github.kein5.astarot.desktop");
        let theirs = "[Desktop Entry]\nType=Application\nName=ASTAROT\nExec=astarot %U\n";
        std::fs::write(&file, theirs).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root reads it anyway, and then finds it is not this app's.
        let readable = std::fs::read_to_string(&file).is_ok();
        let written = write_desktop_file(directory.path(), "/opt/astarot/astarot");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
        assert_eq!(written.is_ok(), readable);
    }

    #[test]
    fn a_file_that_cannot_be_written_leaves_the_one_there() {
        let directory = applications();
        let file = directory.path().join("io.github.kein5.astarot.desktop");
        let before = desktop_entry("/home/user/Downloads/ASTAROT.AppImage");
        std::fs::write(&file, &before).unwrap();
        // The file is written beside it first; here a folder holds that name.
        std::fs::create_dir(
            directory
                .path()
                .join(".io.github.kein5.astarot.desktop.tmp"),
        )
        .unwrap();
        assert!(matches!(
            write_desktop_file(directory.path(), "/opt/astarot/astarot"),
            Err(Error::Desktop(_))
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    fn desktop_exec_is_quoted() {
        assert_eq!(quote("/opt/a b/$x\"y"), "\"/opt/a b/\\$x\\\"y\"");
    }
}
