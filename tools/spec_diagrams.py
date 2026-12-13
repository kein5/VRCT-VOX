#!/usr/bin/env python3
"""Generate the diagram pages of the specification's reference (docs/spec/reference/).

Each diagram in DIAGRAMS is a page of its own, made from sources in the repository and committed
next to the other generated reference pages (decision 1 of docs/design/reference-diagrams/README.md).
A page holds Mermaid diagrams and tables that give the same content as text, the English version
first and the Japanese version after it (decision 5): the labels inside the diagrams are English
in both versions, and the headings, the text, the tables and each diagram's accessible title and
description are in the version's language.

    python tools/spec_diagrams.py --write                  # regenerate every page
    python tools/spec_diagrams.py --check                  # exit 1 when a source has a problem or a page is out of date
    python tools/spec_diagrams.py --check --only <name>    # one diagram (repeat --only for more)

The helpers below keep every page to the rules tools/component_map.py set for Mermaid 11 and 12:
a note at the top that names the tool, the sources and the command; quoted labels with the
characters that would end or mark them up escaped (#amp; #quot; #lt; #gt;); node ids that are not
Mermaid keywords; subgraph titles on one line (Mermaid 11 hides a second line behind the nodes);
the ELK setting that keeps dashed lines dashed in Mermaid 12 on a flowchart with one; accTitle
and accDescr in every diagram; and output that is the same on every system, in a fixed order with
LF line endings. A page is checked against tools/bilingual_docs.py before it is written.

Only the standard library is used (tomllib needs Python 3.11), so that `check --scope tooling`
runs it on Windows, where CI has no Rust. Messages are ASCII apart from quoted values, and stdout
replaces what a Windows console cannot print.
"""

from __future__ import annotations

import argparse
import posixpath
import re
import sys
import tempfile
import tomllib
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import bilingual_docs  # noqa: E402

TOOL = PurePosixPath("tools/spec_diagrams.py")
COMMAND = "python tools/spec_diagrams.py --write"
# The mise task that runs COMMAND (mise.toml); `mise run spec` runs it too.
TASK = "mise run diagrams"
LANGS = ("en", "ja")

# The words Mermaid's flowchart and state diagram grammars read as keywords, in lower case: a node
# or state with one of them as its id ends the diagram or changes its meaning.
RESERVED_IDS = frozenset({
    # flowchart
    "end", "graph", "flowchart", "subgraph", "direction", "style", "class", "classdef", "click",
    "linkstyle", "default", "acctitle", "accdescr", "call", "href",
    # stateDiagram-v2
    "state", "note", "as", "fork", "join", "choice", "hide", "scale", "concurrent",
})
NODE_ID = re.compile(r"[A-Za-z][A-Za-z0-9_]*")
KINDS = ("flowchart TB", "flowchart LR", "stateDiagram-v2")
# A flowchart's dashed link, with or without an arrow head and a label.
DASHED = re.compile(r"\s-\.+-?>?(?:\|.*?\|)?\s")


class Text(NamedTuple):
    """A text in both languages."""

    en: str
    ja: str

    def __call__(self, lang: str) -> str:
        return self.en if lang == "en" else self.ja


@dataclass
class Report:
    """What a diagram's build found. A page with an error is not written."""

    errors: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    def error(self, message: str) -> None:
        self.errors.append(message)

    def warning(self, message: str) -> None:
        self.warnings.append(f"warning: {message}")


@dataclass(frozen=True)
class Diagram:
    """A generated page: its name for --only, where it goes, what it is made from and how."""

    name: str
    page: PurePosixPath
    # The sources, as the note at the top of the page names them.
    sources: str
    # The page's text from the repository at the root given, or None when the sources have a problem
    # (each one reported).
    build: Callable[[Path, Report], str | None]


# --- text for Mermaid and for Markdown ----------------------------------------------------------------

def mermaid_text(value: str) -> str:
    """Text for a quoted Mermaid label, with the characters that would end or mark up the label escaped."""
    return value.replace("&", "#amp;").replace('"', "#quot;").replace("<", "#lt;").replace(">", "#gt;")


def one_line(value: str, what: str, report: Report) -> str:
    """`value` when it is one line of text without spaces at either end; otherwise an error."""
    if not value or value != value.strip() or "\n" in value or "\r" in value:
        report.error(f"{what} must be one line of text without spaces at either end: {value!r}")
    return value


def node_id(value: str, what: str, report: Report) -> str:
    """`value` when Mermaid can take it as a node or state id; otherwise an error."""
    if not NODE_ID.fullmatch(value):
        report.error(f"{what}: id {value!r} must be letters, digits and '_', starting with a letter")
    elif value.lower() in RESERVED_IDS:
        report.error(f"{what}: id {value!r} is a Mermaid keyword")
    return value


def subgraph(identifier: str, title: str, what: str, report: Report) -> str:
    """The line that opens a flowchart's subgraph, with its title kept on one line."""
    node_id(identifier, what, report)
    one_line(title, f"{what}: the subgraph's title", report)
    if re.search(r"<br\s*/?>", title, re.IGNORECASE):
        report.error(f"{what}: the subgraph's title must stay on one line (Mermaid 11 hides a second line)")
    return f'subgraph {identifier}["{mermaid_text(title)}"]'


def mermaid(kind: str, title: str, description: str, body: Iterable[str], report: Report) -> list[str]:
    """A Mermaid block of `kind` with its accessible title and description and the lines of `body`
    (indented by the caller). A flowchart with a dashed link gets the setting that keeps it dashed."""
    if kind not in KINDS:
        report.error(f"diagram kind {kind!r} is not one of {', '.join(KINDS)}")
    one_line(title, "accTitle", report)
    one_line(description, "accDescr", report)
    body = list(body)
    lines = ["```mermaid"]
    # Mermaid 12 lays a flowchart out with ELK, which draws a hop where two lines cross and then
    # redraws the dashed line of a hop as a solid one; the front matter turns the hops off. Mermaid
    # 11 ignores the setting.
    if kind.startswith("flowchart") and any(DASHED.search(f" {line} ") for line in body):
        lines += ["---", "config:", "  elk:", "    lineHops: false", "---"]
    lines += [kind, f"  accTitle: {title}", f"  accDescr: {description}", *body, "```"]
    return lines


def cell(value: str) -> str:
    """Text for a Markdown table cell: on one line, with '|' escaped and no HTML tags."""
    return re.sub(r"\s+", " ", value).replace("|", "\\|").replace("<", "&lt;").replace(">", "&gt;").strip()


def code(value: str) -> str:
    """Inline code for a table cell."""
    return f"`{value}`"


def table(head: Iterable[str], rows: Iterable[Iterable[str]]) -> list[str]:
    """A Markdown table. The cells are given as they are to be written (see `cell`)."""
    head = list(head)
    return ["| " + " | ".join(head) + " |", "|" + "|".join("---" for _ in head) + "|",
            *("| " + " | ".join(row) + " |" for row in rows)]


# --- the page ---------------------------------------------------------------------------------------

def note(diagram: Diagram) -> str:
    return (f"<!-- Generated by {TOOL} from {diagram.sources}. Do not edit by hand; "
            f"run `{TASK}`. -->")


def page(diagram: Diagram, title: Text, version: Callable[[str], list[str]], report: Report) -> str:
    """The page: the note, the English version under `title.en` with the link to the Japanese one,
    the divider, then the Japanese version under `title.ja` and the suffix bilingual_docs reads.
    `version(lang)` gives the lines of a version below its title."""
    japanese_title = title.ja + bilingual_docs.JA_SUFFIX
    lines = [note(diagram), "", f"# {title.en}", "",
             f"[日本語版](#{bilingual_docs.anchor(japanese_title)})", "", *version("en")]
    while lines[-1] == "":
        lines.pop()
    lines += ["", bilingual_docs.DIVIDER, "", f"# {japanese_title}", "", *version("ja")]
    text = "\n".join(line.rstrip() for line in lines).rstrip("\n") + "\n"
    for problem in bilingual_problems(diagram.page, text):
        report.error(f"{diagram.page} would not pass {PurePosixPath('tools/bilingual_docs.py')}: {problem}")
    return text


def bilingual_problems(path: PurePosixPath, text: str) -> list[str]:
    """What tools/bilingual_docs.py would report on `text` at `path`."""
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder, path)
        file.parent.mkdir(parents=True)
        file.write_text(text, encoding="utf-8", newline="\n")
        errors: list[str] = []
        bilingual_docs.check_file(Path(folder), path.as_posix(), errors)
    return errors


# --- reading TOML -------------------------------------------------------------------------------------

def read_toml(root: Path, path: PurePosixPath | str, report: Report) -> dict | None:
    """The TOML file at `path` (from the root), or None when it is missing or not valid TOML."""
    try:
        return tomllib.loads((root / path).read_text(encoding="utf-8"))
    except FileNotFoundError:
        report.error(f"{path} does not exist")
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        report.error(f"{path}: cannot be read as TOML ({exc})")
    return None


def field_text(table: dict, key: str, where: str, report: Report) -> str:
    """A field holding one line of text; '' when it is absent or not valid."""
    value = table.get(key)
    if value is None:
        report.error(f"{where}: missing '{key}'")
        return ""
    if not isinstance(value, str):
        report.error(f"{where}: '{key}' must be one line of text")
        return ""
    return one_line(value, f"{where}: '{key}'", report)


def tables(data: dict, key: str, where: PurePosixPath | str, report: Report) -> list[dict]:
    entries = data.get(key, [])
    if not isinstance(entries, list) or not all(isinstance(entry, dict) for entry in entries):
        report.error(f"{where}: write each {key} as a [[{key}]] table")
        return []
    return entries


def known_fields(table: dict, allowed: tuple[str, ...], where: str, report: Report) -> None:
    for key in table:
        if key not in allowed:
            report.error(f"{where}: unknown field '{key}'")


# --- the crate dependencies (docs/spec/reference/crate-dependencies.md) --------------------------------
#
# The packages of the root Cargo workspace (Cargo.toml, #1353) and the dependencies between them, as
# their manifests give them, with the parts outside Cargo from tools/crate_dependencies.toml
# (decision 6 of the design). The manifests are read here with tomllib, so that the check needs no
# Rust; tests/devtools/test_spec_diagrams.py compares what is read with `cargo metadata` where Cargo
# is installed.

CRATES_DATA = PurePosixPath("tools/crate_dependencies.toml")
CRATES_PAGE = PurePosixPath("docs/spec/reference/crate-dependencies.md")
# The tables of a manifest that name dependencies, and their kind as `cargo metadata` gives it.
DEPENDENCY_TABLES = {"dependencies": "normal", "dev-dependencies": "dev", "build-dependencies": "build"}
LAYERS = ("entry", "hub", "domain", "foundation")
PART_KINDS = ("helper", "ui")
PART_FIELDS = ("id", "path", "kind", "role", "role_ja")
LINK_FIELDS = ("from", "to", "label", "label_ja")

CRATE_WORDS = {
    "title": Text("Crate dependencies", "クレートの依存"),
    "intro": Text(
        "This page shows the packages of the Cargo workspace (`Cargo.toml`, "
        "[#1353](https://github.com/kein5/astarot/issues/1353)) and the dependencies between them, as their "
        "manifests give them, with the parts of ASTAROT that are not Cargo packages. The code names of the "
        "components and the repositories kept outside ASTAROT are on the [component map](component-map.md).",
        "Cargoのワークスペース（`Cargo.toml`、[#1353](https://github.com/kein5/astarot/issues/1353)）の"
        "パッケージと、その間の依存を、マニフェストに書いてあるとおりに示す。"
        "Cargoのパッケージでない、ASTAROTの部品も載せる。コンポーネントのコードネームと、"
        "ASTAROTの外に置くリポジトリは、[構成図](component-map.md)にある。"),
    "diagram": Text("Diagram", "図"),
    "diagram_title": Text("Crate dependencies of ASTAROT", "ASTAROTのクレートの依存"),
    "description": Text(
        "The packages of the Cargo workspace by layer and the dependencies between them.",
        "Cargoのワークスペースのパッケージを層ごとに並べ、その間の依存を示した図。"),
    "lines": Text(
        "A solid line is a dependency of every build, and a dashed line with a label is one that only some "
        "systems or a feature turn on. The diagram leaves out a solid line that a path of other solid lines "
        "already implies; the tables below list every dependency.",
        "実線は、どのビルドでも使う依存である。ラベルの付いた破線は、一部のOSか機能を選んだときだけ使う依存である。"
        "ほかの実線をたどって届く実線は図から省く。下の表には、すべての依存を載せる。"),
    "layers": Text("Layers", "層"),
    "layer_columns": (Text("Layer", "層"), Text("Packages", "パッケージ"), Text("Rule", "決め方")),
    "packages": Text("Packages", "パッケージ"),
    "package_columns": (Text("Package", "パッケージ"), Text("Folder", "フォルダー"), Text("Layer", "層"),
                        Text("Depends on", "依存先"), Text("Used by", "依存元"),
                        Text("Dev and build dependencies", "試験とビルドの依存")),
    "outside": Text("Outside Cargo", "Cargoの外"),
    "outside_columns": (Text("Part", "部品"), Text("Kind", "種類"), Text("Role", "役割"), Text("Used by", "使うパッケージ")),
    "updating": Text("Updating this page", "このページの更新"),
    "updating_text": Text(
        "The packages and their dependencies come from the Cargo manifests: `Cargo.toml` at the root and the "
        "manifest of each member. The parts outside Cargo and the lines to them are edited only in "
        f"`{CRATES_DATA}`. After changing either, regenerate this page with `{TASK}` (`{COMMAND}`). `check` fails "
        "while the "
        "page is out of date, and while a folder in `native/` is neither a member of the workspace nor a part in "
        f"`{CRATES_DATA}` (`tests/devtools/test_spec_diagrams.py`). Where Cargo is installed, the same test "
        "compares the dependencies this page reads with those of `cargo metadata`.",
        "パッケージとその依存は、Cargoのマニフェスト（ルートの`Cargo.toml`と各メンバーのマニフェスト）から読む。"
        f"Cargoの外の部品と、そこへの線は、`{CRATES_DATA}`だけで直す。"
        f"どちらかを変えたら、`{TASK}`（`{COMMAND}`）でこのページを作り直す。"
        "ページが古いままのときと、`native/`のフォルダーがワークスペースのメンバーでも"
        f"`{CRATES_DATA}`の部品でもないときは、`check`が失敗する（`tests/devtools/test_spec_diagrams.py`）。"
        "Cargoが入っている環境では、同じ試験が、このページが読む依存を`cargo metadata`の依存と比べる。"),
    "layer_names": {
        "entry": Text("Entrypoints and workers", "入口とワーカー"),
        "hub": Text("Core", "中核"),
        "domain": Text("Domain crates", "機能のクレート"),
        "foundation": Text("Foundation crates", "土台のクレート"),
    },
    "layer_rules": {
        "entry": Text("No package of the workspace depends on it", "ワークスペースのどのパッケージも依存しない"),
        "hub": Text("Only entrypoints depend on it, and it depends on packages of the workspace",
                    "入口だけが依存し、ワークスペースのパッケージに依存する"),
        "domain": Text("Other packages depend on it, and it depends on packages of the workspace",
                       "ほかのパッケージが依存し、ワークスペースのパッケージに依存する"),
        "foundation": Text("It depends on no package of the workspace", "ワークスペースのパッケージに依存しない"),
    },
    "outside_text": Text(
        "The packages below start C helpers built by `tools/build_voice_gate.py`.",
        "次のパッケージは `tools/build_voice_gate.py` でビルドした C の補助プログラムを起動します。"),
    "outside_diagram_title": Text("Parts of ASTAROT outside Cargo", "Cargoの外のASTAROTの部品"),
    "outside_description": Text(
        "The C helper programs, and the packages of the workspace that start them.",
        "Cの補助プログラムと、それを起動するワークスペースのパッケージ。"),
    "kinds": {"helper": Text("C helper program", "Cの補助プログラム"), "ui": Text("UI", "画面")},
    "optional": Text("optional", "任意"),
    "feature": Text("feature", "機能"),
    "build": Text("build", "ビルド"),
    "itself": Text("itself", "自身"),
}


@dataclass(frozen=True)
class Dependency:
    """One dependency between packages of the workspace, as one manifest table names it."""

    source: str
    target: str
    # "normal", "dev" or "build", as `cargo metadata` names them.
    kind: str
    # The target table it is under (`cfg(...)` or a target triple); '' for every system.
    platform: str = ""
    optional: bool = False
    # The source's features that turn an optional dependency on.
    features: tuple[str, ...] = ()


@dataclass
class Part:
    id: str
    path: str
    kind: str
    role: Text


@dataclass
class Link:
    source: str
    target: str
    label: Text


@dataclass
class Workspace:
    # Package name -> its folder from the root.
    folders: dict[str, str]
    dependencies: list[Dependency]
    parts: list[Part] = field(default_factory=list)
    links: list[Link] = field(default_factory=list)


def workspace_members(root: Path, report: Report) -> tuple[list[str], dict]:
    """The member folders of the root workspace and its shared [workspace.dependencies]."""
    data = read_toml(root, "Cargo.toml", report)
    if data is None:
        return [], {}
    workspace = data.get("workspace")
    if not isinstance(workspace, dict) or not isinstance(workspace.get("members"), list):
        report.error("Cargo.toml: no [workspace] with a list of members")
        return [], {}
    excluded = {posixpath.normpath(path) for path in workspace.get("exclude", []) if isinstance(path, str)}
    folders: list[str] = []
    for pattern in workspace["members"]:
        if not isinstance(pattern, str):
            report.error("Cargo.toml: each workspace member is a folder or a glob pattern")
            continue
        found = sorted(path.relative_to(root).as_posix() for path in root.glob(pattern) if (path / "Cargo.toml").is_file())
        if not found:
            report.error(f"Cargo.toml: the workspace member {pattern!r} has no Cargo.toml")
        folders += [folder for folder in found if folder not in excluded and folder not in folders]
    shared = workspace.get("dependencies", {})
    return folders, shared if isinstance(shared, dict) else {}


def manifest_tables(manifest: dict) -> list[tuple[str, str, dict]]:
    """(kind, platform, table) of each dependency table in a manifest, the target tables included."""
    found = [(kind, "", manifest[name]) for name, kind in DEPENDENCY_TABLES.items() if isinstance(manifest.get(name), dict)]
    targets = manifest.get("target", {})
    for platform, target in sorted(targets.items() if isinstance(targets, dict) else []):
        if isinstance(target, dict):
            found += [(kind, platform, target[name]) for name, kind in DEPENDENCY_TABLES.items()
                      if isinstance(target.get(name), dict)]
    return found


def enabling_features(manifest: dict, key: str) -> tuple[str, ...]:
    """The features of a manifest that turn on its optional dependency `key`."""
    features = manifest.get("features", {})
    names = []
    for feature, enables in sorted(features.items() if isinstance(features, dict) else []):
        if isinstance(enables, list) and any(isinstance(item, str) and
                                             (item == f"dep:{key}" or item.split("/")[0].rstrip("?") == key)
                                             for item in enables):
            names.append(feature)
    return tuple(names)


def read_workspace(root: Path, report: Report) -> Workspace | None:
    """The packages of the workspace and the dependencies between them, or None when Cargo.toml has a problem."""
    folders, shared = workspace_members(root, report)
    if not folders:
        return None
    manifests: dict[str, dict] = {}
    names: dict[str, str] = {}
    for folder in folders:
        manifest = read_toml(root, f"{folder}/Cargo.toml", report)
        package = manifest.get("package") if manifest else None
        name = package.get("name") if isinstance(package, dict) else None
        if manifest is None:
            continue
        if not isinstance(name, str):
            report.error(f"{folder}/Cargo.toml: the workspace member has no [package] name")
            continue
        if name in names.values():
            report.error(f"{folder}/Cargo.toml: the package name {name} is used twice")
            continue
        manifests[folder], names[folder] = manifest, name

    dependencies: list[Dependency] = []
    for folder, manifest in manifests.items():
        for kind, platform, table in manifest_tables(manifest):
            for key, spec in sorted(table.items()):
                if not isinstance(spec, dict):
                    continue  # a version: from a registry
                base: dict = {}
                if spec.get("workspace") is True:
                    base = shared.get(key, {}) if isinstance(shared.get(key), dict) else {}
                    path = base.get("path")
                    target = posixpath.normpath(path) if isinstance(path, str) else None
                else:
                    path = spec.get("path")
                    target = posixpath.normpath(posixpath.join(folder, path)) if isinstance(path, str) else None
                if target is None:
                    continue  # from a registry or a Git repository
                where = f"{folder}/Cargo.toml: the dependency {key}"
                if target not in names:
                    report.error(f"{where} is at {target}, which is not a member of the workspace")
                    continue
                package = spec.get("package", base.get("package", key))
                if package != names[target]:
                    report.error(f"{where} names the package {package}, but {target} holds {names[target]}")
                    continue
                optional = spec.get("optional") is True
                dependencies.append(Dependency(names[folder], names[target], kind, platform, optional,
                                               enabling_features(manifest, key) if optional else ()))
    return Workspace({name: folder for folder, name in names.items()},
                     sorted(set(dependencies), key=lambda d: (d.source, d.target, d.kind, d.platform)))


def read_parts(root: Path, workspace: Workspace, report: Report) -> None:
    """The parts outside Cargo and the lines to them, from the data file, into `workspace`."""
    data = read_toml(root, CRATES_DATA, report)
    if data is None:
        return
    for key in data:
        if key not in ("part", "link"):
            report.error(f"{CRATES_DATA}: unknown table '{key}'")
    member_folders = set(workspace.folders.values())
    for number, table in enumerate(tables(data, "part", CRATES_DATA, report), 1):
        where = f"{CRATES_DATA}: part {number}"
        known_fields(table, PART_FIELDS, where, report)
        part = Part(id=field_text(table, "id", where, report), path=field_text(table, "path", where, report),
                    kind=field_text(table, "kind", where, report),
                    role=Text(field_text(table, "role", where, report), field_text(table, "role_ja", where, report)))
        if part.id:
            node_id(part.id, where, report)
        if part.kind and part.kind not in PART_KINDS:
            report.error(f"{where}: kind must be one of {', '.join(PART_KINDS)}")
        if part.path:
            if part.path != posixpath.normpath(part.path) or part.path.startswith(("/", "..")):
                report.error(f"{where}: path must be a plain folder path in the repository")
            elif not (root / part.path).is_dir():
                report.error(f"{where}: path {part.path} is not a folder in the repository")
            elif part.path in member_folders or (root / part.path / "Cargo.toml").is_file():
                report.error(f"{where}: {part.path} is a Cargo package; the manifests give it")
        workspace.parts.append(part)
    ids = [part.id for part in workspace.parts]
    taken = {crate_node(name) for name in workspace.folders}
    for part_id in sorted({i for i in ids if ids.count(i) > 1 or i in taken}):
        report.error(f"{CRATES_DATA}: id '{part_id}' is used twice")
    paths = [part.path for part in workspace.parts]
    for path in sorted({p for p in paths if paths.count(p) > 1}):
        report.error(f"{CRATES_DATA}: path {path} is given twice")

    for number, table in enumerate(tables(data, "link", CRATES_DATA, report), 1):
        where = f"{CRATES_DATA}: link {number}"
        known_fields(table, LINK_FIELDS, where, report)
        link = Link(source=field_text(table, "from", where, report), target=field_text(table, "to", where, report),
                    label=Text(field_text(table, "label", where, report), field_text(table, "label_ja", where, report)))
        if link.source and link.source not in workspace.folders:
            report.error(f"{where}: 'from' names {link.source}, which is not a package of the workspace")
        if link.target and link.target not in ids:
            report.error(f"{where}: 'to' names {link.target}, which is not a part")
        workspace.links.append(link)
    linked = {link.target for link in workspace.links}
    for part in workspace.parts:
        if part.id and part.id not in linked:
            report.error(f"{CRATES_DATA}: no link goes to the part {part.id}")

    # Every folder in native/ is a member of the workspace or a part, so that none goes missing.
    listed = member_folders | set(paths)
    for folder in sorted(path.relative_to(root).as_posix() for path in (root / "native").glob("*") if path.is_dir()):
        if folder not in listed:
            report.error(f"{folder} is neither a member of the Cargo workspace nor a part in {CRATES_DATA}")


def crate_node(name: str) -> str:
    return name.replace("-", "_")


def build_dependencies(workspace: Workspace) -> dict[tuple[str, str], list[Dependency]]:
    """The dependencies of the builds, by (source, target), without a package's own."""
    pairs: dict[tuple[str, str], list[Dependency]] = {}
    for dependency in workspace.dependencies:
        if dependency.kind == "normal" and dependency.source != dependency.target:
            pairs.setdefault((dependency.source, dependency.target), []).append(dependency)
    return pairs


def unconditional(dependencies: list[Dependency]) -> bool:
    return any(not d.platform and not d.optional for d in dependencies)


def layers(workspace: Workspace) -> dict[str, str]:
    """Each package's layer, from the dependencies of the builds alone."""
    pairs = build_dependencies(workspace)
    uses = {name: {target for source, target in pairs if source == name} for name in workspace.folders}
    used_by = {name: {source for source, target in pairs if target == name} for name in workspace.folders}
    entries = {name for name in workspace.folders if not used_by[name]}
    layer = {}
    for name in workspace.folders:
        if name in entries:
            layer[name] = "entry"
        elif not uses[name]:
            layer[name] = "foundation"
        elif used_by[name] <= entries:
            layer[name] = "hub"
        else:
            layer[name] = "domain"
    return layer


def drawn_dependencies(workspace: Workspace) -> list[tuple[str, str, list[Dependency]]]:
    """The dependencies the diagram draws: every conditional one, and each unconditional one that no
    path of other unconditional ones implies (a transitive reduction)."""
    pairs = build_dependencies(workspace)
    solid = {pair for pair, dependencies in pairs.items() if unconditional(dependencies)}
    after: dict[str, set[str]] = {}
    for source, target in solid:
        after.setdefault(source, set()).add(target)

    def reaches(start: str, goal: str) -> bool:
        seen, queue = set(), [start]
        while queue:
            name = queue.pop()
            if name == goal:
                return True
            if name not in seen:
                seen.add(name)
                queue += after.get(name, ())
        return False

    drawn = []
    for (source, target), dependencies in sorted(pairs.items()):
        if (source, target) in solid and any(reaches(other, target) for other in after[source] if other != target):
            continue
        drawn.append((source, target, dependencies))
    return drawn


def platform_name(platform: str) -> str:
    """A target table's name as a label: `cfg(target_os = "linux")` is linux, `cfg(windows)` is windows."""
    inner = platform[4:-1].strip() if platform.startswith("cfg(") and platform.endswith(")") else platform
    found = re.fullmatch(r'target_os\s*=\s*"([^"]+)"', inner)
    return found[1] if found else inner


def condition(dependencies: list[Dependency], lang: str) -> str:
    """When a conditional dependency applies, as a short text: its systems, or 'optional'."""
    if unconditional(dependencies):
        return ""
    words = []
    platforms = sorted({platform_name(d.platform) for d in dependencies if d.platform})
    if platforms:
        words.append(" / ".join(platforms))
    if any(d.optional for d in dependencies):
        features = sorted({feature for d in dependencies for feature in d.features})
        word = CRATE_WORDS["optional"](lang)
        if features:
            word += (", " if lang == "en" else "、") + CRATE_WORDS["feature"](lang) + (" " if lang == "en" else "") \
                + listed((code(feature) for feature in features), lang)
        words.append(word)
    return ("; " if lang == "en" else "；").join(words)


def crate_diagram(workspace: Workspace, lang: str, report: Report) -> list[str]:
    words = CRATE_WORDS
    layer = layers(workspace)
    body = []
    for name in LAYERS:
        members = sorted(package for package in workspace.folders if layer[package] == name)
        if not members:
            continue
        body.append(f"  {subgraph(name, words['layer_names'][name].en, CRATES_PAGE.as_posix(), report)}")
        for package in members:
            label = f"<b>{mermaid_text(package)}</b><br/>{mermaid_text(workspace.folders[package])}"
            body.append(f'    {node_id(crate_node(package), CRATES_PAGE.as_posix(), report)}["{label}"]')
        body.append("  end")
    for source, target, dependencies in drawn_dependencies(workspace):
        when = condition(dependencies, "en").replace("`", "")
        line = f'-.->|"{mermaid_text(when)}"|' if when else "-->"
        body.append(f"  {crate_node(source)} {line} {crate_node(target)}")
    return mermaid("flowchart TB", words["diagram_title"](lang), words["description"](lang), body, report)


def outside_diagram(workspace: Workspace, lang: str, report: Report) -> list[str]:
    """The parts outside Cargo and the packages that start them, apart from the crates' diagram
    so that its lines do not cross the whole of it."""
    words = CRATE_WORDS
    body = []
    for package in sorted({link.source for link in workspace.links}):
        label = f"<b>{mermaid_text(package)}</b><br/>{mermaid_text(workspace.folders[package])}"
        body.append(f'  {crate_node(package)}["{label}"]')
    for part in sorted(workspace.parts, key=lambda p: p.path):
        label = f"<b>{mermaid_text(part.path)}</b><br/>{mermaid_text(words['kinds'][part.kind].en)}"
        body.append(f'  {part.id}["{label}"]')
    for link in sorted(workspace.links, key=lambda link: (link.source, link.target)):
        body.append(f'  {crate_node(link.source)} -->|"{mermaid_text(link.label.en)}"| {link.target}')
    return mermaid("flowchart LR", words["outside_diagram_title"](lang), words["outside_description"](lang), body,
                   report)


def aside(text: str, lang: str) -> str:
    """`text` in brackets after a word, as each language writes them; '' for no text."""
    if not text:
        return ""
    return f" ({text})" if lang == "en" else f"（{text}）"


def listed(items: Iterable[str], lang: str) -> str:
    """Items one after another, as each language writes a list."""
    return (", " if lang == "en" else "、").join(items)


def package_list(names: Iterable[str], lang: str, note: Callable[[str], str] = lambda name: "") -> str:
    return listed((f"{code(name)}{note(name)}" for name in sorted(names)), lang)


def counts(workspace: Workspace, lang: str) -> str:
    pairs = build_dependencies(workspace)
    packages, total = len(workspace.folders), len(pairs)
    platform = sum(1 for deps in pairs.values() if not unconditional(deps) and any(d.platform for d in deps))
    optional = sum(1 for deps in pairs.values() if not unconditional(deps) and any(d.optional for d in deps))
    drawn = len(drawn_dependencies(workspace))
    tests = len({(d.source, d.target) for d in workspace.dependencies if d.kind != "normal"})
    if lang == "en":
        def number(n, one, many):
            return f"{n} {one if n == 1 else many}"
        return (f"The workspace has {number(packages, 'package', 'packages')}, with "
                f"{number(total, 'dependency', 'dependencies')} between them in the builds: "
                f"{number(platform, 'applies', 'apply')} only on some systems and {number(optional, 'is', 'are')} "
                f"optional. The diagram draws {drawn} of them. The manifests also name "
                f"{number(tests, 'dev-dependency or build-dependency', 'dev-dependencies or build-dependencies')} "
                "between packages of the workspace, which only the table lists.")
    return (f"ワークスペースのパッケージは{packages}個で、ビルドで使うその間の依存は{total}本である。"
            f"そのうち{platform}本は一部のOSだけ、{optional}本は任意である。図には{drawn}本を描く。"
            f"マニフェストには、ワークスペースのパッケージの間の試験とビルドだけの依存（dev-dependenciesと"
            f"build-dependencies）も{tests}本あり、表だけに載せる。")


def crate_version(workspace: Workspace, report: Report) -> Callable[[str], list[str]]:
    words = CRATE_WORDS
    layer = layers(workspace)
    pairs = build_dependencies(workspace)

    def version(lang: str) -> list[str]:
        lines = [words["intro"](lang), "", counts(workspace, lang), "", f"## {words['diagram'](lang)}", "",
                 words["lines"](lang), "", *crate_diagram(workspace, lang, report), ""]

        rows = [[words["layer_names"][name](lang), str(sum(1 for p in layer.values() if p == name)),
                 words["layer_rules"][name](lang)] for name in LAYERS]
        lines += [f"## {words['layers'](lang)}", "", *table((c(lang) for c in words["layer_columns"]), rows), ""]

        rows = []
        for package in sorted(workspace.folders):
            def when(target, package=package):
                return aside(condition(pairs[(package, target)], lang), lang)

            uses = [target for source, target in pairs if source == package]
            used_by = [source for source, target in pairs if target == package]
            others = sorted({(d.target, d.kind) for d in workspace.dependencies if d.source == package and d.kind != "normal"})
            other = listed((code(target) + aside(listed((
                word for word, applies in ((words["itself"](lang), target == package),
                                           (words["build"](lang), kind == "build")) if applies), lang), lang)
                for target, kind in others), lang)
            rows.append([code(package), code(workspace.folders[package]), words["layer_names"][layer[package]](lang),
                         package_list(uses, lang, when), package_list(used_by, lang), other])
        lines += [f"## {words['packages'](lang)}", "",
                  *table((c(lang) for c in words["package_columns"]), rows), ""]

        rows = []
        for part in sorted(workspace.parts, key=lambda p: p.path):
            users = [code(link.source) + aside(cell(link.label(lang)), lang)
                     for link in sorted(workspace.links, key=lambda link: link.source) if link.target == part.id]
            rows.append([code(part.path), words["kinds"][part.kind](lang), cell(part.role(lang)), listed(users, lang)])
        lines += [f"## {words['outside'](lang)}", "", words["outside_text"](lang), "",
                  *outside_diagram(workspace, lang, report), "",
                  *table((c(lang) for c in words["outside_columns"]), rows), ""]
        lines += [f"## {words['updating'](lang)}", "", words["updating_text"](lang), ""]
        return lines

    return version


def build_crates(root: Path, report: Report) -> str | None:
    workspace = read_workspace(root, report)
    if workspace is None:
        return None
    read_parts(root, workspace, report)
    if report.errors:
        return None
    return page(CRATES, CRATE_WORDS["title"], crate_version(workspace, report), report)


CRATES = Diagram(name="crate-dependencies", page=CRATES_PAGE,
                 sources=f"the Cargo manifests and {CRATES_DATA}", build=build_crates)


# --- the state machines (tools/state_machines/) ---------------------------------------------------------
#
# Each file in tools/state_machines/ defines one state machine: its states and its transitions, with
# what causes each (tools/state_machines/README.md describes the fields). A test next to the code
# checks each file against the real state machine, with a driver for each transition that takes the
# machine from the transition's `from` state to its `to` state (decision 3 of the design). Here the
# files are read and their form is checked.

MACHINES = PurePosixPath("tools/state_machines")
# The pseudo-state of a machine being made (as `from`) or done (as `to`).
ENDPOINT = "[*]"
MACHINE_FIELDS = ("title", "title_ja", "summary", "summary_ja", "code", "test", "generation", "generation_ja",
                  "state", "transition")
STATE_FIELDS = ("id", "description", "description_ja")
TRANSITION_FIELDS = ("id", "from", "to", "event", "event_ja", "guard", "guard_ja", "effect", "effect_ja")
TRANSITION_ID = re.compile(r"[a-z][a-z0-9_]*")
# What a transition's label in a state diagram cannot hold: its grammar reads ':' and ';', and
# Mermaid 11 and 12 show an escape such as #58; there as it is written.
LABEL_UNSAFE = re.compile(r"[:;#&<>\"`]")


@dataclass
class State:
    id: str
    description: Text


@dataclass
class Transition:
    id: str
    sources: list[str]
    target: str
    event: Text
    guard: Text | None = None
    effect: Text | None = None


@dataclass
class Machine:
    name: str
    path: PurePosixPath
    title: Text
    summary: Text
    code: list[str]
    test: str
    generation: Text | None
    states: list[State]
    transitions: list[Transition]


def text_pair(table: dict, key: str, where: str, report: Report, *, required: bool = True) -> Text | None:
    """`key` and `key_ja` as a Text; None for an optional pair that is absent. They come together."""
    if not required and key not in table and f"{key}_ja" not in table:
        return None
    if (key in table) != (f"{key}_ja" in table) and not required:
        report.error(f"{where}: give '{key}' and '{key}_ja' together")
        return None
    return Text(field_text(table, key, where, report), field_text(table, f"{key}_ja", where, report))


def repository_file(root: Path, value: object, what: str, report: Report) -> str:
    """A path from the root that names an existing file; '' after an error."""
    if not isinstance(value, str) or not value or value != posixpath.normpath(value) or value.startswith(("/", "..")):
        report.error(f"{what} must be a plain file path in the repository: {value!r}")
        return ""
    if not (root / value).is_file():
        report.error(f"{what} {value} is not a file in the repository")
        return ""
    return value


def read_machine(root: Path, path: PurePosixPath, report: Report) -> Machine | None:
    data = read_toml(root, path, report)
    if data is None:
        return None
    where = str(path)
    known_fields(data, MACHINE_FIELDS, where, report)
    code = data.get("code")
    if not isinstance(code, list) or not code:
        report.error(f"{where}: 'code' must list the files that hold the state machine")
        code = []
    test = repository_file(root, data.get("test"), f"{where}: 'test'", report)
    # The test named is the one that reads this file: it names the file.
    if test and path.as_posix() not in (root / test).read_text(encoding="utf-8"):
        report.error(f"{where}: the test {test} does not read {path}")
    machine = Machine(
        name=path.stem, path=path, title=text_pair(data, "title", where, report),
        summary=text_pair(data, "summary", where, report),
        code=[repository_file(root, file, f"{where}: 'code'", report) for file in code], test=test,
        generation=text_pair(data, "generation", where, report, required=False), states=[], transitions=[])

    for number, table in enumerate(tables(data, "state", where, report), 1):
        at = f"{where}: state {number}"
        known_fields(table, STATE_FIELDS, at, report)
        state = State(id=field_text(table, "id", at, report), description=text_pair(table, "description", at, report))
        if state.id:
            node_id(state.id, at, report)
        machine.states.append(state)
    ids = [state.id for state in machine.states]
    if not ids:
        report.error(f"{where}: no state is listed")
    for state_id in sorted({i for i in ids if i and ids.count(i) > 1}):
        report.error(f"{where}: the state {state_id} is listed twice")

    for number, table in enumerate(tables(data, "transition", where, report), 1):
        at = f"{where}: transition {number}"
        known_fields(table, TRANSITION_FIELDS, at, report)
        transition = Transition(id=field_text(table, "id", at, report), sources=[], target=field_text(table, "to", at, report),
                                event=text_pair(table, "event", at, report),
                                guard=text_pair(table, "guard", at, report, required=False),
                                effect=text_pair(table, "effect", at, report, required=False))
        if transition.event and LABEL_UNSAFE.search(transition.event.en):
            report.error(f"{at}: the English event is the label in the diagram, which cannot show "
                         f"{LABEL_UNSAFE.pattern[1:-1]!r}: {transition.event.en!r}")
        if transition.id and not TRANSITION_ID.fullmatch(transition.id):
            report.error(f"{at}: id {transition.id!r} must be lower case letters, digits and '_'")
        sources = table.get("from")
        sources = [sources] if isinstance(sources, str) else sources
        if not isinstance(sources, list) or not sources or not all(isinstance(s, str) for s in sources):
            report.error(f"{at}: 'from' must be a state, a list of states or {ENDPOINT!r}")
            sources = []
        transition.sources = sources
        if len(set(sources)) != len(sources):
            report.error(f"{at}: 'from' names a state twice")
        if ENDPOINT in sources and len(sources) > 1:
            report.error(f"{at}: {ENDPOINT!r} stands alone in 'from'")
        for name in [*sources, transition.target]:
            if name and name != ENDPOINT and name not in ids:
                report.error(f"{at}: {name} is not a state of the machine")
        if sources == [ENDPOINT] and transition.target == ENDPOINT:
            report.error(f"{at}: a transition joins at least one state")
        machine.transitions.append(transition)
    names = [transition.id for transition in machine.transitions]
    for transition_id in sorted({i for i in names if i and names.count(i) > 1}):
        report.error(f"{where}: the transition {transition_id} is listed twice")
    pairs = [(source, t.target) for t in machine.transitions for source in t.sources]
    if machine.transitions and not any(source == ENDPOINT for source, _ in pairs):
        report.error(f"{where}: no transition comes from {ENDPOINT!r}, where the machine is made")
    entered = {target for _, target in pairs}
    for state_id in ids:
        if state_id and state_id not in entered:
            report.error(f"{where}: no transition enters the state {state_id}")
    return machine


def read_machines(root: Path, report: Report) -> list[Machine]:
    """Every state machine in tools/state_machines/, in the order of their file names."""
    files = sorted((root / MACHINES).glob("*.toml"))
    if not files:
        report.error(f"{MACHINES}/ holds no state machine")
    machines = [read_machine(root, MACHINES / file.name, report) for file in files]
    return [machine for machine in machines if machine is not None]


# --- the state machine page (docs/spec/reference/state-machines.md) ------------------------------------

STATES_PAGE = PurePosixPath("docs/spec/reference/state-machines.md")
# From the page to the root of the repository.
TO_ROOT = "../../../"

STATE_WORDS = {
    "title": Text("State machines", "状態機械"),
    "intro": Text(
        "This page shows state machines of ASTAROT whose transitions decide what is safe: when a server's "
        "address may be used, when the speech the app makes may be heard, what may go to a conversation "
        "service and when the tray companion's window may show. Each is drawn from its definition in "
        f"`{MACHINES}/`, which a test next to the code checks against the real state machine: a definition "
        "that drifts from the code fails that test.",
        "ASTAROTの状態機械のうち、遷移が安全を決めるものを示す。サーバーのアドレスを使ってよいとき、"
        "アプリが作る音声を聞こえるようにしてよいとき、会話のサービスに何を送ってよいか、"
        "トレイのコンパニオンのウィンドウを表示してよいときである。"
        f"どれも`{MACHINES}/`の定義から描き、コードの隣の試験が定義を本物の状態機械と照らし合わせる。"
        "コードとずれた定義は、その試験で失敗する。"),
    "reading": Text(
        "In each diagram, `[*]` is where the machine is made, or where it is done when a line goes to it. A "
        "line's label is what causes the transition; the table below the diagram gives its condition and what "
        "the machine does as it changes.",
        "各図の`[*]`は、状態機械を作るところで、線が向かう側なら、状態機械が終わるところである。"
        "線のラベルは遷移のきっかけで、図の下の表に、その条件と、変わるときに状態機械がすることを書く。"),
    "where": Text("The code is in {code}. {test} checks {definition} against it.",
                  "コードは{code}にある。{test}が、{definition}をコードと照らし合わせる。"),
    "states": Text("States", "状態"),
    "state_columns": (Text("State", "状態"), Text("Description", "説明")),
    "transitions": Text("Transitions", "遷移"),
    "transition_columns": (Text("From", "元"), Text("Event", "きっかけ"), Text("Condition", "条件"),
                           Text("To", "先"), Text("Effect", "すること")),
    "made": Text("(made)", "（作る）"),
    "done": Text("(done)", "（終わり）"),
    "description": Text("{title}: its states and the transitions between them, labelled with what causes each.",
                        "{title}の状態と、きっかけを書いたその間の遷移。"),
    "updating": Text("Updating this page", "このページの更新"),
    "updating_text": Text(
        f"The states and the transitions are edited only in the definitions in `{MACHINES}/` "
        f"([fields](../../../{MACHINES}/README.md)), in the same pull request as the change to the state machine "
        "and to its test. After changing a definition, regenerate this page with "
        f"`{TASK}` (`{COMMAND}`). `check` fails while the page is out of date and while a definition has a problem "
        "(`tests/devtools/test_spec_diagrams.py`), and the test named under each machine fails while its "
        "definition and the code differ.",
        f"状態と遷移は、`{MACHINES}/`の定義（[項目](../../../{MACHINES}/README.md)）だけで直し、"
        "状態機械とその試験の変更と同じプルリクエストに入れる。"
        f"定義を変えたら、`{TASK}`（`{COMMAND}`）でこのページを作り直す。"
        "ページが古いままのときと定義に問題があるときは`check`が失敗し（`tests/devtools/test_spec_diagrams.py`）、"
        "定義とコードが食い違うときは、各状態機械の下に挙げた試験が失敗する。"),
}


def prose_list(items: Iterable[str], lang: str) -> str:
    """Items in a sentence: "a, b and c" in English, "a、b、c" in Japanese."""
    items = list(items)
    if lang != "en" or len(items) < 2:
        return listed(items, lang)
    return ", ".join(items[:-1]) + " and " + items[-1]


def file_link(path: str) -> str:
    return f"[{code(path)}]({TO_ROOT}{path})"


def state_name(name: str, lang: str, as_target: bool) -> str:
    if name == ENDPOINT:
        return STATE_WORDS["done" if as_target else "made"](lang)
    return code(name)


def machine_diagram(machine: Machine, lang: str, report: Report) -> list[str]:
    body = [f"  {source} --> {transition.target}: {transition.event.en}"
            for transition in machine.transitions for source in transition.sources]
    description = STATE_WORDS["description"](lang).format(title=machine.title(lang))
    return mermaid("stateDiagram-v2", machine.title(lang), description, body, report)


def machine_version(machine: Machine, lang: str, report: Report) -> list[str]:
    words = STATE_WORDS
    where = words["where"](lang).format(code=prose_list((file_link(path) for path in machine.code), lang),
                                        test=file_link(machine.test), definition=file_link(machine.path.as_posix()))
    lines = [f"## {machine.title(lang)}", "", cell(machine.summary(lang)), "", where, ""]
    if machine.generation:
        lines += [cell(machine.generation(lang)), ""]
    lines += [*machine_diagram(machine, lang, report), ""]
    rows = [[code(state.id), cell(state.description(lang))] for state in machine.states]
    lines += [f"### {words['states'](lang)}", "", *table((c(lang) for c in words["state_columns"]), rows), ""]
    rows = []
    for transition in machine.transitions:
        sources = listed((state_name(source, lang, False) for source in transition.sources), lang)
        rows.append([sources, cell(transition.event(lang)),
                     cell(transition.guard(lang)) if transition.guard else "",
                     state_name(transition.target, lang, True),
                     cell(transition.effect(lang)) if transition.effect else ""])
    lines += [f"### {words['transitions'](lang)}", "", *table((c(lang) for c in words["transition_columns"]), rows), ""]
    return lines


def build_state_machines(root: Path, report: Report) -> str | None:
    machines = read_machines(root, report)
    if report.errors:
        return None

    def version(lang: str) -> list[str]:
        lines = [STATE_WORDS["intro"](lang), ""]
        lines += [f"- [{machine.title(lang)}](#{bilingual_docs.anchor(machine.title(lang))})" for machine in machines]
        lines += ["", STATE_WORDS["reading"](lang), ""]
        for machine in machines:
            lines += machine_version(machine, lang, report)
        lines += [f"## {STATE_WORDS['updating'](lang)}", "", STATE_WORDS["updating_text"](lang), ""]
        return lines

    return page(STATE_MACHINES, STATE_WORDS["title"], version, report)


STATE_MACHINES = Diagram(name="state-machines", page=STATES_PAGE, sources=f"the definitions in {MACHINES}/",
                         build=build_state_machines)


# The pages this tool makes, in the order it makes them.
DIAGRAMS: tuple[Diagram, ...] = (CRATES, STATE_MACHINES)


# --- command line -----------------------------------------------------------------------------------

def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def main(argv: list[str] | None = None, root: Path = ROOT, diagrams: tuple[Diagram, ...] | None = None) -> int:
    diagrams = DIAGRAMS if diagrams is None else diagrams
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--write", action="store_true", help="regenerate the pages")
    mode.add_argument("--check", action="store_true",
                      help="exit 1 when a source has a problem or a page is out of date")
    parser.add_argument("--only", action="append", metavar="NAME", choices=[d.name for d in diagrams],
                        help="only this diagram: " + (", ".join(d.name for d in diagrams) or "none yet"))
    args = parser.parse_args(argv)
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(errors="backslashreplace")

    failed = False
    for diagram in diagrams:
        if args.only and diagram.name not in args.only:
            continue
        report = Report()
        expected = diagram.build(root, report)
        if expected is not None and not report.errors:
            path = root / diagram.page
            try:
                current = path.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError):
                current = None
            if args.write and current != expected:
                write(path, expected)
                print(f"wrote {diagram.page}")
            elif args.check and current != expected:
                report.error(f"{diagram.page} is out of date with {diagram.sources}; run {COMMAND}")
        elif not report.errors:
            report.error(f"{diagram.name}: the page could not be made")
        for message in (*report.warnings, *report.errors):
            print(message)
        failed |= bool(report.errors)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
