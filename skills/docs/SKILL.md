---
name: docs
description: Steps for updating ASTAROT's documents (the root *.md, docs/, the spec in docs/spec, ADRs and the user guide in site/) after a change. Covers which documents to update, regenerating generated ones, keeping the English (authoritative) and Japanese versions in one file, dated records and old ADRs, the user guide's pages and screenshots in both languages, and the checks and how to split pull requests. Use when updating documentation or the user guide after changing a feature, a setting, UI text, the development steps or the packages, when fixing documentation on its own, or when a document and the implementation disagree. Not for release notes (release-notes skill) or how to write an ADR (adr skill).
---

# Updating documents

Update the documents in the same pull request as the behavior you changed. What goes in which document is set by the table "What to read for each kind of change" in [AGENTS.md](../../AGENTS.md) and by [the entry point of the feature spec](../../docs/spec/README.md). This skill covers the steps from a change to updating the documents it affects. Release notes are in the [release-notes skill](../release-notes/SKILL.md), and design decision records in the [adr skill](../adr/SKILL.md).

## 1. Decide which documents to update

Decide from what you changed. One change often reaches several documents.

| What you changed | Documents to update |
|---|---|
| The core's endpoints, notifications, error codes or setting keys | Regenerate the lists in `docs/spec/reference/` with `mise run spec`. Describe the behavior in the hand-written documents in `docs/spec/` (`cross-cutting.md` and `data-and-persistence.md` for saving settings, `external-interfaces.md` for exchanges with the outside, `use-cases.md` and `sequences.md` for flows) |
| Promises that must not change (stop, mute, consent and the like) | `docs/spec/contracts.md` and the tests that check them |
| UI text | Both `locales/en.yml` and `locales/ja.yml`. If what users do changes, the user guide too (the same page in `site/en` and `site/ja`) |
| The look and operation of screens | `DESIGN.md`. If the user guide's screenshots go out of date, retake them (see 5) |
| The product's purpose, the features it must keep, how users use it | `PRODUCT.md` |
| The development environment, verification commands, check tools | `docs/development.md` |
| Builds, CI, release candidates and the release steps | `docs/readme_build.md`, `docs/internals/release-candidates.md` |
| Dependencies, bundled components, models | `NOTICE.md`, `docs/internals/licensing.md`. Models offered for download go in the catalog ("Important existing boundaries" in AGENTS.md) |
| Names, identifiers, storage locations | `docs/internals/project-rename.md` |
| Supported environments and checks on real machines | `docs/internals/platform-verification.md` and the user guide's table of supported environments (`site/*/guide/support.md`; section 7 of the release skill) |
| Design choices | `docs/adr/` (the adr skill) |

- Keep one document to one feature. Do not write the same thing in two places; connect them with links (the spec's "Update rules").
- When a document and the implementation disagree, do not decide mechanically that one of them is right. Find out whether the description is only out of date or the implementation breaks a policy. If you cannot decide, write it in `docs/spec/open-issues.md` or in an issue.
- Point to a file or a function by the file name and its name, not by line number.

## 2. Do not edit generated documents by hand

Tools write the documents below. Do not edit them by hand. Regenerate them with the tool, then put them in the same pull request.

| Document | Command that regenerates it | Check that fails when it is out of date |
|---|---|---|
| The three lists in `docs/spec/reference/` | `mise run spec` (the tests that write the core's catalog and answers, with the browser contracts in `tests/contracts/` as inputs, then `python tools/spec_catalog.py --write` and `python tools/spec_diagrams.py --write`) | `native/core/tests/spec_catalog.rs`, `native/core/tests/ui_payloads.rs`, `src-ui/logics/ipc/routeManifest.test.ts`, `tests/devtools/test_spec_catalog.py` |
| The index table in `docs/adr/README.md` | `python tools/adr_catalog.py --write` | `tooling` in `check` (`--check`) |
| `docs/spec/reference/component-map.md` (edit `tools/component_map.toml`, not the page) | `mise run component-map` (`python tools/component_map.py --write`) | `tooling` in `check` (`tests/devtools/test_component_map.py`) |
| `docs/spec/reference/crate-dependencies.md` and `state-machines.md` (edit the Cargo manifests, `tools/crate_dependencies.toml` or `tools/state_machines/`, not the pages) | `mise run diagrams` (`python tools/spec_diagrams.py --write`; `mise run spec` runs it too) | `tooling` in `check` (`tests/devtools/test_spec_diagrams.py`), and the test next to each state machine for its definition |
| `CHANGELOG.md` | `tools/changelog.py` (only when preparing a stable release; the release skill) | `python tools/changelog.py check` on `release/*` pull requests and `prepare-release.yml` (only that the version's section exists) |
| `site/theme/tokens.css` | `node tools/site_tokens.mjs` | `--check` in the Pages workflow |

## 3. Keep the documents in one form

- The English version is authoritative, and the Japanese version is made from it. Where the two differ, the English prevails. The rule, what it covers, the order of the work and what is out of scope are in "English and Japanese" in [AGENTS.md](../../AGENTS.md#english-and-japanese).
- The root `*.md` and the documents in `docs/` carry the English and Japanese versions in one file (decision of 2026-11-24, #1080 to #1084). Put the English version first, with one line that links to the Japanese version right under the title. After the divider (`---`), the Japanese version follows under `# <title>（日本語版）`. Give the two versions the same headings in the same order.
- `AGENTS.md`, the skills in `skills/` and the list of the tools agents use (`docs/agent-tools.md`) are read by agents only, so they are in English only: no Japanese version, no link to one and no divider for one (decisions of 2026-12-09). The `jp-writing` skill alone has its title and its body in Japanese; its description is in English, as every skill's is. When you add a skill, write it in English and its description in English.
- Make a change in the English version first, and bring the Japanese version in line in the same pull request. A pull request that changes only the Japanese version is acceptable only as a translation fix that brings the Japanese in line with the English.
- `python tools/bilingual_docs.py --check` (`tooling` in `check`) checks that both versions exist and that their headings match. It does not check that they mean the same, so read the two versions side by side before you open the pull request. Files outside this form (legal texts, the README pair, the changelog, which is in English only, the release notes, which are in English only from 0.7.0, `AGENTS.md`, the skills and `docs/agent-tools.md`, and others) are listed in the tool with their reasons. For the files that agents alone read, the tool checks that the other language has not come back and that a skill's description is in English. It reads only their titles, their headings and the skills' descriptions, and it tells Japanese by its kana alone: Japanese text under an English heading passes it, and so does a heading or a description in kanji only. It does not parse a skill's front matter as YAML either. Read those parts yourself before you open the pull request; what the check covers is in "Checking bilingual documents" in `docs/development.md`.
- The user guide keeps a page of the same name in each language's folder (`site/en/` and `site/ja/`). Do not add or remove a page on one side only.
- When you edit an existing document, follow its style. The Japanese version of `docs/spec/` is written in the plain form (常体).
- A heading that gives both languages puts English first ("Summary / 概要"; decision of 2026-11-23).

## 4. Write

- Follow the [jp-writing skill](../jp-writing/SKILL.md) for Japanese and `docs/writing/english-guideline.md` for English. Documents for users (the user guide, UI text, release notes) also follow each guideline's rules for user-facing text.
- Write facts after checking them against the code. Quote UI text as `locales` has it, and write a settings location in the form "Settings" → "page" → "item".
- `docs/records/` holds the dated verification records, and `docs/design/` holds the proposals. The documents in `docs/internals/` also have many dated sections. Words such as "unreleased" (未公開), "next step" (次工程) and "this time" (今回) describe the state at the time of writing. Do not rewrite the body of a record. Show the current state in another document or in a note.
- Do not rewrite what the body of an old ADR decides or why. Show what changed in the front matter, in a note or in a later ADR. A mechanical fix to a path or a term goes into the body without a note (the adr skill).
- When a dated record linked to a file you delete, replace the link with a GitHub link pinned to the commit before the deletion.
- Do not write people's names, who was in charge or the environment used for the work in a published document.

## 5. Update the user guide

- Follow "The user guide (site/)" in `DESIGN.md` for its layout and design. Give a feature the same name on its main switch, its settings page, its hotkey and in the user guide (`DESIGN.md`).
- When a screen changes and the user guide's screenshots go out of date, retake them with `tools/docs_screenshots.py`. The tool uses the screens of the integration tests and writes screenshots in both languages to `site/public/screenshots/ja/` and `site/public/screenshots/en/`. It needs the integration tests set up (`python tools/dev.py setup --scope ui` and `--scope integration`).

  ```sh
  uv run --no-project --with pillow==13.0.0 python tools/docs_screenshots.py
  ```

- The site is published from `main`. If the user guide describes the behavior of a version that is not released yet, it disagrees with the version users have. Some pull requests, such as the table of supported environments, are merged after the version is released (section 7 of the release skill).
- To check locally, run the steps in the same order as the Pages workflow.

  ```sh
  node tools/site_tokens.mjs --check
  (cd site && npm ci --ignore-scripts && npm run build)
  node tools/check_site_search.mjs site/dist
  node tools/check_site_anchors.mjs site/dist
  node tools/check_site_downloads.mjs
  node tools/check_site_manual.mjs site/dist
  ```

## 6. Checks and pull requests

1. With `python tools/dev.py check`, pass the prose check (`tools/writing_gate`), the UI text check (`tools/i18n_gate`), the bilingual document check (`tools/bilingual_docs.py`) and the checks of the ADR and spec lists.
2. With `python tools/dev.py check --scope links`, check the links between Markdown files and the links to headings. The links between the user guide's pages are checked by `check_site_anchors.mjs` after the site build.
3. When you changed only documents, the verification may be scaled to match (AGENTS.md). Write the verification you did not run in the pull request description, with the reason.
4. Put moves of files and metadata-only changes in a separate pull request from changes to content.
5. A pull request that includes a file in the code owners' list (`.github/CODEOWNERS`: `CHANGELOG.md`, `docs/release-notes/`, `docs/internals/release-candidates.md`, `NOTICE.md` and others) is merged by a maintainer (the pull-request skill). The user guide (`site/`), the workflow that publishes it (`.github/workflows/pages.yml`), the root `README.md` and `docs/readmes/` are not in the list (decisions of 2026-12-09), so a pull request that changes only those follows the usual conditions for merging.
