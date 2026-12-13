"""tools/ci/linux_candidate_paths.py and build-linux.yml release/* path-filter lifting (#1792)."""
from contextlib import redirect_stderr, redirect_stdout
import io
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "ci"))
import linux_candidate_paths as subject  # noqa: E402


class PathMatchingTests(unittest.TestCase):
    def test_matches_linux_candidate_inputs(self):
        for path in (
            ".github/workflows/build-linux.yml",
            "src-tauri/src/lib.rs",
            "distribution/icons/128x128@2x.png",
            "tests/contracts/vr_layout.json",
            "src-ui/App.tsx",
            "packages/segal/src/Button.tsx",
            "locales/ja.yml",
            "vite.config.js",
            "native/core/src/lib.rs",
            "Cargo.toml",
            "Cargo.lock",
            "config/pipewire/default.conf",
            "mise.toml",
            "mise.lock",
            "package.json",
            "package-lock.json",
            "tools/ci/linux_candidate_paths.py",
            "tests/platform/test_linux_package.py",
            "licenses/THIRD_PARTY.txt",
            "docs/internals/appimage.md",
            "docs/internals/linux-build-pipeline.md",
            "docs/internals/local-setup-linux.md",
            "docs/internals/licensing.md",
            "LICENSE",
            "NOTICE.md",
            "src-ui/a\nb.ts",
        ):
            with self.subTest(path=path):
                self.assertIsNotNone(subject.matches_linux_candidate(path))

    def test_ignores_unrelated_documentation_and_subproject_package_files(self):
        for path in (
            "docs/release-notes/0.9.0.md",
            "CHANGELOG.md",
            "docs/adr/adr-020-trunk-based-development.md",
            "README.md",
            "site/package.json",
            "site/package-lock.json",
            "src-tauri-extra/foo.rs",
            ".github/workflows/pages.yml",
        ):
            with self.subTest(path=path):
                self.assertIsNone(subject.matches_linux_candidate(path))


class WorkflowWiringTests(unittest.TestCase):
    def test_build_linux_lifts_paths_for_release_branches_and_keeps_check_name(self):
        text = (ROOT / ".github" / "workflows" / "build-linux.yml").read_text(encoding="utf-8")
        # Trigger-level pull_request must not carry a paths filter that skips release/* PRs.
        header = text.split("\npermissions:", 1)[0]
        self.assertIn("workflow_dispatch:", header)
        self.assertIn("pull_request:", header)
        self.assertNotIn("paths:", header)
        # Check name stays unchanged for the release/* ruleset.
        self.assertIn("name: Linux candidate (not a release)", text)
        # Scope gate skips on workflow_dispatch and release/* PRs, and candidate runs unconditionally there.
        self.assertIn("if: github.event_name == 'pull_request' && !startsWith(github.base_ref, 'release/')", text)
        self.assertIn("needs: changes", text)
        self.assertIn("startsWith(github.base_ref, 'release/')", text)
        self.assertIn("needs.changes.outputs.run == 'true'", text)


@unittest.skipUnless(shutil.which("git"), "needs git")
class GitDiffCLITests(unittest.TestCase):
    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.repo, ignore_errors=True)
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "tester")
        self.write_commit("README.md", "init\n", "chore: init")
        self.write_commit("src-ui/app.ts", "export {}\n", "feat: app")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True)

    def write_commit(self, rel, content, message):
        path = self.repo / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
        self.git("add", rel)
        self.git("commit", "-q", "-m", message)

    def run_cli(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = subject.main(["--root", str(self.repo), "--base", "HEAD^1", "--head", "HEAD"])
        return code, out.getvalue().strip(), err.getvalue().strip()

    def make_pr_merge(self, branch, setup_fn):
        self.git("checkout", "-q", "-b", branch, "main")
        setup_fn()
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--no-ff", branch, "-m", f"Merge {branch}")

    def test_docs_only_pr_skips_linux_candidate(self):
        def edit():
            self.write_commit("CHANGELOG.md", "# Changelog\n", "docs: changelog")
            self.write_commit("docs/release-notes/0.9.0.md", "# Notes\n", "docs: notes")

        self.make_pr_merge("docs-only", edit)
        code, out, _ = self.run_cli()
        self.assertEqual((code, out), (0, "run=false"))

    def test_watched_path_pr_runs_linux_candidate(self):
        self.make_pr_merge("touch-tauri", lambda: self.write_commit("src-tauri/src/lib.rs", "// x\n", "fix: tauri"))
        code, out, err = self.run_cli()
        self.assertEqual((code, out), (0, "run=true"))
        self.assertIn("src-tauri/src/lib.rs", err)

    def test_rename_out_of_watched_path_runs_linux_candidate(self):
        def rename():
            (self.repo / "docs").mkdir(exist_ok=True)
            self.git("mv", "src-ui/app.ts", "docs/app.ts")
            self.git("commit", "-q", "-m", "refactor: move file")

        self.make_pr_merge("rename-out", rename)
        code, out, _ = self.run_cli()
        self.assertEqual((code, out), (0, "run=true"))

    def test_non_merge_commit_fails_open(self):
        code, out, err = self.run_cli()
        self.assertEqual((code, out), (0, "run=true"))
        self.assertIn("failing open", err)

    def test_non_utf8_diff_output_fails_open(self):
        from unittest import mock

        parents_ok = subprocess.CompletedProcess([], 0, stdout="aaa bbb ccc\n", stderr="")
        bad_bytes = subprocess.CompletedProcess([], 0, stdout=b"src-ui/\xff.ts\x00", stderr=b"")
        with mock.patch.object(subject.subprocess, "run", side_effect=[parents_ok, bad_bytes]):
            code, out, err = self.run_cli()
        self.assertEqual((code, out), (0, "run=true"))
        self.assertIn("failing open", err)


if __name__ == "__main__":
    unittest.main()
