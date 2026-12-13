"""Checks whether a pull request changes files that affect the Linux release candidate.

Used by `.github/workflows/build-linux.yml` on pull requests targeting non-release branches so
unrelated edits (for example documentation-only PRs on main) skip the full Linux build, while
pull requests into `release/*` bypass this check and always run the required Linux candidate.

    python3 tools/ci/linux_candidate_paths.py --base HEAD^1 --head HEAD
"""
from __future__ import annotations

import argparse
from pathlib import Path
import re
import subprocess
import sys

# Matches the exact path set previously configured under `on.pull_request.paths` in build-linux.yml.
LINUX_CANDIDATE_PATHS = (
    ".github/workflows/build-linux.yml",
    "src-tauri/**",
    "tests/contracts/**",
    "distribution/**",
    "src-ui/**",
    "packages/**",
    "locales/**",
    "vite.config.js",
    "native/**",
    # The root Cargo workspace (#1353): a dependency update changes only these two.
    "Cargo.toml",
    "Cargo.lock",
    "config/pipewire/**",
    "mise.toml",
    "mise.lock",
    "package*.json",
    "tools/**",
    "tests/**",
    "licenses/**",
    "docs/internals/appimage.md",
    "docs/internals/linux-build-pipeline.md",
    "docs/internals/local-setup-linux.md",
    "docs/internals/licensing.md",
    "LICENSE",
    "NOTICE.md",
)


def _compile_pattern(pattern: str) -> re.Pattern[str]:
    """Compile a GitHub Actions `paths` glob (where `*` does not cross `/` and `/**` matches a subtree)."""
    if pattern.endswith("/**"):
        prefix = re.escape(pattern[:-2])
        return re.compile(rf"\A{prefix}.+\Z", re.DOTALL)
    parts = []
    for char in pattern:
        if char == "*":
            parts.append(r"[^/]*")
        elif char == "?":
            parts.append(r"[^/]")
        else:
            parts.append(re.escape(char))
    return re.compile(r"\A" + "".join(parts) + r"\Z", re.DOTALL)


_COMPILED = tuple((pattern, _compile_pattern(pattern)) for pattern in LINUX_CANDIDATE_PATHS)


def matches_linux_candidate(path: str) -> str | None:
    """Return the first matching pattern for a POSIX-relative path, or None."""
    normalized = path.replace("\\", "/")
    while normalized.startswith("./"):
        normalized = normalized[2:]
    for pattern, regex in _COMPILED:
        if regex.match(normalized):
            return pattern
    return None


def changed_files(root: Path, base: str, head: str) -> list[str] | None:
    """Changed paths between `base` and `head`, or None when the diff cannot be verified safely."""
    parents = subprocess.run(
        ["git", "-C", str(root), "rev-list", "--parents", "-n", "1", head],
        capture_output=True, text=True, encoding="utf-8", check=False,
    )
    if parents.returncode != 0 or len(parents.stdout.strip().split()) < 3:
        return None
    diff = subprocess.run(
        ["git", "-C", str(root), "-c", "core.quotePath=false", "diff", "--name-only", "--no-renames", "-z", base, head],
        capture_output=True, check=False,
    )
    if diff.returncode != 0:
        return None
    try:
        decoded = diff.stdout.decode("utf-8")
    except UnicodeDecodeError:
        return None
    return [entry for entry in decoded.split("\0") if entry]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default="HEAD^1", help="base revision of the PR merge commit (default: HEAD^1)")
    parser.add_argument("--head", default="HEAD", help="head revision to compare against --base (default: HEAD)")
    parser.add_argument("--root", default=".", help="repository root (default: .)")
    args = parser.parse_args(argv)

    paths = changed_files(Path(args.root), args.base, args.head)
    if paths is None:
        print("linux_candidate_paths: could not determine PR merge diff; failing open (run=true)", file=sys.stderr)
        print("run=true")
        return 0
    for path in paths:
        matched = matches_linux_candidate(path)
        if matched is not None:
            print(f"linux_candidate_paths: matched {path} ({matched})", file=sys.stderr)
            print("run=true")
            return 0
    print(f"linux_candidate_paths: none of {len(paths)} changed file(s) affect the Linux candidate", file=sys.stderr)
    print("run=false")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
