"""Check references in tracked Markdown. Run from the root with python -m tools.ref_gate.check."""

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
import json
from pathlib import Path
import re
import subprocess
import sys

from tools import dev, spec_catalog

HERE = Path(__file__).parent
CONFIG = "docs/spec/reference/config-keys.md"
BASELINE = HERE / "baseline.json"


@dataclass(frozen=True)
class Finding:
    path: str
    line: int
    rule: str
    value: str
    remedy: str

    @property
    def key(self):
        return f"{self.rule}|{self.value}"

    def __str__(self):
        return f"{self.path}:{self.line}: {self.rule} [{self.value}] — {self.remedy}"


def exclusions(text):
    """Read the paths subset of exceptions.yml without adding a CLI dependency."""
    lines = [s.strip() for s in text.splitlines() if s.strip() and not s.lstrip().startswith("#")]
    if not lines or lines.pop(0) != "paths:":
        raise ValueError("exceptions.yml needs paths")
    paths, references = [], defaultdict(set)
    while lines:
        item = lines.pop(0)
        path = re.fullmatch(r"- path: ([\w./-]+)", item)
        ref = None
        if lines and lines[0].startswith("reference:"):
            ref = re.fullmatch(r"reference: ([\w./-]+)", lines.pop(0))
            if not ref:
                raise ValueError(f"invalid reference for {item}")
        why = lines.pop(0) if lines else ""
        if not path or not re.fullmatch(r"reason: [\w].*", why) or why.lower() in ("reason: null", "reason: false"):
            raise ValueError(f"exceptions.yml needs a path and a reason: {item}")
        if ref:
            references[path[1]].add(ref[1])
        else:
            paths.append(path[1])
    return paths, references


def documents(files, exceptions):
    for name in sorted(files):
        if name.endswith((".md", ".mdx")) and not any(
            name.startswith(p) if p.endswith("/") else name == p for p in exceptions
        ):
            yield name


def visible_lines(name, lines):
    # An ADR's front matter and status notes describe its current state. Its body is historical.
    adr = name.startswith("docs/adr/adr-")
    metadata = adr and bool(lines) and lines[0] == "---"
    note = False
    comment = False
    for number, line in enumerate(lines, 1):
        if metadata and number > 1 and line == "---":
            metadata = False
        if not line.startswith(">"):
            note = False
        elif line.startswith(("> **Status note", "> **状態の注記", "> **Current decision", "> **いまの決定")):
            note = True
        if adr and not (metadata or note):
            continue
        if comment:
            if "-->" not in line:
                continue
            line = line.partition("-->")[2]
            comment = False
        line = re.sub(r"<!--.*?-->", "", line)
        if "<!--" in line:
            line = line.partition("<!--")[0]
            comment = True
        yield number, line


# Keep retired names here. Add a name when removing the corresponding component.
RETIRED = (
    (r"src-tauri|src-ui|packages/segal|tests/integration|native/browser-core-bridge",
     "removed UI tree", "see native/app, native/ui and their Rust tests"),
    (r"(?:app-tests-windows|(?:release-)?back-merge)\.yml",
     "removed workflow", "check .github/workflows for the current job"),
    (r"npm run (?:test(?::coverage|:mutation)?|typecheck|dev(?::catalog)?|build|release|check:ui)",
     "removed npm command", "check package.json and mise.toml"),
)
RULES = [(re.compile(r"(?<![\w-])(?:" + expr + r")(?![\w:-])", re.ASCII), rule, hint)
         for expr, rule, hint in RETIRED]
BRANCH = re.compile(
    r"\borigin/develop\b|(?:push(?:es|ed)? to|merge (?:in)?to|pull request (?:in)?to|target(?:s|ing)?|base branch(?: is)?|"
    r"integration branch(?: is)?|統合先(?:は|が)|マージ先(?:は|が))\s*`?develop\b|"
    r"\bdevelop`?\s*(?:(?:とmain)?への?\s*(?:push|マージ|PR)|に(?:統合|マージ)|を統合先)", re.I | re.ASCII)
SCOPE = re.compile(r"\bcheck\s+(?:--[\w-]+\s+)*--scope(?:=|\s+)[\"']?([\w-]+)", re.ASCII)
LINK = re.compile(r"\]\([^)]*\)|https?://\S+|^\s*\[[^]]+\]:\s*\S+")
PATH = re.compile(r"(?<![\w./@-])(?:\./)?(?:[.@\w-]+/)+(?:[.@\w-]+(?:\[\w+\][.\w-]*)?)?(?![.\w/@*{}>-]|<(?!br))", re.ASCII)


def app_ui(name):
    return name in {"DESIGN.md", "PRODUCT.md", "ACCESSIBILITY.md", "docs/typescript-migration.md"} or (
        name.startswith(("native/ui", "native/app/", "docs/spec/", "docs/design/components/"))
    )


def scan(name, lines, tree, roots, ignored=()):
    site = name.startswith("site/")
    for number, line in visible_lines(name, lines):
        text = LINK.sub(" ", line)
        retired = []
        for pattern, rule, hint in RULES:
            if rule == "removed npm command" and (site or "cd site " in text or "site/" in text or name.startswith("docs/design/site-")):
                continue  # The site has its own npm scripts.
            for match in pattern.finditer(text):
                retired.append(match.span())
                yield Finding(name, number, rule, match[0], hint)
        archive_note = text.startswith(">") and re.search(r"archiv|historical|当時|旧版|設計記録", text, re.I)
        if app_ui(name) and not archive_note:
            for match in re.finditer(r"\bReact\b", text, re.ASCII):
                yield Finding(name, number, "retired app UI", match[0], "describe the native CPUI screen")
        for match in BRANCH.finditer(text):
            if re.search(r"(?:no (?:back-merge )?|do not )$", text[:match.start()], re.I):
                continue
            yield Finding(name, number, "retired branch", "develop", "target main for integration")
        if not site:
            for match in SCOPE.finditer(text):
                if match[1] not in dev.SCOPES:
                    yield Finding(name, number, "unknown check scope", match[1], "see python tools/dev.py check --help")
        for match in PATH.finditer(text):
            path = match[0].removeprefix("./").rstrip("./")
            if any(path == ref.rstrip("/") or (ref.endswith("/") and path.startswith(ref)) for ref in ignored):
                continue
            if "X.Y" in path or "/target/" in path:
                continue
            parent = Path(name).parent
            root = path.split("/")[0]
            if "/" not in path or (root not in roots and (parent / root).as_posix() not in tree):
                continue
            if any(start < match.end() and end > match.start() for start, end in retired):
                continue
            if path not in tree and (parent / path).as_posix() not in tree:
                yield Finding(name, number, "missing path", path, "check the spelling and location with git ls-files")


def config_findings(lines, keys):
    # Each language has its own complete table, including runtime-only keys.
    split = lines.index("---")
    for lang, first, last in (("en", 0, split), ("ja", split + 1, len(lines))):
        seen = set()
        for i in range(first, last):
            row = re.match(r"^\|\s*`([^`]+)`\s*\|", lines[i])
            if row:
                seen.add(row[1])
                if row[1] not in keys:
                    yield Finding(CONFIG, i + 1, f"unknown key ({lang})", row[1], "check schema.rs and run mise run spec")
        for key in sorted(keys - seen):
            yield Finding(CONFIG, first + 1, f"undocumented key ({lang})", key, "run mise run spec")


def inventory():
    names = subprocess.check_output(["git", "ls-files", "-z"], cwd=dev.ROOT).decode().split("\0")
    files = {p for p in names if p and (dev.ROOT / p).is_file()}
    dirs = {d.as_posix() for p in files for d in Path(p).parents}
    roots = {d for d in dirs if "/" not in d and d != "."}
    tree = files | dirs
    # Crate documentation often omits the crate root or src/ before tests/ and config/.
    for file in tree.copy():
        if file.startswith("native/"):
            for prefix in ("/tests/", "/src/"):
                if prefix in file:
                    relative = file.split(prefix, 1)[1]
                    tree.add(relative if prefix == "/src/" else "tests/" + relative)
    exceptions, references = exclusions((HERE / "exceptions.yml").read_text(encoding="utf-8"))
    for name in documents(files, exceptions):
        lines = (dev.ROOT / name).read_text(encoding="utf-8").splitlines()
        yield from scan(name, lines, tree, roots, references.get(name, ()))
    yield from config_findings((dev.ROOT / CONFIG).read_text(encoding="utf-8").splitlines(),
                               set(spec_catalog.schema_checks()))


def compare(findings, old):
    counts = defaultdict(Counter)
    new = []
    for finding in findings:
        counts[finding.path][finding.key] += 1
        if counts[finding.path][finding.key] > old.get(finding.path, {}).get(finding.key, 0):
            new.append(finding)
    return counts, new


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--update-baseline", action="store_true")
    mode.add_argument("--inventory", action="store_true")
    args = parser.parse_args()
    old = {} if args.update_baseline or args.inventory else json.loads(BASELINE.read_text(encoding="utf-8"))
    counts, new = compare(inventory(), old)
    total = sum(sum(c.values()) for c in counts.values())
    if args.update_baseline:
        BASELINE.write_text(json.dumps(counts, indent=2, sort_keys=True, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"Wrote {total} findings to {BASELINE.name}")
        return 0
    for finding in new:
        print(finding)
    print(f"refs: {total} findings, {len(new)} outside the baseline")
    return int(bool(new) and not args.inventory)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"refs: {error}")
