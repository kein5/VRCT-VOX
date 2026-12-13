"""Runs the mutation tests on what a branch changed (Issue #550, Phase 3).

    python tools/mutation_changed.py                          # against origin's default branch
    python tools/mutation_changed.py --base astarot/main      # the same branch under another remote
    python tools/mutation_changed.py --dry-run                # say what would run

Mutation tests are not run in CI (#862, #871); a change to the logic is checked by hand, on what it
changed. The change is the diff from the merge base of --base and HEAD to the working tree, so
uncommitted edits count too; a new file counts once it is added to git (git add), as git diff
shows it from then on.

- Rust: cargo-mutants --in-diff, crate by crate, for the crates of tools/dev.py (NATIVE_CRATES)
  whose src/ changed. native/core is mutated in place, one mutant at a time, with its unit tests
  only (docs/development.md says why). The crates are one Cargo workspace (#1353): cargo-mutants
  mutates the crate it runs in, reads the diff's paths from the workspace's root and writes its
  report into the crate's folder (--output).

Survivors do not fail it: each is read, to tell a missing test from an equivalent mutant
(docs/development.md). It fails when a tool could not run, for one because the tests fail before
anything is mutated.
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from dev import NATIVE_CRATES  # noqa: E402

# The crate that cannot be copied to a scratch directory (relative paths to its sibling crates
# differ between its dependencies and its test dependencies): it is mutated in place.
IN_PLACE = "native/core"
RUST_JOBS = 4
# cargo-mutants' exit codes that mean it ran: everything caught, mutants missed, or timeouts.
CARGO_MUTANTS_RAN = (0, 2, 3)


def rust_crates(files: list[str]) -> list[str]:
    """The crates whose sources (src/**/*.rs) changed, in tools/dev.py's order."""
    return [crate for crate in NATIVE_CRATES if any(file.startswith(f"{crate}/src/") and file.endswith(".rs") for file in files)]


def rust_command(crate: str, diff: Path, jobs: int | None) -> list[str]:
    # Run in the crate's folder: <crate>/mutants.out, not one report at the root for every crate.
    command = ["cargo", "mutants", "--in-diff", str(diff), "--cargo-arg=--locked", "--output", "."]
    if crate == IN_PLACE:
        # In place, one at a time; its unit tests only.
        return [*command, "--in-place", "--", "--lib"]
    return [*command, "-j", str(jobs or RUST_JOBS)]


def run_env(argv: list[str], base: dict[str, str]) -> dict[str, str]:
    """The environment of a mutation run."""
    # Inputs that a mutant made fail are of no use to keep (docs/development.md).
    env = {**base, "PROPTEST_DISABLE_FAILURE_PERSISTENCE": "1"}
    # cargo-mutants builds each parallel run in its own copy of the crate, with the target
    # directory of that copy. A CARGO_TARGET_DIR passed down would make the copies share one, and
    # a run could test another mutant's build. In place, one at a time, it may stay.
    if argv[:2] == ["cargo", "mutants"] and "--in-place" not in argv:
        env.pop("CARGO_TARGET_DIR", None)
    return env


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def default_base(run_git=None) -> str:
    """The remote default branch to compare against when --base is omitted."""
    run_git = run_git or git
    try:
        ref = run_git("symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD").strip()
        if ref:
            if ref == "origin/develop":
                try:
                    dev_sha = run_git("rev-parse", "--verify", "--quiet", "origin/develop^{commit}").strip()
                    main_sha = run_git("rev-parse", "--verify", "--quiet", "origin/main^{commit}").strip()
                    if dev_sha and main_sha and dev_sha != main_sha:
                        run_git("merge-base", "--is-ancestor", dev_sha, main_sha)
                        raise ValueError(
                            "origin/HEAD still points to origin/develop while origin/main is ahead of it. "
                            "Run `git remote set-head origin -a` or pass --base <remote>/<branch>."
                        )
                except subprocess.CalledProcessError:
                    pass
            return ref
    except subprocess.CalledProcessError:
        pass
    candidates = []
    for candidate in ("origin/main", "origin/develop"):
        try:
            run_git("rev-parse", "--verify", "--quiet", f"{candidate}^{{commit}}")
            candidates.append(candidate)
        except subprocess.CalledProcessError:
            continue
    if len(candidates) == 1:
        return candidates[0]
    raise ValueError(
        "Cannot determine origin's default branch locally. "
        "Run `git remote set-head origin -a` or pass --base <remote>/<branch>."
    )


def run(argv: list[str], cwd: Path, ran: tuple[int, ...]) -> bool:
    print(f"$ (cd {cwd.relative_to(ROOT).as_posix() or '.'}) {subprocess.list2cmdline(argv) if os.name == 'nt' else ' '.join(argv)}", flush=True)
    executable = shutil.which(argv[0])
    if executable is None:
        print(f"missing: {argv[0]} (mise install)", flush=True)
        return False
    code = subprocess.run([executable, *argv[1:]], cwd=cwd, env=run_env(argv, dict(os.environ)), check=False).returncode
    if code not in ran:
        print(f"FAILED: exit {code}", flush=True)
        return False
    return True


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default=None, help="the branch the change goes to (default: origin's default branch)")
    parser.add_argument("-j", "--jobs", type=int, help="parallel runs (cargo-mutants: 4)")
    parser.add_argument("--dry-run", action="store_true", help="print what would run")
    args = parser.parse_args(argv)
    try:
        base = args.base or default_base()
    except ValueError as error:
        print(str(error), file=sys.stderr)
        return 1
    try:
        since = git("merge-base", base, "HEAD").strip()
    except subprocess.CalledProcessError:
        print(f"No merge base with {base}. Name the branch the change goes to: --base <remote>/<branch>.", file=sys.stderr)
        return 1
    files = git("diff", "--name-only", "--diff-filter=ACMR", since).split()
    crates = rust_crates(files)
    print(f"since {since[:12]} ({base}): {len(crates)} Rust crate(s)")
    for crate in crates:
        print(f"  {crate}")
    if not crates:
        print("Nothing to mutate: no changed source that the mutation tests take.")
        return 0
    ok = True
    with tempfile.TemporaryDirectory(prefix="mutation-changed-") as scratch:
        for crate in crates:
            diff = Path(scratch) / (crate.replace("/", "_") + ".diff")
            # Paths from the workspace's root, as cargo-mutants names the files of a member; with paths
            # from the crate's folder nothing matches, and nothing is mutated.
            diff.write_text(git("diff", since, "--", f"{crate}/src"), encoding="utf-8")
            command = rust_command(crate, diff, args.jobs)
            if args.dry_run:
                print(f"$ (cd {crate}) " + " ".join(command))
            else:
                ok = run(command, ROOT / crate, CARGO_MUTANTS_RAN) and ok
    if not args.dry_run:
        print("Results: <crate>/mutants.out/ (Rust). Read each survivor (docs/development.md).")
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
