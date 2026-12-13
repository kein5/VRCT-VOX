"""Each contract of docs/spec/contracts.md is named by a test that checks it.

The Checked by column of contracts.md names, for each contract, the tests that check it, and
test_spec_named_tests.py checks that those files and names exist. But the tests did not say which
contract they keep: a test could be changed or deleted with no sign that a contract lost its
check.

A test that checks a contract names it in a comment just above it:

    // CT-21 (docs/spec/contracts.md): a stop cuts speech and its queue and keeps TTS on.

This checks that each contract in the English version of contracts.md is named in a test file,
unless its Checked by column says Manual and nothing else. A test file is a file under a tests/
folder, a tests.rs or *_tests.rs, a *.test.* or *.spec.* file, a test_*.py, or the part of a Rust
file after its first #[cfg(test)]. test_cited_ids.py checks the other way, that each ID a comment
cites is in contracts.md. Whether the test named really checks the contract is for review.
"""
import re
import subprocess
import unittest
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[2]
CONTRACTS = "docs/spec/contracts.md"
# This file names contracts in its own tests.
SELF = Path(__file__).resolve().relative_to(ROOT).as_posix()

ROW = re.compile(r"^\| (CT-\d{2}) \|")
CITED = re.compile(r"\bCT-\d{2}\b")
CELL_SPLIT = re.compile(r"(?<!\\)\|")
JAPANESE_VERSION = re.compile(r"\n---\n+# [^\n]*（日本語版）")
TEST_FILE = re.compile(r"^(?:tests\.rs|.+_tests\.rs|.+\.(?:test|spec)\.[cm]?[jt]sx?|test_.+\.py)$")
MANUAL = "Manual"


def contracts(text):
    """{ID: its Checked by cell} for each row of the English version."""
    match = JAPANESE_VERSION.search(text)
    english = text[: match.start()] if match else text
    found = {}
    for line in english.splitlines():
        if ROW.match(line):
            cells = [cell.strip() for cell in CELL_SPLIT.split(line.strip()[1:-1])]
            found[cells[0]] = cells[-1]
    return found


def test_part(name, text):
    """The part of a file that holds tests: all of a test file, the part of another Rust file
    after its first #[cfg(test)], and nothing of any other file."""
    path = PurePosixPath(name)
    if "tests" in path.parts[:-1] or TEST_FILE.match(path.name):
        return text
    if path.suffix == ".rs" and "#[cfg(test)]" in text:
        return text[text.index("#[cfg(test)]"):]
    return ""


def tracked_files():
    output = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    return [name for name in output.decode("utf-8").split("\0") if name]


def named_by_tests():
    named = set()
    for name in tracked_files():
        if name == SELF or not name.endswith((".rs", ".py", ".ts", ".tsx", ".js", ".mjs")):
            continue
        try:
            text = (ROOT / name).read_text(encoding="utf-8")
        except (UnicodeDecodeError, FileNotFoundError, IsADirectoryError):
            continue
        named.update(CITED.findall(test_part(name, text)))
    return named


class ContractTestsTests(unittest.TestCase):
    def test_every_contract_is_named_by_a_test(self):
        rows = contracts((ROOT / CONTRACTS).read_text(encoding="utf-8"))
        self.assertTrue(rows, f"no contracts found in {CONTRACTS}")
        named = named_by_tests()
        missing = sorted(identifier for identifier, checked_by in rows.items()
                         if checked_by != MANUAL and identifier not in named)
        self.assertEqual(missing, [], "add a comment naming the contract above a test that checks it, "
                                      "or write Manual in its Checked by column if no test can")

    def test_the_english_version_alone_lists_the_contracts(self):
        text = ("| ID | Contract | Basis | Checked by |\n|---|---|---|---|\n"
                "| CT-01 | One | Basis | `a.rs` |\n| CT-02 | Two \\| more | Basis | Manual |\n"
                "\n---\n\n# 契約（日本語版）\n\n| CT-03 | 三 | 根拠 | 手動 |\n")
        self.assertEqual(contracts(text), {"CT-01": "`a.rs`", "CT-02": MANUAL})

    def test_only_the_tests_of_a_file_count(self):
        cited = "// CT-01: checked here.\n"
        for name in ("native/core/tests/voice.rs", "native/audio-routing/src/voice_route/tests.rs",
                     "native/ops/src/downloads/manager_tests.rs", "src-ui/logics/a.test.ts",
                     "tests/integration/autoSave.spec.ts", "tools/text-gates/src/tests.rs",
                     "tests/voice/test_ocr_distribution.py"):
            with self.subTest(name=name):
                self.assertEqual(CITED.findall(test_part(name, cited)), ["CT-01"])
        source = "// CT-02: the code.\nfn a() {}\n#[cfg(test)]\nmod tests {\n    // CT-03: its test.\n}\n"
        self.assertEqual(CITED.findall(test_part("native/talk-ai/src/proxy/trust.rs", source)), ["CT-03"])
        for name in ("native/core/src/log.rs", "src-ui/logics/a.ts", "tools/dev.py", "docs/spec/contracts.md"):
            with self.subTest(name=name):
                self.assertEqual(test_part(name, cited), "")


if __name__ == "__main__":
    unittest.main()
