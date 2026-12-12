"""Offline contracts for the developer entry point; no product imports."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "tools/dev.py"


class DeveloperCLITests(unittest.TestCase):
    def setUp(self):
        self.assertTrue(SCRIPT.is_file(), "developer entry point is missing")
        spec = importlib.util.spec_from_file_location("vox_dev_cli", SCRIPT)
        self.dev = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = self.dev
        spec.loader.exec_module(self.dev)
        self.tmp = tempfile.TemporaryDirectory(prefix="vox dev tests ")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        (self.root / "package.json").write_text('{"name":"vrct-vox"}')
        (self.root / "package-lock.json").write_text('{}')
        (self.root / "pyproject.toml").write_text('[project]\nname = "vrct-vox"\n')

    def call(self, *args):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            code = self.dev.main(list(args), root=self.root)
        return code, output.getvalue()

    def test_doctor_reports_missing_environment_without_installing(self):
        with patch.dict(os.environ, {"PATH": ""}):
            code, output = self.call("doctor", "--scope", "voice", "--json")
        self.assertEqual(code, 2)
        report = json.loads(output)
        self.assertFalse(report["ok"])
        self.assertTrue(any(row["status"] == "missing" for row in report["checks"]))
        self.assertIn("setup --scope headless", output)
        self.assertFalse((self.root / "build").exists())

    def test_doctor_names_the_versions_pinned_in_mise_toml(self):
        (self.root / "mise.toml").write_text(
            '[tools]\nnode = "22.15.0"\nrust = { version = "1.100.0", profile = "minimal" }\n'
            'cocogitto = "7.0.0"\n', encoding="utf-8")
        self.assertEqual(self.dev.pinned_versions(self.root), {"node": "22.15.0", "cargo": "1.100.0", "cog": "7.0.0"})
        with patch.dict(os.environ, {"PATH": ""}):
            code, output = self.call("doctor", "--scope", "node", "--json")
        self.assertEqual(code, 2)
        self.assertIn("mise.toml pins 22.15.0", output)

    def test_doctor_runs_without_mise_toml(self):
        self.assertEqual(self.dev.pinned_versions(self.root), {})
        self.assertIsNone(self.dev.python_series(self.root))
        (self.root / "mise.toml").write_text("not = [toml", encoding="utf-8")
        self.assertEqual(self.dev.pinned_versions(self.root), {})
        self.assertIsNone(self.dev.python_series(self.root))

    def test_the_python_version_comes_from_mise_toml_alone(self):
        (self.root / "mise.toml").write_text('[tools]\npython = "3.14.10"\n', encoding="utf-8")
        self.assertEqual(self.dev.python_series(self.root), (3, 14))
        # A new owned environment asks uv for that version, never for a download.
        code, output = self.call("setup", "--scope", "headless", "--dry-run")
        self.assertEqual(code, 0, output)
        self.assertIn("venv --python 3.14 --no-python-downloads", output)
        # doctor holds the test environments to it.
        target = self.root / "build/dev/headless-venv"
        python = target / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        python.parent.mkdir(parents=True)
        python.write_text("")
        with patch.object(self.dev, "probe", return_value=subprocess.CompletedProcess([], 0, "3.14.10", "")) as probe:
            self.call("doctor", "--scope", "voice", "--json")
        self.assertIn("sys.version_info[:2] == (3, 14)", probe.call_args.args[0][-1])

    def test_an_owned_environment_of_another_python_is_made_again(self):
        (self.root / "mise.toml").write_text('[tools]\npython = "3.14.10"\n', encoding="utf-8")
        target = self.root / "build/dev/headless-venv"
        python = target / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        python.parent.mkdir(parents=True)
        python.write_text("")
        (target / self.dev.OWNER_FILE).write_text(self.dev.OWNER, encoding="utf8")
        (target / "pyvenv.cfg").write_text("home = x\nversion_info = 3.11.18\n", encoding="utf-8")
        code, output = self.call("setup", "--scope", "headless", "--dry-run")
        self.assertEqual(code, 0, output)
        self.assertIn("venv --python 3.14 --clear --no-python-downloads", output)
        # One made with the pinned Python is only synced.
        (target / "pyvenv.cfg").write_text("home = x\nversion_info = 3.14.10\n", encoding="utf-8")
        code, output = self.call("setup", "--scope", "headless", "--dry-run")
        self.assertEqual(code, 0, output)
        self.assertNotIn(" venv ", output)
        self.assertIn("pip sync", output)

    def test_browser_setup_refuses_a_venv_of_another_python(self):
        (self.root / "mise.toml").write_text('[tools]\npython = "3.14.10"\n', encoding="utf-8")
        with patch.object(self.dev, "probe", return_value=subprocess.CompletedProcess(
            [], 0, '{"venv":true,"version":[3,11]}', '')), \
                patch.object(self.dev, "execute", return_value=0) as execute:
            code, output = self.call("setup", "--scope", "browser", "--python", sys.executable)
        self.assertEqual(code, 2)
        self.assertIn("Python 3.14 virtual environment", output)
        execute.assert_not_called()

    def test_dry_setup_can_be_reviewed_before_tools_are_installed(self):
        with patch.dict(os.environ, {"PATH": ""}):
            code, output = self.call("setup", "--scope", "headless", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("--only-group voice-test", output)
        self.assertIn("--python", output)
        self.assertFalse((self.root / "build").exists())

    def test_headless_syncs_an_exact_export_of_the_lock(self):
        # uv export emits the full transitive set (pytest's pluggy etc.), so the
        # owned environment can be synced to it exactly without re-resolving.
        code, output = self.call("setup", "--scope", "headless", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("export --quiet --frozen", output)
        self.assertIn("pip sync", output)
        self.assertNotIn("--no-hashes", output)
        self.assertIn("check_python_lock.py", output)
        self.assertLess(output.index("check_python_lock.py"), output.index("export --quiet --frozen"))

    def test_python_setups_install_wheels_only(self):
        # Building a source distribution would run the package's own scripts; CI installs with
        # --no-build too (tests/voice/test_security_regressions.py).
        for args in (("--scope", "headless"), ("--scope", "browser"),
                     ("--scope", "browser", "--python", sys.executable)):
            code, output = self.call("setup", *args, "--dry-run")
            self.assertEqual(code, 0, output)
            install = next(line for line in output.splitlines() if line.startswith("[Python dependencies]"))
            self.assertIn(" --no-build ", install, args)

    def test_setup_cannot_inherit_disabled_hash_verification(self):
        with patch.dict(os.environ, {"UV_NO_VERIFY_HASHES": "1"}):
            self.assertEqual(self.dev.child_environment()["UV_NO_VERIFY_HASHES"], "0")

    def test_children_run_with_onnx_runtime_usage_reports_off(self):
        # The onnxruntime wheel (1.32) sends usage events unless this is set (#574).
        with patch.dict(os.environ, {"ORT_DISABLE_TELEMETRY": "0"}):
            self.assertEqual(self.dev.child_environment()["ORT_DISABLE_TELEMETRY"], "1")

    def test_mise_exports_onnx_runtime_usage_reports_off(self):
        mise = tomllib.loads((ROOT / "mise.toml").read_text(encoding="utf-8"))
        self.assertEqual(mise["env"], {"ORT_DISABLE_TELEMETRY": "1"})

    def test_missing_python_dependency_is_a_prerequisite_error(self):
        target = self.root / "build/dev/headless-venv"
        python = target / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        python.parent.mkdir(parents=True)
        python.write_text("")
        with patch.object(self.dev, "probe", return_value=subprocess.CompletedProcess(
            [], 1, '', 'PackageNotFoundError: pytest')):
            code, output = self.call("check", "--scope", "voice")
        self.assertEqual(code, 2)
        self.assertIn("setup --scope headless", output)

    def test_setup_refuses_unowned_environment_without_deleting_it(self):
        target = self.root / "build/dev/headless-venv"
        target.mkdir(parents=True)
        sentinel = target / "user-data"
        sentinel.write_bytes(b"keep me")
        code, output = self.call("setup", "--scope", "headless")
        self.assertEqual(code, 2)
        self.assertIn("owned", output)
        self.assertEqual(sentinel.read_bytes(), b"keep me")

    @unittest.skipIf(os.name == "nt", "symlinks require Windows privilege")
    def test_setup_refuses_symlinked_parent(self):
        external = self.root / "elsewhere"
        external.mkdir()
        (self.root / "build").symlink_to(external, target_is_directory=True)
        code, _ = self.call("setup", "--scope", "headless")
        self.assertEqual(code, 2)
        self.assertEqual(list(external.iterdir()), [])

    def test_node_scope_runs_the_installed_vitest(self):
        folder = self.root / "src-ui/area with spaces"
        folder.mkdir(parents=True)
        # Any one of the patterns in vitest.config.js counts as a test.
        for name in ("one.test.js", "future.test.mjs", "typed.test.ts"):
            (folder / name).write_text('')
            code, output = self.call("check", "--scope", "node", "--dry-run")
            self.assertEqual(code, 0, name)
            # Vitest finds the files itself; Node runs the local copy.
            self.assertIn("node_modules/vitest/vitest.mjs run", output)
            self.assertNotIn("npx", output)
            self.assertNotIn("npm ci", output)
            (folder / name).unlink()

    def test_node_scope_asks_for_setup_when_vitest_is_missing(self):
        (self.root / "src-ui").mkdir(parents=True)
        (self.root / "src-ui/one.test.js").write_text('')
        code, output = self.call("check", "--scope", "node")
        self.assertEqual(code, 2)
        self.assertIn("setup --scope ui", output)

    def test_node_scope_runs_the_i18n_and_writing_gates_and_their_tests(self):
        (self.root / "src-ui").mkdir(parents=True)
        (self.root / "src-ui/one.test.js").write_text('')
        code, output = self.call("check", "--scope", "node", "--dry-run")
        self.assertEqual(code, 0)
        # The gates run after the tests; Vitest runs the gates' own tests (vitest.config.js).
        self.assertLess(output.index("vitest.mjs run"), output.index("tools/i18n_gate/check.mjs"))
        self.assertLess(output.index("tools/i18n_gate/check.mjs"), output.index("tools/writing_gate/check.mjs"))
        config = (Path(__file__).resolve().parents[2] / "vitest.config.js").read_text(encoding="utf-8")
        self.assertIn("tools/i18n_gate/**/*.test.mjs", config)
        self.assertIn("tools/writing_gate/**/*.test.mjs", config)

    def test_ui_scope_runs_the_type_check_before_the_build(self):
        folder = self.root / "src-ui"
        folder.mkdir(parents=True)
        (folder / "one.test.js").write_text('')
        code, output = self.call("check", "--scope", "ui", "--dry-run")
        self.assertEqual(code, 0)
        self.assertLess(output.index("typecheck"), output.index("vite-build"))

    def test_ui_scope_builds_the_component_catalog_after_the_app(self):
        folder = self.root / "src-ui"
        folder.mkdir(parents=True)
        (folder / "one.test.js").write_text('')
        code, output = self.call("check", "--scope", "ui", "--dry-run")
        self.assertEqual(code, 0)
        # Storybook's build of the kit's stories (#1153, decision 5), after the app's own build.
        self.assertLess(output.index("vite-build"), output.index("run build:catalog"))
        # The script builds into build/, which Git ignores, not into the app's dist/.
        scripts = json.loads((Path(__file__).resolve().parents[2] / "package.json").read_text(encoding="utf-8"))["scripts"]
        self.assertEqual(scripts["build:catalog"], "storybook build --output-dir build/storybook")
        # The node scope (part of quick) does not build it.
        code, output = self.call("check", "--scope", "node", "--dry-run")
        self.assertNotIn("build:catalog", output)

    def test_ui_scope_runs_biome_before_the_type_check(self):
        folder = self.root / "src-ui"
        folder.mkdir(parents=True)
        (folder / "one.test.js").write_text('')
        code, output = self.call("check", "--scope", "ui", "--dry-run")
        self.assertEqual(code, 0)
        # Lint, then the format check (read-only: no --write), before the type check.
        self.assertLess(output.index("biome lint"), output.index("biome format"))
        self.assertLess(output.index("biome format"), output.index("typecheck"))
        self.assertNotIn("--write", output)
        # The node scope (part of quick) does not need Biome.
        code, output = self.call("check", "--scope", "node", "--dry-run")
        self.assertNotIn("biome", output)

    def test_doctor_takes_biome_only_at_the_pinned_version(self):
        (self.root / "mise.toml").write_text('[tools]\nbiome = "2.6.6"\n')
        self.assertEqual(self.dev.pinned_versions(self.root).get("biome"), "2.6.6")

    def test_node_scope_does_not_pass_when_no_tests_were_found(self):
        code, output = self.call("check", "--scope", "node", "--dry-run")
        self.assertEqual(code, 2)
        self.assertIn("No UI tests", output)

    def test_rust_check_uses_only_locked_cached_dependencies(self):
        code, output = self.call("check", "--scope", "rust", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("--offline", output)
        self.assertIn("--locked", output)
        self.assertNotIn("cargo fetch", output)

    def test_integration_builds_the_core_host_and_the_page_before_the_tests(self):
        # ADR-017: the screens in Chromium and WebKit, through the core's host of its own crate.
        code, output = self.call("check", "--scope", "integration", "--dry-run")
        self.assertEqual(code, 0)
        host = output.index("cargo build --locked --offline --manifest-path native/browser-core-bridge/Cargo.toml")
        # The host's own tests (#1419): the integration job is the one that builds it, on Windows too.
        host_tests = output.index("cargo test --locked --offline --manifest-path native/browser-core-bridge/Cargo.toml")
        page = output.index("vite.js build --config tests/integration/vite.config.ts")
        tests = output.index("@playwright/test/cli.js test --config tests/integration/playwright.config.ts")
        self.assertLess(host, host_tests)
        self.assertLess(host_tests, page)
        self.assertLess(page, tests)
        self.assertNotIn("playwright install", output, "a check never downloads the browsers")
        self.assertIn("integration", self.dev.GROUPS["all"])

    def test_integration_asks_for_setup_when_playwright_is_missing(self):
        code, output = self.call("check", "--scope", "integration")
        self.assertEqual(code, 2)
        self.assertIn("setup --scope ui", output)

    def test_integration_setup_fetches_the_host_crate_and_both_browsers(self):
        (self.root / "node_modules/@playwright/test").mkdir(parents=True)
        (self.root / "node_modules/@playwright/test/cli.js").write_text("")
        code, output = self.call("setup", "--scope", "integration", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("fetch --locked --manifest-path native/browser-core-bridge/Cargo.toml", output)
        self.assertIn("@playwright/test/cli.js install chromium webkit", output)

    def test_workflow_check_runs_actionlint_and_zizmor_on_the_whole_repository(self):
        with patch.dict(os.environ, {"GITHUB_ACTIONS": ""}):
            code, output = self.call("check", "--scope", "workflows", "--dry-run")
        self.assertEqual(code, 0)
        # shellcheck runs on the scripts in `run:` (pinned in mise.toml); pyflakes stays off.
        self.assertIn("[actionlint] actionlint -pyflakes=\n", output)
        # The root, so that the composite actions and dependabot.yml are audited too.
        self.assertIn("[zizmor] zizmor .", output)
        with patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}):
            _, output = self.call("check", "--scope", "workflows", "--dry-run")
        self.assertIn("zizmor --format github .", output)

    def test_workflow_check_names_the_missing_tools_and_their_pins(self):
        (self.root / "mise.toml").write_text('[tools]\nactionlint = "1.7.12"\nzizmor = "1.32.0"\nshellcheck = "0.11.0"\n')
        with patch.object(self.dev.shutil, "which", return_value=None):
            code, output = self.call("doctor", "--scope", "workflows")
        self.assertEqual(code, 2)
        self.assertIn("mise install (mise.toml pins 1.7.12)", output)
        self.assertIn("mise install (mise.toml pins 1.32.0)", output)
        self.assertIn("mise install (mise.toml pins 0.11.0)", output)

    def test_doctor_reads_shellchecks_version_from_its_own_line_and_wants_the_pin(self):
        (self.root / "mise.toml").write_text('[tools]\nshellcheck = "0.11.0"\n')
        title = "ShellCheck - shell script analysis tool\n"
        for version, status in (("0.11.0", "ok"), ("0.10.0", "missing")):
            completed = subprocess.CompletedProcess([], 0, stdout=f"{title}version: {version}\nlicense: GPLv3\n", stderr="")
            with patch.object(self.dev.shutil, "which", return_value="/usr/bin/shellcheck"), \
                 patch.object(self.dev, "probe", return_value=completed):
                _, output = self.call("doctor", "--scope", "workflows", "--json")
            rows = {row["name"]: row for row in json.loads(output)["checks"]}
            self.assertEqual((rows["shellcheck"]["status"], rows["shellcheck"]["detail"]), (status, f"version: {version}"), version)

    def test_rust_check_runs_the_native_tests_with_nextest_and_keeps_the_doctests(self):
        (self.root / "native/core/src").mkdir(parents=True)
        (self.root / "native/core/src/lib.rs").write_text("")
        code, output = self.call("check", "--scope", "rust", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("cargo nextest run --locked --offline --manifest-path native/core/Cargo.toml", output)
        self.assertNotIn("cargo test --locked", output)
        self.assertNotIn("--no-tests pass", output)
        # nextest does not run doctests: a crate with a library runs them with cargo test --doc.
        self.assertIn("cargo test --doc --locked --offline --manifest-path native/core/Cargo.toml", output)
        self.assertNotIn("--doc --locked --offline --manifest-path native/tts/Cargo.toml", output)

    def test_rust_check_runs_a_binary_that_needs_features_with_them(self):
        # The crate's own run skips a binary with required-features, and its tests with it (#1270).
        (self.root / "native/rvc-runtime").mkdir(parents=True)
        (self.root / "native/rvc-runtime/Cargo.toml").write_text(
            '[package]\nname = "x"\n\n[[bin]]\nname = "plain"\n\n'
            '[[bin]]\nname = "astarot-rvc-worker"\nrequired-features = ["worker", "extra"]\n', encoding="utf-8")
        code, output = self.call("check", "--scope", "rust", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("cargo nextest run --locked --offline --manifest-path native/rvc-runtime/Cargo.toml "
                      "--features worker,extra --bin astarot-rvc-worker", output)
        self.assertNotIn("--bin plain", output)
        self.assertEqual(output.count("--features"), 1)

    def test_ci_runs_every_binary_that_needs_features(self):
        # The same binaries in the repository, run by the crates job of voice-tests.yml.
        workflow = (ROOT / ".github/workflows/voice-tests.yml").read_text(encoding="utf-8")
        found = [(crate, *binary) for crate in self.dev.NATIVE_CRATES for binary in self.dev.feature_binaries(ROOT, crate)]
        self.assertIn(("native/rvc-runtime", "astarot-rvc-worker", ["worker"]), found)
        for crate, binary, features in found:
            command = f"cargo test --locked --manifest-path {crate}/Cargo.toml --features {','.join(features)} --bin {binary}"
            self.assertTrue(command in workflow, f"voice-tests.yml does not run: {command}")

    def test_crate_check_runs_cargo_deny_offline_once_on_the_whole_workspace(self):
        # One Cargo workspace (#1353): every member's dependencies in one graph, and a license,
        # exception or source that no member uses fails it too (no -A for the unused ones).
        code, output = self.call("check", "--scope", "crates", "--dry-run")
        self.assertEqual(code, 0)
        lines = [line for line in output.splitlines() if line.startswith("[cargo-deny")]
        self.assertEqual(lines, ["[cargo-deny] cargo-deny --frozen --manifest-path Cargo.toml --config deny.toml check "
                                 "licenses bans sources"])

    def test_tooling_names_old_adr_checks_as_a_warning_only(self):
        args = self.dev.parser().parse_args(["check", "--scope", "tooling"])
        self.assertEqual([step.name for step in self.dev.checks_plan(args, self.root)], ["developer CLI tests"])
        (self.root / "tools").mkdir()
        (self.root / self.dev.ADR_CATALOG).write_text("", encoding="utf-8")
        tests, dates = self.dev.checks_plan(args, self.root)
        self.assertEqual(dates.argv[1:], [self.dev.ADR_CATALOG, "--stale"])
        # The exit code adr_catalog.py --stale gives when an ADR's check is old.
        spec = importlib.util.spec_from_file_location("adr_catalog_for_dev", ROOT / self.dev.ADR_CATALOG)
        catalog = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(catalog)
        self.assertEqual(dates.warn_on, (catalog.STALE_EXIT,))

    def test_rustdoc_check_fails_on_broken_doc_links_in_two_runs(self):
        # The Tauri app cannot be built together with the crates on CPUI, so it is documented apart.
        code, output = self.call("check", "--scope", "rustdoc", "--dry-run")
        self.assertEqual(code, 0)
        lines = [line for line in output.splitlines() if line.startswith("[Rust doc links")]
        self.assertEqual(len(lines), 2, output)
        for line in lines:
            self.assertIn("rustdoc::broken_intra_doc_links", line)
            self.assertIn(" doc --locked --offline --no-deps --document-private-items --keep-going ", line)
        self.assertTrue(lines[0].endswith("--workspace --exclude astarot"), lines[0])
        self.assertTrue(lines[1].endswith("--package astarot"), lines[1])
        # The value of cargo's --config is TOML: a broken link is an error, not a warning.
        flags = tomllib.loads(self.dev.RUSTDOC_DENY)["build"]["rustdocflags"]
        self.assertEqual(flags, ["-D", "rustdoc::broken_intra_doc_links"])
        self.assertIn("rustdoc", self.dev.GROUPS["all"])
        # CI runs the same scope on both systems: a module built for one is documented only there.
        workflow = (ROOT / ".github/workflows/rust-docs.yml").read_text(encoding="utf-8")
        self.assertIn("run: python tools/dev.py check --scope rustdoc", workflow)
        self.assertIn("os: [ubuntu-latest, windows-latest]", workflow)

    def test_rustdoc_flags_in_the_environment_keep_broken_links_an_error(self):
        # Cargo reads rustdoc flags from the environment in place of --config, so the deny is added there.
        deny = "-D rustdoc::broken_intra_doc_links"
        rustdoc_environment = self.dev.rustdoc_environment
        self.assertEqual(rustdoc_environment({}), {})
        self.assertEqual(rustdoc_environment({"RUSTDOCFLAGS": " --cfg  probe "}), {"RUSTDOCFLAGS": f"--cfg probe {deny}"})
        self.assertEqual(rustdoc_environment({"RUSTDOCFLAGS": ""}), {"RUSTDOCFLAGS": deny})
        encoded = deny.replace(" ", "\x1f")
        self.assertEqual(rustdoc_environment({"CARGO_ENCODED_RUSTDOCFLAGS": "--cfg\x1fprobe", "RUSTDOCFLAGS": "x"}),
                         {"CARGO_ENCODED_RUSTDOCFLAGS": f"--cfg\x1fprobe\x1f{encoded}"})
        self.assertEqual(rustdoc_environment({"CARGO_ENCODED_RUSTDOCFLAGS": ""}), {"CARGO_ENCODED_RUSTDOCFLAGS": encoded})
        # An empty field is an empty value (here of --crate-version): it stays, or -D would take its place.
        self.assertEqual(rustdoc_environment({"CARGO_ENCODED_RUSTDOCFLAGS": "--crate-version\x1f"}),
                         {"CARGO_ENCODED_RUSTDOCFLAGS": f"--crate-version\x1f\x1f{encoded}"})
        # The step's command gets them on top of the usual environment.
        with patch.dict(os.environ, {"RUSTDOCFLAGS": "--cfg probe"}), \
                patch.object(self.dev.shutil, "which", return_value=sys.executable), \
                patch.object(self.dev, "doctor", return_value=0), \
                patch.object(self.dev.subprocess, "run") as run:
            # An encoded value from the parent would win over RUSTDOCFLAGS; patch.dict puts it back.
            os.environ.pop("CARGO_ENCODED_RUSTDOCFLAGS", None)
            run.return_value.returncode = 0
            self.assertEqual(self.call("check", "--scope", "rustdoc")[0], 0)
        self.assertEqual(run.call_count, 2)
        for call in run.call_args_list:
            self.assertEqual(call.kwargs["env"]["RUSTDOCFLAGS"], f"--cfg probe {deny}")
            self.assertEqual(call.kwargs["env"]["CARGO_NET_OFFLINE"], "true")

    def test_rustdoc_doctor_asks_for_cargo_and_the_tauri_resources_but_not_nextest(self):
        with patch.object(self.dev.sys, "platform", "win32"), \
                patch.object(self.dev.shutil, "which", return_value=None):
            code, output = self.call("doctor", "--scope", "rustdoc", "--json")
        self.assertEqual(code, 2, output)
        rows = {row["name"]: row["status"] for row in json.loads(output)["checks"]}
        self.assertEqual((rows.get("cargo"), rows.get("Tauri resources")), ("missing", "missing"), rows)
        self.assertNotIn("cargo-nextest", rows)

    def test_hooks_setup_installs_hk_hooks_only_when_asked(self):
        # #837: the hooks go in through their own scope; no other setup scope installs them.
        code, output = self.call("setup", "--scope", "hooks", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("[Git hooks (hk.pkl)] hk install", output)
        for scope in self.dev.SETUP_SCOPES:
            if scope == "hooks":
                continue
            _, other = self.call("setup", "--scope", scope, "--dry-run")
            self.assertNotIn("hk install", other, scope)

    def test_rust_setup_fetches_the_workspace_cargo_deny_reads(self):
        code, output = self.call("setup", "--scope", "rust", "--dry-run")
        self.assertEqual(code, 0)
        self.assertEqual([line for line in output.splitlines() if " fetch " in line],
                         ["[locked Rust dependencies] cargo --config net.offline=false fetch --locked --manifest-path Cargo.toml"])

    def test_secret_check_scans_only_the_new_commits_and_never_prints_a_value(self):
        code, output = self.call("check", "--scope", "secrets", "--dry-run")
        self.assertEqual(code, 2)
        self.assertIn("secrets requires --base", output)
        code, output = self.call("check", "--scope", "secrets", "--base", "origin/develop", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("gitleaks git --redact --no-banner --log-opts origin/develop..HEAD .", output)

    def test_vulnerability_check_names_each_lock_file_and_leaves_out_the_rest(self):
        for name in ("uv.lock", "Cargo.lock"):
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_text("")
        with patch.object(self.dev.shutil, "which", return_value=sys.executable), \
             patch.object(self.dev, "doctor", return_value=0), \
             patch.object(self.dev.subprocess, "run") as run:
            run.return_value.returncode = 0
            self.assertEqual(self.call("check", "--scope", "vulns")[0], 0)
        argv = run.call_args.args[0]
        # setUp writes a package-lock.json; site/ and the other workspaces have none here.
        self.assertEqual(argv[1:], ["scan", "source", "--config", "osv-scanner.toml", "--lockfile", "uv.lock",
                                    "--lockfile", "package-lock.json", "--lockfile", "Cargo.lock"])

    def git(self, *args):
        # A Git hook's variables would point git at the repository that runs these tests.
        environment = {key: value for key, value in os.environ.items() if key not in self.dev.GIT_LOCATION}
        subprocess.run(["git", "-c", "commit.gpgsign=false", *args], cwd=self.root, env=environment,
                       check=True, capture_output=True)

    def vulns_plan(self, *extra):
        args = self.dev.parser().parse_args(["check", "--scope", "vulns", *extra])
        # As from another repository's hook: the plan still reads the checkout at root.
        elsewhere = str(self.root / "elsewhere")
        with patch.dict(os.environ, {"GIT_DIR": elsewhere, "GIT_WORK_TREE": elsewhere}):
            (step,) = self.dev.checks_plan(args, self.root)
        return step

    @unittest.skipUnless(shutil.which("git"), "needs git")
    def test_vulnerability_check_on_a_pull_request_fails_only_when_it_changes_a_dependency_file(self):
        # The decision of 2026-12-02: an advisory published after a pull request's base fails only
        # the pull requests that change a lock file, a manifest or osv-scanner.toml. On the others
        # osv-scanner's "found" (exit 1) warns; its errors (127) still fail.
        (self.root / ".gitignore").write_text("node_modules/\n")
        self.git("init", "-q", "-b", "develop")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "tester")
        self.git("add", ".")
        self.git("commit", "-q", "--no-verify", "-m", "chore: start")
        self.git("branch", "base")
        (self.root / "docs").mkdir()
        (self.root / "docs/notes.md").write_text("notes\n")
        self.git("add", ".")
        self.git("commit", "-q", "--no-verify", "-m", "docs: add notes")
        # A package.json that .gitignore leaves out (node_modules/) is not a change.
        (self.root / "node_modules/some").mkdir(parents=True)
        (self.root / "node_modules/some/package.json").write_text("{}")
        step = self.vulns_plan("--base", "base")
        self.assertEqual(step.warn_on, (1,))
        self.assertIn("main and the daily run fail", step.warning)
        # A manifest anywhere, added or not yet, and the list of exceptions.
        for name, add in (("native/app/Cargo.toml", True), ("site/motion/package.json", True),
                          ("osv-scanner.toml", True), ("native/new/Cargo.toml", False)):
            with self.subTest(name=name):
                (self.root / name).parent.mkdir(parents=True, exist_ok=True)
                (self.root / name).write_text("")
                if add:
                    self.git("add", name)
                step = self.vulns_plan("--base", "base")
                self.assertEqual(step.warn_on, ())
                self.assertIn(name, step.name)
                if add:
                    self.git("rm", "-q", "--cached", name)
                (self.root / name).unlink()
        # A line break in a path is shown escaped, so that it cannot start a line in CI's log.
        if os.name != "nt":
            (self.root / "odd\nname").mkdir()
            (self.root / "odd\nname/package.json").write_text("{}")
            step = self.vulns_plan("--base", "base")
            self.assertIn("odd\\x0aname/package.json", step.name)
            self.assertNotIn("\n", step.name)
            shutil.rmtree(self.root / "odd\nname")
        (self.root / "pyproject.toml").write_text('[project]\nname = "astarot"\n')
        self.assertEqual(self.vulns_plan("--base", "base").warn_on, ())
        # The commands of the commits and secrets scopes read the same checkout as the plan.
        with patch.dict(os.environ, {"GIT_DIR": "elsewhere", "GIT_INDEX_FILE": "elsewhere"}):
            self.assertFalse(set(self.dev.GIT_LOCATION) & set(self.dev.child_environment()))
        # Without --base, as on a push or the daily run, every finding fails.
        self.assertEqual(self.vulns_plan().warn_on, ())
        self.assertEqual(self.vulns_plan("--base", "base", "--dry-run").warn_on, ())

    def test_a_step_that_may_warn_goes_on_but_its_other_failures_stop_the_plan(self):
        marker = self.root / "later-ran"
        later = self.dev.Step("later", [sys.executable, "-c", f"open({str(marker)!r}, 'w').close()"])
        warns = self.dev.Step("found", [sys.executable, "-c", "raise SystemExit(1)"], warn_on=(1,),
                              warning="Found, 100% known.")
        output = io.StringIO()
        with patch.dict(os.environ, {"GITHUB_ACTIONS": "true"}), contextlib.redirect_stdout(output):
            code = self.dev.execute([warns, later], self.root, dry_run=False)
        self.assertEqual(code, 0)
        self.assertTrue(marker.exists())
        self.assertIn("WARNING: found (child exit 1). Found, 100% known.", output.getvalue())
        self.assertIn("::warning::Found, 100%25 known.", output.getvalue())
        marker.unlink()
        broken = self.dev.Step("error", [sys.executable, "-c", "raise SystemExit(127)"], warn_on=(1,), warning="x")
        with contextlib.redirect_stdout(io.StringIO()):
            code = self.dev.execute([broken, later], self.root, dry_run=False)
        self.assertEqual(code, 1)
        self.assertFalse(marker.exists())

    def test_each_vulnerability_exception_says_why_and_when_to_look_again(self):
        # osv-scanner.toml (#835): a notice that cannot be fixed now is listed with its reason
        # and a day to look at it again; on that day the exception ends and the check fails.
        import datetime
        config = tomllib.loads((ROOT / "osv-scanner.toml").read_text(encoding="utf-8"))
        entries = config["IgnoredVulns"]
        self.assertTrue(entries)
        self.assertEqual(len({entry["id"] for entry in entries}), len(entries), "each notice once")
        for entry in entries:
            self.assertEqual(set(entry), {"id", "ignoreUntil", "reason"}, entry["id"])
            self.assertIsInstance(entry["ignoreUntil"], datetime.date, entry["id"])
            self.assertTrue(entry["reason"].strip(), entry["id"])

    def test_link_check_stays_offline_and_resolves_root_links_from_the_repository(self):
        code, _ = self.call("check", "--scope", "links", "--dry-run")
        self.assertEqual(code, 0)
        # The planned argv, not the printed line: the temporary folder's name has spaces, which
        # POSIX shells and Windows quote differently.
        args = self.dev.parser().parse_args(["check", "--scope", "links", "--dry-run"])
        (step,) = self.dev.checks_plan(args, self.root)
        self.assertEqual(step.argv, ["lychee", "--offline", "--no-progress", "--root-dir", str(self.root.resolve()), "."])

    def test_hook_check_validates_the_settings_without_installing_any_hook(self):
        code, output = self.call("check", "--scope", "hooks", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("[hk validate] hk validate", output)
        self.assertNotIn("hk install", output)

    def test_browser_setup_adds_dependencies_to_explicit_existing_python(self):
        code, output = self.call("setup", "--scope", "browser", "--python",
            sys.executable, "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("--only-group voice-ui-test", output)
        self.assertIn("pip install", output)
        self.assertNotIn("pip sync", output)
        self.assertNotIn("--no-hashes", output)
        self.assertIn("check_python_lock.py", output)
        self.assertNotIn("--with-deps", output)

    def test_browser_setup_refuses_system_interpreter(self):
        with patch.object(self.dev, "probe", return_value=subprocess.CompletedProcess(
            [], 0, '{"venv":false,"version":[3,14]}', '')), \
                patch.object(self.dev, "execute", return_value=0):
            code, output = self.call("setup", "--scope", "browser", "--python", sys.executable)
        self.assertEqual(code, 2)
        self.assertIn("virtual environment", output)

    def test_browser_doctor_selects_browser_environment(self):
        target = self.root / "build/dev/browser-venv"
        python = target / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
        python.parent.mkdir(parents=True)
        python.write_text("")
        with patch.object(self.dev, "probe", return_value=subprocess.CompletedProcess(
            [], 0, '3.14.10\npytest 9.2.0\nplaywright 1.65.2', '')):
            code, output = self.call("doctor", "--scope", "browser", "--json")
        self.assertEqual(code, 0, output)

    def test_linux_tray_library_accepts_either_provider_but_not_neither(self):
        resources = self.root / "src-tauri/bin/_internal"
        resources.mkdir(parents=True)
        (resources / "resource").write_text("existing")
        for available in ("appindicator3-0.1", "ayatana-appindicator3-0.1", None):
            with self.subTest(available=available):
                def lookup(argv, root):
                    if "-vV" in argv:
                        return subprocess.CompletedProcess(argv, 0, "host: x86_64-unknown-linux-gnu\n", "")
                    if argv[0] == "pkg-config":
                        missing = argv[-1] in ("appindicator3-0.1", "ayatana-appindicator3-0.1") and argv[-1] != available
                        return subprocess.CompletedProcess(argv, int(missing), "", "")
                    return subprocess.CompletedProcess(argv, 0, "cargo 1.99.1", "")
                with patch.object(self.dev.sys, "platform", "linux"), \
                        patch.object(self.dev.shutil, "which", side_effect=lambda name: name), \
                        patch.object(self.dev, "probe", side_effect=lookup):
                    code, output = self.call("doctor", "--scope", "rust", "--json")
                self.assertEqual(code, 0 if available else 2, output)
                if available:
                    self.assertIn(available, output)

    def test_commits_requires_explicit_base_instead_of_scanning_old_history(self):
        code, output = self.call("check", "--scope", "commits", "--dry-run")
        self.assertEqual(code, 2)
        self.assertIn("--base", output)

    def test_unknown_base_is_not_treated_as_empty_success(self):
        code, _ = self.call("check", "--scope", "commits", "--base", "missing-base")
        self.assertEqual(code, 2)

    def test_tooling_does_not_inherit_live_acceptance_flags(self):
        test_dir = self.root / "tests/devtools"
        test_dir.mkdir(parents=True)
        (test_dir / "test_probe.py").write_text(
            'import os, unittest\n'
            'class Probe(unittest.TestCase):\n'
            ' def test_environment(self):\n'
            '  self.assertNotIn("VRCT_SEED_POC", os.environ)\n'
            '  self.assertNotIn("ASTAROT_TEST_NATIVE_GUI", os.environ)\n'
            '  self.assertEqual(os.environ["HF_HUB_OFFLINE"], "1")\n'
            '  self.assertNotIn("PYTEST_ADDOPTS", os.environ)\n',
            encoding="utf8",
        )
        with patch.dict(os.environ, {
            "VRCT_SEED_POC": "never-start", "ASTAROT_TEST_NATIVE_GUI": "1",
            "PYTEST_ADDOPTS": "--unwanted", "HF_HUB_OFFLINE": "0",
        }):
            code, _ = self.call("check", "--scope", "tooling")
        self.assertEqual(code, 0)

    def test_failure_stops_plan_and_propagates_nonzero_exit(self):
        marker = self.root / "must-not-exist"
        steps = [
            self.dev.Step("failure", [sys.executable, "-c", "raise SystemExit(7)"]),
            self.dev.Step("later", [sys.executable, "-c", f"open({str(marker)!r}, 'w').close()"]),
        ]
        with contextlib.redirect_stdout(io.StringIO()):
            code = self.dev.execute(steps, self.root, dry_run=False)
        self.assertEqual(code, 1)
        self.assertFalse(marker.exists())

    def test_child_receives_space_and_shell_characters_as_one_argument(self):
        value = "path with spaces;$(not-a-command)"
        step = self.dev.Step("argv", [sys.executable, "-c",
            "import sys; assert sys.argv[1] == 'path with spaces;$(not-a-command)'", value])
        with contextlib.redirect_stdout(io.StringIO()):
            code = self.dev.execute([step], self.root, dry_run=False)
        self.assertEqual(code, 0)

    def test_help_runs_without_site_packages(self):
        result = subprocess.run([sys.executable, "-S", str(SCRIPT), "--help"],
            capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0)
        self.assertIn("doctor", result.stdout)
        self.assertIn("check", result.stdout)


if __name__ == "__main__":
    unittest.main()
