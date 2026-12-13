"""tools/changelog.py: how commits are sorted, how CHANGELOG.md is written, and the release notes."""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import changelog as cl  # noqa: E402

TITLES = cl.load_type_titles(ROOT / "cog.toml")
KANA = r"[\u3040-\u30ff]"  # hiragana and katakana
REPO = "https://github.com/kein5/VRCT-VOX"
# Labels of tools/changelog_areas.toml that no release has listed yet: each is a commit scope decided
# before its first entry, with the decision. Remove a label once CHANGELOG.md uses it.
NEW_LABELS = {
    "internals": "the scope of the documents in docs/internals (decision of 2026-12-02)",
}


def commit(type_, summary, scope=None, breaking=False, footers=(), id_="0123456789abcdef0123456789abcdef01234567",
           files=()):
    return cl.Commit(id=id_, type=type_, scope=scope, summary=summary, breaking=breaking, footers=tuple(footers),
                     files=tuple(files))


class ClassifyTest(unittest.TestCase):
    def check(self, item, expected):
        self.assertEqual(cl.classify(item), expected, item)

    def test_user_facing_types(self):
        self.check(commit("feat", "add a page"), ("user", "Features"))
        self.check(commit("fix", "keep the queue"), ("user", "Bug Fixes"))
        self.check(commit("perf", "start sooner"), ("user", "Performance"))
        self.check(commit("fix", "check the token", scope="security"), ("user", "Security"))

    def test_internal_types(self):
        self.check(commit("refactor", "split the module"), ("internal", "Refactoring"))
        self.check(commit("build", "bump tauri", scope="deps"), ("internal", "Dependencies"))
        self.check(commit("chore", "update uv.lock", scope="deps"), ("internal", "Dependencies"))
        self.check(commit("build", "pin the bundle"), ("internal", "Build & CI"))
        self.check(commit("ci", "cache uv"), ("internal", "Build & CI"))
        self.check(commit("test", "cover the queue"), ("internal", "Tests"))
        self.check(commit("docs", "explain the route"), ("internal", "Documentation"))
        self.check(commit("chore", "tidy"), ("internal", "Maintenance"))
        self.check(commit("style", "format"), ("internal", "Maintenance"))
        self.check(commit("revert", "undo the cache"), ("internal", "Maintenance"))

    def test_a_feature_or_fix_for_developers_stays_internal(self):
        self.check(commit("feat", "add developer checks", scope="dev"), ("internal", "Maintenance"))
        self.check(commit("fix", "retry the mirror", scope="ci"), ("internal", "Build & CI"))
        self.check(commit("fix", "stabilise the timer", scope="tests"), ("internal", "Tests"))
        self.check(commit("fix", "relock", scope="deps"), ("internal", "Dependencies"))

    def test_breaking_changes_come_first_whatever_the_type(self):
        self.check(commit("refactor", "rename the setting", breaking=True), ("user", "Breaking Changes"))
        self.check(commit("feat", "drop the old route", scope="dev", breaking=True), ("user", "Breaking Changes"))

    def test_the_changelog_footer_decides_when_the_type_does_not_say_enough(self):
        footer = lambda value: [("Changelog", value)]  # noqa: E731
        self.check(commit("docs", "add the own-model guide", footers=footer("user")), ("user", "Improvements"))
        self.check(commit("feat", "add a page", footers=footer("user")), ("user", "Features"))
        self.check(commit("chore", "update a vulnerable library", scope="deps", footers=footer("security")), ("user", "Security"))
        self.check(commit("feat", "add a debug switch", footers=footer("internal")), ("internal", "Maintenance"))
        self.check(commit("fix", "a typo in a test name", footers=footer("skip")), None)
        self.check(commit("refactor", "rename", breaking=True, footers=footer("internal")), ("internal", "Refactoring"))

    def test_release_commits_are_left_out(self):
        self.check(commit("chore", "version 0.2.0", scope="release"), None)


class ParseTest(unittest.TestCase):
    def test_reads_cog_json_with_the_titles_of_cog_toml(self):
        line = json.dumps({"id": "a" * 40, "type": "Bug Fixes", "scope": "api", "summary": "change the reply",
                           "breaking_change": True, "body": None,
                           "footers": [{"footer": {"token": "BREAKING CHANGE", "content": "read the new field."}},
                                       {"github_co_authored_by": {"user": "x", "username": None}}]})
        [item] = cl.parse_commits([line, ""], TITLES)
        self.assertEqual((item.type, item.scope, item.breaking), ("fix", "api", True))
        self.assertEqual(item.footers, (("BREAKING CHANGE", "read the new field."),))

    def test_skips_the_separator_cog_prints_between_releases(self):
        line = json.dumps({"id": "b" * 40, "type": "Features", "scope": None, "summary": "show", "footers": []})
        self.assertEqual(len(cl.parse_commits([line, "", "- - -", "", line.replace("b" * 40, "c" * 40)], TITLES)), 2)

    def test_every_title_in_cog_toml_is_distinct(self):
        self.assertEqual(len(TITLES), 11)
        self.assertEqual(TITLES["Features"], "feat")


class RenderTest(unittest.TestCase):
    def section(self, commits, **kwargs):
        return cl.render_section("0.2.0-beta.1", "2026-11-14", "v0.1.0", commits, repo_url=REPO, **kwargs)

    def test_user_facing_first_breaking_on_top_and_empty_headings_left_out(self):
        text = self.section([
            commit("test", "cover the queue", id_="1" * 40, files=["tests/platform/test_queue.py"]),
            commit("feat", "add a page", scope="site", id_="2" * 40),
            commit("fix", "change the reply", scope="api", breaking=True, id_="3" * 40,
                   footers=[("BREAKING CHANGE", "clients must read the new field.")]),
        ])
        self.assertEqual(text, "\n".join([
            "## [0.2.0-beta.1] - 2026-11-14",
            "",
            f"Changes since [v0.1.0]({REPO}/compare/v0.1.0...v0.2.0-beta.1).",
            "",
            "### User-facing Changes",
            "",
            "#### Breaking Changes",
            "",
            f"- **api:** Change the reply ([3333333]({REPO}/commit/{'3' * 40}))",
            "  - clients must read the new field.",
            "",
            "#### Features",
            "",
            f"- **site:** Add a page ([2222222]({REPO}/commit/{'2' * 40}))",
            "",
            "### Internal Changes",
            "",
            "#### Tests",
            "",
            f"- **platform:** Cover the queue ([1111111]({REPO}/commit/{'1' * 40}))",
            "",
        ]))

    def test_the_same_change_twice_is_one_line_with_both_commits(self):
        text = self.section([commit("fix", "keep the queue", id_="a" * 40, files=["src-ui/queue.ts"]),
                             commit("fix", "keep the queue", id_="b" * 40, files=["src-ui/queue.ts"])])
        self.assertIn(f"- **ui:** Keep the queue ([aaaaaaa]({REPO}/commit/{'a' * 40}), [bbbbbbb]({REPO}/commit/{'b' * 40}))",
                      text)
        self.assertEqual(text.count("Keep the queue"), 1)

    def test_a_release_with_nothing_to_list_says_so(self):
        text = self.section([commit("chore", "version 0.2.0", scope="release")])
        self.assertIn("No changes to list.", text)
        self.assertNotIn("### User-facing Changes", text)

    def test_a_stable_release_names_the_pre_releases_it_includes(self):
        text = cl.render_section("0.2.0", "2026-12-01", "v0.2.0-beta.2", [], repo_url=REPO,
                                 included=["0.2.0-beta.1", "0.2.0-beta.2"])
        self.assertIn("This release includes the changes of 0.2.0-beta.1 and 0.2.0-beta.2, listed below.", text)

    def test_a_commit_without_a_scope_gets_a_label_and_keeps_its_heading(self):
        # tools/ is a developer's area, yet a feat without a scope stays under Features.
        text = self.section([commit("feat", "list the models", id_="c" * 40, files=["tools/models.py"])])
        self.assertIn(f"#### Features\n\n- **dev:** List the models ([ccccccc]({REPO}/commit/{'c' * 40}))", text)

    def test_the_entries_the_rules_labelled_are_listed_for_the_writer(self):
        ruled = []
        self.section([
            commit("feat", "show the panel", scope="ui", id_="1" * 40),
            commit("docs", "describe the queue", id_="2" * 40, files=["docs/spec/queue.md"]),
            commit("fix", "keep the queue", id_="3" * 40, files=["src-ui/queue.ts"]),
            commit("fix", "keep the queue", id_="4" * 40, files=["src-ui/queue.ts"]),
        ], ruled=ruled)
        # In the order of the section, one line per entry; the commit with a scope is not listed.
        self.assertEqual(ruled, [cl.RuledEntry("ui", "files", "Keep the queue", ("3" * 40, "4" * 40)),
                                 cl.RuledEntry("spec", "files", "Describe the queue", ("2" * 40,))])
        self.assertEqual(cl.ruled_report(ruled), "\n".join([
            "2 entries have no scope; changelog_areas.toml gave the labels. Check them in the section:",
            "  - ui (files): Keep the queue (3333333, 4444444)",
            "  - spec (files): Describe the queue (2222222)",
            "",
        ]))
        self.assertTrue(cl.ruled_report(ruled[:1]).startswith("1 entry has no scope;"))
        self.assertEqual(cl.ruled_report([]), "")


class AreaTest(unittest.TestCase):
    """The label of an entry whose commit has no scope (tools/changelog_areas.toml)."""

    areas = cl.load_areas()

    def label(self, type_, summary, *files, scope=None):
        return self.areas.label(commit(type_, summary, scope=scope, files=files))

    def test_a_scope_stays_the_label(self):
        self.assertEqual(self.label("docs", "explain the queue", "docs/spec/queue.md", scope="ui"), "ui")

    def test_a_kind_in_the_summary_comes_before_the_files(self):
        self.assertEqual(self.label("ci", "bump actions/checkout from 4.4.0 to 7.0.1", ".github/workflows/release.yml"),
                         "deps")
        self.assertEqual(self.label("docs", "say how the mutation run is read", "docs/spec/queue.md"), "dev")

    def test_component_map_prose_keeps_its_area_but_generation_is_tooling(self):
        path = "docs/spec/reference/component-map.md"
        self.assertEqual(self.label("docs", "write the component map in plain language", path), "spec")
        self.assertEqual(self.label("docs", "generate a component map", path), "dev")
        self.assertEqual(self.label("docs", "describe how to regenerate the component map", path), "dev")
        self.assertEqual(self.label("docs", "explain regenerating the component map", path), "dev")
        self.assertEqual(self.label("docs", "explain regeneration of the component map", path), "dev")
        self.assertEqual(self.label("docs", "explain the component map", path), "spec")
        self.assertEqual(self.label("docs", "describe the generated component map", path), "spec")
        self.assertEqual(self.label("docs", "describe the regenerated component map", path), "spec")

    def test_a_kind_can_be_kept_to_some_types(self):
        # A test that pins mutants keeps the area it tests.
        self.assertEqual(self.label("test", "pin the edges mutants found in onset", "native/tts/src/onset.rs"), "tts")

    def test_the_label_of_most_files(self):
        self.assertEqual(self.label("docs", "describe the queue", "docs/adr/adr-020.md", "docs/spec/a.md",
                                    "docs/spec/b.md"), "spec")
        # The longest entry wins: a file before its folder.
        self.assertEqual(self.label("docs", "describe the names", "docs/internals/project-rename.md"), "rename")
        self.assertEqual(self.label("docs", "describe the route", "docs/internals/route.md"), "internals")

    def test_which_files_count_depends_on_the_type(self):
        # A docs commit counts its documents, a test commit its tests, others what is neither.
        self.assertEqual(self.label("docs", "describe the tool", "docs/spec/a.md", "tools/a.py", "tools/b.py"), "spec")
        self.assertEqual(self.label("test", "cover the panel", "tests/platform/test_panel.py", "src-ui/a.ts",
                                    "src-ui/b.ts"), "platform")
        self.assertEqual(self.label("feat", "show the panel", "src-ui/panel.tsx", "docs/spec/a.md", "docs/spec/b.md",
                                    "tests/integration/panel.spec.ts"), "ui")
        # With none of the kind, every file counts.
        self.assertEqual(self.label("test", "pin the onset", "native/tts/src/onset.rs"), "tts")

    def test_a_group_when_no_label_has_most_files(self):
        self.assertEqual(self.label("test", "pin the edges", "native/transcription/src/diagnostics.rs",
                                    "native/tts/src/onset.rs"), "voice")
        self.assertEqual(self.label("chore", "name the crates", "native/core/Cargo.toml", "native/ops/Cargo.toml",
                                    "native/ocr-runtime/Cargo.toml", "cog.toml"), "native")
        self.assertEqual(self.label("docs", "bring the guides up to date", "AGENTS.md", "README.md", "docs/adr/x.md"),
                         "docs")

    def test_the_type_decides_when_the_files_are_spread(self):
        self.assertEqual(self.label("ci", "name the workflows", ".github/workflows/build-linux.yml",
                                    ".github/workflows/pages.yml", ".github/workflows/release.yml"), "ci")
        # A type without a default takes the label of the most files, the earliest first on a tie.
        self.assertEqual(self.label("fix", "keep the window", "src-ui/window.ts", "src-tauri/src/window.rs"), "ui")

    def test_a_commit_with_no_files_takes_the_type_or_the_fallback(self):
        self.assertEqual(self.label("docs", "explain"), "docs")
        self.assertEqual(self.label("feat", "add"), self.areas.fallback)
        self.assertEqual(self.label("feat", "add", "a-file-no-entry-names"), self.areas.fallback)

    def test_each_rule_names_itself(self):
        def rule(type_, summary, *files, scope=None):
            return self.areas.decide(commit(type_, summary, scope=scope, files=files))[1]

        self.assertEqual(rule("docs", "explain", "docs/spec/a.md", scope="ui"), "scope")
        self.assertEqual(rule("ci", "bump actions/checkout from 4.4.0 to 7.0.1"), "summary")
        self.assertEqual(rule("docs", "describe the queue", "docs/spec/a.md"), "files")
        self.assertEqual(rule("test", "pin the edges", "native/transcription/src/a.rs", "native/tts/src/b.rs"), "group")
        self.assertEqual(rule("ci", "name the workflows", ".github/workflows/build-linux.yml",
                              ".github/workflows/pages.yml"), "type")
        self.assertEqual(rule("fix", "keep the window", "src-ui/window.ts", "src-tauri/src/window.rs"), "most files")
        self.assertEqual(rule("docs", "explain"), "type")
        self.assertEqual(rule("feat", "add"), "fallback")

    def test_every_label_is_one_the_changelog_already_uses(self):
        # Or a scope decided before a release lists it (NEW_LABELS).
        used = set(re.findall(r"^- \*\*([^*]+):\*\* ", (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), re.M))
        self.assertEqual(self.areas.labels() - used - set(NEW_LABELS), set())

    def test_each_kind_gives_the_label_most_existing_entries_of_it_have(self):
        # Rule 1 rests on the entries that already carry a label: among those whose summary matches
        # a kind (under the headings of its types), at least four in five carry the kind's label.
        entries, heading = [], None
        for line in (ROOT / "CHANGELOG.md").read_text(encoding="utf-8").splitlines():
            if line.startswith("#### "):
                heading = line[5:]
            found = re.match(r"^- \*\*([^*]+):\*\* (.*) \(\[[0-9a-f]{7}\]", line)
            if found:
                entries.append((heading, found[1], found[2]))
        for pattern, label, types in self.areas.kinds:
            headings = {cl.INTERNAL_BY_TYPE[name] for name in types} if types else None
            matched = [have for where, have, summary in entries
                       if pattern.search(summary) and (headings is None or where in headings)]
            with self.subTest(pattern=pattern.pattern):
                self.assertGreaterEqual(len(matched), 2)
                self.assertGreaterEqual(matched.count(label) * 5, len(matched) * 4, matched)

    def test_a_folder_holds_what_is_under_it_and_a_pattern_the_whole_path(self):
        self.assertTrue(cl.path_matches("docs/", "docs/spec/a.md"))
        self.assertFalse(cl.path_matches("docs/", "site/docs/a.md"))
        self.assertTrue(cl.path_matches("*.md", "native/core/README.md"))
        self.assertTrue(cl.path_matches("*/tests/*", "native/core/tests/queue.rs"))
        self.assertFalse(cl.path_matches("README.md", "docs/readmes/README.md"))


class UpdateTest(unittest.TestCase):
    SECTION = "## [0.2.0] - 2026-11-14\n\nChanges since v0.1.0.\n"

    def test_creates_the_file_with_its_header_and_the_link_to_older_releases(self):
        text = cl.update_changelog("", "0.2.0", self.SECTION)
        self.assertTrue(text.startswith("# Changelog\n"))
        self.assertIn("Only stable releases are listed", text)
        self.assertLess(text.index("## [0.2.0]"), text.index(cl.OLDER_HEADING))
        self.assertEqual(cl.update_changelog(text, "0.2.0", self.SECTION), text)

    def test_a_new_release_goes_above_the_previous_one(self):
        text = cl.update_changelog("", "0.2.0", self.SECTION)
        newer = self.SECTION.replace("0.2.0", "0.3.0")
        text = cl.update_changelog(text, "0.3.0", newer)
        self.assertLess(text.index("## [0.3.0]"), text.index("## [0.2.0]"))

    def test_a_different_section_for_a_written_release_needs_force(self):
        text = cl.update_changelog("", "0.2.0", self.SECTION)
        changed = self.SECTION + "\n- One more line\n"
        with self.assertRaises(cl.ChangelogError):
            cl.update_changelog(text, "0.2.0", changed)
        self.assertIn("One more line", cl.update_changelog(text, "0.2.0", changed, force=True))

    def test_reads_back_the_date(self):
        text = cl.update_changelog("", "0.2.0", self.SECTION)
        self.assertEqual(cl.section_date(text, "0.2.0"), "2026-11-14")
        self.assertIsNone(cl.section_date(text, "0.3.0"))

    def test_pre_releases_are_not_written(self):
        with self.assertRaises(cl.ChangelogError):
            cl.update_changelog("", "0.2.0-beta.1", self.SECTION.replace("0.2.0", "0.2.0-beta.1"))


class EnglishOnlyTest(unittest.TestCase):
    """The changelog is in English only (decision of 2026-11-29): CHANGELOG.md has no Japanese
    version, and the tool writes none."""

    def section(self, version="0.2.0", previous="v0.1.0", commits=()):
        return cl.render_section(version, "2026-11-14", previous, list(commits), repo_url=REPO)

    def test_a_new_file_has_no_japanese_version(self):
        text = cl.update_changelog("", "0.2.0", self.section())
        text = cl.update_changelog(text, "0.3.0", self.section("0.3.0", "v0.2.0", [commit("fix", "keep the queue")]))
        self.assertNotRegex(text, KANA)
        self.assertNotIn("\n---\n", text)
        self.assertEqual(text, cl.HEADER + "\n" + self.section("0.3.0", "v0.2.0", [commit("fix", "keep the queue")])
                         .rstrip("\n") + "\n\n" + self.section().rstrip("\n") + "\n\n" + cl.OLDER)

    def test_changelog_md_is_the_header_its_sections_and_the_earlier_releases(self):
        text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        # The newest section changes at every stable release, so only its shape is held here.
        self.assertRegex(text, r"\A" + re.escape(cl.HEADER) + r"\n## \[\d+\.\d+\.\d+\] - \d{4}-\d{2}-\d{2}\n")
        self.assertTrue(text.endswith("\n" + cl.OLDER))
        self.assertNotIn("\n---\n", text)
        self.assertNotIn("日本語版", text)
        headings = re.findall(r"^#+ .*$", text, re.M)
        self.assertEqual([heading for heading in headings if re.search(KANA, heading)], [])
        versions = [name for name, _, _ in cl.sections(text)]
        self.assertRegex(versions[0], r"^\d+\.\d+\.\d+$")
        self.assertEqual(versions[-1], "0.2.0")


class ReleaseNotesTest(unittest.TestCase):
    def section(self, version, previous):
        return cl.render_section(version, "2026-11-14", previous, [
            commit("feat", "add a page", id_="2" * 40), commit("test", "cover", id_="1" * 40),
            commit("docs", "explain", id_="4" * 40)], repo_url=REPO)

    def test_notes_lead_with_what_users_weigh(self):
        notes = cl.release_notes(self.section("0.2.0", "v0.1.0"), "0.2.0", repo_url=REPO, checklist="- check the hashes")
        order = [notes.index(heading) for heading in
                 ("## Highlights", "## Breaking Changes", "## Upgrade Notes", "## Known Issues", "## Changes")]
        self.assertEqual(order, sorted(order))
        self.assertIn("None.", notes.split("## Breaking Changes")[1].split("##")[0])
        self.assertIn("Add a page", notes)
        self.assertNotIn("Cover", notes)
        self.assertIn("Internal changes: 2 (Tests 1, Documentation 1).", notes)
        self.assertIn("<!--\n- check the hashes\n-->", notes)

    def test_a_stable_release_points_to_the_changelog(self):
        notes = cl.release_notes(self.section("0.2.0", "v0.1.0"), "0.2.0", repo_url=REPO, checklist="")
        self.assertIn(f"{REPO}/blob/v0.2.0/CHANGELOG.md", notes)

    def test_a_pre_release_points_to_its_commits(self):
        notes = cl.release_notes(self.section("0.2.0-beta.1", "v0.1.0"), "0.2.0-beta.1", repo_url=REPO, checklist="")
        self.assertIn(f"{REPO}/compare/v0.1.0...v0.2.0-beta.1", notes)
        self.assertNotIn("CHANGELOG.md", notes)

    def test_the_draft_carries_the_checklist_in_english_only(self):
        checklist = cl.draft_checklist((ROOT / "docs/release-draft-template.md").read_text(encoding="utf-8"))
        self.assertTrue(checklist.startswith("# Release draft checklist\n\nBefore publishing this draft"), checklist)
        self.assertIn("`docs/release-notes/<version>.md`", checklist)
        notes = cl.release_notes(self.section("0.2.0", "v0.1.0"), "0.2.0", repo_url=REPO, checklist=checklist)
        self.assertIn("<!--\n# Release draft checklist\n", notes)
        self.assertNotRegex(notes, KANA)

    def test_no_notes_for_a_stable_release_without_its_section(self):
        with self.assertRaises(cl.ChangelogError):
            cl.section_text("# Changelog\n", "0.2.0")


class NotesScaffoldTest(unittest.TestCase):
    """docs/release-notes/<version>.md starts from the format of docs/release-notes/README.md."""

    def test_pull_requests_go_to_the_group_of_their_most_user_facing_commit(self):
        pulls = {"1" * 40: cl.PullRequest(12, "feat(ui): show the flow"), "2" * 40: cl.PullRequest(12, "feat(ui): show the flow"),
                 "3" * 40: cl.PullRequest(5, "docs: explain the route"),
                 "4" * 40: cl.PullRequest(30, "fix(api)!: change the reply"),
                 "6" * 40: cl.PullRequest(8, "chore(release): version 0.2.0")}
        entries = cl.notes_entries([
            commit("test", "cover the flow", id_="1" * 40), commit("feat", "show the flow", scope="ui", id_="2" * 40),
            commit("docs", "explain the route", id_="3" * 40),
            commit("fix", "change the reply", scope="api", breaking=True, id_="4" * 40),
            commit("fix", "keep the queue", scope="tts", id_="5" * 40),
            commit("chore", "version 0.2.0", scope="release", id_="6" * 40),
            commit("test", "rename a test", footers=[("Changelog", "skip")], id_="7" * 40),
        ], pulls)
        self.assertEqual(entries, [
            cl.NotesEntry("internal", "docs: explain the route", "#5"),
            cl.NotesEntry("user", "feat(ui): show the flow", "#12"),
            cl.NotesEntry("breaking", "fix(api)!: change the reply", "#30"),
            cl.NotesEntry("user", "fix(tts): keep the queue", "5555555"),
        ])

    def scaffold(self, entries=()):
        return cl.notes_scaffold("0.6.0", "2026-11-20", "v0.5.2", list(entries), repo_url=REPO)

    def test_the_scaffold_is_in_english_only(self):
        notes = self.scaffold()
        body = notes.split("-->", 1)[1].lstrip("\n")
        self.assertTrue(body.startswith("# ASTAROT 0.6.0\n\nIn ASTAROT 0.6.0, "), body)
        self.assertNotIn("日本語", body)
        self.assertNotIn("\n---\n", notes)
        # Below the title, every heading is ## and sits flat, as the format asks.
        self.assertEqual(re.findall(r"^#+ ", notes, re.M), ["# "] + ["## "] * 4)
        self.assertIn("from v0.5.2 to 0.6.0", notes)

    def test_the_scaffold_follows_the_order_of_the_format(self):
        notes = self.scaffold([
            cl.NotesEntry("internal", "docs: explain the route", "#5"),
            cl.NotesEntry("user", "feat(ui): show the flow", "#12"),
            cl.NotesEntry("breaking", "fix(api)!: change the reply", "#30"),
        ])
        texts = ("## (One emoji)", "## ⚠️ When you update", "## 🐞 Known issues", "## 🔧 Internal changes",
                 "- fix(api)!: change the reply (#30)", "- feat(ui): show the flow (#12)",
                 "- docs: explain the route (#5)", f"({REPO}/blob/main/CHANGELOG.md#060---2026-11-20).")
        order = [notes.index(text) for text in texts]
        self.assertEqual(order, sorted(order))
        self.assertEqual(len(order), len(set(order)))
        # The notes end with the Code signing policy line, after the CHANGELOG.md link.
        self.assertTrue(notes.rstrip().endswith("\n\n" + cl.CODE_SIGNING_LINE))

    def test_the_code_signing_line_is_the_one_the_format_gives(self):
        # SignPath Foundation asks every release page to name its "Code signing policy".
        self.assertIn("[Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing)",
                      cl.CODE_SIGNING_LINE)
        format_text = (ROOT / "docs/release-notes/README.md").read_text(encoding="utf-8")
        self.assertEqual(format_text.count(f"`{cl.CODE_SIGNING_LINE}`"), 2)  # the English and Japanese versions

    def test_a_release_without_pull_requests_says_so(self):
        notes = self.scaffold()
        self.assertIn("No pull requests merged after v0.5.2 were found", notes.split("## 🔧 Internal changes")[1])

    def test_the_changelog_links_reach_the_headings_github_makes(self):
        self.assertEqual(cl.changelog_anchor("0.5.1", "2026-11-18"), "051---2026-11-18")
        self.assertEqual(cl.changelog_anchor("1.10.0", "2027-01-02"), "1100---2027-01-02")
        changelog = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        self.assertIn("\n## [0.5.1] - 2026-11-18\n", changelog)
        self.assertIn("\n## [0.7.0] - 2026-11-28\n", changelog)
        # The notes written by hand before the scaffold link the same way.
        notes = (ROOT / "docs/release-notes/0.5.1.md").read_text(encoding="utf-8")
        self.assertIn("CHANGELOG.md#051---2026-11-18", notes)
        notes = (ROOT / "docs/release-notes/0.7.0.md").read_text(encoding="utf-8")
        self.assertIn("CHANGELOG.md#070---2026-11-28", notes)


class VersionTest(unittest.TestCase):
    def test_accepts_the_release_channels_and_nothing_else(self):
        for good in ("0.1.0", "0.2.0-beta.1", "1.10.3-rc.2"):
            cl.require_version(good)
        for bad in ("v0.1.0", "0.1", "0.1.0-", "01.0.0", "0.1.0+build"):
            with self.assertRaises(cl.ChangelogError, msg=bad):
                cl.require_version(bad)

    def test_version_key_follows_semver_ordering(self):
        ordered = ["0.8.0", "0.9.0-beta.1", "0.9.0-beta.2", "0.9.0-beta.10", "0.9.0", "0.9.1", "0.10.0-beta.1", "0.10.0"]
        self.assertEqual(sorted(reversed(ordered), key=cl.version_key), ordered)


class CogCommandTest(unittest.TestCase):
    """mise on PATH without Cocogitto (a CI job that installs only Node) is no Cocogitto."""

    def which(self, cog=None):
        return lambda name: {"cog": cog, "mise": "/bin/mise"}.get(name)

    def test_cog_on_path_wins(self):
        with mock.patch.object(cl.shutil, "which", self.which(cog="/bin/cog")), \
                mock.patch.object(cl.subprocess, "run") as run:
            self.assertEqual(cl.cog_command(), ["cog"])
        run.assert_not_called()

    def test_mise_without_cocogitto_is_not_a_command(self):
        missing = subprocess.CompletedProcess([], 1, stdout="", stderr="cog is not a mise bin")
        with mock.patch.object(cl.shutil, "which", self.which()), \
                mock.patch.object(cl.subprocess, "run", return_value=missing):
            self.assertIsNone(cl.cog_command())

    def test_cocogitto_from_mise_runs_by_its_path(self):
        with tempfile.TemporaryDirectory() as folder:
            binary = Path(folder) / "cog"
            binary.write_text("")
            found = subprocess.CompletedProcess([], 0, stdout=f"{binary}\n", stderr="")
            with mock.patch.object(cl.shutil, "which", self.which()), \
                    mock.patch.object(cl.subprocess, "run", return_value=found) as run:
                self.assertEqual(cl.cog_command(), [str(binary)])
            self.assertEqual(run.call_args.args[0], ["/bin/mise", "which", "cog"])
            self.assertEqual(run.call_args.kwargs["cwd"], cl.ROOT)


@unittest.skipUnless(shutil.which("git") and cl.cog_command(), "needs git and Cocogitto")
class EndToEndTest(unittest.TestCase):
    """A small repository with real commits: a beta, then the stable release."""

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True)

    def commit_files(self, *rows):
        for name, message in rows:
            (self.repo / name).write_text(name)
            self.git("add", name)
            self.git("commit", "-q", "-m", message)

    def set_version(self, version):
        (self.repo / "native/app").mkdir(parents=True, exist_ok=True)
        (self.repo / "native/app/Cargo.toml").write_text(f'[package]\nversion = "{version}"\n', encoding="utf-8")

    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.repo, ignore_errors=True)
        shutil.copy(ROOT / "cog.toml", self.repo)
        self.set_version("0.2.0-beta.1")
        self.git("init", "-q", "-b", "develop")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "tester")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "chore: start")
        self.git("tag", "v0.1.0")
        self.commit_files(("a", "feat(ui): show the flow"), ("b", "test: cover the flow"))

    def run_tool(self, *args):
        return subprocess.run([sys.executable, str(ROOT / "tools" / "changelog.py"), *args, "--root", str(self.repo)],
                              capture_output=True, text=True, encoding="utf-8")

    def test_a_beta_gets_notes_from_its_commits_and_no_changelog_section(self):
        write = self.run_tool("write")
        self.assertNotEqual(write.returncode, 0)
        self.assertIn("stable", write.stderr)
        self.assertFalse((self.repo / "CHANGELOG.md").exists())
        check = self.run_tool("check")
        self.assertEqual(check.returncode, 0, check.stderr)
        notes = self.run_tool("release-notes")
        self.assertEqual(notes.returncode, 0, notes.stderr)
        self.assertIn("Show the flow", notes.stdout)
        self.assertIn("compare/v0.1.0...v0.2.0-beta.1", notes.stdout)
        self.assertNotRegex(notes.stdout, KANA)

    def test_the_stable_section_covers_its_betas_and_a_second_run_changes_nothing(self):
        self.git("tag", "v0.2.0-beta.1")
        self.commit_files(("c", "fix(api)!: change the reply\n\nBREAKING CHANGE: read the new field."))
        self.set_version("0.2.0")
        self.assertNotEqual(self.run_tool("check").returncode, 0)
        first = self.run_tool("write", "--date", "2026-11-14")
        self.assertEqual(first.returncode, 0, first.stderr)
        text = (self.repo / "CHANGELOG.md").read_text(encoding="utf-8")
        self.assertIn("## [0.2.0] - 2026-11-14", text)
        self.assertIn("compare/v0.1.0...v0.2.0", text)
        self.assertIn("This release includes the changes of 0.2.0-beta.1", text)
        self.assertIn("Show the flow", text)
        self.assertNotIn("日本語", text)
        self.assertLess(text.index("#### Breaking Changes"), text.index("#### Features"))
        self.assertLess(text.index("### User-facing Changes"), text.index("### Internal Changes"))
        again = self.run_tool("write", "--date", "2026-11-20")
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertEqual((self.repo / "CHANGELOG.md").read_text(encoding="utf-8"), text)
        self.assertEqual(self.run_tool("check").returncode, 0)
        notes = self.run_tool("release-notes")
        self.assertIn("blob/v0.2.0/CHANGELOG.md", notes.stdout)

    def test_a_commit_without_a_scope_takes_the_label_of_its_files(self):
        (self.repo / "docs" / "spec").mkdir(parents=True)
        (self.repo / "docs" / "spec" / "queue.md").write_text("queue")
        self.git("add", "docs/spec/queue.md")
        self.git("commit", "-q", "-m", "docs: describe the queue")
        self.set_version("0.2.0")
        result = self.run_tool("print", "--date", "2026-11-14")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(result.stdout, r"- \*\*spec:\*\* Describe the queue \(\[[0-9a-f]{7}\]")
        self.assertRegex(result.stdout, r"- \*\*ui:\*\* Show the flow \(")
        # The writer sees the labels the rules gave on stderr; the section on stdout stays as it is.
        self.assertIn("entries have no scope; changelog_areas.toml gave the labels", result.stderr)
        self.assertRegex(result.stderr, r"  - spec \(files\): Describe the queue \([0-9a-f]{7}\)")
        self.assertNotIn("Show the flow", result.stderr)
        self.assertNotIn("no scope", result.stdout)
        write = self.run_tool("write", "--date", "2026-11-14")
        self.assertEqual(write.returncode, 0, write.stderr)
        self.assertIn("wrote the section for 0.2.0", write.stdout)
        self.assertRegex(write.stderr, r"  - spec \(files\): Describe the queue \(")

    def test_the_output_is_utf8_on_a_console_that_is_not(self):
        # A Windows console's code page (cp1252 on the CI runners) cannot encode Japanese, which a
        # commit summary may carry; the tool writes UTF-8 whatever the console's encoding is.
        self.commit_files(("c", "fix(ui): keep the label 字幕 on one line"))
        env = {**os.environ, "PYTHONIOENCODING": "cp1252"}
        notes = subprocess.run([sys.executable, str(ROOT / "tools" / "changelog.py"), "release-notes",
                                "--root", str(self.repo)], capture_output=True, env=env)
        self.assertEqual(notes.returncode, 0, notes.stderr.decode("utf-8", "replace"))
        self.assertIn("字幕", notes.stdout.decode("utf-8"))

    def test_refuses_a_version_that_is_already_tagged(self):
        self.set_version("0.2.0")
        self.git("tag", "v0.2.0")
        result = self.run_tool("write")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("v0.2.0", result.stderr)

    def merge_pull_request(self, number, branch, title, *rows):
        self.git("checkout", "-q", "-b", branch)
        self.commit_files(*rows)
        self.git("checkout", "-q", "develop")
        self.git("merge", "-q", "--no-ff", branch, "-m", f"Merge pull request #{number} from someone/{branch}", "-m", title)

    def test_the_notes_scaffold_lists_the_pull_requests_and_never_overwrites(self):
        self.merge_pull_request(12, "flow", "Show the flow in one place", ("c", "feat(ui): show the flow in one place"),
                                ("d", "test: cover the flow in one place"))
        self.merge_pull_request(14, "deps", "build(deps): update the tools", ("e", "build(deps): update the tools"))
        self.set_version("0.2.0")
        first = self.run_tool("scaffold-notes", "--date", "2026-11-14")
        self.assertEqual(first.returncode, 0, first.stderr)
        self.assertIn("no section for 0.2.0 yet", first.stderr)
        path = self.repo / "docs" / "release-notes" / "0.2.0.md"
        notes = path.read_text(encoding="utf-8")
        user, internal = notes.split("## 🔧 Internal changes")[1].split("<!-- Pull requests with internal changes only")
        # One line per pull request, under its most user-facing commit; its test commit is folded in.
        self.assertIn("- Show the flow in one place (#12)", user)
        self.assertNotIn("cover the flow in one place", notes)
        self.assertIn("- build(deps): update the tools (#14)", internal)
        # The commits made on develop itself have no pull request; their ids stand in.
        self.assertRegex(user, r"- feat\(ui\): show the flow \([0-9a-f]{7}\)")
        self.assertRegex(internal, r"- test: cover the flow \([0-9a-f]{7}\)")
        self.assertIn("CHANGELOG.md#020---2026-11-14", notes)
        path.write_text("written by hand\n", encoding="utf-8")
        again = self.run_tool("scaffold-notes")
        self.assertNotEqual(again.returncode, 0)
        self.assertIn("never overwritten", again.stderr)
        self.assertEqual(path.read_text(encoding="utf-8"), "written by hand\n")

    def test_the_notes_scaffold_is_for_stable_releases(self):
        result = self.run_tool("scaffold-notes")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("pre-release", result.stderr)
        self.assertFalse((self.repo / "docs").exists())


@unittest.skipUnless(shutil.which("git") and cl.cog_command(), "needs git and Cocogitto")
class ReleaseBranchTest(unittest.TestCase):
    """D4(a) release/X.Y model: tags live on release/X.Y branches and are not ancestors of main."""

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.repo, check=True, capture_output=True, text=True,
                              encoding="utf-8").stdout.strip()

    def commit_file(self, name, content, message):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")
        self.git("add", name)
        self.git("commit", "-q", "-m", message)
        return self.git("rev-parse", "HEAD")

    def merge_pr(self, base, number, branch, title, rows):
        self.git("checkout", "-q", base)
        self.git("checkout", "-q", "-b", branch)
        shas = [self.commit_file(name, content, message) for name, content, message in rows]
        self.git("checkout", "-q", base)
        self.git("merge", "-q", "--no-ff", branch, "-m", f"Merge pull request #{number} from someone/{branch}", "-m", title)
        return shas

    def set_version(self, version):
        (self.repo / "native/app").mkdir(parents=True, exist_ok=True)
        (self.repo / "native/app/Cargo.toml").write_text(f'[package]\nversion = "{version}"\n', encoding="utf-8")

    def run_tool(self, *args):
        return subprocess.run([sys.executable, str(ROOT / "tools" / "changelog.py"), *args, "--root", str(self.repo)],
                              capture_output=True, text=True, encoding="utf-8")

    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.repo, ignore_errors=True)
        shutil.copy(ROOT / "cog.toml", self.repo)
        self.set_version("0.8.0")
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.email", "t@example.invalid")
        self.git("config", "user.name", "tester")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "chore: start")
        self.git("tag", "v0.8.0")
        # Work merged into main before release/0.9 is cut.
        self.merge_pr("main", 10, "base-09", "feat(ui): base work for 0.9",
                      [("shared.txt", "base\n", "feat(ui): base work for 0.9")])
        # Cut release/0.9 from main.
        self.git("branch", "release/0.9", "main")
        # Three fixes land on main and will be cherry-picked to release/0.9 in different ways.
        [self.clean_x_sha] = self.merge_pr(
            "main", 11, "fix-clean-x", "fix(tts): clean cherry-pick with -x",
            [("clean_x.txt", "fix\n", "fix(tts): clean cherry-pick with -x")])
        [self.clean_nox_sha] = self.merge_pr(
            "main", 12, "fix-clean-nox", "fix(asr): clean cherry-pick without -x",
            [("clean_nox.txt", "fix\n", "fix(asr): clean cherry-pick without -x")])
        [self.conflict_sha] = self.merge_pr(
            "main", 13, "fix-conflict", "fix(ocr): conflict-edited cherry-pick",
            [("shared.txt", "base\nmain-edit\n", "fix(ocr): conflict-edited cherry-pick")])
        # New 0.10-only feature lands on main (never cherry-picked to release/0.9).
        self.merge_pr(
            "main", 14, "feat-010", "feat(vr): only in 0.10",
            [("only_010.txt", "0.10\n", "feat(vr): only in 0.10")])
        # Ship 0.9.0 from release/0.9 with all three cherry-picks.
        self.git("checkout", "-q", "release/0.9")
        self.git("cherry-pick", "-x", self.clean_x_sha)
        self.git("cherry-pick", self.clean_nox_sha)
        # Simulate a conflict-resolved cherry-pick -x whose patch-id differs from main's commit.
        self.commit_file(
            "shared.txt", "base\nrelease-0.9-adapted\n",
            f"fix(ocr): conflict-edited cherry-pick\n\n(cherry picked from commit {self.conflict_sha})")
        self.set_version("0.9.0")
        self.git("add", "native/app/Cargo.toml")
        self.git("commit", "-q", "-m", "chore(release): version 0.9.0")
        self.git("tag", "v0.9.0")

    def test_next_series_excludes_previous_release_branch_changes_and_cherry_picks(self):
        # Cut release/0.10 from main: v0.9.0 is NOT an ancestor of HEAD.
        self.git("checkout", "-q", "-b", "release/0.10", "main")
        self.set_version("0.10.0-beta.1")
        beta_notes = self.run_tool("release-notes")
        self.assertEqual(beta_notes.returncode, 0, beta_notes.stderr)
        self.assertIn("compare/v0.9.0...v0.10.0-beta.1", beta_notes.stdout)
        self.assertIn("Only in 0.10", beta_notes.stdout)
        self.assertNotIn("Base work for 0.9", beta_notes.stdout)
        self.assertNotIn("Clean cherry-pick with -x", beta_notes.stdout)
        self.assertNotIn("Clean cherry-pick without -x", beta_notes.stdout)
        self.assertNotIn("Conflict-edited cherry-pick", beta_notes.stdout)
        self.git("add", "native/app/Cargo.toml")
        self.git("commit", "-q", "-m", "chore(release): version 0.10.0-beta.1")
        self.git("tag", "v0.10.0-beta.1")

        # Add a beta fix on release/0.10 and prepare 0.10.0 stable.
        self.merge_pr("release/0.10", 15, "fix-010-beta", "fix(ui): polish 0.10 beta",
                      [("beta_fix.txt", "ok\n", "fix(ui): polish 0.10 beta")])
        self.set_version("0.10.0")
        write = self.run_tool("write", "--date", "2026-12-10")
        self.assertEqual(write.returncode, 0, write.stderr)
        changelog = (self.repo / "CHANGELOG.md").read_text(encoding="utf-8")
        self.assertIn("from `release/X.Y`", changelog)
        self.assertIn("compare/v0.9.0...v0.10.0", changelog)
        self.assertIn("This release includes the changes of 0.10.0-beta.1", changelog)
        self.assertIn("Only in 0.10", changelog)
        self.assertIn("Polish 0.10 beta", changelog)
        self.assertNotIn("Base work for 0.9", changelog)
        self.assertNotIn("Clean cherry-pick with -x", changelog)
        self.assertNotIn("Clean cherry-pick without -x", changelog)
        self.assertNotIn("Conflict-edited cherry-pick", changelog)

        # scaffold-notes also covers only 0.10 PRs (#14, #15), not 0.9 PRs (#10-#13).
        scaffold = self.run_tool("scaffold-notes", "--date", "2026-12-10")
        self.assertEqual(scaffold.returncode, 0, scaffold.stderr)
        notes = (self.repo / "docs" / "release-notes" / "0.10.0.md").read_text(encoding="utf-8")
        self.assertIn("from v0.9.0 to 0.10.0", notes)
        self.assertIn("#14", notes)
        self.assertIn("#15", notes)
        for old_pr in ("#10", "#11", "#12", "#13"):
            self.assertNotIn(old_pr, notes)

    def test_patch_and_parallel_beta_with_shared_conflict_edited_cherry_pick(self):
        # Cut release/0.10 and ship 0.10.0-beta.1 first.
        self.git("checkout", "-q", "-b", "release/0.10", "main")
        self.set_version("0.10.0-beta.1")
        self.git("add", "native/app/Cargo.toml")
        self.git("commit", "-q", "-m", "chore(release): version 0.10.0-beta.1")
        self.git("tag", "v0.10.0-beta.1")

        # Urgent fix lands on main, then is cherry-picked (with different conflict edits) to both
        # release/0.10 (0.10.0-beta.2) and release/0.9 (0.9.1).
        [urgent_sha] = self.merge_pr(
            "main", 20, "fix-urgent", "fix(core): prevent crash on exit",
            [("urgent.txt", "main-fix\n", "fix(core): prevent crash on exit")])

        self.git("checkout", "-q", "release/0.10")
        self.commit_file(
            "urgent.txt", "0.10-adapted-fix\n",
            f"fix(core): prevent crash on exit\n\n(cherry picked from commit {urgent_sha})")
        self.set_version("0.10.0-beta.2")
        self.git("add", "native/app/Cargo.toml")
        self.git("commit", "-q", "-m", "chore(release): version 0.10.0-beta.2")
        self.git("tag", "v0.10.0-beta.2")

        # Patch 0.9.1 on release/0.9 must compare against v0.9.0 (not v0.10.0-beta.2).
        self.git("checkout", "-q", "release/0.9")
        self.commit_file(
            "urgent.txt", "0.9-adapted-fix\n",
            f"fix(core): prevent crash on exit\n\n(cherry picked from commit {urgent_sha})")
        self.set_version("0.9.1")
        patch_out = self.run_tool("print", "--date", "2026-12-11")
        self.assertEqual(patch_out.returncode, 0, patch_out.stderr)
        self.assertIn("compare/v0.9.0...v0.9.1", patch_out.stdout)
        self.assertIn("Prevent crash on exit", patch_out.stdout)
        self.git("add", "native/app/Cargo.toml")
        self.git("commit", "-q", "-m", "chore(release): version 0.9.1")
        self.git("tag", "v0.9.1")

        # 0.10.0 stable on release/0.10 compares against v0.9.1 and drops the shared urgent fix.
        self.git("checkout", "-q", "release/0.10")
        self.set_version("0.10.0")
        stable_out = self.run_tool("print", "--date", "2026-12-12")
        self.assertEqual(stable_out.returncode, 0, stable_out.stderr)
        self.assertIn("compare/v0.9.1...v0.10.0", stable_out.stdout)
        self.assertIn("Only in 0.10", stable_out.stdout)
        self.assertNotIn("Prevent crash on exit", stable_out.stdout)


if __name__ == "__main__":
    unittest.main()
