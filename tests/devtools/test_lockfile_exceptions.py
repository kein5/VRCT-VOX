"""What an exception in osv-scanner.toml, or an override in package.json, rests on, checked in the
lock files and manifests.

The native workspace keeps chrono out of the build.

The motion project pins cross-spawn for execa. Check that the override remains
necessary and that every resolved version includes the fixes.

ws is not an exception either: site/motion/package.json overrides it to 8.23.0, the first release
with the fix for GHSA-37g9-w4hg-h9qr, for @remotion/renderer (development only), which asks for
exactly 8.21.0. A test fails once the renderer asks only for releases with the fix, or no longer
asks for ws: then the override goes, and ws follows Remotion's updates again.
"""
import json
from pathlib import Path
import re
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
# The root Cargo workspace's one lock file (#1353).
CARGO_LOCK = ROOT / "Cargo.lock"
# The npm projects that override cross-spawn (the folder of their package.json), each with the
# package the override is for.
CROSS_SPAWN_PARENTS = {"site/motion": "execa"}
# The first cross-spawn release with the fixes for GHSA-ghv9-86vm-4v8m, GHSA-m6qr-m48x-3xhh (both
# 7.1.0) and GHSA-w3gc-668g-rf8f (7.1.1).
CROSS_SPAWN_FIXED = (7, 1, 1)
# The npm project that overrides ws (the folder of its package.json), and the package the override
# is for.
WS_PROJECT = "site/motion"
WS_PARENT = "@remotion/renderer"
# The first ws release with the fix for GHSA-37g9-w4hg-h9qr.
WS_FIXED = (8, 23, 0)


def lock_files():
    return sorted(path for path in [CARGO_LOCK, *ROOT.glob("tools/*/Cargo.lock"), *ROOT.glob("native/*/Cargo.lock")]
                  if path.is_file())


def manifests():
    return sorted(path for path in [*ROOT.glob("tools/*/Cargo.toml"), *ROOT.glob("native/*/Cargo.toml")] if path.is_file())


def packages(lock):
    return tomllib.loads(lock.read_text(encoding="utf-8")).get("package", [])


def dependents(lock, name):
    """The packages of a lock file that depend on `name`."""
    return {package["name"] for package in packages(lock)
            if any(dependency.split(" ")[0] == name for dependency in package.get("dependencies", []))}


def asked_for(manifest):
    """Every crate a manifest names as a dependency, and every feature it turns on."""
    names = set()

    def tables(node):
        for key, value in node.items():
            if not isinstance(value, dict):
                continue
            if key in ("dependencies", "dev-dependencies", "build-dependencies"):
                yield value
            else:
                yield from tables(value)

    data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    for table in tables(data):
        for crate, spec in table.items():
            names.add(crate)
            if isinstance(spec, dict):
                names.update(spec.get("features", []))
    for features in data.get("features", {}).values():
        names.update(features)
    return names


class ChronoStaysOutTests(unittest.TestCase):
    def test_only_the_workspaces_lock_file_lists_chrono_and_only_for_serde_with(self):
        self.assertEqual(lock_files(), [CARGO_LOCK, ROOT / "tools/updater-sign/Cargo.lock"], "the members keep no lock files of their own (#1353)")
        for lock in lock_files():
            with self.subTest(lock=str(lock.relative_to(ROOT))):
                if lock == CARGO_LOCK:
                    self.assertLessEqual(dependents(lock, "chrono"), {"serde_with"})
                else:
                    self.assertNotIn("chrono", {package["name"] for package in packages(lock)})

    def test_no_manifest_asks_for_chrono(self):
        # Neither as a dependency nor through a feature that turns it on (serde_with's
        # chrono_0_4, for one).
        for manifest in manifests():
            with self.subTest(manifest=str(manifest.relative_to(ROOT))):
                self.assertEqual({name for name in asked_for(manifest) if "chrono" in name}, set())


def version(text):
    """A release's numbers, without a pre-release part: "14.0.6" is (14, 0, 6)."""
    return tuple(int(part) for part in text.split("-")[0].split("."))


def npm_project(folder):
    """The lock file's packages and the manifest's overrides of an npm project."""
    packages = json.loads((ROOT / folder / "package-lock.json").read_text(encoding="utf-8"))["packages"]
    overrides = json.loads((ROOT / folder / "package.json").read_text(encoding="utf-8")).get("overrides", {})
    return packages, overrides


class CrossSpawnOverrideTests(unittest.TestCase):
    def project(self, folder):
        return npm_project(folder)

    def test_the_overrides_stay_only_while_a_parent_accepts_a_release_without_the_fixes(self):
        for folder, parent in CROSS_SPAWN_PARENTS.items():
            with self.subTest(project=folder or "(root)"):
                packages, overrides = self.project(folder)
                asked = packages.get(f"node_modules/{parent}", {}).get("dependencies", {}).get("cross-spawn", "")
                lowest = re.search(r"\d+\.\d+\.\d+", asked)
                manifest = (ROOT / folder / "package.json").relative_to(ROOT)
                self.assertTrue(lowest and version(lowest.group()) < CROSS_SPAWN_FIXED,
                                f"{parent} no longer accepts a cross-spawn without the fixes (it asks for "
                                f"{asked or 'nothing'}): remove its cross-spawn override from {manifest}")
                self.assertGreaterEqual(version(overrides[parent]["cross-spawn"]), CROSS_SPAWN_FIXED)

    def test_every_cross_spawn_in_the_lock_files_has_the_fixes(self):
        for folder in CROSS_SPAWN_PARENTS:
            packages, _ = self.project(folder)
            releases = {path: package["version"] for path, package in packages.items()
                        if path.rsplit("node_modules/", 1)[-1] == "cross-spawn"}
            for path, release in releases.items():
                with self.subTest(project=folder or "(root)", path=path):
                    self.assertGreaterEqual(version(release), CROSS_SPAWN_FIXED)


class WsOverrideTests(unittest.TestCase):
    def setUp(self):
        self.packages, self.overrides = npm_project(WS_PROJECT)

    def test_the_override_stays_only_while_the_renderer_accepts_a_release_without_the_fix(self):
        asked = self.packages.get(f"node_modules/{WS_PARENT}", {}).get("dependencies", {}).get("ws", "")
        lowest = re.search(r"\d+\.\d+\.\d+", asked)
        self.assertTrue(lowest and version(lowest.group()) < WS_FIXED,
                        f"{WS_PARENT} no longer accepts a ws without the fix (it asks for {asked or 'nothing'}): "
                        f"remove its ws override from {WS_PROJECT}/package.json")
        self.assertGreaterEqual(version(self.overrides[WS_PARENT]["ws"]), WS_FIXED)

    def test_every_ws_in_the_lock_file_has_the_fix(self):
        releases = {path: package["version"] for path, package in self.packages.items()
                    if path.rsplit("node_modules/", 1)[-1] == "ws"}
        self.assertTrue(releases, "the lock file has no ws: remove the override and these tests")
        for path, release in releases.items():
            with self.subTest(path=path):
                self.assertGreaterEqual(version(release), WS_FIXED)


if __name__ == "__main__":
    unittest.main()
