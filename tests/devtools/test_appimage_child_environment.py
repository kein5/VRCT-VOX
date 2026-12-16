"""Every program the app starts gets the host's environment back under the AppImage (#924, item 22).

`tools/appimage/AppRun` points `LD_LIBRARY_PATH`, `PATH` and the GTK and WebKit variables at the
AppImage's own libraries for the GUI, and keeps the host's values beside them. A program the app
starts (speech.cpp, the RVC worker, the audio helpers, the clipboard tools, `xdg-open`) is not part
of the GUI: started with the GUI's values, it may load the AppImage's libraries first and fail. The
places that start one give it the host's values back (`astarot_app_identity::appimage`), and only a
real AppImage shows a place that does not.

This reads the app's Rust sources (`native/*/src`, without their tests) without
building them. Every file that makes a `Command` must be one of the places listed here, and each must
still give the program the host's environment the way the list says. A new place that starts a
program fails here until it does the same and is added.
"""
from pathlib import Path
import re
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]

# The places that start a program, and what in each gives it the host's environment.
SITES = {
    "native/adapters/src/clipboard/copy.rs": "appimage::restore_host_environment(",
    # Every command of the audio helpers comes from `ProcessEnv`, whose default is the host's.
    "native/audio-routing/src/process.rs": "appimage::host_environment(",
    # The CPUI app starting itself again for a setting that applies from the next start.
    "native/app/src/restart.rs": "appimage::restore_host_environment(",
    "native/ui/src/settings/avatar.rs": "appimage::restore_host_environment(",
    "native/core/src/controller/services.rs": "appimage::restore_host_environment(",
    "native/core/src/controller/files.rs": "appimage::restore_host_environment(",
    "native/core/src/gpu_memory/linux.rs": "appimage::restore_host_environment(",
    "native/ops/src/downloads/hardware.rs": "appimage::restore_host_environment(",
    # The CPUI app's links, handed to `xdg-open` or `gio`.
    "native/platform/src/opener.rs": "appimage::restore_host_environment(",
    "native/platform/src/portal/screencast.rs": "appimage::restore_host_environment(",
    # speech.cpp's and llama.cpp's servers and their listings: `astarot-server-runner`'s `command`,
    # which `astarot-speech-server` and `astarot-llama-server` both use (#1478).
    "native/server-runner/src/start.rs": "appimage::restore_host_environment(",
    # In-app VOICEVOX's worker (ADR-019), measuring and reading aloud.
    "native/tts/src/in_app_voicevox.rs": "appimage::restore_host_environment(",
    "native/voice-conversion/src/runtime.rs": "appimage::restore_host_environment(",
    "native/voice-conversion/src/worker.rs": "appimage::restore_host_environment(",
}

COMMAND = re.compile(r"\bCommand::new\(")
# The test module at the end of a file: `#[cfg(test)]` (or a `cfg` with `test` in it, such as
# `#[cfg(all(test, unix))]`) and then `mod <name> {`.
TEST_MODULE = re.compile(r"^#\[cfg\([^\]\n]*\btest\b[^\]\n]*\)\]\s*\n\s*mod\s+\w+\s*\{", re.MULTILINE)


def production(text):
    """The part of a source file that is built into the app: what comes before its test module."""
    found = TEST_MODULE.search(text)
    return text[:found.start()] if found else text


def is_test_file(path):
    """A file of tests kept under src (`mod tests;` beside the code)."""
    return path.name == "tests.rs" or path.name.endswith("_tests.rs") or "tests" in path.parts[:-1]


def starting_files(root):
    """The source files outside the tests that make a `Command`, relative to `root`."""
    found = []
    folders = sorted(root.glob("native/*/src"))
    for folder in folders:
        for path in sorted(folder.rglob("*.rs")):
            relative = path.relative_to(root)
            if is_test_file(relative):
                continue
            if COMMAND.search(production(path.read_text(encoding="utf-8"))):
                found.append(relative.as_posix())
    return found


def problems(root, sites):
    """Places that start a program without the listed way to the host's environment."""
    found = []
    starting = starting_files(root)
    for name in starting:
        if name not in sites:
            found.append(f"{name}: starts a program; give it the host's environment and list it here")
    for name, needed in sorted(sites.items()):
        path = root / name
        if not path.is_file():
            found.append(f"{name}: listed but gone")
        elif name not in starting:
            found.append(f"{name}: listed but starts no program")
        elif needed not in production(path.read_text(encoding="utf-8")):
            found.append(f"{name}: no {needed.rstrip('(')}")
    return found


class ChildEnvironmentTests(unittest.TestCase):
    def test_every_place_that_starts_a_program_gives_it_the_host_s_environment(self):
        self.assertEqual(problems(ROOT, SITES), [])

    def test_a_new_place_or_a_lost_restore_is_found(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name, text in {
                "native/kept/src/lib.rs": "fn run() { let mut c = Command::new(\"x\"); appimage::restore_host_environment(&mut c); }\n",
                "native/lost/src/lib.rs": "fn run() { Command::new(\"x\").status(); }\n",
                "native/new/src/run.rs": "fn run() { std::process::Command::new(\"x\").status(); }\n",
                # Only its tests start a program.
                "native/quiet/src/lib.rs": "fn plain() {}\n\n#[cfg(test)]\nmod tests {\n    fn t() { Command::new(\"x\"); }\n}\n",
                "native/quiet/src/unix.rs": "fn plain() {}\n\n#[cfg(all(test, unix))]\nmod tests {\n    fn t() { Command::new(\"x\"); }\n}\n",
                "native/quiet/src/part/tests.rs": "fn t() { Command::new(\"x\"); }\n",
            }.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text, encoding="utf-8")
            sites = {
                "native/kept/src/lib.rs": "appimage::restore_host_environment(",
                "native/lost/src/lib.rs": "appimage::restore_host_environment(",
                "native/quiet/src/lib.rs": "appimage::restore_host_environment(",
                "native/gone/src/lib.rs": "appimage::restore_host_environment(",
            }
            self.assertEqual(problems(root, sites), [
                "native/new/src/run.rs: starts a program; give it the host's environment and list it here",
                "native/gone/src/lib.rs: listed but gone",
                "native/lost/src/lib.rs: no appimage::restore_host_environment",
                "native/quiet/src/lib.rs: listed but starts no program",
            ])


if __name__ == "__main__":
    unittest.main()
