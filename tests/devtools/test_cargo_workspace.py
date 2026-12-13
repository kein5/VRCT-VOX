"""The root Cargo workspace (Cargo.toml, #1353): its members, the one lock file, and the
dependencies the members share.

The Tauri app and the native crates were Cargo workspaces of their own until #1353, each with its
own Cargo.lock, and their versions of the same dependency drifted apart. These tests keep them in
one workspace: every crate that tools/dev.py knows is a member, no member brings back a lock file
or a [workspace] table, and a dependency that two members ask for comes from
[workspace.dependencies] in both.
"""
import json
from pathlib import Path
import re
import sys
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import dev  # noqa: E402

SECTIONS = ("dependencies", "dev-dependencies", "build-dependencies")


def load(path):
    return tomllib.loads(path.read_text(encoding="utf-8"))


def workspace():
    return load(ROOT / "Cargo.toml")["workspace"]


def dependency_tables(manifest):
    """Every dependency table of a manifest, the target-specific ones too."""
    for section in SECTIONS:
        yield manifest.get(section, {})
    for target in manifest.get("target", {}).values():
        for section in SECTIONS:
            yield target.get(section, {})


def registry_dependencies(manifest):
    """{name: [spec]}: the dependencies that are not other crates of the repository (path)."""
    found = {}
    for table in dependency_tables(manifest):
        for name, spec in table.items():
            if isinstance(spec, dict) and "path" in spec:
                continue
            found.setdefault(spec.get("package", name) if isinstance(spec, dict) else name, []).append(spec)
    return found


class MembersTest(unittest.TestCase):
    def test_the_members_are_the_crates_tools_dev_knows(self):
        self.assertEqual(sorted(workspace()["members"]), sorted(dev.CARGO_MEMBERS))
        for member in dev.CARGO_MEMBERS:
            self.assertTrue((ROOT / member / "Cargo.toml").is_file(), member)

    def test_every_rust_crate_of_the_repository_is_a_member(self):
        crates = {path.parent.relative_to(ROOT).as_posix() for path in ROOT.glob("native/*/Cargo.toml")}
        self.assertLessEqual(crates | {"src-tauri"}, set(workspace()["members"]))

    def test_a_build_at_the_root_means_the_app(self):
        self.assertEqual(workspace()["default-members"], ["native/app"])

    def test_the_members_keep_no_workspace_profile_or_lock_file_of_their_own(self):
        # Cargo reads profiles only at the root and ignores a member's, and a member's
        # [workspace] would take it out of this one.
        self.assertTrue((ROOT / "Cargo.lock").is_file())
        for member in dev.CARGO_MEMBERS:
            with self.subTest(member=member):
                manifest = load(ROOT / member / "Cargo.toml")
                self.assertNotIn("workspace", manifest)
                self.assertNotIn("profile", manifest)
                self.assertFalse((ROOT / member / "Cargo.lock").exists())

    def test_every_member_states_the_license_of_the_repository_from_the_workspace(self):
        # One license for the repository's code (LICENSE): the members take it from the workspace,
        # and the npm package states the same one.
        self.assertTrue((ROOT / "LICENSE").read_text(encoding="utf-8").startswith("MIT License\n"))
        self.assertEqual(workspace()["package"]["license"], "MIT")
        self.assertEqual(json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["license"], "MIT")
        for member in dev.CARGO_MEMBERS:
            with self.subTest(member=member):
                self.assertEqual(load(ROOT / member / "Cargo.toml")["package"]["license"], {"workspace": True})

    def test_the_rvc_worker_builds_with_the_profile_its_build_names(self):
        sys.path.insert(0, str(ROOT / "tools"))
        import build_rvc_worker
        profile = load(ROOT / "Cargo.toml")["profile"][build_rvc_worker.PROFILE]
        self.assertEqual(profile, {"inherits": "release", "lto": "thin"})


class WorkflowPathsTest(unittest.TestCase):
    def test_a_workflow_that_follows_the_crates_follows_the_root_manifest_and_lock(self):
        # A dependency update changes only the root Cargo.toml and Cargo.lock (#1353). Until then
        # each crate's lock file was under native/** or src-tauri/**, so a workflow that lists
        # those folders in its paths ran on every update; it has to list the root files now, or
        # an update that breaks the app's build never runs it.
        workflows = sorted((ROOT / ".github/workflows").glob("*.yml"))
        followers = 0
        for workflow in workflows:
            patterns = set(re.findall(r"^\s*-\s*'([^']+)'\s*$", workflow.read_text(encoding="utf-8"), re.MULTILINE))
            if not patterns & {"native/**", "src-tauri/**"}:
                continue
            followers += 1
            with self.subTest(workflow=workflow.name):
                self.assertLessEqual({"Cargo.toml", "Cargo.lock"}, patterns)
        self.assertGreater(followers, 0)


class TauriOutputTest(unittest.TestCase):
    def test_the_installer_templates_paths_reach_src_tauri_from_where_tauri_writes_the_script(self):
        # Tauri writes the NSIS script to target/<profile>/nsis/x64/ in the workspace's target
        # folder (#1353), and makensis reads the template's relative paths from there.
        import re
        script = ROOT / "target" / "release" / "nsis" / "x64"
        template = (ROOT / "distribution/nsis/template.nsi").read_text(encoding="utf-8")
        paths = re.findall(r'^\s*(?:!include(?: /NONFATAL)?|File|!addplugindir) "(\.\.\\[^"]+)"', template, re.MULTILINE)
        self.assertEqual(len(paths), 4)
        for path in paths:
            with self.subTest(path=path):
                target = Path(script, *path.split("\\")).resolve()
                self.assertTrue(target.is_relative_to((ROOT / "distribution/nsis").resolve()), target)
                # package-hashes.nsh is written at release time; its folder is what must exist.
                folder = target if path.endswith("x86-unicode") else target.parent
                self.assertTrue(folder.is_dir(), folder)
                if "*" in target.name:
                    self.assertTrue(list(folder.glob(target.name)), target)


class SharedDependenciesTest(unittest.TestCase):
    def test_a_dependency_two_members_ask_for_comes_from_the_workspace(self):
        users = {}
        for member in dev.CARGO_MEMBERS:
            for name, specs in registry_dependencies(load(ROOT / member / "Cargo.toml")).items():
                users.setdefault(name, {})[member] = specs
        for name, by_member in sorted(users.items()):
            if len(by_member) < 2:
                continue
            with self.subTest(dependency=name):
                for member, specs in by_member.items():
                    for spec in specs:
                        self.assertTrue(isinstance(spec, dict) and spec.get("workspace") is True,
                                        f"{member} asks for {name} without workspace = true")

    def test_each_workspace_dependency_is_shared_pinned_and_without_features(self):
        # The features stay each member's own, so that a member never gets one that only another
        # member needs; and every entry is used by two members or more.
        declared = workspace()["dependencies"]
        users = {name: 0 for name in declared}
        for member in dev.CARGO_MEMBERS:
            for name, specs in registry_dependencies(load(ROOT / member / "Cargo.toml")).items():
                if name in users and any(isinstance(spec, dict) and spec.get("workspace") for spec in specs):
                    users[name] += 1
        for name, spec in declared.items():
            with self.subTest(dependency=name):
                version = spec if isinstance(spec, str) else spec["version"]
                self.assertTrue(version.startswith("="), f"{name} {version} is not an exact version")
                self.assertFalse(isinstance(spec, dict) and spec.get("features"), f"{name} has features")
                self.assertGreaterEqual(users[name], 2, f"{name} is used by {users[name]} member(s)")


if __name__ == "__main__":
    unittest.main()
