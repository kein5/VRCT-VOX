# ASTAROT guide for development agents

ASTAROT (formerly VRCT-VOX) is a desktop app for VRChat that combines speech recognition (ASR), text to speech (TTS), voice conversion (RVC), chat reading (OCR) and translation. Stable 0.8.x releases ship the React 19 UI on Tauri. Starting with the 0.9.0 beta, beta packages ship only the native CPUI app (`native/app`). The backend is the Rust core (`native/core`), which runs inside the app's process. From 0.5.0 the packages contain no Python. The Python backend (`src-python/`) was removed in 0.6.0. The record of the port is in `docs/internals/core-integration.md`. The app's display name is ASTAROT (ADR-011). The repository was renamed to `kein5/astarot` at the stable release of 0.5.0. The executable names, the app ID and the storage locations for each OS are in `docs/internals/project-rename.md`. The project is derived from [VRCT](https://github.com/misyaguziya/VRCT), and tracking upstream or staying compatible with it is not a goal.

This document is the starting point for work. For details, read the authoritative documents in the table below.

## How to approach the work

- Within the purpose and scope of the request, you may decide on your own which design changes and refactoring are needed and carry them out. The project does not forbid changes to particular files or modules, and does not make approval in advance mandatory.
- This permission does not extend to features the request did not ask for, a complete rebuild or external actions. Keep to the user's instructions, the policies on publishing, sending and distributing, and the license terms.
- Before you start, check the branch, HEAD and uncommitted changes. Do not delete or revert changes you did not make.
- When a repository's documentation and its existing code disagree, follow the conventions used in the existing code, and in your final reply point out each inconsistency you found between the documentation and the code.
- Treat a policy differently from a convention. When the implementation seems to break a policy (for example one under "Important existing boundaries" or in an ADR), do not decide mechanically which of the two is right. Find out whether the description is only out of date or the implementation breaks the policy. If you cannot decide, report it as unresolved.
- `docs/records/` holds the dated verification records, and `docs/design/` holds the proposals. The documents in `docs/internals/` also have many dated sections. Words such as "unreleased" (未公開), "next step" (次工程) and "this time" (今回) refer to the state at the time of writing. Read these documents as distinct from the policies that have been adopted.
- On your own pull request, read every CodeRabbit review comment. Fix what it points out, or reply on the thread with why not, before the pull request is merged. The details, with SonarCloud and Bencher, are in "CodeRabbit, SonarCloud and Bencher" in `CONTRIBUTING.md`.

## What to read for each kind of change

Reading only what is relevant is enough. You do not need to read everything every time.

| What you change | Read first |
|---|---|
| The product's purpose, the features it must keep, how users use it | `PRODUCT.md` |
| Features, the API (IPC endpoints), data formats, cross-cutting behavior, contracts | `docs/spec/README.md` (regenerate the list with `mise run spec`, which writes `tools/spec_core_catalog.json` and `tests/contracts/core_payloads.json`, and then runs `python tools/spec_catalog.py --write` and `python tools/spec_diagrams.py --write`) |
| The UI's look, operation and accessibility | `DESIGN.md` |
| The development environment, verification commands, commit format | `docs/development.md` |
| English text (documents, UI text, release notes, commit messages, pull requests and issues, work reports) | `docs/writing/english-guideline.md` |
| Japanese text (documents, UI text, pull requests and issues, work reports) | `docs/writing/japanese-guideline.md` |
| Launching, builds, CI, release candidates | `docs/readme_build.md`, `docs/internals/release-candidates.md` |
| Branches, pull requests, dependencies, models offered for download, text the app shows | `CONTRIBUTING.md` |
| Licenses of bundled components, models and dependency libraries | `NOTICE.md`, `docs/internals/licensing.md` |
| The Rust backend core, and the record of the port from Python | `docs/internals/core-integration.md` |
| Names, identifiers, storage locations, the relationship to upstream VRCT | `docs/internals/project-rename.md`, `docs/internals/publication-and-upstream.md`; for the rename to ASTAROT, `docs/adr/adr-011-astarot-brand-and-multimodal-accessibility.md` |
| The model download screens and consent | `docs/internals/model-downloads.md` |
| Linux builds, AppImage, GUI tests on a real machine | `docs/internals/linux-build-pipeline.md`, `docs/internals/appimage.md` |
| Design decisions (ADRs) | `docs/adr/README.md` (the index, what the fields mean, how to write a new ADR) and each ADR. Check an ADR's state in the front matter at its top. |

## English and Japanese

For every document in this repository that people read, the English version is authoritative and the Japanese version is derived from it. This covers the root `*.md` and `docs/` (the specification in `docs/spec/`, the ADRs and the writing guidelines in `docs/writing/` included). Where the two versions differ, the English prevails. Pull requests and issues are written mainly in Japanese instead (below).

- The documents that only agents read are in English only and have no Japanese version (decisions of 2026-12-09). These are this file, the skills in `skills/` and the list of the tools agents use (`docs/agent-tools.md`). The one exception is the `jp-writing` skill: its title and its body are in Japanese, because a skill for writing Japanese reads more naturally in Japanese. Its description is in English, as every skill's is.
- Make a change in the English version first. The Japanese version follows in the same pull request. A pull request that changes only the Japanese version is acceptable only as a translation fix that brings the Japanese in line with the English.
- A document keeps both versions in one file: the English version with a link to the Japanese version under its title, then a `---` line, then the Japanese version under `# <title>（日本語版）`. Section 3 of the `docs` skill describes the form.
- `python tools/bilingual_docs.py --check`, which runs in `check --scope tooling` and in CI, checks that each bilingual file has both versions and that their headings match, in the same order. For the English-only files above, it reads only the titles, the headings and each skill's description. It fails when the title of a Japanese version or a heading in Japanese comes back to an English-only file, and when a skill's description is empty, holds Japanese, is too long or is written in one of the ways the check knows to break its YAML (`docs/development.md`, "Checking bilingual documents", lists them). It does not parse the front matter as YAML, so other mistakes in it pass. It tells Japanese by its kana alone, so a heading or a description in kanji only passes it. It does not read the body text of these files, and for a bilingual file it cannot tell whether the two versions say the same thing. The rule above and review cover what the check does not.
- Pull request descriptions, and the issue bodies and comments that agents (sessions) write, such as records of decisions, are in Japanese, with the key points in English at the top (decision of 2026-12-02). The English is a summary of a few sentences, not a translation of the whole. The form of a pull request description is in the `pull-request` skill, and an issue body or a comment follows the same idea. Issues and comments that people write may be in English or Japanese; they need not carry both. Reports that outside users file from the issue templates may also stay in one language, as before. Pull requests and issues written before the decision keep their split form (all of the English, then a `---` line, then all of the Japanese) and are not rewritten.
- `NOTICE.md` and other legal texts stay in English only. The user guide (`site/`) keeps a page for each language, and the UI text in `locales/` has its own check (`cargo run --locked -p text-gates -- i18n`).
- `CHANGELOG.md` and the release notes (`docs/release-notes/<version>.md` and the pre-release notes of a beta) are in English only, because a Japanese version made them too long (decision of 2026-11-29). `CHANGELOG.md` has no Japanese version at all. The release notes are in English only from 0.7.0; the notes up to 0.6.0 keep their Japanese versions as they are, and those are not updated. The format of the notes is in `docs/release-notes/README.md`, and `tools/bilingual_docs.py` lists these files in `ENGLISH_ONLY`.

## Facts in documents and comments

No check reads most of what a hand-written document or a code comment states, so a statement stays true only until someone changes what it describes. Many of the statements that have gone out of date took one of the three forms below. Write facts in a way that does not take them.

- Do not copy a count or a list of things that another file defines, such as the crates, the Git hooks, the files a tool writes, the endpoints or the windows. Point to the place that defines them instead: the constant, the generated page or the tool's docstring. When someone adds an item there, the copy does not change, and nothing fails. A single value, such as a timeout or a default, may be written with the name of its constant.
- Do not write in a code comment how far the project's work has got ("not yet", "still", "for now", "まだ"). Such a comment goes out of date when the work moves on. Say what the code does now, and name the issue that tracks the rest. This is about the work, not about the program: "a child process not yet reaped" describes a state of the running code and stays.
- When a document or a comment names the removed Python backend, write that sentence as where something came from, in the past tense ("ported from the Python backend's `X`"; "由来" in Japanese). Keep it apart from the sentence that says what the code does now, so that a reader does not take a Python name or behavior for one that still exists. A comparison with how a Python library behaves, such as `json.dumps`, describes a format and is not covered.

The rules for the specification in `docs/spec/` are in "Update rules" in `docs/spec/README.md`.

## Entry points for development and verification

The entry point is `python tools/dev.py`. The versions of Node, Rust, Python, uv and Cocogitto are pinned in `mise.toml`, and `mise install` installs them. Frequent steps are set up as mise tasks (`mise run doctor`, `mise run check`, `mise run check:voice` and others; `mise tasks` lists them), and they run the same `tools/dev.py`. The npm scripts do not carry these shortcuts. They run Vite, Tauri, Vitest, type checks, launches and builds. Some also call Python directly (`stage-resources`, `clean`, `clean-soft`, `update-version` and `changelog`). Check the list of scopes, the setup steps and the exit codes in `docs/development.md` and with `--help`.

```sh
python tools/dev.py doctor                  # show missing tools and dependencies
python tools/dev.py setup --scope headless  # prepare the dependencies for tests without models
python tools/dev.py setup --scope ui        # install the UI test dependencies
python tools/dev.py setup --scope rust      # fetch dependencies for offline text checks
python tools/dev.py check                   # light checks (tooling, node, lint)
```

The tools for UI audits, revising text, checking screens on a real machine, drawing diagrams and similar work are collected in `docs/agent-tools.md`.

After a change, run the light checks and the scope that matches what you changed. When the impact is wide, add more verification.

| What you changed | Also run |
|---|---|
| Python tools and their tests (`tools/`, `tests/voice/`), checks of the packages | `check --scope voice` (on Linux it needs a C compiler, pkg-config and the PipeWire development files) |
| The UI (`src-ui/`), its kit Segal (`packages/segal/`) or its text | `check --scope ui` |
| The Rust backend core (`native/core`) and the crates in `native/`, Tauri (`src-tauri/`) | `check --scope rust` (the crates it covers are `NATIVE_CRATES` in `tools/dev.py`; for other crates, `cargo test --manifest-path native/<crate>/Cargo.toml`) |
| Flows from the UI through the core (changes that touch both `src-ui/` and `native/core`), integration tests (`tests/integration/`, `native/browser-core-bridge`) | `check --scope integration` (run `setup --scope integration` first; ADR-017) |
| Several areas, or before a merge | `check --scope all` |
| Commits | `check --scope commits --base origin/main` |

- Run browser tests, native GUI tests and checks of audio and model inference on a real machine explicitly, by their own procedures. The steps are in the sections of the documents above. The usual `check` does not include them.
- If the display turns off while you test the GUI on a real machine, rendering stops and the cause of the failure is misread. On a Linux desktop, run the tests under `tools/display_power_guard.py` (`docs/internals/linux-build-pipeline.md`).
- When the impact is small, for example when only documents changed, verification may be scaled to match.

## Verification and completion reports

- Passing the light checks does not mean that the full tests or the checks on a real machine passed.
- Report successes, failures, skips, checks not run and missing environments separately. For a failure, add the relevant lines of its output.
- A completion report states these four points:
  - The main points of the change
  - The verification you ran, and its results
  - The verification you did not run, and why
  - Remaining concerns
- Give measured values with the environment and conditions they were measured under. Do not present performance on one PC as a general guarantee.
- Write a report in English following "Agent reports" in `docs/writing/english-guideline.md`, and a report in Japanese following "エージェントの報告文" in `docs/writing/japanese-guideline.md`.

## Commits and the changelog

The rules are the same as for human developers. The table of types, examples, the criteria for sorting changes and the release steps are in "Commit messages" and "Changelog and releases" in `CONTRIBUTING.md`.

- Write commit messages in English as Conventional Commits 1.0.0. The form is `<type>(<scope>)!: <summary>`. The summary is in the imperative, starts in lower case and has no period. Describe what changed in the words of the people it affects.
- Choose the type by what the change does: `feat` when users can do something new, `fix` for a bug users run into, and `feat(dev)`, `ci`, `build`, `chore` and the like for changes to development tools or CI only.
- When a setting, a file format, an IPC or OSC contract, or a supported environment can no longer be used as before, mark it with `!` and a `BREAKING CHANGE:` footer. In the footer, write what users or developers need to do.
- When the type alone would put a commit under the wrong CHANGELOG heading, add a `Changelog: user`, `Changelog: security`, `Changelog: internal` or `Changelog: skip` footer.
- Some environments do not have the commit-msg hook installed. Before you commit, check the message with `cog verify "<message>"`, and also pass `python tools/dev.py check --scope commits --base origin/main`.
- `CHANGELOG.md` is written by `tools/changelog.py` and lists stable releases only. Do not edit it unless you were asked to prepare a stable release. To fix a section that has been written, first compare it with the output of `python tools/changelog.py print`. Changes in betas go in the notes of the GitHub prerelease, not in the CHANGELOG.
- Do not use `cog bump`. Do not create tags or push them. A tag is created when a maintainer publishes the GitHub Releases draft.
- When asked to prepare a release, set the version in `package.json`, then run `npm run update-version`. For a stable release only, then run `npm run changelog`. Make all of it one commit, `chore(release): version X.Y.Z`.

## Design decision records (ADRs)

`docs/adr/README.md` is the authoritative description of how to write ADRs and what their fields mean. Only the main points are listed here.

- Keep ADRs only in `docs/adr/`. Start a new ADR from `docs/adr/TEMPLATE.md`, and do not reuse a number.
- In the front matter at the top, record the state of adoption (`status`) and the state of implementation checks (`implementation_status`) separately. Do not take `accepted` alone as evidence that something is implemented. Do not make up values that have no evidence; if you have not checked, use `unknown`.
- When you read an old ADR, look first at `era` (the assumptions at the time it was written) and `validity` (whether it still holds, whether only the way of implementing it changed, or whether a later ADR replaced it). The body is a record of the time it was written, so do not rewrite what it decides or why; show what changed in the front matter, in notes or in a later ADR. A mechanical fix to a path or a term goes into the body without a note.
- After you add an ADR or change front matter, regenerate the index table with `python tools/adr_catalog.py --write`. The `tooling` part of `check` runs it with `--check`, which checks for duplicate numbers, fields and values, evidence paths, the paths in `implementation_note`, links and an out-of-date table.
- Put moves of files and metadata-only changes in a separate pull request from changes to what a decision says.

## Skills

Skills that set out work procedures are in `skills/`. `.claude/skills` and `.agents/skills` are symbolic links to `skills/`. When your work matches a skill, read the skill before you go on.

- `adr`: when you write a design decision as an ADR, read one, correct its state or replace it
- `pull-request`: from cutting a branch to merging into main, including the pull request description, the conditions for merging, stacked pull requests and hotfixes cherry-picked to `release/X.Y`
- `release`: version bumps, release notes, drafts, publishing and post-publish checks from `release/X.Y` branches
- `jp-writing`: writing and revising Japanese text. Release notes are in English only, so it does not cover them. This skill is written in Japanese.
- `e2e`: running the native GUI acceptance tests (`tools/native_acceptance.py`) and the SERGULATH real-machine E2E suite, posting results, and connecting them to the test overview and E2E badge
- `real-machine-check`: post-release verification on a real Windows PC, covering installer checks, placement and registry migration, user data preservation, SERGULATH update-channel checks, and `cua-driver` UI checks
- `ci-triage`: triaging failing or warning CI checks on pull requests and main, including Bencher Report alerts, flaky test tracking in Issue #1073, and rerun scope selection
- `release-notes`: writing, revising and checking the release notes of a stable release or a beta, including the range of pull requests, UI text and settings locations, wording for users, and putting the notes into the draft. The notes are in English only
- `docs`: deciding which documents a change has to update and updating them, including the generated spec lists, the English and Japanese versions in one file, the documents kept in one language, dated records, and the user guide's pages and screenshots
- `testing`: choosing the layer for a test, writing tests that do not flake, choosing which checks to run, and running and reporting mutation testing for changed code and at milestones (#550)

In a clone set up not to create symbolic links (the default of Git on Windows), each link becomes a file that holds one line. In that case, read `skills/<name>/SKILL.md` directly. When a skill and another document disagree, do not decide mechanically that one of them is right; check, then fix it in the same pull request.

## Important existing boundaries

The details are in the authoritative document for each. Only the main points are listed here.

- **External actions**: Contact upstream VRCT, propose that it take changes, or create a pull request for it (drafts included) only when explicitly instructed (`publication-and-upstream.md`). Push, open pull requests, publish Releases and upload to Hugging Face when the request covers it. A Release is published after a maintainer has checked it (`release-candidates.md`).
- **Packages and licenses**: Do not put OCR weights (the upstream chat bubble detection model included), models without permission to redistribute, or the Mia2026 voice into the packages. When you change dependencies or bundled components, check `NOTICE.md` and the license register. List each model offered for download in the catalog with its version, size, SHA-256 and license pinned: the speech, voice and OCR models in the model catalog (`native/model-catalog`), which the downloads (`native/ops/src/downloads/catalog.rs`) and chat reading (`native/ocr-runtime/src/models.rs`) both read, and the speech recognition and local translation models in the data of `native/ops/data/`. Do not make a model with a restrictive license, such as a non-commercial one, the default.
- **Compatibility**: Do not bulk-replace the internal identifier `VRCT`, the settings format or the IPC and OSC contracts only because of a rename. When you change an identifier such as a storage location or the app ID, also provide a migration (`project-rename.md`).
- **User actions and consent**: Download a model only after showing its license and size and getting consent. Make sure a UI change does not by itself turn on a microphone, download a model, send a message or change an audio route.
- **Audio AI runtimes**: Bring in a new audio AI model first as an upstream contribution to speech.cpp. Add an app-specific inference engine or a separate runtime only when you have confirmed both a technical reason the existing foundation cannot do it and a clear advantage in performance, maintenance and distribution costs, and an ADR for that exception has approved it. The split is: audio AI inference (ASR, TTS, VAD, speaker, speech enhancement) goes to speech.cpp; OCR and local translation to ONNX Runtime; audio input and output and non-AI DSP to Rust and the OS; and control specific to the app, such as captions and OSC, to the app. As a managed exception, RVC keeps its ONNX Runtime implementation, and moving it is not required. The steps, non-functional requirements and verification are in ADR-012 (`docs/adr/adr-012-audio-ai-runtime-consolidation.md`).
- **Stop and independent controls**: Keep the behavior of stop and mute, the separate switches for TTS and RVC, Quick Chat, the VR UI and hotkeys (`PRODUCT.md`, `DESIGN.md`).
- **UI**: The project is migrating the desktop and VR UI to native Rust (`cpui` and `segal-cpui`). ADR-020 D5 also applies to the CPUI app: during the 0.9.0 betas, keep the screens and features already connected in 0.9.0-beta.1, and merge other unfinished CPUI work into `main` with that work disconnected from the shipping UI. ADR-021 records the decision and what a CPUI screen keeps: the policy, the colors, the roles, the names and the way settings save. The stable 0.8.x Tauri frontend keeps React 19, vanilla-extract, Jotai and i18next. Its staged move to TypeScript and Radix UI follows ADR-010, section 2, which ADR-021 keeps for that frontend. For TypeScript, the state of each stage is in `docs/typescript-migration.md`, and the conventions are in `docs/development.md`. Do not bring in remote fonts. Put the text the app shows in `locales/`, and always update both `en.yml` and `ja.yml`. The text check in `check` (`tools/text-gates/src/source.rs`) blocks missing keys, interpolation variables that differ and text hard-coded into the UI. Give a reason for any string left untranslated on purpose (`docs/development.md`, section "Checking UI text and translations"). Keyboard operation, visible focus, long Japanese text and narrow windows are also part of what you check. The 0.8.x Tauri UI is expected to run on both WebView2 on Windows and WebKitGTK on Linux. Use features that are Baseline Widely available as they are, and use newer features only with feature detection and a fallback display.
- **Parallel work**: When you have split the work with another session, do not edit or commit files outside the scope you agreed on.

## Updating AGENTS.md itself

- You may correct paths, commands and references, or correct facts within existing policy, as part of related work.
- To add a new prohibition, a new thing to protect or a new rule of approval in advance, or to make an existing rule stronger, first only propose it to the user.
- A change that loosens an existing prohibition or an approval boundary is not treated as a simple correction of facts either.
- When you add a condition to protect, write out the specification, behavior or compatibility to keep, rather than forbidding changes file by file, wherever you can.
- You may tidy up temporary notes and duplicated explanations. Do not, however, delete protection conditions agreed with the user without asking.
- Do not write here test counts, the latest commit, a list of what is unimplemented at a given time, performance figures on a particular PC, design proposals that have not been adopted, or instructions for one-off work.
