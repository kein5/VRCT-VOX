"""tools/update_version.py: the app's version reaches tauri.conf.json, Cargo.toml, Cargo.lock,
package-lock.json and pyproject.toml, all of them or none."""
from contextlib import redirect_stdout
import io
import json
import os
import sys
import tempfile
import tomllib
import unittest
from unittest import mock
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import update_version  # noqa: E402

MANIFEST = """[package]
name = "app"
# package.json's version
version = "0.0.0"
edition = "2024"

[dependencies]
serde = { version = "1.0.0" }
"""
CPUI_MANIFEST = """[package]
name = "app-cpui"
version = "0.0.0"
edition = "2024"

[dependencies]
app-core = { path = "../core" }
"""
LOCK = """version = 4

[[package]]
name = "app"
version = "0.0.0"
dependencies = [
 "app-core",
]

[[package]]
name = "app-cpui"
version = "0.0.0"
dependencies = [
 "app-core",
]

[[package]]
name = "app-core"
version = "0.0.0"
"""
PACKAGE_LOCK = {
    "name": "app",
    "version": "0.6.0",
    "lockfileVersion": 3,
    "requires": True,
    "packages": {"": {"name": "app", "version": "0.6.0", "license": "MIT"},
                 "node_modules/dep": {"version": "1.0.0"}},
}
PYPROJECT = '[project]\nname = "app"\nversion = "0.6.0"\n'
UV_LOCK = 'version = 1\n\n[[package]]\nname = "app"\nversion = "0.6.0"\nsource = { virtual = "." }\n'


class UpdateVersionTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        (self.root / "Cargo.toml").write_text('[workspace]\nmembers = ["native/app", "src-tauri"]\n', encoding="utf-8")
        (self.root / "src-tauri").mkdir()
        (self.root / "native/app").mkdir(parents=True)
        (self.root / "src-tauri/tauri.conf.json").write_text(json.dumps({"version": "0.6.0"}, indent=4) + "\n",
                                                             encoding="utf-8")
        (self.root / "src-tauri/Cargo.toml").write_text(MANIFEST, encoding="utf-8")
        (self.root / "native/app/Cargo.toml").write_text(CPUI_MANIFEST, encoding="utf-8")
        (self.root / "Cargo.lock").write_text(LOCK, encoding="utf-8")
        (self.root / "package-lock.json").write_text(json.dumps(PACKAGE_LOCK, indent=2) + "\n", encoding="utf-8")
        (self.root / "pyproject.toml").write_text(PYPROJECT, encoding="utf-8")
        self.files = [self.root / name for name in ("src-tauri/tauri.conf.json", "src-tauri/Cargo.toml",
                                                    "native/app/Cargo.toml", "Cargo.lock",
                                                    "package-lock.json", "pyproject.toml")]

    def tearDown(self):
        self.tmp.cleanup()

    def update(self, version):
        return update_version.write_files(update_version.version_files(str(self.root), version))

    def texts(self):
        return [path.read_text(encoding="utf-8") for path in self.files]

    def test_the_app_crate_and_its_lock_entry_take_the_version(self):
        self.update("0.8.0-beta.1")
        manifest = (self.root / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
        self.assertEqual(manifest, MANIFEST.replace('version = "0.0.0"', 'version = "0.8.0-beta.1"'))
        cpui_manifest = (self.root / "native/app/Cargo.toml").read_text(encoding="utf-8")
        self.assertEqual(cpui_manifest, CPUI_MANIFEST.replace('version = "0.0.0"', 'version = "0.8.0-beta.1"'))
        lock = (self.root / "Cargo.lock").read_text(encoding="utf-8")
        # Both app crates take the version; the other workspace members keep their own versions.
        expected_lock = (
            LOCK.replace('name = "app"\nversion = "0.0.0"', 'name = "app"\nversion = "0.8.0-beta.1"')
                .replace('name = "app-cpui"\nversion = "0.0.0"', 'name = "app-cpui"\nversion = "0.8.0-beta.1"')
        )
        self.assertEqual(lock, expected_lock)
        conf = json.loads((self.root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
        self.assertEqual(conf, {"version": "0.8.0-beta.1"})
        self.assertIn('version = "0.8.0-beta.1"', (self.root / "pyproject.toml").read_text(encoding="utf-8"))

    def test_native_workspace_needs_no_tauri_files(self):
        (self.root / "Cargo.toml").write_text('[workspace]\nmembers = ["native/app"]\n', encoding="utf-8")
        for file in self.files[:2]:
            file.unlink()
        lock = LOCK[:LOCK.index("[[package]]")] + LOCK[LOCK.index('[[package]]\nname = "app-cpui"'):]
        (self.root / "Cargo.lock").write_text(lock, encoding="utf-8")
        self.update("0.10.0")
        self.assertEqual((self.root / "Cargo.lock").read_text(encoding="utf-8"),
                         lock.replace("0.0.0", "0.10.0", 1))
        self.assertIn('version = "0.10.0"', (self.root / "native/app/Cargo.toml").read_text(encoding="utf-8"))

    def test_missing_config_of_a_workspace_member_stops_the_update(self):
        (self.root / "src-tauri/tauri.conf.json").unlink()
        with self.assertRaises(FileNotFoundError):
            self.update("0.10.0")
        self.assertEqual((self.root / "native/app/Cargo.toml").read_text(encoding="utf-8"), CPUI_MANIFEST)

    def test_package_lock_takes_the_version_in_both_places(self):
        self.update("0.7.0")
        lock = json.loads((self.root / "package-lock.json").read_text(encoding="utf-8"))
        self.assertEqual(lock["version"], "0.7.0")
        self.assertEqual(lock["packages"][""], {"name": "app", "version": "0.7.0", "license": "MIT"})
        self.assertEqual(lock["packages"]["node_modules/dep"], {"version": "1.0.0"})
        self.assertTrue((self.root / "package-lock.json").read_text(encoding="utf-8").endswith("}\n"))

    def test_files_that_already_hold_the_version_are_not_written(self):
        self.assertEqual(len(self.update("0.7.0")), 6)
        for path in self.files:
            os.utime(path, ns=(0, 0))
        # An unchanged Cargo.toml keeps its time, so a build after `npm run dev` compiles nothing again.
        self.assertEqual(self.update("0.7.0"), [])
        self.assertEqual([path.stat().st_mtime_ns for path in self.files], [0] * 6)

    def test_a_lock_without_the_app_entry_stops_the_update_before_any_write(self):
        for missing in ("app", "app-cpui"):
            with self.subTest(missing=missing):
                (self.root / "Cargo.lock").write_text(
                    LOCK.replace(f'name = "{missing}"\n', 'name = "other"\n'), encoding="utf-8"
                )
                before = self.texts()
                with self.assertRaises(SystemExit):
                    self.update("0.7.0")
                # tauri.conf.json and earlier Cargo.toml files keep their versions too: a run after
                # the repair starts from all as they were.
                self.assertEqual(self.texts(), before)
                (self.root / "Cargo.lock").write_text(LOCK, encoding="utf-8")

    def test_an_unreadable_package_lock_stops_the_update_before_any_write(self):
        (self.root / "package-lock.json").write_text('{"version": ', encoding="utf-8")
        before = self.texts()
        with self.assertRaises(ValueError):
            self.update("0.7.0")
        # The Cargo pair, worked out before package-lock.json, is not written either.
        self.assertEqual(self.texts(), before)

    def run_update_versions(self, version, uv_lock_version):
        """The commands a full run starts, with package.json at version and uv.lock at uv_lock_version."""
        (self.root / "package.json").write_text(json.dumps({"version": version}), encoding="utf-8")
        (self.root / "uv.lock").write_text(UV_LOCK.replace("0.6.0", uv_lock_version), encoding="utf-8")
        with mock.patch.object(update_version.subprocess, "run") as run, redirect_stdout(io.StringIO()):
            update_version.update_versions(str(self.root))
        return [call.args[0][:2] for call in run.call_args_list]

    def test_uv_lock_runs_while_uv_lock_records_another_version(self):
        # pyproject.toml already holds 0.7.0, as after a run whose `uv lock` failed.
        (self.root / "pyproject.toml").write_text(PYPROJECT.replace("0.6.0", "0.7.0"), encoding="utf-8")
        self.assertIn(["uv", "lock"], self.run_update_versions("0.7.0", "0.6.0"))

    def test_uv_lock_does_not_run_when_uv_lock_holds_the_version(self):
        (self.root / "pyproject.toml").write_text(PYPROJECT.replace("0.6.0", "0.7.0"), encoding="utf-8")
        commands = self.run_update_versions("0.7.0", "0.7.0")
        self.assertNotIn(["uv", "lock"], commands)
        # The spec catalog lists the version, so it is regenerated on every run.
        self.assertEqual(len(commands), 1)

    def test_uv_lock_runs_when_uv_lock_cannot_be_parsed(self):
        # The tool does not stop on a damaged uv.lock: `uv lock` is the one that writes it again.
        (self.root / "pyproject.toml").write_text(PYPROJECT.replace("0.6.0", "0.7.0"), encoding="utf-8")
        self.assertIn(["uv", "lock"], self.run_update_versions("0.7.0", '0.7.0"\n[[package'))

    def test_uv_lock_runs_when_uv_lock_is_not_utf8(self):
        (self.root / "pyproject.toml").write_text(PYPROJECT.replace("0.6.0", "0.7.0"), encoding="utf-8")
        (self.root / "uv.lock").write_bytes(b'version = 1\n# \xff\n')
        self.assertTrue(update_version.uv_lock_is_behind(str(self.root), "0.7.0"))

    def test_a_beta_is_compared_as_uv_lock_spells_it(self):
        # uv.lock records 0.8.0-beta.1 as 0.8.0b1: a beta that is locked does not relock on every run.
        self.assertEqual(update_version.python_version("0.8.0-beta.1"), "0.8.0b1")
        self.assertEqual(update_version.python_version("1.0.0-rc.2"), "1.0.0rc2")
        self.assertEqual(update_version.python_version("0.7.0"), "0.7.0")
        self.assertNotIn(["uv", "lock"], self.run_update_versions("0.8.0-beta.1", "0.8.0b1"))
        self.assertIn(["uv", "lock"], self.run_update_versions("0.8.0-beta.2", "0.8.0b1"))

    def test_the_repository_json_files_keep_their_layout(self):
        # A run with the version they already hold must leave them byte for byte: package-lock.json
        # as npm writes it, tauri.conf.json as this tool always has.
        layouts = {"package-lock.json": 2}
        if "src-tauri" in tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["members"]:
            layouts["src-tauri/tauri.conf.json"] = 4
        for name, indent in layouts.items():
            with self.subTest(name=name):
                text = (ROOT / name).read_text(encoding="utf-8")
                self.assertEqual(json.dumps(json.loads(text), indent=indent, ensure_ascii=False) + "\n", text)


if __name__ == "__main__":
    unittest.main()
