"""The files that were in docs/voice-stack are not named by their old paths.

docs/voice-stack was sorted out in two steps on 2026-12-02. First the dated records, the design
proposals and two pinned data files left it, so that it kept only the current references. Then
the folder itself was renamed docs/internals. The old paths no longer exist, and GitHub does not
redirect the URL of a moved file. A tool or a test that reads an old path fails, and lychee stops
a Markdown link to one; but a path in text or in a comment, or a GitHub URL on the site, sends the
reader nowhere without any error. These lists keep the old paths from coming back, as
tools/adr_catalog.py does for the ADRs moved to docs/adr.

A new document for developers goes in docs/internals, a dated record in docs/records, a proposal in
docs/design. A file that mentions docs/voice-stack as history (where something was at the time)
goes in FOLDER_HISTORY with the reason.
"""
import posixpath
import re
import subprocess
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
OLD = "docs/voice-stack"
NEW = "docs/internals"
# File name in docs/voice-stack: the folder it moved to.
MOVED = {
    "architecture-evaluation-2026-10-27.md": "docs/records",
    "astarot-rename-inventory.md": "docs/records",
    "benchmarks.md": "docs/records",
    "inference-runtime-comparison.md": "docs/records",
    "local-translation-gpu-2026-11-18.md": "docs/records",
    "pipeline-latency-2026-11-18.md": "docs/records",
    "repository-rename.md": "docs/records",
    "rvc-base-artifacts.proposal.json": "docs/records",
    "rvc-execution-providers-2026-11-20.md": "docs/records",
    "rvc-low-latency-2026-11-20.md": "docs/records",
    "seed-vc-poc-artifacts.json": "docs/records",
    "single-package.md": "docs/records",
    "speaker-diarization-2026-11-13.md": "docs/records",
    "speechcpp-bundle-report.md": "docs/records",
    "translategemma.md": "docs/records",
    "translation-llm-runtime-plan.md": "docs/records",
    "web-translators-research.md": "docs/records",
    "windows-field-tests.md": "docs/records",
    "windows-pending-checks.md": "docs/records",
    "windows-voice-report.md": "docs/records",
    "quick-chat-design.md": "docs/design",
    "talk-ai-and-hexagram-polish-2026-11-29.md": "docs/design",
    "talk-ai-proxy-conversation-2026-11-30.md": "docs/design",
    "appimage-tools.json": "tools/appimage",
    "speechcpp-bundle-artifacts.json": "tools",
    # The current references stayed together; the folder was renamed.
    "appimage.md": NEW,
    "core-integration.md": NEW,
    "licensing.md": NEW,
    "linux-build-pipeline.md": NEW,
    "local-setup-linux.md": NEW,
    "local-setup-windows.md": NEW,
    "model-downloads.md": NEW,
    "pipeline-latency-tracking.md": NEW,
    "platform-constraints.md": NEW,
    "platform-verification.md": NEW,
    "project-rename.md": NEW,
    "publication-and-upstream.md": NEW,
    "release-candidates.md": NEW,
    "troubleshooting.md": NEW,
    "tts-quickstart-ja.md": NEW,
}
HISTORY = {"CHANGELOG.md"}
# Files that name the folder itself as history: where something was at the time.
FOLDER_HISTORY = {
    "tools/ref_gate/exceptions.yml": "identifies the former folder in the ADR relocation table",
    "CHANGELOG.md": "the release history",
    "docs/adr/README.md": "where the ADRs were until 2026-11-18, and the table of their old paths",
    "docs/adr/adr-001-external-speechcpp-and-voice-worker.md": "the migration note: the former decisions.md",
    "docs/adr/adr-002-output-and-lifetime.md": "the migration note: the former decisions.md",
    "docs/adr/adr-003-voice-conversion-selection-deferred.md": "the migration note: the former decisions.md",
    "docs/adr/adr-011-astarot-brand-and-multimodal-accessibility.md": "the path note: the paths changed on 2026-12-02",
    "docs/adr/adr-012-audio-ai-runtime-consolidation.md": "the migration note: where the ADR was written",
    "docs/adr/adr-013-secret-store.md": "the migration note: where the ADR was written",
    "docs/adr/adr-014-internal-identifier-migration.md": "the path note: the paths changed on 2026-12-02",
    "docs/adr/adr-019-voicevox-core-tts-runtime-exception.md": "the path note: the paths changed on 2026-12-02",
    "docs/records/astarot-rename-inventory.md": "the inventory of 2026-11-16, when the records were in the folder",
    "tools/adr_catalog.py": "keeps the ADRs away from their old place",
    "tests/devtools/test_adr_catalog.py": "the old places of the ADRs in its fixtures",
    "tests/devtools/test_moved_documents.py": "this test",
}

# "voice-stack/<moved name>" in any form: a path from the root, a relative path, a GitHub URL. The
# name ends where no other file name character follows (a sentence's full stop may).
NAMES = "|".join(re.escape(name) for name in sorted(MOVED, key=len, reverse=True))
OLD_PATH = re.compile(r"voice-stack/(" + NAMES + r")(?![A-Za-z0-9_-]|\.[A-Za-z0-9_-])")
# The folder in any form: "docs/voice-stack" (from the root, in a URL) or "../voice-stack/".
OLD_FOLDER = re.compile(r"docs/voice-stack(?![A-Za-z0-9_-])|(?<![A-Za-z0-9_.-])(?:\.\./)+voice-stack/")
# The target of an inline Markdown link.
LINK = re.compile(r"\]\(<?([^)\s>]+)")
SCHEME = re.compile(r"[A-Za-z][A-Za-z0-9+.-]*:")


def tracked():
    listing = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return [path for path in listing.decode("utf-8").split("\0") if path and (ROOT / path).is_file()]


def text_of(path):
    data = (ROOT / path).read_bytes()
    return None if b"\0" in data else data.decode("utf-8", errors="replace")


def new_place(name):
    return f"{MOVED[name]}/{name}"


class MovedDocumentsTest(unittest.TestCase):
    def test_each_file_is_in_its_new_folder_and_gone_from_the_old_one(self):
        for name in MOVED:
            with self.subTest(name=name):
                self.assertTrue((ROOT / new_place(name)).is_file(), f"{new_place(name)} is not a file")
                self.assertFalse((ROOT / OLD / name).exists(), f"{OLD}/{name} is back")

    def test_the_old_folder_holds_no_file(self):
        self.assertEqual([], [path for path in tracked() if path.startswith(OLD + "/")],
                         f"{OLD} was renamed {NEW}; put a new file there, in docs/records or in docs/design")

    def test_no_file_names_an_old_path(self):
        found = []
        for path in tracked():
            text = None if path in HISTORY else text_of(path)
            for number, line in enumerate((text or "").splitlines(), 1):
                for match in OLD_PATH.finditer(line):
                    found.append(f"{path}:{number}: {match.group(0)} moved to {new_place(match.group(1))}")
        self.assertEqual([], found)

    def test_no_file_names_the_old_folder_but_as_history(self):
        found = []
        for path in tracked():
            text = None if path in FOLDER_HISTORY else text_of(path)
            for number, line in enumerate((text or "").splitlines(), 1):
                for match in OLD_FOLDER.finditer(line):
                    found.append(f"{path}:{number}: {match.group(0)} is now {NEW}")
        self.assertEqual([], found)

    def test_no_link_in_docs_internals_leads_to_a_file_that_moved_elsewhere(self):
        # A link by file name alone, written when both files were in docs/voice-stack.
        found = []
        for path in tracked():
            if posixpath.dirname(path) != NEW or not path.endswith(".md"):
                continue
            for number, line in enumerate(text_of(path).splitlines(), 1):
                for target in LINK.findall(line):
                    if SCHEME.match(target) or target.startswith(("#", "/")):
                        continue
                    resolved = posixpath.normpath(posixpath.join(NEW, target.split("#", 1)[0]))
                    name = posixpath.basename(resolved)
                    if posixpath.dirname(resolved) == NEW and MOVED.get(name, NEW) != NEW:
                        found.append(f"{path}:{number}: {target} moved to {new_place(name)}")
        self.assertEqual([], found)


if __name__ == "__main__":
    unittest.main()
