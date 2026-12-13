"""Measures the coverage of each Rust crate with cargo-llvm-cov and prints it as a table (#550).

    python tools/rust_coverage.py                          # the crates of tools/dev.py's NATIVE_CRATES
    python tools/rust_coverage.py --crate native/ops       # one crate (repeatable)
    python tools/rust_coverage.py --crate tools/text-gates        # any crate of the workspace, also one CI does not measure
    python tools/rust_coverage.py --summary "$GITHUB_STEP_SUMMARY"
    python tools/rust_coverage.py --check-ledger           # the ledger against the sources only

Each crate is measured with its own tests, so code its callers' tests reach counts for them only.
A failing test does not stop the measurement (`--ignore-run-fail`); its crate is marked in the
table. A crate that cannot be built or measured is listed as such and the others go on. The
numbers are reported, never held to a threshold: the CI job shows them and does not fail on them
(decision 1 of #871). The source files' test modules count too, so added tests also add lines.
docs/development.md tells how to read and run it.

The tests and the report run as two steps (`cargo llvm-cov --no-report`, then `cargo llvm-cov
report`). In between, llvm-profdata reads every profile the tests wrote (`*.profraw`). One it
cannot read, such as the profile of a child process killed while it was writing it, would stop
the merge for the whole crate, so it is left out of the report and counted in the table. An empty
one, which the merge would skip, is counted too. A crate is not measured only when none of its
profiles can be read. `--no-report` also turns off what
cargo-llvm-cov removes before its tests, so `clean` removes it first.

tools/rust_coverage_exclusions.toml lists the lines no test runs on purpose. The table above keeps
counting them; a second table gives the line figures without them, counted as llvm-cov counts lines
(tools/rust_coverage_ledger.py). Lines of the kind "not-found" are left out too, and counted in a
column of their own: a search only failed to reach them. An entry whose function or text no longer matches the
source is not left out and is listed instead; `--check-ledger` checks the ledger without measuring
(an entry of the wrong form fails, a stale one warns). An entry may name any crate of the workspace
(tools/dev.py's CARGO_MEMBERS); those CI does not measure, such as tools/text-gates, are left out when the
crate is measured with `--crate`.

It needs cargo-llvm-cov (mise.toml) and rustup's llvm-tools component.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import rust_coverage_ledger as ledger  # noqa: E402
from dev import CARGO_MEMBERS, NATIVE_CRATES  # noqa: E402

KINDS = ("lines", "functions", "regions")
NOT_BUILT = "not measured (build or run failed)"


def cargo(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["cargo", *args], cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace")


def rustc() -> str:
    """The compiler cargo runs: $RUSTC, else $CARGO_BUILD_RUSTC (`build.rustc`), else rustc."""
    return os.environ.get("RUSTC") or os.environ.get("CARGO_BUILD_RUSTC") or "rustc"


def llvm_profdata() -> str:
    """The llvm-profdata cargo-llvm-cov uses: $LLVM_PROFDATA, else the llvm-tools of the compiler
    cargo runs."""
    if os.environ.get("LLVM_PROFDATA"):
        return os.environ["LLVM_PROFDATA"]
    libdir = subprocess.run([rustc(), "--print", "target-libdir"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    return str(Path(libdir).parent / "bin" / ("llvm-profdata.exe" if os.name == "nt" else "llvm-profdata"))


def layout(manifest: Path) -> dict | None:
    """Where cargo-llvm-cov keeps one crate's build and profiles: {"target", "profdata", "package"}."""
    run = cargo("metadata", "--format-version", "1", "--no-deps", "--locked", "--manifest-path", str(manifest))
    if run.returncode != 0:
        return None
    metadata = json.loads(run.stdout)
    packages = [p["name"] for p in metadata["packages"] if Path(p["manifest_path"]).resolve() == manifest.resolve()]
    if not packages:
        return None
    custom = os.environ.get("CARGO_LLVM_COV_TARGET_DIR")
    target = ROOT / custom if custom else Path(metadata["target_directory"]) / "llvm-cov-target"
    return {"target": target, "profdata": target / f"{Path(metadata['workspace_root']).name}.profdata", "package": packages[0]}


def clean(manifest: Path, where: dict) -> None:
    """What `cargo llvm-cov` removes before its tests unless --no-report is given: the earlier
    profiles, their merge and the crate's own build, so that no earlier run counts."""
    for old in [*where["target"].glob("*.profraw"), where["profdata"]]:
        old.unlink(missing_ok=True)
    cargo("clean", "--package", where["package"], "--manifest-path", str(manifest), "--target-dir", str(where["target"]))


def readable(profdata: str, profile: Path) -> bool:
    """Whether llvm-profdata reads the profile, as the merge would. It runs from the root, as cargo
    does, so that a relative $LLVM_PROFDATA names the same program for both."""
    return subprocess.run([profdata, "show", str(profile)], cwd=ROOT, capture_output=True).returncode == 0


def drop_unreadable(profiles: list[Path], profdata: str) -> list[Path]:
    """Removes each profile llvm-profdata cannot read and returns them."""
    dropped = [profile for profile in profiles if not readable(profdata, profile)]
    for profile in dropped:
        profile.unlink(missing_ok=True)
    return dropped


def measure(crate: str, out: Path, entries: list[ledger.Entry] = ()) -> dict:
    """{"totals": ..., "tests_failed": bool, "profiles": n, "unreadable_profiles": n} for one
    crate, or {"error": reason}. With ledger entries for the crate, also {"ledger": ...}
    (`without_ledger`)."""
    manifest = ROOT / crate / "Cargo.toml"
    where = layout(manifest)
    if where is None:
        return {"error": NOT_BUILT}
    clean(manifest, where)
    run = cargo("llvm-cov", "--locked", "--manifest-path", str(manifest), "--ignore-run-fail", "--no-report")
    if run.returncode != 0:
        return {"error": NOT_BUILT}
    failed = "test result: FAILED" in run.stdout + run.stderr
    profiles = sorted(where["target"].glob("*.profraw"))
    dropped = drop_unreadable(profiles, llvm_profdata())
    if not profiles:
        return {"error": "not measured (no profile written)"}
    if len(dropped) == len(profiles):
        return {"error": f"not measured (none of {len(profiles)} profiles readable)"}
    # The ledger's lines are counted from the functions' regions, which only the full export has.
    # When that export fails, the summary still gives the usual figures, and the entries wait.
    data = report(manifest, out / (crate.replace("/", "_") + ".json"), full=True) if entries else None
    if not isinstance(data, dict):
        failed_full = data
        data = report(manifest, out / (crate.replace("/", "_") + ".json"), full=False)
        if not isinstance(data, dict):
            return {"error": data}
    else:
        failed_full = None
    totals = data["totals"]
    result = {"totals": {kind: totals[kind] for kind in KINDS}, "tests_failed": failed,
              "profiles": len(profiles), "unreadable_profiles": len(dropped)}
    if entries:
        lines = result["totals"]["lines"]
        if failed_full:
            result["ledger"] = not_applied(entries, lines, f"the full report failed ({failed_full.removeprefix('not measured (').rstrip(')')})")
        else:
            try:
                result["ledger"] = without_ledger(entries, data, lines)
            except Exception as error:  # noqa: BLE001 - the usual figures must still be reported
                result["ledger"] = not_applied(entries, lines, f"the figures without them failed: {type(error).__name__}: {error}")
    return result


def report(manifest: Path, path: Path, full: bool) -> dict | str:
    """`data[0]` of `cargo llvm-cov report --json` (the functions' regions too when `full`), or the
    reason it is not there."""
    detail = ("--json",) if full else ("--summary-only", "--json")
    run = cargo("llvm-cov", "report", "--manifest-path", str(manifest), *detail, "--output-path", str(path))
    if run.returncode != 0 or not path.is_file():
        return "not measured (report failed)"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))["data"][0]
        data["totals"]["lines"]
    except (OSError, ValueError, KeyError, IndexError, TypeError):
        return "not measured (unreadable report)"
    return data


def not_applied(entries: list[ledger.Entry], lines: dict, why: str) -> dict:
    """The ledger's part of a crate whose entries could not be applied: the usual figure, and why."""
    return {"lines": {"covered": lines["covered"], "count": lines["count"]},
            "left_out": {"entries": 0, "lines": 0, "ran": 0}, "not_found": {"entries": 0, "lines": 0, "ran": 0},
            "not_applied": [{"entry": entry.where(), "why": why} for entry in entries], "ran": []}


def without_ledger(entries: list[ledger.Entry], data: dict, lines: dict) -> dict:
    """The crate's line figure without the left-out lines of `entries`, and what was left out.
    A file's entries are applied only where its lines, counted from the functions' regions, come
    out as llvm-cov's own count of the file; otherwise they are listed as not applied."""
    wanted: dict[Path, tuple[set[int], set[int]]] = {}
    for entry in entries:
        left_out, not_found = wanted.setdefault(entry.path.resolve(), (set(), set()))
        (not_found if entry.kind == ledger.NOT_FOUND else left_out).update(entry.lines)
    counted = ledger.count_lines(data, wanted)
    summaries = {}
    for item in data.get("files", []):
        summaries[Path(item["filename"]).resolve()] = [item["summary"]["lines"]["count"], item["summary"]["lines"]["covered"]]
    result = {"lines": {"covered": lines["covered"], "count": lines["count"]},
              "left_out": {"entries": 0, "lines": 0, "ran": 0}, "not_found": {"entries": 0, "lines": 0, "ran": 0},
              "not_applied": [], "ran": []}
    for path in wanted:
        mine = [entry for entry in entries if entry.path.resolve() == path]
        found = counted.get(path, ledger.FileLines())
        if path not in summaries:
            why = "the report has no lines of this file"
        elif found.all != summaries[path]:
            why = f"its file's lines could not be counted as llvm-cov counts them ({found.all[0]} lines, llvm-cov {summaries[path][0]})"
        else:
            why = None
        if why:
            result["not_applied"] += [{"entry": entry.where(), "why": why} for entry in mine]
            continue
        # Both kinds leave the figure (decision of 2026-12-02); each is counted in its own column.
        result["lines"]["count"] -= found.all[0] - found.kept[0]
        result["lines"]["covered"] -= found.all[1] - found.kept[1]
        result["left_out"]["lines"] += found.left_out[0]
        result["left_out"]["ran"] += found.left_out[1]
        result["not_found"]["lines"] += found.not_found[0]
        result["not_found"]["ran"] += found.not_found[1]
        for entry in mine:
            result["not_found" if entry.kind == ledger.NOT_FOUND else "left_out"]["entries"] += 1
            ran = [line for line in entry.lines if line in found.ran]
            if ran:
                result["ran"].append({"entry": entry.where(), "lines": ledger.show_ranges((line, line) for line in ran)})
    return result


def percent(part: dict) -> str:
    return f"{100 * part['covered'] / part['count']:.1f}%" if part["count"] else "—"


def aggregate(results: dict[str, dict]) -> dict[str, dict[str, int]]:
    total = {kind: {"covered": 0, "count": 0} for kind in KINDS}
    for result in results.values():
        if "error" in result:
            continue
        totals = result["totals"]
        for kind in KINDS:
            total[kind]["covered"] += totals[kind]["covered"]
            total[kind]["count"] += totals[kind]["count"]
    return total


def note(result: dict) -> str:
    notes = ["a test failed"] if result["tests_failed"] else []
    if result.get("unreadable_profiles"):
        notes.append(f"{result['unreadable_profiles']} of {result['profiles']} profiles unreadable, left out")
    return "; ".join(notes)


def table(results: dict[str, dict]) -> str:
    """A Markdown table of `crate -> measure()`, with the total of the measured crates."""
    lines = ["| Crate | Lines | Functions | Regions | Lines not run | Note |", "|---|---:|---:|---:|---:|---|"]
    for crate, result in results.items():
        name = f"`{crate.removeprefix('native/')}`"
        if "error" in result:
            lines.append(f"| {name} | — | — | — | — | {result['error']} |")
            continue
        totals = result["totals"]
        missed = totals["lines"]["count"] - totals["lines"]["covered"]
        lines.append(f"| {name} | {percent(totals['lines'])} | {percent(totals['functions'])} | {percent(totals['regions'])} | {missed} | {note(result)} |")
    total = aggregate(results)
    missed = total["lines"]["count"] - total["lines"]["covered"]
    lines.append(f"| Total | {percent(total['lines'])} | {percent(total['functions'])} | {percent(total['regions'])} | {missed} | |")
    return "\n".join(lines) + "\n"


LEDGER_INTRO = ("`tools/rust_coverage_exclusions.toml` lists the lines no test runs on purpose, each with the reason. "
                "These line figures leave them out, counted as llvm-cov counts lines. Lines of the kind \"not-found\" "
                "are left out too but counted in a column of their own: a search did not reach them, which does not "
                "prove that no input does.")


def read_ledger(path: Path, crates: list[str]) -> dict:
    """{"entries": [...], "error": message or None, "stale": [ledger.Stale]}, with only the entries
    of the crates measured checked against the sources. A ledger that is missing or cannot be read
    leaves no line out; it does not stop the measurement, and neither does a failure while reading
    or checking it: the usual figures never wait on the ledger."""
    try:
        entries = ledger.load(path)
        return {"entries": entries, "error": None, "stale": ledger.stale([entry for entry in entries if entry.crate in crates], CARGO_MEMBERS)}
    except ledger.LedgerError as error:
        return {"entries": [], "error": str(error), "stale": []}
    except Exception as error:  # noqa: BLE001 - the usual figures must still be measured
        return {"entries": [], "error": ledger.escape_controls(f"reading or checking it failed: {type(error).__name__}: {error}"), "stale": []}


def ledger_total(results: dict[str, dict]) -> dict:
    """The lines of every measured crate without the ledger's left-out lines, and the sums."""
    total = {"lines": {"covered": 0, "count": 0}, "left_out": {"entries": 0, "lines": 0, "ran": 0},
             "not_found": {"entries": 0, "lines": 0, "ran": 0}}
    for result in results.values():
        if "error" in result:
            continue
        part = result.get("ledger", {"lines": result["totals"]["lines"]})
        for key in ("covered", "count"):
            total["lines"][key] += part["lines"][key]
        for group in ("left_out", "not_found"):
            for key in total[group]:
                total[group][key] += part.get(group, {}).get(key, 0)
    return total


def plural(number: int, word: str, words: str) -> str:
    return f"{number} {word if number == 1 else words}"


def amount(part: dict) -> str:
    return f"{plural(part['lines'], 'line', 'lines')}, {plural(part['entries'], 'entry', 'entries')}" if part["entries"] else "—"


def ledger_section(results: dict[str, dict], state: dict) -> str:
    """The line figures without the ledger's lines: a row for each measured crate the ledger has
    entries for, the total of every measured crate, then the entries not applied and the left-out
    lines that ran."""
    text = "\n### Without the ledger's lines\n\n" + LEDGER_INTRO + "\n\n"
    if state["error"]:
        return text + f"The ledger cannot be read, so no line is left out: {ledger.escape_controls(state['error'])}\n"
    crates = [crate for crate in results if any(entry.crate == crate for entry in state["entries"])]
    if not crates:
        return text + "The ledger has no entry for the crates measured here.\n"
    stale = {crate: [item for item in state["stale"] if item.entry.crate == crate] for crate in crates}
    rows = ["| Crate | Lines | Lines not run | Left out | Not-found, left out too | Note |", "|---|---:|---:|---:|---:|---|"]
    not_applied = [{"entry": item.entry.where(), "why": item.message} for item in state["stale"] if item.entry.crate in results]
    ran = []
    for crate in crates:
        name = f"`{crate.removeprefix('native/')}`"
        result = results[crate]
        if "error" in result:
            rows.append(f"| {name} | — | — | — | — | {result['error']} |")
            continue
        part = result.get("ledger", {"lines": result["totals"]["lines"], "left_out": {"entries": 0}, "not_found": {"entries": 0},
                                     "not_applied": [], "ran": []})
        not_applied += part["not_applied"]
        ran += part["ran"]
        notes = []
        if stale[crate] or part["not_applied"]:
            notes.append(f"{plural(len(stale[crate]) + len(part['not_applied']), 'entry', 'entries')} not applied (below)")
        if part["ran"]:
            notes.append(f"left-out lines of {plural(len(part['ran']), 'entry', 'entries')} ran (below)")
        missed = part["lines"]["count"] - part["lines"]["covered"]
        rows.append(f"| {name} | {percent(part['lines'])} | {missed} | {amount(part['left_out'])} | {amount(part['not_found'])} | {'; '.join(notes)} |")
    total = ledger_total(results)
    missed = total["lines"]["count"] - total["lines"]["covered"]
    rows.append(f"| Total | {percent(total['lines'])} | {missed} | {amount(total['left_out'])} | {amount(total['not_found'])} | |")
    text += "\n".join(rows) + "\n"
    if not_applied:
        text += ("\nNot applied, so their lines still count (`python tools/rust_coverage.py --check-ledger` checks "
                 "the ledger):\n\n" + "".join(f"- {item['entry']}: {item['why']}\n" for item in not_applied))
    if ran:
        text += ("\nLeft out, but these lines ran in the tests, so the entry may no longer be true:\n\n"
                 + "".join(f"- {item['entry']}: lines {item['lines']}\n" for item in ran))
    return text


def annotate(level: str, path: Path, line: int, message: str) -> None:
    """A problem of the ledger, and on GitHub Actions the same as a workflow command, which shows
    it on the run and on the pull request."""
    where = ledger.relative(path)
    plain = ledger.escape_controls(message)
    shown = ledger.escape_controls(where)
    print(f"{shown}:{line}: {level}: {plain}" if line else f"{shown}: {level}: {plain}")
    if os.environ.get("GITHUB_ACTIONS") == "true":
        # A property's value escapes `:` and `,` too, which would otherwise end it.
        prop = shown.replace("%", "%25").replace(":", "%3A").replace(",", "%2C")
        print(f"::{level} file={prop}{f',line={line}' if line else ''}::{plain.replace('%', '%25')}")


def check_ledger(path: Path) -> int:
    """The ledger against the sources, without measuring: 1 when it cannot be read or an entry has
    the wrong form; a stale entry only warns (its lines are not left out until it is brought up
    to date)."""
    try:
        entries = ledger.load(path)
    except ledger.LedgerError as error:
        for line, message in error.problems:
            annotate("error", path, line, message)
        print(f"Rust coverage ledger: {len(error.problems)} error(s) in {ledger.escape_controls(ledger.relative(path))}")
        return 1
    found = ledger.stale(entries, CARGO_MEMBERS)
    for item in found:
        annotate("warning", path, item.entry.line, f"{item.entry.where()} does not match the source, so its lines are not left out: {item.message}")
    if found:
        print(f"Rust coverage ledger: {len(found)} of {len(entries)} entries do not match the sources (warnings)")
    else:
        print(f"Rust coverage ledger: {len(entries)} entries, all match the sources")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--crate", action="append", help="a crate folder of the workspace (native/<name>, tools/text-gates); default: tools/dev.py's NATIVE_CRATES")
    parser.add_argument("--summary", type=Path, help="also append the table to this file (GITHUB_STEP_SUMMARY)")
    parser.add_argument("--json", type=Path, help="also write the measured totals as JSON")
    parser.add_argument("--ledger", type=Path, default=ledger.LEDGER, help="the ledger of lines no test runs on purpose "
                        "(default: tools/rust_coverage_exclusions.toml)")
    parser.add_argument("--check-ledger", action="store_true", help="only check the ledger against the sources, without measuring")
    args = parser.parse_args(argv)
    if args.check_ledger:
        return check_ledger(args.ledger)
    crates = args.crate or list(NATIVE_CRATES)
    unknown = [crate for crate in crates if not (ROOT / crate / "Cargo.toml").is_file()]
    if unknown:
        parser.error(f"not a crate: {', '.join(unknown)}")
    state = read_ledger(args.ledger, crates)
    stale = {item.entry for item in state["stale"]}
    with tempfile.TemporaryDirectory() as out:
        results = {}
        for crate in crates:
            print(f"[coverage] {crate}", file=sys.stderr, flush=True)
            entries = [entry for entry in state["entries"] if entry.crate == crate and entry not in stale]
            results[crate] = measure(crate, Path(out), entries)
    text = ("## Rust coverage\n\nEach crate with its own tests (cargo-llvm-cov). Reported, not a threshold.\n\n"
            + table(results) + ledger_section(results, state))
    print(text)
    if args.summary:
        with args.summary.open("a", encoding="utf-8") as summary:
            summary.write(text)
    if args.json:
        args.json.parent.mkdir(parents=True, exist_ok=True)
        payload = {"crates": results, "total": aggregate(results),
                   "ledger": {"path": ledger.relative(args.ledger), "error": state["error"], "entries": len(state["entries"]),
                              "stale": [{"entry": item.entry.where(), "why": item.message} for item in state["stale"]],
                              "total": ledger_total(results)}}
        args.json.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
