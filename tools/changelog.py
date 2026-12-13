"""Writes CHANGELOG.md when a stable release is prepared, and the GitHub release notes.

    python tools/changelog.py write           # add the section of native/app/Cargo.toml's (stable) version
    python tools/changelog.py print           # show the version's changes, write nothing
    python tools/changelog.py check           # a stable version needs its CHANGELOG.md section
    python tools/changelog.py release-notes --output notes.md
    python tools/changelog.py scaffold-notes  # start docs/release-notes/<version>.md; never overwrites

Only stable releases go into CHANGELOG.md. A stable section covers every commit since the
previous stable release, its betas included. A beta (X.Y.Z-beta.N) gets no section; its release
notes are made from the commits since the previous release tag by semantic version. Cocogitto reads
the commits (`cog changelog <tag>..HEAD` with tools/changelog_commits.tera); this file sorts them
for readers and drops commits already cherry-picked into the previous release. A section is written once: running it again gives the same file, and a section that
would come out differently is not replaced unless --force is given. The rules are in
CONTRIBUTING.md, "Changelog and releases".

Each entry starts with its area in bold: the commit's scope, or for a commit without one the label
that tools/changelog_areas.toml gives it from its summary and its files. The label only names the
area; the type, the scope and the footers alone decide the heading. `write` and `print` list the
entries labelled that way on stderr, for the writer to check first.

scaffold-notes starts the hand-written notes of a stable release in the format of
docs/release-notes/README.md. It reads the same commits as `print` and lists, under the internal
changes, the pull requests that merged them, so that the writer can lift the user-facing ones.

The changelog and the release notes are in English only (decision of 2026-11-29); the notes up to
0.6.0 keep their Japanese versions.
"""
from __future__ import annotations

import argparse
import datetime
import fnmatch
import functools
import json
import re
import shutil
import subprocess
import sys
import tomllib
from collections import Counter
from dataclasses import dataclass, replace
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO_URL = "https://github.com/kein5/astarot"
# The last line of every release's notes (docs/release-notes/README.md). SignPath Foundation asks the
# release page to name its "Code signing policy".
CODE_SIGNING_LINE = ("Which release files are submitted for code signing, and who approves each signing, is in the "
                     "[Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing).")
TEMPLATE = Path(__file__).resolve().with_name("changelog_commits.tera")
AREAS_FILE = Path(__file__).resolve().with_name("changelog_areas.toml")
TEMPLATE_CHECKLIST = ROOT / "docs" / "release-draft-template.md"

USER, INTERNAL = "user", "internal"
USER_HEADINGS = ("Breaking Changes", "Features", "Improvements", "Bug Fixes", "Performance", "Security")
INTERNAL_HEADINGS = ("Refactoring", "Dependencies", "Build & CI", "Tests", "Documentation", "Maintenance")
GROUP_TITLES = {USER: "User-facing Changes", INTERNAL: "Internal Changes"}
# A feat, fix or perf in these scopes changes how ASTAROT is built or checked, not the app.
DEVELOPER_SCOPES = {"dev": "Maintenance", "tooling": "Maintenance", "ci": "Build & CI", "build": "Build & CI",
                    "test": "Tests", "tests": "Tests", "deps": "Dependencies", "docs": "Documentation"}
INTERNAL_BY_TYPE = {"refactor": "Refactoring", "build": "Build & CI", "ci": "Build & CI", "test": "Tests",
                    "docs": "Documentation", "chore": "Maintenance", "style": "Maintenance", "revert": "Maintenance",
                    "feat": "Maintenance", "fix": "Maintenance", "perf": "Maintenance"}
USER_BY_TYPE = {"feat": "Features", "fix": "Bug Fixes", "perf": "Performance"}
CHANGELOG_FOOTER = "changelog"
FOOTER_VALUES = {"user", "security", "internal", "skip"}
VERSION = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?")
SECTION = re.compile(r"^## \[(?P<version>[^\]]+)\] - (?P<date>\d{4}-\d{2}-\d{2})$", re.M)
OLDER_HEADING = "## Earlier releases"
HEADER = f"""# Changelog

All notable changes to ASTAROT, newest first. Only stable releases are listed: each section
covers everything since the previous stable release, its betas included. Betas (`X.Y.Z-beta.N`,
from `release/X.Y`) are described in their [GitHub pre-release notes]({REPO_URL}/releases).
Versions follow [Semantic Versioning](https://semver.org/). The layout follows the ideas of
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/): changes that users notice come first, and
changes for developers follow.

A section is written when its release is prepared (`python tools/changelog.py write`), not on
every commit. See [Changelog and releases](CONTRIBUTING.md#changelog-and-releases).
"""
# Releases up to 0.1.0 were published as VRCT-VOX. Their notes moved with the repository when it
# was renamed; the old address now belongs to another repository, so the link uses the new one.
OLDER = f"""{OLDER_HEADING}

Releases up to 0.1.0 are described in [GitHub Releases]({REPO_URL}/releases).
"""
# The changelog is in English only (decision of 2026-11-29); its Japanese version was removed.
NOTES_DIR = Path("docs") / "release-notes"
PRODUCT = "ASTAROT"
# GitHub's merge commit names the pull request; its body is the pull request's title.
MERGED_PULL = re.compile(r"^Merge pull request #(?P<number>\d+) from ")
# A squashed or rebased pull request ends its subject with the number instead.
SQUASHED_PULL = re.compile(r" \(#(?P<number>\d+)\)$")
# git cherry-pick -x appends this line with the original commit's full SHA.
CHERRY_PICKED_FROM = re.compile(r"^\(cherry picked from commit ([0-9a-f]{40})\)$", re.M)
# The groups of the pull request list, most user-facing first, with what the writer does with each.
# The notes are in English only (decision of 2026-11-29).
NOTES_GROUPS = (
    ("breaking",
     "Pull requests with changes that alter compatibility. Rewrite them as a heading and a paragraph in the sections "
     "above, and write what users do under \"⚠️ When you update\"."),
    ("user",
     "Pull requests with changes that matter to users. Rewrite them as a heading and a paragraph and move them to the "
     "sections above."),
    ("internal",
     "Pull requests with internal changes only. Rewrite each as one short line."),
)


class ChangelogError(Exception):
    pass


@dataclass(frozen=True)
class Commit:
    id: str
    type: str
    scope: str | None
    summary: str
    breaking: bool
    footers: tuple = ()
    files: tuple = ()  # the paths the commit changed, from git

    def footer(self, token):
        return next((content.strip() for name, content in self.footers if name.lower() == token), None)


def load_type_titles(path=ROOT / "cog.toml"):
    """Maps each changelog title in cog.toml back to its commit type."""
    types = tomllib.loads(Path(path).read_text(encoding="utf-8"))["commit_types"]
    titles = {config["changelog_title"]: name for name, config in types.items()}
    if len(titles) != len(types):
        raise ChangelogError("cog.toml: two commit types share a changelog_title")
    return titles


def parse_commits(lines, titles):
    commits = []
    for line in lines:
        # Between releases inside the range, cog prints a `- - -` line; only JSON lines are commits.
        if not line.lstrip().startswith("{"):
            continue
        row = json.loads(line)
        if row["type"] not in titles:
            raise ChangelogError(f"commit {row['id'][:7]}: type '{row['type']}' is not in cog.toml")
        footers = tuple((item["footer"]["token"], item["footer"]["content"])
                        for item in row.get("footers") or [] if "footer" in item)
        commits.append(Commit(id=row["id"], type=titles[row["type"]], scope=row.get("scope"), summary=row["summary"],
                              breaking=bool(row.get("breaking_change")), footers=footers))
    return commits


def classify(commit):
    """Returns (group, heading), or None for a commit left out."""
    choice = (commit.footer(CHANGELOG_FOOTER) or "").lower()
    if choice and choice not in FOOTER_VALUES:
        raise ChangelogError(f"commit {commit.id[:7]}: 'Changelog: {choice}' is not one of {sorted(FOOTER_VALUES)}")
    if choice == "skip" or (commit.type == "chore" and commit.scope == "release"):
        return None
    if choice == "internal":
        return INTERNAL, internal_heading(commit)
    if commit.breaking:
        return USER, "Breaking Changes"
    if choice == "security" or (commit.scope == "security" and commit.type in USER_BY_TYPE):
        return USER, "Security"
    if choice == "user":
        return USER, USER_BY_TYPE.get(commit.type, "Improvements")
    if commit.type in USER_BY_TYPE and commit.scope not in DEVELOPER_SCOPES:
        return USER, USER_BY_TYPE[commit.type]
    return INTERNAL, internal_heading(commit)


def internal_heading(commit):
    if commit.scope == "deps":
        return "Dependencies"
    if commit.type in USER_BY_TYPE and commit.scope in DEVELOPER_SCOPES:
        return DEVELOPER_SCOPES[commit.scope]
    return INTERNAL_BY_TYPE[commit.type]


def path_matches(pattern, path):
    """A folder ("docs/") holds every path under it; any other pattern is matched against the whole
    path, where "*" also crosses "/"."""
    return path.startswith(pattern) if pattern.endswith("/") else fnmatch.fnmatchcase(path, pattern)


@dataclass(frozen=True)
class Areas:
    """The labels of the entries whose commit has no scope (tools/changelog_areas.toml)."""
    kinds: tuple  # (compiled pattern, label, commit types or None)
    paths: dict  # path or folder -> label
    groups: tuple  # (label, patterns)
    defaults: dict  # commit type -> label
    fallback: str
    documents: tuple
    tests: tuple

    def labels(self):
        """Every label the file can give."""
        return ({label for _, label, _ in self.kinds} | set(self.paths.values()) | {label for label, _ in self.groups}
                | set(self.defaults.values()) | {self.fallback})

    def file_label(self, path):
        """The label of the longest entry that is the path itself or a folder above it."""
        found = [entry for entry in self.paths if entry == path or (entry.endswith("/") and path.startswith(entry))]
        return self.paths[max(found, key=len)] if found else self.fallback

    def counted(self, commit):
        """A docs commit's documents, a test commit's tests, and any other commit's remaining files;
        all of them when none of that kind is left."""
        def document(path):
            return any(path_matches(pattern, path) for pattern in self.documents)

        def test(path):
            return any(path_matches(pattern, path) for pattern in self.tests)

        if commit.type == "docs":
            chosen = [path for path in commit.files if document(path)]
        elif commit.type == "test":
            chosen = [path for path in commit.files if test(path)]
        else:
            chosen = [path for path in commit.files if not document(path) and not test(path)]
        return chosen or list(commit.files)

    def label(self, commit):
        """The commit's scope, or the label its summary and files give (see changelog_areas.toml)."""
        return self.decide(commit)[0]

    def decide(self, commit):
        """(label, rule): the rule is "scope" for a commit with a scope, or the rule of
        changelog_areas.toml that gave the label: "summary", "files", "group", "type", "most files"
        or "fallback"."""
        if commit.scope:
            return commit.scope, "scope"
        for pattern, label, types in self.kinds:
            if (types is None or commit.type in types) and pattern.search(commit.summary):
                return label, "summary"
        files = self.counted(commit)
        if not files:
            return (self.defaults[commit.type], "type") if commit.type in self.defaults else (self.fallback, "fallback")
        # Counter keeps the first label seen ahead of a later one with as many files.
        top, count = Counter(self.file_label(path) for path in files).most_common(1)[0]
        if count * 2 > len(files):
            return top, "files"
        for label, patterns in self.groups:
            if sum(any(path_matches(pattern, path) for pattern in patterns) for path in files) * 2 > len(files):
                return label, "group"
        return (self.defaults[commit.type], "type") if commit.type in self.defaults else (top, "most files")


@functools.lru_cache(maxsize=None)
def load_areas(path=AREAS_FILE):
    try:
        data = tomllib.loads(Path(path).read_text(encoding="utf-8"))
        kinds = tuple((re.compile(kind["pattern"], re.I), kind["label"], frozenset(kind["types"]) if "types" in kind else None)
                      for kind in data.get("kinds", []))
        groups = tuple((group["label"], tuple(group["paths"])) for group in data.get("groups", []))
        return Areas(kinds=kinds, paths=dict(data["paths"]), groups=groups, defaults=dict(data.get("defaults", {})),
                     fallback=data["fallback"], documents=tuple(data["documents"]), tests=tuple(data["tests"]))
    except (OSError, tomllib.TOMLDecodeError, KeyError, TypeError, re.error) as error:
        raise ChangelogError(f"{Path(path).name}: {error!r}") from None


@dataclass(frozen=True)
class RuledEntry:
    """An entry whose commit has no scope, with the label changelog_areas.toml gave it."""
    label: str
    rule: str
    summary: str
    ids: tuple


def render_section(version, date, previous_tag, commits, *, repo_url=REPO_URL, included=(), areas=None, ruled=None):
    """The section's text. When `ruled` is a list, each entry labelled by changelog_areas.toml is
    added to it, in the order of the section."""
    areas = areas or load_areas()
    lines = [f"## [{version}] - {date}", ""]
    if previous_tag:
        lines += [f"Changes since [{previous_tag}]({repo_url}/compare/{previous_tag}...v{version}).", ""]
    if included:
        names = included[0] if len(included) == 1 else ", ".join(included[:-1]) + " and " + included[-1]
        lines += [f"This release includes the changes of {names}, listed below.", ""]
    entries = {}  # (group, heading) -> {line key -> entry}
    for commit in commits:
        place = classify(commit)
        if place is None:
            continue
        key = (commit.scope, commit.summary.strip().lower(), breaking_note(commit))
        entry = entries.setdefault(place, {}).setdefault(key, {"commit": commit, "ids": []})
        if commit.id not in entry["ids"]:
            entry["ids"].append(commit.id)
    if not entries:
        lines += ["No changes to list.", ""]
    for group, headings in ((USER, USER_HEADINGS), (INTERNAL, INTERNAL_HEADINGS)):
        present = [heading for heading in headings if (group, heading) in entries]
        if not present:
            continue
        lines += [f"### {GROUP_TITLES[group]}", ""]
        for heading in present:
            lines += [f"#### {heading}", ""]
            for entry in entries[(group, heading)].values():
                label, rule = areas.decide(entry["commit"])
                if ruled is not None and rule != "scope":
                    ruled.append(RuledEntry(label, rule, entry_summary(entry["commit"]), tuple(entry["ids"])))
                lines += entry_lines(entry["commit"], entry["ids"], repo_url, label=label)
            lines.append("")
    return "\n".join(lines)


def breaking_note(commit):
    return commit.footer("breaking change") or commit.footer("breaking-change") if commit.breaking else None


def entry_summary(commit):
    summary = commit.summary.strip()
    return summary[:1].upper() + summary[1:]


def ruled_report(ruled):
    """The stderr list of the entries whose label came from changelog_areas.toml, or "" for none."""
    if not ruled:
        return ""
    count = f"{len(ruled)} entry has" if len(ruled) == 1 else f"{len(ruled)} entries have"
    lines = [f"{count} no scope; {AREAS_FILE.name} gave the labels. Check them in the section:"]
    lines += [f"  - {entry.label} ({entry.rule}): {entry.summary} ({', '.join(id_[:7] for id_ in entry.ids)})"
              for entry in ruled]
    return "\n".join(lines) + "\n"


def entry_lines(commit, ids, repo_url, label=None):
    summary = entry_summary(commit)
    label = label or commit.scope
    scope = f"**{label}:** " if label else ""
    links = ", ".join(f"[{sha[:7]}]({repo_url}/commit/{sha})" for sha in ids)
    lines = [f"- {scope}{summary} ({links})"]
    note = breaking_note(commit)
    if note:
        lines.append(f"  - {note}")
    return lines


def sections(text):
    """(version, start, end) of each release section, in file order."""
    found = list(SECTION.finditer(text))
    ends = [match.start() for match in found[1:]]
    older = text.find(OLDER_HEADING)
    result = []
    for match, end in zip(found, ends + [None]):
        if end is None:
            end = older if older > match.start() else len(text)
        result.append((match["version"], match.start(), end))
    return result


def is_pre_release(version):
    return "-" in version


def update_changelog(text, version, section, force=False):
    """Add a stable release's section, or replace it with --force."""
    if is_pre_release(version):
        raise ChangelogError(f"{version} is a pre-release; only stable releases are written to CHANGELOG.md")
    if not text.strip():
        text = HEADER + "\n" + OLDER
    section = section.rstrip("\n") + "\n\n"
    for name, start, end in sections(text):
        if name == version:
            if text[start:end] == section:
                return text
            if not force:
                raise ChangelogError(f"CHANGELOG.md already has a different section for {version}; "
                                     "check it, then run again with --force to replace it")
            return text[:start] + section + text[end:]
    existing = sections(text)
    at = existing[0][1] if existing else text.find(OLDER_HEADING)
    if at < 0:
        at = len(text)
    return text[:at] + section + text[at:]


def section_date(text, version):
    return next((match["date"] for match in SECTION.finditer(text) if match["version"] == version), None)


def section_text(text, version):
    for name, start, end in sections(text):
        if name == version:
            return text[start:end].rstrip("\n")
    raise ChangelogError(f"CHANGELOG.md has no section for {version}; run python tools/changelog.py write first")


def release_notes(section, version, *, repo_url=REPO_URL, checklist=""):
    """GitHub release notes from a section: what users weigh first, then the user-facing list,
    with internal changes counted. A stable release points to CHANGELOG.md, a beta to its commits."""
    user = dict(_headed(_between(section, "### User-facing Changes", "### Internal Changes")))
    internal = _headed(_between(section, "### Internal Changes", None))
    breaking = user.pop("Breaking Changes", "").strip("\n")
    rest = "\n\n".join(f"### {heading}\n\n" + user[heading].strip("\n") for heading in USER_HEADINGS if heading in user)
    counts = [(heading, len(re.findall(r"^- ", part, re.M))) for heading, part in internal]
    lines = []
    if checklist.strip():
        lines += ["<!--", checklist.strip(), "-->", ""]
    lines += ["## Highlights", "", "_Write two to four lines on what this release gives users before publishing._", "",
              "## Breaking Changes", "", breaking.strip() or "None.", "",
              "## Upgrade Notes", "", "_Write what users must do when they update, or remove this heading._", "",
              "## Known Issues", "", "_List the limitations and the checks that were not run (docs/internals/release-candidates.md)._", "",
              "## Changes", ""]
    lines += [rest or "No user-facing changes.", ""]
    if counts:
        total = sum(count for _, count in counts)
        detail = ", ".join(f"{heading} {count}" for heading, count in counts)
        lines += [f"Internal changes: {total} ({detail}).", ""]
    if is_pre_release(version):
        compare = re.search(r"\]\((\S+/compare/\S+)\)", section)
        if compare:
            lines += [f"All commits: [{compare[1].rsplit('/', 1)[1]}]({compare[1]}).", ""]
    else:
        lines += [f"The full list is in [CHANGELOG.md]({repo_url}/blob/v{version}/CHANGELOG.md).", ""]
    return "\n".join(lines)


def _headed(part):
    """(heading, entries) for each #### heading of a section's part."""
    return re.findall(r"^#### ([^\n]+)\n(.*?)(?=^#### |\Z)", part, re.M | re.S)


def _between(text, start, stop):
    at = text.find(start)
    if at < 0:
        return ""
    at += len(start)
    end = text.find(stop, at) if stop else -1
    return text[at:end if end >= 0 else len(text)].strip("\n")


@dataclass(frozen=True)
class PullRequest:
    number: int
    title: str


@dataclass(frozen=True)
class NotesEntry:
    group: str  # "breaking", "user" or "internal", as in NOTES_GROUPS
    title: str
    refs: str  # "#627", or the short ids of commits that came in without a pull request


def notes_entries(commits, pulls):
    """One entry per pull request (by number), then one per commit that came in without one.

    The same commits as CHANGELOG.md: a commit it leaves out is left out here, and a pull request
    goes into the group of its most user-facing commit."""
    rank = {group: index for index, (group, *_) in enumerate(NOTES_GROUPS)}
    found = {}  # key -> [group, title, refs]
    for commit in commits:
        place = classify(commit)
        if place is None:
            continue
        group = "breaking" if place == (USER, "Breaking Changes") else "user" if place[0] == USER else "internal"
        pull = pulls.get(commit.id)
        if pull:
            key, title, ref = (0, pull.number), pull.title, f"#{pull.number}"
        else:
            key = (1, commit.scope, commit.summary.strip().lower())
            scope = f"({commit.scope})" if commit.scope else ""
            title, ref = f"{commit.type}{scope}{'!' if commit.breaking else ''}: {commit.summary.strip()}", commit.id[:7]
        entry = found.setdefault(key, [group, title, []])
        entry[0] = min(entry[0], group, key=rank.get)
        if ref not in entry[2]:
            entry[2].append(ref)
    # Pull requests by number; commits without one in the order they came.
    order = sorted((key for key in found if key[0] == 0), key=lambda key: key[1]) + [key for key in found if key[0] == 1]
    return [NotesEntry(found[key][0], found[key][1], ", ".join(found[key][2])) for key in order]


def heading_anchor(heading):
    """The id GitHub gives a Markdown heading: lower case, punctuation (full-width too) left out, a
    hyphen for each space. Letters such as kana and kanji stay."""
    return re.sub(r"[^\w\- ]", "", heading).lower().replace(" ", "-")


def changelog_anchor(version, date):
    """The id GitHub gives the heading "## [version] - date" of CHANGELOG.md."""
    return heading_anchor(f"[{version}] - {date}")


def notes_scaffold(version, date, previous, entries, *, repo_url=REPO_URL):
    """The start of docs/release-notes/<version>.md, in the format of docs/release-notes/README.md:
    the notes in English only under "# ASTAROT <version>" (decision of 2026-11-29), with an opening
    paragraph, the user-facing headings, the upgrade notes and known issues, and the internal changes.
    Every pull request starts under the internal changes; the writer moves the user-facing ones up.
    Text in ( ) and the comments are for the writer and go before publishing."""
    lines = [
        "<!--",
        "python tools/changelog.py scaffold-notes made this scaffold in the format of docs/release-notes/README.md.",
        f"\"🔧 Internal changes\" lists the pull requests merged from {previous} to {version}, sorted as in "
        "CHANGELOG.md.",
        "Replace the placeholders in ( ). Delete unused sections and comments like this one before publishing.",
        "The notes are in English only; they have no Japanese version.",
        "-->",
        "",
        f"# {PRODUCT} {version}",
        "",
        f"In {PRODUCT} {version}, (the biggest change). (What users can do with it.)",
        "",
        "## (One emoji) (Short title)",
        "",
        "(Paragraph)",
        "",
        "## ⚠️ When you update",
        "",
        "(What users do when they update from the previous stable release, and what is no longer compatible. "
        "If there is nothing to write, delete the whole section.)",
        "",
        "## 🐞 Known issues",
        "",
        "(Limitations, and what could not be checked before publishing. If there is nothing to write, delete the "
        "whole section.)",
        "",
        "## 🔧 Internal changes",
        "",
    ]
    lines += notes_pull_requests(entries, previous)
    link = f"{repo_url}/blob/main/CHANGELOG.md#{changelog_anchor(version, date)}"
    lines += [f"All changes are in [CHANGELOG.md]({link}).", "", CODE_SIGNING_LINE, ""]
    return "\n".join(lines)


def notes_pull_requests(entries, previous):
    """The pull request list under the internal changes, by group."""
    lines = []
    if not entries:
        lines += [f"<!-- No pull requests merged after {previous} were found. -->", ""]
    for group, guide in NOTES_GROUPS:
        listed = [entry for entry in entries if entry.group == group]
        if listed:
            lines += [f"<!-- {guide} -->", ""]
            lines += [f"- {entry.title} ({entry.refs})" for entry in listed]
            lines.append("")
    return lines


def require_version(version):
    if not VERSION.fullmatch(version):
        raise ChangelogError(f"'{version}' is not a version like 0.2.0 or 0.2.0-beta.1")


def cog_command():
    if shutil.which("cog"):
        return ["cog"]
    # mise being on PATH does not mean it has Cocogitto: ask for the binary mise.toml pins, here
    # in the repository, and run it by its path (cog runs in another folder, without mise.toml).
    mise = shutil.which("mise")
    if mise:
        try:
            found = subprocess.run([mise, "which", "cog"], cwd=ROOT, capture_output=True, text=True,
                                   encoding="utf-8", timeout=30, check=False)
        except (OSError, subprocess.TimeoutExpired):
            return None
        path = found.stdout.strip()
        if found.returncode == 0 and path and Path(path).is_file():
            return [path]
    return None


def git(root, *args):
    result = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, encoding="utf-8")
    return result.stdout.strip() if result.returncode == 0 else None


def version_key(version):
    """SemVer 2.0.0 sort key for a validated version string."""
    match = VERSION.fullmatch(version)
    if not match:
        raise ChangelogError(f"'{version}' is not a version like 0.2.0 or 0.2.0-beta.1")
    major, minor, patch, pre = match.groups()
    core = (int(major), int(minor), int(patch))
    if pre is None:
        return (core, 1, ())
    identifiers = tuple((0, int(part)) if part.isdigit() else (1, part) for part in pre.split("."))
    return (core, 0, identifiers)


def previous_tag(root, version):
    """The highest earlier release tag by semantic version; for a stable release, stable tags only.

    Under trunk-based development with short-lived release/X.Y branches (ADR-020), earlier release
    tags live on their own release/X.Y branches and are not ancestors of main or of the next
    release/X.Y branch, so tags are ordered by semantic version rather than git describe reachability.
    """
    target = version_key(version)
    stable_only = not is_pre_release(version)
    tags = (git(root, "tag", "--list", "v[0-9]*") or "").split()
    candidates = []
    for tag in tags:
        name = tag[1:]
        if not VERSION.fullmatch(name):
            continue
        if stable_only and is_pre_release(name):
            continue
        key = version_key(name)
        if key < target:
            candidates.append((key, tag))
    return max(candidates)[1] if candidates else None


def _cherry_picked_origins(root, rev_range):
    """Map each commit SHA in `rev_range` to original commit SHAs named by `git cherry-pick -x`."""
    log = git(root, "log", "--format=%x1e%H%n%B", rev_range)
    if log is None:
        raise ChangelogError(f"git log {rev_range} failed")
    origins = {}
    for record in filter(None, log.split("\x1e")):
        commit_id, _, body = record.partition("\n")
        commit_id = commit_id.strip()
        if not commit_id:
            continue
        found = set(CHERRY_PICKED_FROM.findall(body))
        if found:
            origins[commit_id] = found
    return origins


def already_released_commits(root, since):
    """Commits in `since..HEAD` that already shipped in `since` via cherry-pick.

    When `since` lives on an earlier release/X.Y branch (not an ancestor of HEAD), a fix that
    landed on main and was cherry-picked onto that branch still appears in `since..HEAD` under its
    main SHA. Drop commits that match `HEAD..since` either by git patch-id (`--cherry-mark`) or by
    `git cherry-pick -x` origin SHA (covering cherry-picks edited to resolve conflicts).
    """
    if git(root, "merge-base", "--is-ancestor", since, "HEAD") is not None:
        return set()
    marked = git(root, "rev-list", "--cherry-mark", "--right-only", "--no-merges", f"{since}...HEAD")
    if marked is None:
        raise ChangelogError(f"git rev-list {since}...HEAD failed")
    excluded = {line[1:] for line in marked.splitlines() if line.startswith("=")}
    since_origins = set().union(*_cherry_picked_origins(root, f"HEAD..{since}").values())
    if since_origins:
        excluded |= since_origins
        for commit_id, origins in _cherry_picked_origins(root, f"{since}..HEAD").items():
            if origins & since_origins:
                excluded.add(commit_id)
    return excluded


def pre_release_tags(root, version):
    """The betas of a stable version that HEAD contains, oldest first, without the v."""
    if is_pre_release(version):
        return []
    tags = (git(root, "tag", "--merged", "HEAD", "--list", f"v{version}-*") or "").split()
    return sorted((tag[1:] for tag in tags if VERSION.fullmatch(tag[1:])), key=version_key)


def read_commits(root, since):
    command = cog_command()
    if command is None:
        raise ChangelogError("Cocogitto (cog) is not installed; see docs/development.md")
    result = subprocess.run([*command, "changelog", f"{since}..HEAD", "-t", str(TEMPLATE)], cwd=root,
                            capture_output=True, text=True, encoding="utf-8")
    if result.returncode != 0:
        raise ChangelogError(f"cog changelog failed:\n{result.stderr.strip()}")
    commits = parse_commits(result.stdout.splitlines(), load_type_titles(Path(root) / "cog.toml"))
    excluded = already_released_commits(root, since)
    if excluded:
        commits = [commit for commit in commits if commit.id not in excluded]
    files = commit_files(root, since)
    return [replace(commit, files=files.get(commit.id, ())) for commit in commits]


def commit_files(root, since):
    """The paths each commit of since..HEAD changed, by commit id. A move counts both paths, and the
    paths are not quoted, so the result does not depend on the Git settings of the clone."""
    log = git(root, "-c", "core.quotePath=false", "log", "--no-renames", "--name-only", "--format=%x1e%H", f"{since}..HEAD")
    if log is None:
        raise ChangelogError(f"git log {since}..HEAD failed")
    files = {}
    for record in filter(None, (part.strip("\n") for part in log.split("\x1e"))):
        commit_id, *paths = record.split("\n")
        files[commit_id.strip()] = tuple(path for path in paths if path)
    return files


def build_section(root, version, text, date=None, ruled=None):
    require_version(version)
    if git(root, "rev-parse", "-q", "--verify", f"refs/tags/v{version}"):
        raise ChangelogError(f"the tag v{version} already exists; set the next version in native/app/Cargo.toml first")
    since = previous_tag(root, version)
    if not since:
        raise ChangelogError("no earlier release tag (v*) was found")
    date = section_date(text, version) or date or datetime.date.today().isoformat()
    return render_section(version, date, since, read_commits(root, since), included=pre_release_tags(root, version),
                          ruled=ruled)


def merged_pull_requests(root, since):
    """The pull request that brought in each commit of since..HEAD, by commit id.

    Walks HEAD's first-parent line oldest first. A merge commit "Merge pull request #N" brings in
    the commits of its second parent that the first parent lacks; a squashed or rebased commit
    ends with "(#N)". A commit belongs to the first pull request that brought it in."""
    log = git(root, "log", "--first-parent", "--reverse", "--format=%H%x1f%P%x1f%s%x1f%b%x1e", f"{since}..HEAD")
    if log is None:
        raise ChangelogError(f"git log {since}..HEAD failed")
    pulls = {}
    for record in filter(None, (part.strip("\n") for part in log.split("\x1e"))):
        commit_id, parents, subject, body = record.split("\x1f", 3)
        parents = parents.split()
        merged = MERGED_PULL.match(subject)
        if merged and len(parents) == 2:
            title = next((line.strip() for line in body.splitlines() if line.strip()), subject)
            pull = PullRequest(int(merged["number"]), title)
            for brought in (git(root, "rev-list", f"{parents[0]}..{parents[1]}") or "").split():
                pulls.setdefault(brought, pull)
            continue
        squashed = SQUASHED_PULL.search(subject)
        if squashed:
            pulls.setdefault(commit_id, PullRequest(int(squashed["number"]), subject[:squashed.start()]))
    return pulls


def build_notes_scaffold(root, version, text, date=None):
    """The scaffold of a stable version's notes, from the same commits as `print`."""
    require_version(version)
    if is_pre_release(version):
        raise ChangelogError(f"{version} is a pre-release; {NOTES_DIR.as_posix()} holds the notes of stable releases "
                             "(a beta's notes come from release-notes)")
    if git(root, "rev-parse", "-q", "--verify", f"refs/tags/v{version}"):
        raise ChangelogError(f"the tag v{version} already exists; set the next version in native/app/Cargo.toml first")
    since = previous_tag(root, version)
    if not since:
        raise ChangelogError("no earlier release tag (v*) was found")
    written = section_date(text, version)
    entries = notes_entries(read_commits(root, since), merged_pull_requests(root, since))
    scaffold = notes_scaffold(version, written or date or datetime.date.today().isoformat(), since, entries)
    return scaffold, written is not None


def draft_checklist(text):
    """The English version of the release draft checklist (docs/release-draft-template.md), which the
    draft carries in a comment. The release notes are in English only (decision of 2026-11-29), so the
    link to the Japanese version and everything from the divider on are left out."""
    lines = []
    for line in text.split("\n"):
        if line.strip() == "---":
            break
        if not re.fullmatch(r"\[日本語版\]\(#[^)]*\)", line.strip()):
            lines.append(line)
    return re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).strip()


def utf8_output():
    """Write stdout and stderr as UTF-8 whatever the console's encoding is. Commit summaries and the
    files the notes are made from can hold characters (Japanese UI words, emoji, 〜) that a Windows
    console's code page such as cp1252 cannot encode."""
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is not None:
            reconfigure(encoding="utf-8")


def main(argv=None):
    utf8_output()
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("write", "print", "check", "release-notes", "scaffold-notes"))
    parser.add_argument("--version", help="defaults to native/app/Cargo.toml's version")
    parser.add_argument("--date", help="the date of a new section (YYYY-MM-DD); defaults to today")
    parser.add_argument("--force", action="store_true", help="replace a section that would come out differently")
    parser.add_argument("--output", help="release-notes: the file to write; scaffold-notes: the file to start "
                                         "instead of docs/release-notes/<version>.md (never overwritten)")
    parser.add_argument("--root", default=str(ROOT), help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    root = Path(args.root)
    version = args.version or tomllib.loads((root / "native/app/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    path = root / "CHANGELOG.md"
    text = path.read_text(encoding="utf-8") if path.exists() else ""
    try:
        if args.command == "check":
            if is_pre_release(version):
                print(f"{version} is a pre-release; CHANGELOG.md lists stable releases only")
            else:
                section_text(text, version)
                print(f"CHANGELOG.md has a section for {version}")
        elif args.command == "release-notes":
            checklist = ""
            if TEMPLATE_CHECKLIST.exists():
                checklist = draft_checklist(TEMPLATE_CHECKLIST.read_text(encoding="utf-8"))
            section = build_section(root, version, text) if is_pre_release(version) else section_text(text, version)
            notes = release_notes(section, version, checklist=checklist)
            if args.output:
                Path(args.output).parent.mkdir(parents=True, exist_ok=True)
                Path(args.output).write_text(notes, encoding="utf-8", newline="\n")
            else:
                sys.stdout.write(notes)
        elif args.command == "scaffold-notes":
            target = Path(args.output) if args.output else root / NOTES_DIR / f"{version}.md"
            # Checked before the commits are read, and again by the exclusive open below: the file
            # may already hold notes written by hand.
            if target.exists():
                raise ChangelogError(f"{target} already exists; it is never overwritten (delete it to start again)")
            scaffold, dated = build_notes_scaffold(root, version, text, args.date)
            target.parent.mkdir(parents=True, exist_ok=True)
            try:
                with target.open("x", encoding="utf-8", newline="\n") as file:
                    file.write(scaffold)
            except FileExistsError:
                raise ChangelogError(f"{target} already exists; it is never overwritten (delete it to start again)") from None
            print(f"started the notes for {version} in {target}")
            if not dated:
                print(f"CHANGELOG.md has no section for {version} yet: the link at the end uses the date "
                      f"{args.date or 'of today'}; check it after `write`", file=sys.stderr)
        else:
            ruled = []
            section = build_section(root, version, text, args.date, ruled=ruled)
            if args.command == "write" and is_pre_release(version):
                raise ChangelogError(f"{version} is a pre-release; only stable releases are written to CHANGELOG.md "
                                     "(its release notes come from release-notes)")
            if args.command == "print":
                sys.stdout.write(section)
            else:
                updated = update_changelog(text, version, section, force=args.force)
                if updated == text:
                    print(f"CHANGELOG.md already has this section for {version}; nothing changed")
                else:
                    path.write_text(updated, encoding="utf-8", newline="\n")
                    print(f"wrote the section for {version} to CHANGELOG.md")
            sys.stderr.write(ruled_report(ruled))
    except ChangelogError as error:
        print(f"changelog: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
