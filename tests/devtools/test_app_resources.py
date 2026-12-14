"""tools/app_resources.py: the files the packages ship in `_internal` without a Python backend."""
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

import app_resources  # noqa: E402


def _build(base, platform):
    build = base / "build"
    exe = ".exe" if platform == "windows" else ""
    for bundle in app_resources.SPEECH_BUNDLES[platform]:
        (build / bundle / "notices").mkdir(parents=True)
        (build / bundle / f"speech{exe}").write_bytes(b"engine")
        (build / bundle / "bundle.json").write_text("{}")
        (build / bundle / "notices/LICENSE.txt").write_text("notice")
    if platform == "windows":
        for dll in app_resources.WINDOWS_DLLS:
            (build / "speechcpp" / dll).write_bytes(b"ggml")
    (build / f"astarot-rvc-worker{exe}").write_bytes(b"worker")
    (build / f"astarot-voicevox-worker{exe}").write_bytes(b"worker")
    (build / "licenses/rust").mkdir(parents=True)
    (build / "licenses/rust/crates.json").write_text("[]")
    if platform == "linux":
        for name in app_resources.LINUX_HELPERS:
            (build / name).write_bytes(b"helper")
    for name in app_resources.runtime_libraries(platform):
        (build / name).parent.mkdir(parents=True, exist_ok=True)
        (build / name).write_bytes(b"library")
    (build / "sudachi").mkdir()
    for name in app_resources.SUDACHI_FILES:
        (build / "sudachi" / name).write_bytes(b"dictionary")
    return build


class AppResourcesTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name)
        self.output = self.base / "_internal"

    def test_windows_staging_has_everything_a_package_needs(self):
        (self.output / "stale").mkdir(parents=True)
        self.assertEqual(app_resources.stage(self.output, "windows", _build(self.base, "windows"), ROOT), [])
        self.assertFalse((self.output / "stale").exists(), "the folder is replaced, not merged")
        for name in app_resources.required("windows"):
            self.assertTrue((self.output / name).is_file(), name)
        self.assertTrue((self.output / "build/speechcpp/notices/LICENSE.txt").is_file())
        names = {path.relative_to(self.output).as_posix() for path in self.output.rglob("*") if path.is_file()}
        self.assertFalse([name for name in names if name.endswith((".pyd", ".pyc", ".py")) or "python" in name.lower()])

    def test_linux_staging_adds_the_helpers(self):
        self.assertEqual(app_resources.stage(self.output, "linux", _build(self.base, "linux"), ROOT), [])
        for name in app_resources.LINUX_HELPERS:
            self.assertTrue((self.output / "build" / name).is_file(), name)
        self.assertFalse((self.output / "licenses/nscurl").exists())

    def test_linux_ships_both_engine_builds_and_windows_the_vulkan_build_only(self):
        self.assertEqual(app_resources.stage(self.output, "linux", _build(self.base, "linux"), ROOT), [])
        for bundle in ("speechcpp", "speechcpp-cpu"):
            self.assertTrue((self.output / "build" / bundle / "notices/LICENSE.txt").is_file(), bundle)
        self.assertIn("build/speechcpp-cpu/speech", app_resources.required("linux"))
        self.assertFalse([name for name in app_resources.required("windows") if "speechcpp-cpu" in name])
        # A CPU build left in a Windows build folder is not shipped.
        build = _build(self.base / "windows", "windows")
        (build / "speechcpp-cpu").mkdir()
        (build / "speechcpp-cpu/speech.exe").write_bytes(b"engine")
        output = self.base / "windows_internal"
        app_resources.stage(output, "windows", build, ROOT)
        self.assertFalse((output / "build/speechcpp-cpu").exists())

    def test_a_linux_package_without_the_cpu_build_is_incomplete(self):
        build = _build(self.base, "linux")
        for file in (build / "speechcpp-cpu").rglob("*"):
            if file.is_file():
                file.unlink()
        absent = app_resources.stage(self.output, "linux", build, ROOT)
        self.assertEqual(absent, ["build/speechcpp-cpu/speech", "build/speechcpp-cpu/bundle.json"])

    def test_onnx_runtime_and_openvr_ship_where_the_core_looks(self):
        # native/core/src/shipped_libraries.rs; 0.5.0-beta.4 shipped neither (issue #509).
        self.assertIn("onnxruntime/onnxruntime.dll", app_resources.required("windows"))
        self.assertIn("openvr/libopenvr_api_64.dll", app_resources.required("windows"))
        self.assertIn("onnxruntime/libonnxruntime.so", app_resources.required("linux"))
        self.assertIn("openvr/libopenvr_api_64.so", app_resources.required("linux"))
        core = (ROOT / "native/core/src/shipped_libraries.rs").read_text(encoding="utf-8")
        for name in ("onnxruntime/onnxruntime.dll", "onnxruntime/libonnxruntime.so",
                     "openvr/libopenvr_api_64.dll", "openvr/libopenvr_api_64.so"):
            self.assertIn(f'"{name}"', core)
        build = _build(self.base, "windows")
        (build / "onnxruntime/onnxruntime.dll").unlink()
        (build / "openvr/libopenvr_api_64.dll").unlink()
        absent = app_resources.stage(self.output, "windows", build, ROOT)
        self.assertEqual(absent, ["onnxruntime/onnxruntime.dll", "openvr/libopenvr_api_64.dll"])

    def test_a_package_without_the_readings_dictionary_is_incomplete(self):
        # 0.5.0 shipped without it, and messages had no readings (#924).
        for platform in ("windows", "linux"):
            self.assertIn("build/sudachi/system.dic", app_resources.required(platform))
            self.assertIn("build/sudachi/LEGAL", app_resources.required(platform))
        build = _build(self.base, "windows")
        (build / "sudachi/system.dic").unlink()
        self.assertEqual(app_resources.stage(self.output, "windows", build, ROOT), ["build/sudachi/system.dic"])

    def test_bundled_noto_sans_jp_font_is_excluded_by_default_and_staged_when_flagged(self):
        from unittest.mock import patch

        expected = (
            "fonts/NotoSansJP[wght].ttf",
            "licenses/noto-sans-jp/NOTICE.md",
            "licenses/noto-sans-jp/OFL.txt",
        )
        for platform in ("windows", "linux"):
            # Default (flag off): current Tauri releases omit the 9.15 MiB CPUI font and OFL notices.
            for rel in expected:
                self.assertNotIn(rel, app_resources.required(platform))
                self.assertIn(rel, app_resources.required(platform, include_cpui_fonts=True))

            build = _build(self.base / f"b_{platform}", platform)
            default_out = self.base / f"default_stage_{platform}"
            self.assertEqual(app_resources.stage(default_out, platform, build, ROOT), [])
            for rel in expected:
                self.assertFalse((default_out / rel).exists(), f"default {platform} should omit {rel}")
            with patch.dict("os.environ", {}, clear=False):
                self.assertEqual(
                    app_resources.main(["--platform", platform, "check", "--no-include-cpui-fonts", str(default_out)]),
                    0,
                )
                self.assertEqual(
                    app_resources.main(["--platform", platform, "check", "--include-cpui-fonts", str(default_out)]),
                    1,
                )

            # Flag on (explicit CLI / include_cpui_fonts=True): stages the exact 3 declared files.
            flagged_out = self.base / f"flagged_stage_{platform}"
            self.assertEqual(
                app_resources.stage(flagged_out, platform, build, ROOT, include_cpui_fonts=True),
                [],
            )
            for rel in expected:
                self.assertTrue((flagged_out / rel).is_file(), f"flagged {platform} must include {rel}")
            self.assertEqual(
                app_resources.main(["--platform", platform, "check", "--include-cpui-fonts", str(flagged_out)]),
                0,
            )
            # Flag-off check must reject a reused _internal that still contains CPUI font files.
            self.assertEqual(
                app_resources.main(["--platform", platform, "check", "--no-include-cpui-fonts", str(flagged_out)]),
                1,
            )

        # Environment variable ASTAROT_INCLUDE_CPUI_FONTS=1 enables staging; --no-include-cpui-fonts overrides.
        with patch.dict("os.environ", {app_resources.INCLUDE_CPUI_FONTS_ENV: "1"}, clear=False):
            self.assertTrue(app_resources.resolve_include_cpui_fonts(None))
            self.assertFalse(app_resources.resolve_include_cpui_fonts(False))
            env_out = self.base / "env_stage_windows"
            self.assertEqual(
                app_resources.main([
                    "--platform", "windows", "stage",
                    "--output", str(env_out),
                    "--build-dir", str(_build(self.base / "env_b", "windows")),
                ]),
                0,
            )
            for rel in expected:
                self.assertTrue((env_out / rel).is_file(), f"env-flagged staging must include {rel}")
            self.assertEqual(app_resources.main(["--platform", "windows", "check", str(env_out)]), 0)

    def test_cpui_font_staging_copies_only_declared_files_and_rejects_extras_or_missing(self):
        fake_root = self.base / "fake_repo"
        fake_root.mkdir(parents=True)
        (fake_root / "LICENSE").write_text("license", encoding="utf-8")
        (fake_root / "NOTICE.md").write_text("notice", encoding="utf-8")
        (fake_root / "distribution/nsis/licenses/nscurl").mkdir(parents=True)
        (fake_root / "distribution/nsis/licenses/nscurl/LICENSE.md").write_text("nscurl", encoding="utf-8")
        (fake_root / "fonts").mkdir(parents=True)
        (fake_root / "fonts/NotoSansJP[wght].ttf").write_bytes(b"ttf")
        (fake_root / "fonts/stray-extra.ttf").write_bytes(b"stray")
        (fake_root / "licenses/noto-sans-jp").mkdir(parents=True)
        (fake_root / "licenses/noto-sans-jp/NOTICE.md").write_text("notice", encoding="utf-8")
        (fake_root / "licenses/noto-sans-jp/OFL.txt").write_text("ofl", encoding="utf-8")
        (fake_root / "licenses/noto-sans-jp/stray-notes.txt").write_text("stray", encoding="utf-8")

        build = _build(self.base / "explicit_b", "windows")
        out = self.base / "explicit_out"
        self.assertEqual(app_resources.stage(out, "windows", build, fake_root, include_cpui_fonts=True), [])
        # Only the 3 explicitly declared files are copied; stray files in the source folders are skipped.
        self.assertTrue((out / "fonts/NotoSansJP[wght].ttf").is_file())
        self.assertTrue((out / "licenses/noto-sans-jp/NOTICE.md").is_file())
        self.assertTrue((out / "licenses/noto-sans-jp/OFL.txt").is_file())
        self.assertFalse((out / "fonts/stray-extra.ttf").exists())
        self.assertFalse((out / "licenses/noto-sans-jp/stray-notes.txt").exists())
        self.assertEqual(app_resources.unexpected(out, include_cpui_fonts=True), [])

        # Planting a stray file in `_internal/fonts` or `_internal/licenses/noto-sans-jp` is rejected
        # in both flag-on and flag-off check modes.
        stray = out / "fonts/stray-extra.ttf"
        stray.write_bytes(b"stray")
        self.assertEqual(app_resources.unexpected(out, include_cpui_fonts=True), ["fonts/stray-extra.ttf"])
        self.assertEqual(app_resources.main(["--platform", "windows", "check", "--include-cpui-fonts", str(out)]), 1)
        self.assertEqual(app_resources.main(["--platform", "windows", "check", "--no-include-cpui-fonts", str(out)]), 1)
        stray.unlink()

        # Missing any one of the 3 declared files fails staging & check.
        (fake_root / "licenses/noto-sans-jp/OFL.txt").unlink()
        out_missing = self.base / "explicit_missing"
        absent = app_resources.stage(out_missing, "windows", build, fake_root, include_cpui_fonts=True)
        self.assertEqual(absent, ["licenses/noto-sans-jp/OFL.txt"])
        self.assertEqual(app_resources.main(["--platform", "windows", "check", "--include-cpui-fonts", str(out_missing)]), 1)

    def test_windows_zip_packaging_respects_cpui_font_flag_without_cpui_binary(self):
        import importlib
        import types
        from unittest.mock import patch
        import zipfile

        tqdm_stub = types.ModuleType("tqdm")
        tqdm_stub.tqdm = lambda iterable, **_: iterable
        with patch.dict(sys.modules, {"tqdm": sys.modules.get("tqdm", tqdm_stub)}):
            zip_tool = importlib.import_module("zip")
            for include_fonts in (False, True):
                label = "flagged" if include_fonts else "default"
                stage_root = self.base / f"win_pkg_{label}"
                internal = stage_root / "_internal"
                self.assertEqual(
                    app_resources.stage(
                        internal,
                        "windows",
                        _build(self.base / f"wb_{label}", "windows"),
                        ROOT,
                        include_cpui_fonts=include_fonts,
                    ),
                    [],
                )
                fake_exe = stage_root / "astarot.exe"
                fake_exe.write_bytes(b"MZfake")
                fake_manifest = stage_root / "astarot.vrmanifest"
                fake_manifest.write_text("{}", encoding="utf-8")

                archive_path = self.base / f"ASTAROT_{label}.zip"
                zip_tool.zip_files_and_directory(
                    str(archive_path),
                    [str(fake_exe), str(fake_manifest)],
                    [str(internal)],
                )
                with zipfile.ZipFile(archive_path) as archive:
                    names = set(archive.namelist())
                for rel in (
                    "_internal/fonts/NotoSansJP[wght].ttf",
                    "_internal/licenses/noto-sans-jp/OFL.txt",
                    "_internal/licenses/noto-sans-jp/NOTICE.md",
                ):
                    if include_fonts:
                        self.assertIn(rel, names, f"{label} ZIP must include {rel}")
                    else:
                        self.assertNotIn(rel, names, f"{label} ZIP must omit {rel}")
                # ADR-020 D5: CPUI binary remains disconnected from release packages in both modes.
                self.assertFalse(any("astarot-app" in name for name in names))

    def test_a_missing_engine_is_reported(self):
        build = self.base / "build"
        build.mkdir()
        absent = app_resources.stage(self.output, "windows", build, ROOT)
        self.assertIn("build/speechcpp/speech.exe", absent)
        self.assertIn("build/astarot-rvc-worker.exe", absent)
        self.assertIn("build/astarot-voicevox-worker.exe", absent, "the packages ship the VOICEVOX worker (ADR-019)")
        self.assertEqual(app_resources.main(["--platform", "windows", "check", str(self.output)]), 1)


if __name__ == "__main__":
    unittest.main()
