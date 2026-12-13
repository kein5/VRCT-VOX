"""Offline checks of the document reference gate."""
import unittest
from unittest.mock import patch

from tools.ref_gate import check


def scan(name, *lines):
    return list(check.scan(name, lines, {"tools/dev.py", "tools/real.py", "docs/spec", "docs/spec/file.md"}, {"tools", "docs"}))


class ReferenceTests(unittest.TestCase):
    def test_new_occurrences_and_changed_references_fail_even_if_the_total_is_flat(self):
        old = {"README.md": {"missing path|tools/gone.py": 2}}
        found = scan("README.md", "", "tools/gone.py tools/other.py")
        counts, new = check.compare(found, old)
        self.assertEqual([item.value for item in new], ["tools/other.py"])
        self.assertIn("README.md:2: missing path [tools/other.py]", str(new[0]))
        self.assertIn("git ls-files", str(new[0]))
        self.assertEqual(check.compare(found * 2, counts)[1], found)

    def test_paths_in_prose_code_and_links(self):
        found = scan("docs/example.md", "tools/real.py `spec/file.md` tools/absent.py。 `docs/missing/`",
                     "[link](tools/linked.py) https://example.org/tools/web.py tools/*.py",
                     "<!-- tools/hidden.py -->", "tools/<name>.py docs/release-notes/X.Y.Z.md")
        self.assertEqual([item.value for item in found], ["tools/absent.py", "docs/missing"])

    def test_scopes_follow_the_cli(self):
        with patch.object(check.dev, "SCOPES", ("fresh",)):
            found = scan("README.md", "python tools/dev.py check --scope fresh", "check --scope=old",
                         "dev.py setup --scope headless")
        self.assertEqual([item.value for item in found], ["old"])

    def test_site_checks_only_retired_names_and_paths(self):
        found = scan("site/ja/page.mdx", "React src-ui/ check --scope bad tools/missing.py npm run build")
        self.assertEqual([item.value for item in found], ["src-ui", "tools/missing.py"])

    def test_app_scope_and_archived_notes(self):
        self.assertEqual(scan("docs/other.md", "React"), [])
        self.assertEqual(scan("DESIGN.md", "> React paths are historical"), [])
        self.assertEqual(scan("native/ui/README.md", "React")[0].value, "React")

    def test_adr_body_and_history(self):
        found = scan("docs/adr/adr-123-test.md", "---", "evidence: src-ui", "---", "src-tauri",
                     "> **Status note** tools/gone.py", "", "> src-ui")
        self.assertEqual([item.line for item in found], [2, 5])
        paths, _ = check.exclusions((check.HERE / "exceptions.yml").read_text(encoding="utf-8"))
        self.assertEqual(list(check.documents(["CHANGELOG.md", "docs/release-notes/x.md",
                                             "docs/records/y.md", "README.md"], paths)), ["README.md"])

    def test_retired_commands_workflows_and_integration_targets(self):
        found = scan("README.md", "npm run test:coverage app-tests-windows.yml",
                     "target `develop`", "統合先はdevelop", "develop was deleted", "develop software",
                     "mise run check:ui", "src-ui-next")
        self.assertEqual([item.value for item in found],
                         ["app-tests-windows.yml", "npm run test:coverage", "develop", "develop"])

    def test_neither_language_can_hide_key_drift_in_the_other(self):
        found = list(check.config_findings(["| `OLD` |", "---", "| `NEW` |"], {"NEW"}))
        self.assertEqual([(f.rule, f.value) for f in found],
                         [("unknown key (en)", "OLD"), ("undocumented key (en)", "NEW")])

    def test_exceptions_need_reasons(self):
        for why in ("", "reason: ", "reason: # comment", "reason: null", 'reason: ""'):
            with self.subTest(why=why), self.assertRaises(ValueError):
                check.exclusions(f"paths:\n  - path: README.md\n    {why}")
