"""Check references in tracked Markdown. Run from the root with python -m tools.ref_gate.check."""

import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
import json
from pathlib import Path
import posixpath
import re
import subprocess
import sys
import tempfile

from tools import dev, spec_catalog

HERE = dev.ROOT / "tools/ref_gate"
CONFIG = "docs/spec/reference/config-keys.md"
BASELINE = HERE / "baseline.json"


def diagnostic(text):
    """Keep repository data on one log line and out of runner command syntax."""
    text = re.sub(r"[\x00-\x1f\x7f-\x9f]", lambda m: f"\\x{ord(m[0]):02x}", text)
    return re.sub(r":(?=:)", r"\\x3a", text).replace("##[", "# #[")


def regular_file(path):
    """Reject redirected paths, including symlinks in parent directories."""
    if not path.is_relative_to(dev.ROOT) or path.resolve() != path or not path.is_file():
        raise ValueError(f"expected a regular file in the checkout: {path}")
    return path


def write_baseline(counts):
    # Replace the directory entry instead of truncating a possible hard link.
    target = regular_file(BASELINE)
    output = tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=target.parent, delete=False)
    temporary = Path(output.name)
    try:
        with output:
            json.dump(counts, output, indent=2, sort_keys=True, ensure_ascii=False)
            output.write("\n")
        temporary.replace(target)
    finally:
        temporary.unlink(missing_ok=True)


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
        return diagnostic(f"{self.path}:{self.line}: {self.rule} [{self.value}] — {self.remedy}")


def exclusions(text):
    """Read the paths subset of exceptions.yml without adding a CLI dependency."""
    lines = [s.strip() for s in text.splitlines() if s.strip() and not s.lstrip().startswith("#")]
    if not lines or lines.pop(0) != "paths:":
        raise ValueError("exceptions.yml needs paths")
    paths, references, bases = [], defaultdict(set), {}
    while lines:
        item = lines.pop(0)
        path = re.fullmatch(r"- path: ([\w./-]+)", item)
        ref = None
        if lines and lines[0].startswith(("reference:", "relative_to:")):
            ref = re.fullmatch(r"(reference|relative_to): ([\w./-]+)", lines.pop(0))
            if not ref:
                raise ValueError(f"invalid reference for {item}")
        why = lines.pop(0) if lines else ""
        if not path or not re.fullmatch(r"reason: [\w].*", why) or why.lower() in ("reason: null", "reason: false"):
            raise ValueError(f"exceptions.yml needs a path and a reason: {item}")
        if ref and ref[1] == "relative_to":
            bases[path[1]] = ref[2]
        elif ref:
            references[path[1]].add(ref[2])
        else:
            paths.append(path[1])
    return paths, references, bases


def documents(files, exceptions):
    for name in sorted(files):
        if name.endswith((".md", ".mdx")) and not any(
            name.startswith(p) if p.endswith("/") else name == p for p in exceptions
        ):
            yield name


def uncommented(lines):
    """Keep one output line per input line, even across Markdown comment boundaries."""
    inside = False
    for line in lines:
        parts = []
        start = 0
        while True:
            marker = "-->" if inside else "<!--"
            end = line.find(marker, start)
            if end == -1:
                if not inside:
                    parts.append(line[start:])
                break
            if not inside:
                parts.append(line[start:end])
            inside = not inside
            start = end + len(marker)
        # A comment between two paths must not join them into one path.
        yield " ".join(parts)


def visible_lines(name, lines):
    # An ADR's front matter and status notes describe its current state. Its body is historical.
    adr = name.startswith("docs/adr/adr-")
    metadata = adr and bool(lines) and lines[0] == "---"
    note = False
    for number, line in enumerate(uncommented(lines), 1):
        if metadata and number > 1 and line == "---":
            metadata = False
        if not line.startswith(">"):
            note = False
        elif line.startswith(("> **Status note", "> **状態の注記", "> **Current decision", "> **いまの決定")):
            note = True
        if adr and not (metadata or note):
            continue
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


def missing_path(name, path, tree, roots, base, explicit_crate=None):
    if explicit_crate:
        return posixpath.normpath(posixpath.join(explicit_crate, path)) not in tree
    parent = posixpath.dirname(name)
    relative = posixpath.normpath(posixpath.join(parent, path))
    if path.startswith("../"):
        return relative not in tree
    if "/" not in path:
        return False

    # Recognize a directory and resolve its files against the same search locations.
    locations = [parent]
    if base:
        locations.append(base)
    parts = name.split("/")
    if parts[0] == "native" and len(parts) >= 3:
        crate = "/".join(parts[:2])
        locations.extend((crate, f"{crate}/src"))
    root = path.partition("/")[0]
    if root not in roots and not any(posixpath.join(folder, root) in tree for folder in locations):
        return False
    return path not in tree and all(posixpath.normpath(posixpath.join(folder, path)) not in tree for folder in locations)


def scan(name, lines, tree, roots, ignored=(), base=None):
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
        # Link labels can name archived sources. Keep offsets for the retired-name spans.
        prose = re.sub(r"\[[^]\n]*(?=\]\()", lambda m: " " * len(m[0]), line)
        prose = LINK.sub(" ", prose)
        for match in PATH.finditer(prose):
            path = match[0].removeprefix("./").rstrip("./")
            if any(path == ref.rstrip("/") or (ref.endswith("/") and path.startswith(ref)) for ref in ignored):
                continue
            if "X.Y" in path or "/target/" in path:
                continue
            if any(start < match.end() and end > match.start() for start, end in retired):
                continue
            # An explicit crate takes precedence over the document's default.
            crate = None
            if path.startswith("src/"):
                # A crate in a closed aside does not qualify the next source path.
                prefix = prose[:match.start()]
                context = re.split(r"[)）]", prefix)[-1]
                crates = re.findall(r"`(native/[\w-]+)(?=/|`)", context)
                if crates:
                    crate = crates[-1]
                else:
                    # A fully qualified example may be repeated in short form.
                    example = re.search(r"`(native/[\w-]+)/" + re.escape(path) + r"`", prefix)
                    if example:
                        crate = example[1]
            if missing_path(name, path, tree, roots, base, crate):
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


def base_settings(sha):
    """Read both settings from the target commit, without changing the checkout."""
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        raise ValueError("expected a full base commit SHA")
    paths = ["tools/ref_gate/baseline.json", "tools/ref_gate/exceptions.yml"]
    tracked = subprocess.check_output(["git", "ls-tree", "--name-only", sha, "--", *paths], cwd=dev.ROOT)
    if not tracked:
        return None  # The pull request introducing the gate has no earlier settings.
    # A missing half of the pair is an error, as is an unavailable commit.
    return tuple(subprocess.check_output(["git", "show", f"{sha}:{path}"], cwd=dev.ROOT).decode("utf-8")
                 for path in paths)


def inventory(exception_text=None):
    names = subprocess.check_output(["git", "ls-files", "-z"], cwd=dev.ROOT).decode().split("\0")
    files = {p for p in names if p and (dev.ROOT / p).is_file()}
    dirs = {d.as_posix() for p in files for d in Path(p).parents}
    roots = {d for d in dirs if "/" not in d and d != "."}
    tree = files | dirs
    using_base_settings = exception_text is not None
    if not using_base_settings:
        exception_text = regular_file(HERE / "exceptions.yml").read_text(encoding="utf-8")
    exceptions, references, bases = exclusions(exception_text)
    for document, base in bases.items():
        # A PR can retire a document and its crate together. Only the old settings
        # may still name that pair. Validate every entry in the checkout itself.
        if using_base_settings and document not in files:
            continue
        if base not in dirs:
            raise ValueError(f"exceptions.yml: {document}: relative_to must be a tracked directory: {base}")
    for name in documents(files, exceptions):
        lines = regular_file(dev.ROOT / name).read_text(encoding="utf-8").splitlines()
        yield from scan(name, lines, tree, roots, references.get(name, ()), bases.get(name))
    regular_file(spec_catalog.SCHEMA)
    yield from config_findings(regular_file(dev.ROOT / CONFIG).read_text(encoding="utf-8").splitlines(),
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
    mode.add_argument("--base-settings", metavar="SHA", help="check the checkout using the target commit's settings")
    args = parser.parse_args()
    exception_text = None
    if args.base_settings:
        settings = base_settings(args.base_settings)
        if settings is None:
            print("refs: no settings on the base commit; only the introducing change's settings apply")
            return 0
        baseline, exception_text = settings
        old = json.loads(baseline)
    elif args.update_baseline or args.inventory:
        old = {}
    else:
        old = json.loads(regular_file(BASELINE).read_text(encoding="utf-8"))
    counts, new = compare(inventory(exception_text), old)
    total = sum(sum(c.values()) for c in counts.values())
    if args.update_baseline:
        write_baseline(counts)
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
        sys.exit(diagnostic(f"refs: {error}"))
