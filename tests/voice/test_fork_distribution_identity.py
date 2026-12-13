import json
from pathlib import Path
import re
import subprocess
import tomllib

import pytest

ROOT = Path(__file__).resolve().parents[2]


def test_fork_identity_and_backend_contract():
    conf = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    # The installer's title, install folder, shortcuts, the Apps list and the executable's
    # version information show productName (Issue #535). The executable moved with its own step of
    # ADR-014 (2.5 and 2.6): the installer replaces vrct-vox.exe, and the window class follows it.
    assert conf["productName"] == "ASTAROT"
    assert conf["mainBinaryName"] == "astarot"
    # The app ID moved with the desktop integration's migration (ADR-014, 2.6): Tauri's data
    # folder, the portals' app id and the desktop file follow it.
    assert conf["identifier"] == "io.github.kein5.astarot"
    assert conf["bundle"]["publisher"] == "kein5"
    # The executable's copyright line is LICENSE's copyright notices, joined into one line
    # (decision of 2026-12-07). No apostrophe: the resource compiler step of the Tauri build
    # writes one as \' and the backslash then shows in the executable's properties.
    license_lines = (ROOT / "LICENSE").read_text(encoding="utf-8").splitlines()
    notices = [line for line in license_lines[:6] if line.startswith("Copyright (c) ")]
    assert len(notices) == 2
    assert conf["bundle"]["copyright"] == ", ".join(notices)
    assert "'" not in conf["bundle"]["copyright"]
    # The window title is the display name (ADR-011 P1).
    assert conf["app"]["windows"][0]["title"] == "ASTAROT"
    # The backend runs inside the app: no program ships beside it and the UI starts none.
    assert "externalBin" not in conf["bundle"]
    assert conf["bundle"]["resources"] == {"bin/_internal": "_internal"}
    controller = (ROOT / "src-ui/views/app/_app_controllers/StartPythonController.tsx").read_text(encoding="utf-8")
    assert "Command.sidecar" not in controller and "plugin-shell" not in controller
    assert "createCoreBackendCommand" in controller


def test_build_metadata_and_launchers_agree_on_renamed_binaries():
    package = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))
    lock = json.loads((ROOT / "package-lock.json").read_text(encoding="utf-8"))
    cargo = tomllib.loads((ROOT / "src-tauri/Cargo.toml").read_text(encoding="utf-8"))
    cargo_lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    # The packages are astarot (ADR-014, PR 12), and so is the executable (PR 6).
    assert package["name"] == lock["name"] == lock["packages"][""]["name"] == cargo["package"]["name"] == "astarot"
    assert any(p["name"] == "astarot" and p["version"] == cargo["package"]["version"] for p in cargo_lock["package"])
    conf = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    assert [b["name"] for b in cargo["bin"]] == ["astarot"] == [conf["mainBinaryName"]]
    desktop = (ROOT / "tools/appimage/astarot.desktop").read_text(encoding="utf-8")
    # Name is only shown in menus (ADR-011 P1); the file name, Exec, Icon and StartupWMClass identify the app.
    # Exec and StartupWMClass follow the executable (ADR-014, 2.6); the file name and the icon are
    # the Linux package's (2.7). All of them are astarot from 0.7.0.
    assert not (ROOT / "tools/appimage/vrct-vox.desktop").exists()
    assert "Name=ASTAROT\n" in desktop and "Exec=astarot\n" in desktop
    assert "Icon=astarot\n" in desktop and "StartupWMClass=astarot\n" in desktop
    # The AppImage starts the GUI only; the backend core runs inside it.
    assert not (ROOT / "tools/appimage/sidecar").exists()
    assert not (ROOT / "spec").exists(), "no PyInstaller build is left"


# CT-03 (docs/spec/contracts.md): the installer script names the registry keys of the old name, and
# its Install section has no 'Delete "$INSTDIR\config.json"' command.
def test_windows_installer_identity_finds_previous_install_location():
    script = (ROOT / "distribution/nsis/template.nsi").read_text(encoding="utf-8")
    # ADR-014, 2.5: the keys moved to ASTAROT; an install recorded under VRCT-VOX is still found.
    assert '!define INSTALLREGNAME "ASTAROT"' in script
    assert '!define OLDINSTALLREGNAME "VRCT-VOX"' in script
    assert 'Uninstall\\${INSTALLREGNAME}"' in script
    assert 'Software\\${MANUFACTURER}\\${INSTALLREGNAME}"' in script
    assert 'Uninstall\\${OLDINSTALLREGNAME}"' in script
    assert 'Software\\${MANUFACTURER}\\${OLDINSTALLREGNAME}"' in script
    assert 'WriteRegStr SHCTX "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"' in script
    install = script[script.index("\nSection Install\n"):script.index("SectionEnd", script.index("\nSection Install\n"))]
    assert 'Delete "$INSTDIR\\config.json"' not in install


# The names ADR-014 keeps under the old name (2.3), as each file that defines one spells it.
# A shipped version, a saved file or a downloaded model depends on each of them, so a change made
# only to follow the new name breaks what users already have.
KEPT_IDENTIFIERS = (
    # The update check and telemetry Workers: shipped versions contain the URLs.
    ("native/app/src/update.rs",
     'STABLE_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/latest.json"'),
    ("native/app/src/update.rs",
     'BETA_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/beta/latest.json"'),
    ("src-tauri/src/app_update.rs",
     'STABLE_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/latest.json"'),
    ("src-tauri/src/app_update.rs",
     'BETA_MANIFEST: &str = "https://vrct-vox-updates.kei9d09.workers.dev/beta/latest.json"'),
    ("native/ops/src/telemetry/client.rs",
     'ENDPOINT: &str = "https://vrct-vox-telemetry.kei9d09.workers.dev/v1/events"'),
    # The chat box detector: a downloaded model is found by its ID, folder and repository.
    ("native/model-catalog/src/lib.rs", 'DETECTOR_MODEL_ID: &str = "vrct-vox-chatbox-detector"'),
    ("native/model-catalog/src/lib.rs", 'DETECTOR_FILE_NAME: &str = "vrct_vox_chatbox_yolox_tiny.onnx"'),
    ("native/model-catalog/src/lib.rs", 'DETECTOR_REPO: &str = "kein5/vrct-vox-chatbox-detector"'),
    # A value the IPC answers with: the name of the chat box detection.
    ("native/ocr-runtime/src/pipeline.rs", '"vrct-vox-chatbox".into()'),
    # A setting key: renaming it would make the validation reset every hotkey.
    ("native/core/src/config/schema.rs", '"toggle_vrct_visibility",'),
    # The entropy that encrypts secrets.json: a saved file could no longer be decrypted.
    ("native/core/src/config/secrets.rs", 'ENTROPY: &[u8] = b"VRCT-VOX secrets v1"'),
    # The platform keys of latest.json, which shipped versions look up.
    # test_updater_manifest.py checks the generated platform entries and their release URLs.
    ("native/app/src/update.rs", 'Self::WindowsInstaller | Self::WindowsPortable => Some("windows-x86_64")'),
    ("native/app/src/update.rs",
     'Self::AppImage | Self::AppImageReadOnly | Self::LinuxArchive => Some("linux-x86_64")'),
    # The OSC addresses VRChat listens on and sends.
    ("native/adapters/src/osc/mod.rs", 'PARAMETER_MUTE_SELF: &str = "/avatar/parameters/MuteSelf"'),
    ("native/adapters/src/osc/mod.rs", 'AVATAR_PARAMETERS: &str = "/avatar/parameters/"'),
    ("native/adapters/src/osc/mod.rs", 'CHATBOX_TYPING: &str = "/chatbox/typing"'),
    ("native/adapters/src/osc/mod.rs", 'CHATBOX_INPUT: &str = "/chatbox/input"'),
    ("native/core/src/controller/adapters/osc.rs", 'AVATAR_CHANGE: &str = "/avatar/change"'),
)


# CT-03 (docs/spec/contracts.md): the names ADR-014 keeps under the old name (2.3) are still
# spelled as they were.
@pytest.mark.parametrize(("path", "text"), KEPT_IDENTIFIERS, ids=[f"{p}:{t[:40]}" for p, t in KEPT_IDENTIFIERS])
def test_a_name_kept_under_the_old_name_is_unchanged(path, text):
    assert text in (ROOT / path).read_text(encoding="utf-8"), (
        f"{path} no longer has {text!r}; ADR-014, 2.3 keeps it, so change it only with a migration"
    )


# CT-03 (docs/spec/contracts.md): the updater plugin still asks the Worker of the old name.
def test_the_updater_still_asks_the_worker_of_the_old_name():
    conf = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    assert conf["plugins"]["updater"]["endpoints"] == ["https://vrct-vox-updates.kei9d09.workers.dev/latest.json"]


def test_tauri_uses_the_same_update_key_as_cpui():
    conf = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    assert conf["plugins"]["updater"]["pubkey"] == (ROOT / "native/app/updater.pub").read_text(encoding="ascii").strip()


def test_installer_never_skips_the_package_checksum():
    script = (ROOT / "distribution/nsis/template.nsi").read_text(encoding="utf-8")
    assert '"HTTP|404"' not in script
    assert "size-only" not in script


def test_installer_downloads_belong_to_fork():
    # The app's own release URLs are checked by the tests in native/app/src/update.rs.
    script = (ROOT / "distribution/nsis/template.nsi").read_text(encoding="utf-8")
    assert "ms-software/VRCT" not in script
    assert "https://github.com/kein5/astarot/releases/download/" in script


# The old name kein5/VRCT-VOX is now a repository of its own that keeps only a copy of the 0.5.0
# release (Issue #534), so GitHub no longer forwards it. Shipped code and the release workflow
# must name the current repository, or downloads newer than 0.5.0 return 404.
OLD_REPOSITORY = re.compile(r"(github\.com|repos)/kein5/VRCT-VOX\b", re.IGNORECASE)
SHIPPED = ("distribution", "src-tauri", "native", "src-ui", "spec", "tools/build.bat")
RELEASE_FILES = (".github/workflows/prepare-release.yml", ".github/workflows/release-draft-auto.yml",
                 "tools/release_candidate.py", "tools/release_automation.py",
                 "tools/updater_manifest.py", "tools/linux_packages.py")


def test_shipped_code_does_not_name_the_old_repository():
    tracked = subprocess.run(["git", "ls-files", "--", *SHIPPED, *RELEASE_FILES], cwd=ROOT,
                             capture_output=True, text=True, check=True).stdout.splitlines()
    offenders = []
    for name in tracked:
        path = ROOT / name
        if path.suffix.lower() in {".png", ".ico", ".icns", ".jpg", ".gif", ".webp", ".onnx", ".wav", ".bin"}:
            continue
        try:
            text = path.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):  # binaries, submodules and links
            continue
        offenders += [f"{name}:{n}" for n, line in enumerate(text.splitlines(), 1) if OLD_REPOSITORY.search(line)]
    assert offenders == []


def test_release_workflow_cannot_publish_or_inject_upstream_keys():
    import yaml
    workflow = yaml.load((ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
    assert set(workflow["on"]) == {"workflow_dispatch", "pull_request"}
    assert workflow["on"]["pull_request"] == {"branches": ["release/*"]}
    assert workflow["permissions"] == {"contents": "read"}
    text = json.dumps(workflow)
    for forbidden in ("HF_TOKEN", "TELEMETRY_KEY", "hf upload", "create-release", "upload-release-asset", "ms-software/VRCT"):
        assert forbidden not in text
    assert "--nsis" in text
    # One Windows package since #288; VRCT-VOX_cuda.zip was released up to 0.5. It is ASTAROT.zip
    # from 0.7.0 (ADR-014, 2.10); tools/release_candidate.py adds the copy under the old name.
    assert "ASTAROT.zip" in text and "VRCT-VOX.zip" not in text and "_cuda.zip" not in text
