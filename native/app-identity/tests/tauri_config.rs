//! `distribution/product.json` names the app ID and the executable for the installer, which
//! cannot read them from this crate. The two must stay the same: the desktop file the app
//! writes for the portals carries the app ID and the executable's window class.

use std::path::Path;

/// The string value of the first `"key": "..."` in `text`.
fn string_value<'a>(text: &'a str, key: &str) -> &'a str {
    let quoted = format!("\"{key}\"");
    let after = &text[text.find(&quoted).unwrap_or_else(|| panic!("{key} in product.json")) + quoted.len()..];
    let value = after.trim_start().strip_prefix(':').expect("a colon after the key").trim_start();
    let value = value.strip_prefix('"').expect("a string value");
    &value[..value.find('"').expect("the end of the string")]
}

fn product_config() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../distribution/product.json");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_installer_uses_the_app_id_written_here() {
    assert_eq!(string_value(&product_config(), "identifier"), astarot_app_identity::APP_ID.current());
}

#[test]
fn the_installer_names_the_executable_written_here() {
    assert_eq!(string_value(&product_config(), "mainBinaryName"), astarot_app_identity::EXECUTABLE.current());
}

fn installer_template() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../distribution/nsis/template.nsi");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

// CT-03 (docs/spec/contracts.md): the uninstaller's template names the old app ID and removes its
// data folders too. The uninstaller is not run here.
#[test]
fn the_uninstaller_also_removes_the_data_of_the_old_app_id() {
    // ADR-014, 2.5: "delete the app data" takes the WebView folders of both app IDs.
    let template = installer_template();
    let old = format!("!define OLDBUNDLEID \"{}\"", astarot_app_identity::APP_ID.legacy);
    assert!(template.lines().any(|line| line == old), "{old}");
    for folder in ["$APPDATA", "$LOCALAPPDATA"] {
        for id in ["BUNDLEID", "OLDBUNDLEID"] {
            let line = format!("RmDir /r \"{folder}\\${{{id}}}\"");
            assert!(template.lines().any(|l| l.trim() == line), "{line}");
        }
    }
}

// CT-03 (docs/spec/contracts.md): the installer's template names the keys, folder and files of an
// install under the old name, and the folder it moves to. Finding and moving such an install is
// not run here; it is checked on a real Windows PC.
#[test]
fn the_installer_moves_the_install_between_the_names_written_here() {
    // ADR-014, 2.5: the keys and the default folder of 0.5.0 and earlier, the keys and the default
    // folder now, and the file the moved install hands the app.
    use astarot_app_identity::{EXECUTABLE, INSTALLER_MOVED_FROM, WINDOWS_INSTALL};
    let template = installer_template();
    for line in [
        format!("!define INSTALLREGNAME \"{}\"", WINDOWS_INSTALL.current()),
        format!("!define OLDINSTALLREGNAME \"{}\"", WINDOWS_INSTALL.other()),
        format!("!define OLDINSTALLFOLDER \"{}\"", WINDOWS_INSTALL.legacy),
        format!("!define MOVEDFROMFILE \"{INSTALLER_MOVED_FROM}\""),
        // The installer stops and replaces the main binary under the name it does not ship
        // (ADR-014, 2.5, 3 and 8), and shortcuts up to 0.5.0 carried that name.
        format!("!define OTHERBINARYNAME \"{}\"", EXECUTABLE.other()),
        format!("!define OLDSHORTCUTNAME \"{}\"", EXECUTABLE.legacy),
    ] {
        assert!(template.lines().any(|l| l == line), "{line}");
    }
    // A new install goes to $LOCALAPPDATA\<productName>, which is where the old default moves.
    assert!(template.contains("StrCpy $MoveTo \"$LOCALAPPDATA\\${PRODUCTNAME}\""));
    assert_eq!(string_value(&product_config(), "productName"), WINDOWS_INSTALL.astarot);
}
