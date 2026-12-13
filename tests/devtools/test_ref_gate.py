"""Offline checks of the document reference gate."""
from pathlib import Path
import tempfile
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
        paths, _, _ = check.exclusions((check.HERE / "exceptions.yml").read_text(encoding="utf-8"))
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

    def test_parent_paths_resolve_from_the_document(self):
        found = scan("docs/example.md", "../tools/dev.py ../tools/absent.py ../tools/../tools/dev.py")
        self.assertEqual([item.value for item in found], ["../tools/absent.py"])

    def test_crate_paths_do_not_leak_into_other_documents(self):
        tree = {"native/vr-overlay/tests/interaction.rs", "native/vr-overlay/src/config/schema.rs"}
        lines = ["tests/interaction.rs config/schema.rs"]
        roots = {"tests", "config"}
        self.assertFalse(list(check.scan("native/vr-overlay/README.md", lines, tree, roots)))
        for name in ("README.md", "native/core/README.md"):
            self.assertEqual(len(list(check.scan(name, lines, tree, roots))), 2)
        found = check.scan("docs/example.md", lines, tree, roots, base="native/vr-overlay")
        self.assertEqual([item.value for item in found], ["config/schema.rs"])

    def test_inventory_keeps_the_root_tree_free_of_crate_aliases(self):
        names = b"README.md\0native/vr-overlay/tests/interaction.rs\0"
        with patch.object(check.subprocess, "check_output", return_value=names), \
                patch.object(check, "exclusions", return_value=([], {}, {})), \
                patch.object(check, "scan", return_value=[]) as scanner:
            list(check.inventory())
        tree = scanner.call_args.args[2]
        self.assertIn("native/vr-overlay/tests/interaction.rs", tree)
        self.assertNotIn("tests/interaction.rs", tree)

    def test_log_data_cannot_start_a_runner_command(self):
        finding = check.Finding(":::notice::\nreadme.md", 7, "key", "x\r##[warning]\x1b", "fix")
        self.assertEqual(len(str(finding).splitlines()), 1)
        for marker in ("::", "##[", "\x1b"):
            self.assertNotIn(marker, str(finding))

    def test_refuse_redirected_inputs_and_baseline(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            outside = root / "outside"
            outside.write_text("untouched", encoding="utf-8")
            checkout = root / "checkout"
            checkout.mkdir()
            link = checkout / "baseline.json"
            try:
                link.symlink_to(outside)
            except OSError as error:
                self.skipTest(str(error))
            with patch.object(check.dev, "ROOT", checkout), patch.object(check, "BASELINE", link):
                with self.assertRaises(ValueError):
                    check.regular_file(link)
                with self.assertRaises(ValueError):
                    check.write_baseline({})
                self.assertEqual(outside.read_text(encoding="utf-8"), "untouched")
                link.unlink()
                link.touch()
                check.write_baseline({})
                self.assertEqual(link.read_text(encoding="utf-8"), "{}\n")

    def test_paths_known_only_under_a_source_directory(self):
        tree = {"native/core/src/controller", "native/core/src/controller/routes.rs"}
        lines = ["controller/routes.rs controller/does-not-exist.rs"]
        for name, base in (("docs/spec/overview.md", "native/core/src"), ("native/core/README.md", None)):
            with self.subTest(name=name):
                found = check.scan(name, lines, tree, set(), base=base)
                self.assertEqual([item.value for item in found], ["controller/does-not-exist.rs"])

    def test_source_paths_in_table_rows_use_the_named_crate_only(self):
        tree = {"native/test-fakes/src", "native/core/src/real.rs", "native/core"}
        lines = ["| `native/core` | `src/real.rs` |", "src/real.rs", "[`src/old.rs`](https://example.org/old)"]
        found = list(check.scan("docs/dev.md", lines, tree, {"native"}, base="native/test-fakes"))
        self.assertEqual([(item.line, item.value) for item in found], [(2, "src/real.rs")])

    def test_invalid_relative_to_is_a_configuration_error(self):
        for base in ("native/core/typo", "tools/dev.py"):
            with self.subTest(base=base), patch.object(check, "exclusions", return_value=(
                    [], {}, {"docs/spec/overview.md": base})):
                with self.assertRaisesRegex(ValueError, f"relative_to.*{base}"):
                    list(check.inventory())

    def test_explicit_crate_missing_source_cannot_fall_back(self):
        tree = {"native/vr-overlay", "native/vr-overlay/src/fonts.rs", "native/test-fakes/src/missing.rs"}
        lines = ["（`native/vr-overlay`。主に`src/fonts.rs` と `src/missing.rs`）"]
        for base in (None, "native/test-fakes"):
            with self.subTest(base=base):
                found = check.scan("docs/spec/example.md", lines, tree, {"native"}, base=base)
                self.assertEqual([item.value for item in found], ["src/missing.rs"])

    def test_crate_in_an_aside_does_not_qualify_a_later_path(self):
        tree = {"native/other", "native/ops/src", "native/ops/src/catalog.rs"}
        lines = ["モデル（`native/other` のフォルダ）です。`src/catalog.rs` が読みます。"]
        self.assertFalse(list(check.scan("native/ops/data/README.md", lines, tree, {"native"})))

    def test_explicit_crate_normalizes_dot_segments(self):
        tree = {"native/vr-overlay", "native/vr-overlay/src/fonts.rs"}
        lines = ["（`native/vr-overlay`。`src/./fonts.rs`、`src/../src/fonts.rs`、`src/./gone.rs`）"]
        found = check.scan("native/vr-overlay/README.md", lines, tree, {"native"})
        self.assertEqual([item.value for item in found], ["src/./gone.rs"])

    def test_base_check_uses_both_settings_from_git(self):
        sha = "a" * 40
        finding = check.Finding("README.md", 1, "missing path", "tools/gone.py", "check path")
        with patch("sys.argv", ["refs", "--base-settings", sha]), \
                patch.object(check.subprocess, "check_output", side_effect=[b"baseline.json", b"{}", b"paths:"]) as git, \
                patch.object(check, "inventory", return_value=[finding]) as inventory, patch("builtins.print"):
            self.assertEqual(check.main(), 1)
            inventory.assert_called_once_with("paths:")
            self.assertEqual([call.args[0][-1] for call in git.call_args_list[1:]],
                             [f"{sha}:tools/ref_gate/baseline.json", f"{sha}:tools/ref_gate/exceptions.yml"])

    def test_only_absent_base_settings_allow_bootstrap(self):
        with patch.object(check.subprocess, "check_output", return_value=b""):
            self.assertIsNone(check.base_settings("a" * 40))
            with self.assertRaises(ValueError):
                check.base_settings("not-a-commit")

    def test_only_base_settings_ignore_a_directory_for_a_deleted_document(self):
        text = "paths:\n  - path: retired.md\n    relative_to: native/retired\n    reason: Crate paths\n"
        with patch.object(check.subprocess, "check_output", return_value=b"README.md\0"), \
                patch.object(check, "scan", return_value=[]) as scanner:
            list(check.inventory(text))
            self.assertEqual(scanner.call_args.args[0], "README.md")
            with self.assertRaisesRegex(ValueError, "relative_to.*native/retired"):
                list(check.inventory(text.replace("retired.md", "README.md")))
            with patch.object(check, "exclusions", return_value=([], {}, {"retired.md": "native/retired"})):
                with self.assertRaisesRegex(ValueError, "relative_to.*native/retired"):
                    list(check.inventory())

    def test_multiline_comments_preserve_surrounding_references_and_line_numbers(self):
        found = scan("README.md", "tools/first.py<!-- src-ui", "tools/hidden.py", "-->tools/second.py",
                     "tools/third.py<!-- x --><!-- y -->tools/fourth.py", "<!-- src-tauri", "tools/hidden.py")
        self.assertEqual([(item.line, item.value) for item in found], [
            (1, "tools/first.py"), (3, "tools/second.py"), (4, "tools/third.py"), (4, "tools/fourth.py")])

    def test_comments_crossing_adr_body_lines_do_not_hide_later_notes(self):
        found = scan("docs/adr/adr-123-test.md", "> **Status note** <!--", "hidden -->",
                     "> **Status note** tools/missing.py")
        self.assertEqual([(item.line, item.value) for item in found], [(3, "tools/missing.py")])
