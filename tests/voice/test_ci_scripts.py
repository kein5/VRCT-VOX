"""The scripts in tools/ci/ that several workflows share (decision 13 of #1541): the apt-get
install with its retries, the hand-over of the private PipeWire prefix to the next steps, and the
version check of a Windows candidate. No network, no package and no real PipeWire."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

import pytest

ROOT = Path(__file__).resolve().parents[2]
needs_bash = pytest.mark.skipif(sys.platform == "win32" or not shutil.which("bash"), reason="bash scripts of the Linux jobs")
PWSH = shutil.which("pwsh")


def fake_sudo(tmp_path, failures):
    """A sudo on PATH that logs its arguments and fails its first `failures` apt-get updates."""
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    sudo = bin_dir / "sudo"
    sudo.write_text(
        "#!/usr/bin/env bash\n"
        f"echo \"$*\" >> {tmp_path / 'calls.log'}\n"
        f"count=$(cat {tmp_path / 'count'} 2>/dev/null || echo 0)\n"
        "if [[ \"$*\" == *' update' ]]; then\n"
        f"  echo $((count + 1)) > {tmp_path / 'count'}\n"
        f"  [[ $count -ge {failures} ]] || exit 100\n"
        "fi\n", encoding="utf-8")
    sudo.chmod(0o755)
    return {**os.environ, "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}", "APT_RETRY_DELAY": "0"}


def apt_install(tmp_path, failures, *arguments):
    env = fake_sudo(tmp_path, failures)
    result = subprocess.run(["bash", str(ROOT / "tools/ci/apt_install.sh"), *arguments], env=env,
                            capture_output=True, text=True, check=False)
    calls = (tmp_path / "calls.log").read_text(encoding="utf-8").splitlines() if (tmp_path / "calls.log").exists() else []
    return result, calls


@needs_bash
def test_apt_install_passes_the_options_and_packages_on(tmp_path):
    result, calls = apt_install(tmp_path, 0, "--no-install-recommends", "gnome-keyring", "dbus")
    assert result.returncode == 0, result.stderr
    assert calls == ["apt-get -o Acquire::Retries=3 update",
                     "apt-get -o Acquire::Retries=3 install -y --no-install-recommends gnome-keyring dbus"]


@needs_bash
def test_apt_install_tries_again_after_a_failed_attempt(tmp_path):
    result, calls = apt_install(tmp_path, 2, "meson")
    assert result.returncode == 0, result.stderr
    assert [call.split()[-1] for call in calls] == ["update", "update", "update", "meson"]


@needs_bash
def test_apt_install_gives_up_after_four_attempts(tmp_path):
    result, calls = apt_install(tmp_path, 9, "meson")
    assert result.returncode == 1
    assert calls == ["apt-get -o Acquire::Retries=3 update"] * 4
    assert "giving up" in result.stderr


@needs_bash
def test_apt_install_needs_a_package(tmp_path):
    result, calls = apt_install(tmp_path, 0)
    assert result.returncode == 2 and calls == []


@needs_bash
def test_the_private_pipewire_prefix_goes_to_the_next_steps(tmp_path):
    scripts = tmp_path / "ci"
    scripts.mkdir()
    shutil.copy(ROOT / "tools/ci/use_private_pipewire.sh", scripts)
    # A stand-in for setup_pipewire.sh: the environment file and the prefix it leaves.
    (scripts / "setup_pipewire.sh").write_text(
        "set -eu\nmkdir -p \"$1/prefix/bin\"\nprintf 'PKG_CONFIG_PATH=%s\\n' \"$1/prefix/lib/pkgconfig\" > \"$1/environment\"\n",
        encoding="utf-8")
    env_file, path_file = tmp_path / "env", tmp_path / "path"
    env = {**os.environ, "RUNNER_TEMP": str(tmp_path), "GITHUB_ENV": str(env_file), "GITHUB_PATH": str(path_file)}
    result = subprocess.run(["bash", str(scripts / "use_private_pipewire.sh")], env=env,
                            capture_output=True, text=True, check=False)
    assert result.returncode == 0, result.stderr
    destination = tmp_path / "vrct-pipewire"
    assert env_file.read_text(encoding="utf-8") == f"PKG_CONFIG_PATH={destination}/prefix/lib/pkgconfig\n"
    assert path_file.read_text(encoding="utf-8") == f"{destination}/prefix/bin\n"


def candidate_version(tmp_path, package, app):
    (tmp_path / "native/app").mkdir(parents=True)
    (tmp_path / "pyproject.toml").write_text(f'[project]\nversion = {json.dumps(package)}\n', encoding="utf-8")
    # The CPUI app's manifest, as tools/update_version.py writes it: the packages install it.
    (tmp_path / "native/app/Cargo.toml").write_text(
        f'[package]\nname = "astarot-app"\nversion = "{app}"\n', encoding="utf-8")
    env_file = tmp_path / "github-env"
    result = subprocess.run([PWSH, "-NoProfile", "-NonInteractive", "-File", str(ROOT / "tools/ci/candidate_version.ps1")],
                            cwd=tmp_path, env={**os.environ, "GITHUB_ENV": str(env_file)},
                            capture_output=True, text=True, check=False)
    written = env_file.read_text(encoding="utf-8-sig") if env_file.exists() else ""
    return result, written


@pytest.mark.skipif(not PWSH, reason="PowerShell runs the version check of the Windows jobs")
@pytest.mark.parametrize("version", ["0.8.0", "0.8.0-beta.1"])
def test_the_candidate_version_goes_to_the_next_steps(tmp_path, version):
    result, written = candidate_version(tmp_path, version, version)
    assert result.returncode == 0, result.stdout + result.stderr
    assert written.strip() == f"VERSION={version}"


@pytest.mark.skipif(not PWSH, reason="PowerShell runs the version check of the Windows jobs")
@pytest.mark.parametrize("package, app", [("0.8.0", "0.7.0"), ("0.8", "0.8"), ("0.8.0\nX=1", "0.8.0\nX=1"), (["0.8.0"], "0.8.0"),
                                            ("0.9.0-beta.1", "0.9.0-Beta.1")])
def test_a_wrong_or_different_version_stops_the_job_and_writes_nothing(tmp_path, package, app):
    result, written = candidate_version(tmp_path, package, app)
    assert result.returncode != 0
    assert written == ""


@pytest.mark.skipif(not PWSH, reason="PowerShell runs the version check of the Windows jobs")
@pytest.mark.parametrize("app", ["0.8.0", "0.9.0-Beta.1"])
def test_a_cpui_app_of_another_version_stops_the_job_and_writes_nothing(tmp_path, app):
    result, written = candidate_version(tmp_path, "0.9.0-beta.1", app)
    assert result.returncode != 0
    assert f"native/app/Cargo.toml version ({app})" in result.stdout
    assert written == ""
