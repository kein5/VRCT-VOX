"""Where the developer shortcuts live (2026-11-21): the shortcuts to tools/dev.py are mise tasks
(mise.toml). The root npm scripts are limited to packaging and maintenance."""
import importlib.util
import json
from pathlib import Path
import re
import sys
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools/dev.py"


class DevShortcutsTests(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("vox_dev_shortcuts", SCRIPT)
        self.dev = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = self.dev
        spec.loader.exec_module(self.dev)
        self.tasks = tomllib.loads((ROOT / "mise.toml").read_text(encoding="utf-8"))["tasks"]
        self.scripts = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["scripts"]

    def test_the_development_cli_is_reached_through_mise_only(self):
        through_npm = {name: script for name, script in self.scripts.items() if "tools/dev.py" in script}
        self.assertEqual(through_npm, {}, "tools/dev.py's shortcuts are mise tasks (docs/development.md)")

    def test_a_scope_task_is_named_after_its_scope(self):
        for name, task in self.tasks.items():
            run = task["run"]
            found = re.fullmatch(r"python tools/dev\.py (check|setup)(?: --scope (\S+))?(.*)", run)
            if not found:
                self.assertNotIn("tools/dev.py check", run, name)
                self.assertNotIn("tools/dev.py setup", run, name)
                continue
            command, scope, rest = found.groups()
            known = self.dev.SCOPES if command == "check" else self.dev.SETUP_SCOPES
            if scope is None:
                self.assertEqual((name, rest), (command, ""), "the command's default scope")
                continue
            self.assertIn(scope, known, name)
            self.assertEqual(name, f"{command}:{scope}", run)
            # A check of new commits compares them with origin's default branch (origin/HEAD); a
            # later --base on the command line takes its place.
            self.assertIn(rest, ("", " --base origin/HEAD"), name)
            if scope == "commits":
                self.assertEqual(rest, " --base origin/HEAD", "the commit check needs a base")


    def test_commit_base_rejects_stale_origin_head_when_main_is_ahead_of_develop(self):
        import types
        from unittest import mock

        class FakeProc:
            def __init__(self, returncode=0, stdout=""):
                self.returncode = returncode
                self.stdout = stdout

        def fake_probe(argv, _root):
            if argv[:3] == ["git", "rev-parse", "--verify"] and argv[-1] == "origin/HEAD^{commit}":
                return FakeProc(0, "1111111\n")
            if argv[:3] == ["git", "symbolic-ref", "--quiet"]:
                return FakeProc(0, "origin/develop\n")
            if argv[:3] == ["git", "rev-parse", "--verify"] and argv[-1] == "origin/main^{commit}":
                return FakeProc(0, "2222222\n")
            if argv[:3] == ["git", "merge-base", "--is-ancestor"]:
                return FakeProc(0, "")
            raise AssertionError(argv)

        args = types.SimpleNamespace(base="origin/HEAD", dry_run=False)
        with mock.patch.object(self.dev, "probe", side_effect=fake_probe):
            with self.assertRaises(self.dev.DevError) as ctx:
                self.dev.commit_base(args, ROOT, "secrets")
        self.assertIn("git remote set-head origin -a", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
