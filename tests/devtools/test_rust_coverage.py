"""tools/rust_coverage.py: the table it reports (decision 1 of #871: numbers, not a threshold), the
profiles it leaves out of a crate's report when llvm-profdata cannot read them, and the figures
without the lines of tools/rust_coverage_exclusions.toml."""
import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import rust_coverage as subject  # noqa: E402
import rust_coverage_ledger as ledger  # noqa: E402


def measured(lines, functions, regions, failed=False, profiles=(0, 0)):
    part = lambda covered, count: {"covered": covered, "count": count}  # noqa: E731
    return {"totals": {"lines": part(*lines), "functions": part(*functions), "regions": part(*regions)}, "tests_failed": failed,
            "profiles": profiles[1], "unreadable_profiles": profiles[0]}


class RustCoverageTableTests(unittest.TestCase):
    def test_each_crate_and_the_total_of_those_measured(self):
        text = subject.table({
            "native/ops": measured((90, 100), (9, 10), (45, 50)),
            "native/tts": measured((30, 100), (1, 10), (5, 50), failed=True),
            "native/audio-routing": {"error": "not measured (build or run failed)"},
        })
        rows = [line for line in text.splitlines() if line.startswith("| `") or line.startswith("| Total")]
        self.assertEqual(rows, [
            "| `ops` | 90.0% | 90.0% | 90.0% | 10 |  |",
            "| `tts` | 30.0% | 10.0% | 10.0% | 70 | a test failed |",
            "| `audio-routing` | — | — | — | — | not measured (build or run failed) |",
            "| Total | 60.0% | 50.0% | 50.0% | 80 | |",
        ])

    def test_left_out_profiles_are_noted_with_the_crates_numbers(self):
        text = subject.table({
            "native/core": measured((90, 100), (9, 10), (45, 50), profiles=(1, 195)),
            "native/tts": measured((30, 100), (1, 10), (5, 50), failed=True, profiles=(2, 9)),
            "native/ops": {"error": "not measured (none of 3 profiles readable)"},
        })
        rows = [line for line in text.splitlines() if line.startswith("| `")]
        self.assertEqual(rows, [
            "| `core` | 90.0% | 90.0% | 90.0% | 10 | 1 of 195 profiles unreadable, left out |",
            "| `tts` | 30.0% | 10.0% | 10.0% | 70 | a test failed; 2 of 9 profiles unreadable, left out |",
            "| `ops` | — | — | — | — | not measured (none of 3 profiles readable) |",
        ])

    def test_a_crate_without_code_counts_as_no_percentage(self):
        self.assertEqual(subject.percent({"covered": 0, "count": 0}), "—")

    def test_aggregate_sums_measured_crates_only(self):
        total = subject.aggregate({
            "native/ops": measured((90, 100), (9, 10), (45, 50)),
            "native/audio-routing": {"error": "not measured (build or run failed)"},
            "native/tts": measured((30, 100), (1, 10), (5, 50)),
        })
        self.assertEqual(total["lines"], {"covered": 120, "count": 200})

    def test_every_crate_of_the_development_cli_is_measured(self):
        # The same list check --scope rust tests, with the two crates CI added for #871.
        self.assertIn("native/ocr-runtime", subject.NATIVE_CRATES)
        self.assertIn("native/rvc-runtime", subject.NATIVE_CRATES)
        for crate in subject.NATIVE_CRATES:
            self.assertTrue((ROOT / crate / "Cargo.toml").is_file(), crate)


class RustCoverageProfileTests(unittest.TestCase):
    """measure() with cargo, cargo-llvm-cov and llvm-profdata stood in for."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.target, self.out = Path(folder.name) / "llvm-cov-target", Path(folder.name) / "out"
        self.target.mkdir()
        self.out.mkdir()
        self.where = {"target": self.target, "profdata": self.target / "astarot.profdata", "package": "astarot-ops"}
        self.calls = []
        self.full_report_fails = False

    def measure(self, written, test_exit=0):
        """Runs measure() on native/ops: the tests write `written` (name -> readable), the report
        sees what is left. An earlier run's profile and merge are there before."""
        (self.target / "earlier-1-2_0.profraw").write_bytes(b"x")
        self.where["profdata"].write_bytes(b"x")

        def cargo(*args):
            self.calls.append(args)
            if args[:1] == ("clean",):
                return subprocess.CompletedProcess(args, 0, "", "")
            if args[:2] == ("llvm-cov", "report"):
                if self.full_report_fails and "--summary-only" not in args:
                    return subprocess.CompletedProcess(args, 1, "", "error: out of memory")
                left = sorted(path.name for path in self.target.glob("*.profraw"))
                self.reported = left
                totals = {kind: {"covered": 9, "count": 10} for kind in subject.KINDS}
                Path(args[args.index("--output-path") + 1]).write_text(json.dumps({"data": [{"totals": totals}]}), encoding="utf-8")
                return subprocess.CompletedProcess(args, 0, "", "")
            # The tests: the earlier profile and merge are gone by now.
            self.assertEqual(sorted(path.name for path in self.target.iterdir()), [])
            for name in written:
                (self.target / name).write_bytes(b"profile")
            return subprocess.CompletedProcess(args, test_exit, "test result: ok.", "")

        def readable(_profdata, path):
            return written[path.name]

        with patch.object(subject, "layout", return_value=self.where), patch.object(subject, "cargo", side_effect=cargo), \
                patch.object(subject, "llvm_profdata", return_value="llvm-profdata"), patch.object(subject, "readable", side_effect=readable):
            return subject.measure("native/ops", self.out)

    def test_an_unreadable_profile_is_left_out_and_counted(self):
        result = self.measure({"a-1-7_0.profraw": True, "a-2-9_0.profraw": False, "a-3-7_0.profraw": True})
        self.assertEqual((result["profiles"], result["unreadable_profiles"]), (3, 1))
        self.assertEqual(result["totals"]["lines"], {"covered": 9, "count": 10})
        self.assertEqual(self.reported, ["a-1-7_0.profraw", "a-3-7_0.profraw"])

    def test_the_crate_is_not_measured_only_when_no_profile_is_readable(self):
        result = self.measure({"a-1-7_0.profraw": False, "a-2-9_0.profraw": False})
        self.assertEqual(result, {"error": "not measured (none of 2 profiles readable)"})
        self.assertFalse([call for call in self.calls if call[:2] == ("llvm-cov", "report")])

    def test_the_tests_and_the_report_are_two_steps_after_cargo_llvm_covs_clean(self):
        self.measure({"a-1-7_0.profraw": True})
        self.assertEqual([call[:2] for call in self.calls], [("clean", "--package"), ("llvm-cov", "--locked"), ("llvm-cov", "report")])
        self.assertIn("--no-report", self.calls[1])
        self.assertIn("--ignore-run-fail", self.calls[1])
        self.assertIn("astarot-ops", self.calls[0])

    def test_a_failed_build_is_not_measured(self):
        self.assertEqual(self.measure({}, test_exit=101), {"error": "not measured (build or run failed)"})

    def test_only_a_crate_with_ledger_entries_asks_for_the_functions(self):
        self.measure({"a-1-7_0.profraw": True})
        self.assertIn("--summary-only", self.calls[-1])
        self.calls.clear()
        entry = ledger.Entry(1, 1, "native/ops", "src/lib.rs", ("f",), ((3, 3),), "0" * 12, "guard", "r")
        with patch.object(subject, "without_ledger", return_value={"lines": "x"}) as applied:
            result = self.run_measure_with({"a-1-7_0.profraw": True}, [entry])
        self.assertNotIn("--summary-only", self.calls[-1])
        self.assertIn("--json", self.calls[-1])
        self.assertEqual(result["ledger"], {"lines": "x"})
        self.assertEqual(applied.call_args.args[0], [entry])

    def test_a_failed_full_report_falls_back_to_the_summary(self):
        self.full_report_fails = True
        entry = ledger.Entry(1, 1, "native/ops", "src/lib.rs", ("f",), ((3, 3),), "0" * 12, "guard", "r")
        result = self.run_measure_with({"a-1-7_0.profraw": True}, [entry])
        self.assertEqual(result["totals"]["lines"], {"covered": 9, "count": 10})
        self.assertIn("--summary-only", self.calls[-1])
        self.assertEqual(result["ledger"]["lines"], {"covered": 9, "count": 10})
        self.assertEqual(result["ledger"]["not_applied"], [{"entry": entry.where(), "why": "the full report failed (report failed)"}])

    def test_a_failure_while_leaving_lines_out_keeps_the_usual_figures(self):
        entry = ledger.Entry(1, 1, "native/ops", "src/lib.rs", ("f",), ((3, 3),), "0" * 12, "guard", "r")
        with patch.object(subject, "without_ledger", side_effect=KeyError("regions")):
            result = self.run_measure_with({"a-1-7_0.profraw": True}, [entry])
        self.assertEqual(result["totals"]["lines"], {"covered": 9, "count": 10})
        self.assertEqual(result["ledger"]["left_out"]["lines"], 0)
        self.assertEqual(result["ledger"]["not_applied"][0]["why"], "the figures without them failed: KeyError: 'regions'")

    def run_measure_with(self, written, entries):
        original = subject.measure
        with patch.object(subject, "measure", lambda crate, out: original(crate, out, entries)):
            return self.measure(written)


def entry(number, file, lines, kind="unreachable"):
    return ledger.Entry(number, number * 10, "native/ocr-runtime", file, ("f",), lines, "0" * 12, kind, "reason")


def code(start, end, count):
    return [*start, *end, count, 0, 0, 0]


class RustCoverageLedgerTests(unittest.TestCase):
    """The figures without the ledger's lines, from a report with the functions' regions."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        patcher = patch.object(ledger, "ROOT", self.root)
        patcher.start()
        self.addCleanup(patcher.stop)

    def report(self, files):
        """A report of `files` (name -> (functions' regions, llvm-cov's [count, covered]))."""
        base = self.root / "native/ocr-runtime"
        return {"files": [{"filename": str(base / name), "summary": {"lines": {"count": summary[0], "covered": summary[1]}}}
                          for name, (_, summary) in files.items()],
                "functions": [{"filenames": [str(base / name)], "regions": regions}
                              for name, (functions, _) in files.items() for regions in functions]}

    def test_left_out_and_not_found_lines_leave_the_figure_each_counted_apart(self):
        # a.rs: lines 1-4 ran, 5-6 did not (llvm-cov: 6 lines, 4 run); b.rs: lines 1-3, none run.
        data = self.report({
            "src/a.rs": ([[code((1, 1), (6, 2), 1), code((4, 10), (6, 2), 0)]], [6, 4]),
            "src/b.rs": ([[code((1, 1), (3, 2), 0)]], [3, 0]),
        })
        entries = [entry(1, "src/a.rs", ((5, 5),)), entry(2, "src/a.rs", ((6, 6),), kind="not-found"),
                   entry(3, "src/b.rs", ((1, 2),), kind="model")]
        result = subject.without_ledger(entries, data, {"covered": 104, "count": 120})
        self.assertEqual(result["lines"], {"covered": 104, "count": 116})
        self.assertEqual(result["left_out"], {"entries": 2, "lines": 3, "ran": 0})
        self.assertEqual(result["not_found"], {"entries": 1, "lines": 1, "ran": 0})
        self.assertEqual((result["not_applied"], result["ran"]), ([], []))

    def test_a_left_out_line_that_ran_is_listed(self):
        data = self.report({"src/a.rs": ([[code((1, 1), (6, 2), 1), code((4, 10), (6, 2), 0)]], [6, 4])})
        result = subject.without_ledger([entry(1, "src/a.rs", ((2, 3),))], data, {"covered": 4, "count": 6})
        self.assertEqual(result["lines"], {"covered": 2, "count": 4})
        self.assertEqual(result["left_out"], {"entries": 1, "lines": 2, "ran": 2})
        self.assertEqual(result["ran"], [{"entry": "entry 1 (native/ocr-runtime/src/a.rs, f, lines 2-3)", "lines": "2, 3"}])

    def test_entries_are_not_applied_where_the_count_differs_from_llvm_covs(self):
        data = self.report({"src/a.rs": ([[code((1, 1), (6, 2), 1)]], [7, 6])})
        entries = [entry(1, "src/a.rs", ((2, 2),)), entry(2, "src/gone.rs", ((2, 2),))]
        result = subject.without_ledger(entries, data, {"covered": 6, "count": 7})
        self.assertEqual(result["lines"], {"covered": 6, "count": 7})
        self.assertEqual(result["left_out"], {"entries": 0, "lines": 0, "ran": 0})
        self.assertEqual(result["not_applied"], [
            {"entry": "entry 1 (native/ocr-runtime/src/a.rs, f, lines 2)",
             "why": "its file's lines could not be counted as llvm-cov counts them (6 lines, llvm-cov 7)"},
            {"entry": "entry 2 (native/ocr-runtime/src/gone.rs, f, lines 2)", "why": "the report has no lines of this file"},
        ])


class RustCoverageLedgerSectionTests(unittest.TestCase):
    def results(self):
        ocr = measured((900, 1000), (9, 10), (45, 50))
        ocr["ledger"] = {"lines": {"covered": 900, "count": 960}, "left_out": {"entries": 4, "lines": 40, "ran": 0},
                         "not_found": {"entries": 1, "lines": 2, "ran": 0}, "not_applied": [],
                         "ran": [{"entry": "entry 3 (native/ocr-runtime/src/a.rs, f, lines 7)", "lines": "7"}]}
        return {"native/ocr-runtime": ocr, "native/ops": measured((90, 100), (9, 10), (45, 50)),
                "native/tts": {"error": "not measured (build or run failed)"}}

    def test_a_row_for_each_crate_with_entries_and_the_total_of_every_measured_crate(self):
        stale = ledger.Stale(entry(9, "src/b.rs", ((4, 4),)), "the lines moved: the same text is now at lines = \"5\"")
        state = {"entries": [entry(3, "src/a.rs", ((7, 7),)), stale.entry], "error": None, "stale": [stale]}
        text = subject.ledger_section(self.results(), state)
        rows = [line for line in text.splitlines() if line.startswith("| `") or line.startswith("| Total")]
        self.assertEqual(rows, [
            "| `ocr-runtime` | 93.8% | 60 | 40 lines, 4 entries | 2 lines, 1 entry | 1 entry not applied (below); left-out lines of 1 entry ran (below) |",
            "| Total | 93.4% | 70 | 40 lines, 4 entries | 2 lines, 1 entry | |",
        ])
        self.assertIn('- entry 9 (native/ocr-runtime/src/b.rs, f, lines 4): the lines moved: the same text is now at lines = "5"', text)
        self.assertIn("- entry 3 (native/ocr-runtime/src/a.rs, f, lines 7): lines 7", text)
        self.assertIn('"not-found" are left out too but counted in a column of their own', text)
        self.assertIn("| Not-found, left out too |", text)

    def test_the_main_table_is_unchanged_by_the_ledger(self):
        results = self.results()
        bare = {crate: {key: value for key, value in result.items() if key != "ledger"} for crate, result in results.items()}
        self.assertEqual(subject.table(results), subject.table(bare))
        self.assertEqual(subject.aggregate(results), subject.aggregate(bare))

    def test_an_unreadable_ledger_leaves_no_line_out(self):
        text = subject.ledger_section(self.results(), {"entries": [], "error": "tools/rust_coverage_exclusions.toml is missing", "stale": []})
        self.assertIn("The ledger cannot be read, so no line is left out: tools/rust_coverage_exclusions.toml is missing", text)
        self.assertNotIn("| Total", text)

    def test_the_reason_a_ledger_cannot_be_read_stays_on_its_line(self):
        text = subject.ledger_section(self.results(), {"entries": [], "error": "unknown key\n::error::x", "stale": []})
        self.assertIn("no line is left out: unknown key\\x0a::error::x\n", text)
        self.assertNotIn("\n::error::", text)

    def test_no_entry_for_the_crates_measured(self):
        text = subject.ledger_section({"native/ops": measured((90, 100), (9, 10), (45, 50))},
                                      {"entries": [entry(1, "src/a.rs", ((7, 7),))], "error": None, "stale": []})
        self.assertIn("The ledger has no entry for the crates measured here.", text)


class RustCoverageLedgerCommandTests(unittest.TestCase):
    """`--check-ledger`, and a measurement whatever state the ledger is in."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.ledger = Path(folder.name) / "ledger.toml"
        self.environment = {name: value for name, value in os.environ.items() if name != "GITHUB_ACTIONS"}

    def call(self, *args, environment=None):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(io.StringIO()), \
                patch.dict(os.environ, environment or self.environment, clear=True):
            code = subject.main([*args, "--ledger", str(self.ledger)])
        return code, output.getvalue()

    def test_a_broken_ledger_fails_the_check(self):
        self.ledger.write_text("[[exclusions]]\ncrate = \"native/ocr-runtime\"\n", encoding="utf-8")
        code, output = self.call("--check-ledger")
        self.assertEqual(code, 1)
        self.assertIn(":1: error: entry 1: `file` must be a non-empty string", output)
        self.assertIn("error(s) in", output)

    def test_a_missing_ledger_fails_the_check(self):
        code, output = self.call("--check-ledger")
        self.assertEqual(code, 1)
        self.assertIn("is missing", output)

    def test_a_stale_entry_only_warns_and_github_shows_it(self):
        stale = ledger.Stale(entry(1, "src/a.rs", ((7, 7),)), "the text of the lines changed")
        with patch.object(ledger, "load", return_value=[stale.entry]), patch.object(ledger, "stale", return_value=[stale]):
            code, output = self.call("--check-ledger", environment={**self.environment, "GITHUB_ACTIONS": "true"})
        self.assertEqual(code, 0)
        self.assertIn(":10: warning: entry 1 (native/ocr-runtime/src/a.rs, f, lines 7) does not match the source", output)
        self.assertRegex(output, r"(?m)^::warning file=.*ledger\.toml,line=10::entry 1 ")
        self.assertIn("1 of 1 entries do not match the sources (warnings)", output)

    def test_the_plain_line_shows_a_line_break_escaped(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), patch.dict(os.environ, self.environment, clear=True):
            subject.annotate("warning", self.ledger, 3, "one\n::error::two")
        self.assertEqual(output.getvalue().splitlines(), [f"{self.ledger}:3: warning: one\\x0a::error::two"])

    def test_the_ledgers_path_is_escaped_in_the_annotation(self):
        # The name as a linked ledger could give it; no file is made (Windows refuses such names).
        output = io.StringIO()
        with contextlib.redirect_stdout(output), patch.dict(os.environ, {**self.environment, "GITHUB_ACTIONS": "true"}, clear=True), \
                patch.object(ledger, "relative", return_value="tools/a,b:c\n::error::d.toml"):
            subject.annotate("warning", self.ledger, 3, "stale")
        self.assertEqual(output.getvalue().splitlines(), [
            "tools/a,b:c\\x0a::error::d.toml:3: warning: stale",
            "::warning file=tools/a%2Cb%3Ac\\x0a%3A%3Aerror%3A%3Ad.toml,line=3::stale",
        ])

    def test_an_unreadable_report_file_is_not_measured(self):
        folder = Path(self.ledger.parent)
        with patch.object(subject, "cargo", return_value=subprocess.CompletedProcess([], 0, "", "")), \
                patch.object(Path, "read_text", side_effect=PermissionError("denied")):
            (folder / "report.json").touch()
            self.assertEqual(subject.report(folder / "Cargo.toml", folder / "report.json", full=True), "not measured (unreadable report)")

    def test_a_failure_while_checking_the_ledger_still_measures(self):
        good = entry(1, "src/a.rs", ((7, 7),))
        with patch.object(ledger, "load", return_value=[good]), patch.object(ledger, "stale", side_effect=RecursionError("deep")), \
                patch.object(subject, "measure", return_value=measured((9, 10), (1, 1), (1, 1))) as measure:
            code, output = self.call("--crate", "native/ocr-runtime")
        self.assertEqual(code, 0)
        self.assertEqual(measure.call_args.args[2], [])
        self.assertIn("| `ocr-runtime` | 90.0% |", output)
        self.assertIn("The ledger cannot be read, so no line is left out: reading or checking it failed: RecursionError: deep", output)

    def test_the_footer_of_a_broken_ledger_escapes_its_path(self):
        self.ledger.write_text("not toml =", encoding="utf-8")
        with patch.object(ledger, "relative", return_value="tools/x\n::error::y.toml"):
            code, output = self.call("--check-ledger")
        self.assertEqual(code, 1)
        self.assertIn("error(s) in tools/x\\x0a::error::y.toml", output)
        self.assertNotIn("\n::error::", output)

    def test_the_measurement_goes_on_without_a_ledger(self):
        out = Path(self.ledger.parent) / "raw.json"
        with patch.object(subject, "measure", return_value=measured((9, 10), (1, 1), (1, 1))) as measure:
            code, output = self.call("--crate", "native/ops", "--json", str(out))
        self.assertEqual(code, 0)
        self.assertEqual(measure.call_args.args[2], [])
        self.assertIn("| `ops` | 90.0% |", output)
        self.assertIn("The ledger cannot be read, so no line is left out", output)
        payload = json.loads(out.read_text(encoding="utf-8"))
        self.assertEqual(payload["total"]["lines"], {"covered": 9, "count": 10})
        self.assertIn("is missing", payload["ledger"]["error"])
        self.assertEqual(payload["ledger"]["total"]["lines"], {"covered": 9, "count": 10})

    def test_only_the_measured_crates_entries_are_checked_against_the_sources(self):
        ops = ledger.Entry(1, 10, "native/ops", "src/a.rs", ("f",), ((7, 7),), "0" * 12, "guard", "r")
        ocr = entry(2, "src/b.rs", ((4, 4),))
        with patch.object(ledger, "load", return_value=[ops, ocr]), patch.object(ledger, "stale", return_value=[]) as stale, \
                patch.object(subject, "measure", return_value=measured((9, 10), (1, 1), (1, 1))):
            self.call("--crate", "native/ops")
        self.assertEqual(stale.call_args.args[0], [ops])

    def test_a_crate_ci_does_not_measure_has_its_entries_left_out_too(self):
        # tools/text-gates is measured only with --crate. Its entries are checked against the sources as
        # any crate of the workspace is, and the ones that match reach its measurement.
        self.assertNotIn("tools/text-gates", subject.NATIVE_CRATES)
        gates = ledger.Entry(1, 10, "tools/text-gates", "src/a.rs", ("f",), ((7, 7),), "0" * 12, "wrapper", "r")
        with patch.object(ledger, "load", return_value=[gates]), patch.object(ledger, "stale", return_value=[]) as stale, \
                patch.object(subject, "measure", return_value=measured((9, 10), (1, 1), (1, 1))) as measure:
            self.call("--crate", "tools/text-gates")
        self.assertEqual(stale.call_args.args, ([gates], subject.CARGO_MEMBERS))
        self.assertEqual(measure.call_args.args[2], [gates])

    def test_only_entries_that_match_reach_the_measurement(self):
        good, old = entry(1, "src/a.rs", ((7, 7),)), entry(2, "src/b.rs", ((4, 4),))
        with patch.object(ledger, "load", return_value=[good, old]), \
                patch.object(ledger, "stale", return_value=[ledger.Stale(old, "moved")]), \
                patch.object(subject, "measure", return_value=measured((9, 10), (1, 1), (1, 1))) as measure:
            self.call("--crate", "native/ocr-runtime")
        self.assertEqual(measure.call_args.args[2], [good])


@unittest.skipIf(os.name == "nt", "the stand-in programs are shell scripts")
class RustCoverageProfilerTests(unittest.TestCase):
    """Which llvm-profdata reads the profiles, and from where: the one cargo-llvm-cov merges them with."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.environment = {name: value for name, value in os.environ.items() if name not in ("RUSTC", "CARGO_BUILD_RUSTC", "LLVM_PROFDATA")}

    def program(self, path, body):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("#!/bin/sh\n" + body + "\n", encoding="utf-8")
        path.chmod(0o755)
        return path

    def test_the_profiler_is_the_one_of_the_compiler_cargo_runs(self):
        libdir = self.folder / "selected" / "lib" / "rustlib" / "x86_64-unknown-linux-gnu" / "lib"
        selected = self.program(self.folder / "selected-rustc", f'echo "{libdir}"')
        other = self.program(self.folder / "other-rustc", 'echo "/other/lib/rustlib/x86_64-unknown-linux-gnu/lib"')
        expected = str(libdir.parent / "bin" / "llvm-profdata")
        with patch.dict(os.environ, {**self.environment, "CARGO_BUILD_RUSTC": str(selected)}, clear=True):
            self.assertEqual(subject.llvm_profdata(), expected)
        # $RUSTC comes before build.rustc, as in cargo.
        with patch.dict(os.environ, {**self.environment, "RUSTC": str(selected), "CARGO_BUILD_RUSTC": str(other)}, clear=True):
            self.assertEqual(subject.llvm_profdata(), expected)
        with patch.dict(os.environ, {**self.environment, "LLVM_PROFDATA": "/given/llvm-profdata", "CARGO_BUILD_RUSTC": str(other)}, clear=True):
            self.assertEqual(subject.llvm_profdata(), "/given/llvm-profdata")
        with patch.dict(os.environ, self.environment, clear=True):
            self.assertEqual(subject.rustc(), "rustc")

    def test_a_relative_profiler_is_found_from_the_root_wherever_the_tool_starts(self):
        root = self.folder / "root"
        self.program(root / "toolchain" / "llvm-profdata", 'case "$2" in *good.profraw) exit 0;; *) exit 1;; esac')
        elsewhere = self.folder / "elsewhere"
        elsewhere.mkdir()
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(elsewhere)
        with patch.object(subject, "ROOT", root):
            self.assertTrue(subject.readable("./toolchain/llvm-profdata", self.folder / "good.profraw"))
            self.assertFalse(subject.readable("./toolchain/llvm-profdata", self.folder / "bad.profraw"))


if __name__ == "__main__":
    unittest.main()
