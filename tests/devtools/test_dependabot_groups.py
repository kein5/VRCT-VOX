"""The npm groups of .github/dependabot.yml (the CI audit of 2026-11-22, item 6): the packages
whose major versions move together are grouped before the group of every minor and patch update,
and each package a group names exactly is one the project uses. The GitHub Actions entry covers
the workflows and every composite action of the repository. Read without a YAML library, as the
tooling tests use the standard library only."""
import fnmatch
import json
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]


def items(found):
    """The items of a flow list `[a, "b"]` that `found` matched, unquoted."""
    return [item.strip().strip('"') for item in found.group(1).split(",")] if found else []


def npm_groups():
    """[(name, patterns, update types)] of the npm entry, in their order."""
    text = (ROOT / ".github/dependabot.yml").read_text(encoding="utf-8")
    entry = re.search(r"- package-ecosystem: npm\n(.*?)(?=\n  - package-ecosystem:|\Z)", text, re.S).group(1)
    groups = []
    for name, body in re.findall(r"^      ([\w-]+):\n((?:        .*\n)+)", entry + "\n", re.M):
        patterns = re.search(r"patterns: \[(.*?)\]", body)
        types = re.search(r"update-types: \[(.*?)\]", body)
        groups.append((name, items(patterns), items(types)))
    return groups


class DependabotGroupTests(unittest.TestCase):
    def setUp(self):
        self.packages = set()
        for folder in ("site", "site/motion"):
            package = json.loads((ROOT / folder / "package.json").read_text(encoding="utf-8"))
            self.packages.update(package.get("dependencies", {}))
            self.packages.update(package.get("devDependencies", {}))
        self.groups = npm_groups()


    def test_every_package_a_group_names_is_used(self):
        for name, patterns, _ in self.groups:
            for pattern in patterns:
                if "*" in pattern:
                    self.assertTrue(any(fnmatch.fnmatchcase(p, pattern) for p in self.packages), f"{name}: {pattern} matches nothing")
                else:
                    self.assertIn(pattern, self.packages, f"{name}: {pattern} is not in package.json")


class DependabotDirectoryTests(unittest.TestCase):
    def test_the_actions_entry_covers_the_workflows_and_every_composite_action(self):
        # With "/" alone Dependabot reads .github/workflows only: #490 bumped jdx/mise-action in
        # the workflows and left the composite action that builds the Windows package behind.
        text = (ROOT / ".github/dependabot.yml").read_text(encoding="utf-8")
        entry = re.search(r"- package-ecosystem: github-actions\n(.*?)(?=\n  - package-ecosystem:|\Z)", text, re.S).group(1)
        directories = items(re.search(r"^    directories: \[(.*?)\]", entry, re.M))
        self.assertIn("/", directories)
        actions = sorted((ROOT / ".github/actions").glob("*/action.yml"))
        self.assertTrue(actions)
        for action in actions:
            folder = "/" + action.parent.relative_to(ROOT).as_posix()
            with self.subTest(action=folder):
                self.assertTrue(any(fnmatch.fnmatchcase(folder, pattern) for pattern in directories), folder)

    def test_every_action_update_goes_to_one_group(self):
        # A week's action updates come together (decision 16 of #1541).
        text = (ROOT / ".github/dependabot.yml").read_text(encoding="utf-8")
        entry = re.search(r"- package-ecosystem: github-actions\n(.*?)(?=\n  - package-ecosystem:|\Z)", text, re.S).group(1)
        groups = re.findall(r"^      ([\w-]+):\n        patterns: \[(.*?)\]", entry, re.M)
        self.assertEqual([(name, [item.strip().strip('"') for item in patterns.split(",")]) for name, patterns in groups],
                         [("github-actions", ["*"])])


if __name__ == "__main__":
    unittest.main()
