# Contributing to ASTAROT

[日本語版](#astarot-への貢献日本語版)

Issues and pull requests are welcome in English or Japanese. Report security vulnerabilities privately as described in [SECURITY.md](SECURITY.md).

## Branches and releases

| Branch | Purpose | Releases |
|---|---|---|
| `main` | Default branch and single trunk; open routine pull requests here (protected) | None directly; `release/X.Y` branches are cut from here |
| `release/X.Y` | Short-lived release branch for one minor series (protected) | Betas (`X.Y.Z-beta.N`), stable releases (`X.Y.0`) and patches (`X.Y.Z`) |
| `develop` | Read-only (deprecated); kept until `0.9.0` ships, then deleted | None |

Create a topic branch from `main` (for example `fix/quick-chat-focus`) and open a pull request to `main` (ADR-020).

At the first beta of a minor series, cut a `release/X.Y` branch from `main`. Betas (`X.Y.Z-beta.N`), the stable release (`X.Y.0`) and patches (`X.Y.Z`) all ship from `release/X.Y`, with the channel decided from the version format. Between the first beta (`X.Y.0-beta.1`) and the stable release (`X.Y.0`), only fixes for issues found in the beta and release-preparation changes (version bumps, `CHANGELOG.md` updates and release notes) merge into `release/X.Y`, while `main` stays open for ongoing work ([beta freeze](docs/internals/release-candidates.md#change-freeze-during-the-beta-period)). Fixes land on `main` first and are cherry-picked to `release/X.Y` through a pull request. Before publishing a stable release, check beta telemetry (`app_started` and `error` events) against the previous stable release to confirm no notable rise in errors ([telemetry check](docs/internals/release-candidates.md#check-the-beta-periods-telemetry-before-publishing)). Each `release/X.Y` branch stays open while `X.Y` is the latest published stable series (including while the next series is in beta) and is deleted after the next series' stable release ships. There is no back-merge pull request into `develop`. See [Changelog and releases](#changelog-and-releases) and [release candidates](docs/internals/release-candidates.md), which draws the whole release flow, betas included, as [one diagram](docs/internals/release-candidates.md#overall-flow).

To fix a published release urgently while `main` already holds the next series' work, bring only the fix and what `release/X.Y` needs to build from `main` onto `release/X.Y` by `git cherry-pick -x` via a pull request. The steps (including cutting `release/0.8` on demand from `v0.8.0` for the 0.8 series) are in [release candidates](docs/internals/release-candidates.md#urgent-fixes-to-a-published-version).

### Branch rulesets

The repository enforces different GitHub rulesets on `main`, `release/*` and `develop` (ADR-020 D3 and D8). Release tags (`release tags are immutable`) cannot be moved or deleted once published.

| Ruleset | Target | Push and deletion | Pull request rules | Required checks |
|---|---|---|---|---|
| `main: PR + required checks` | `main` | No direct push, force push or deletion | Merge commit only (no squash or rebase), code-owner review on `.github/CODEOWNERS` paths, stale reviews dismissed on push, all conversations resolved, 0 approvals required for other files | `headless (ubuntu-latest)`, `headless (windows-latest)`, `commit-conventions`, `dependency-review` (`strict` off), plus CodeQL (`errors` / `high_or_higher`) |
| `release/*: release branches` | `release/*` | No direct push or force push; deletion stays allowed so retired series can be removed | Merge commit only, code-owner review on `.github/CODEOWNERS` paths, stale reviews dismissed on push, all conversations resolved, 0 approvals required for other files | `Linux candidate (not a release)`, `Windows candidate (not a release)` (`strict` off) |
| `develop: read-only (deprecated)` | `develop` | Read-only: creation, update, force push and deletion are all blocked until `0.9.0` ships | No new pull requests or merges | None |

In addition, the `release` deployment environment restricts signing and release secrets to `release/*` branches, and `github-pages` deploys the user guide only from `main`. The former `experimental` branch was deleted when `main` became the default branch; unfinished work merges into `main` only while disconnected from user-facing screens (ADR-020 D5).

## Pull requests

From an issue to a change in `main`:

```mermaid
flowchart TD
    issue["Issue: a bug report, an idea or a task<br>a small, clear fix may start at the branch"] --> branch["Topic branch from main<br>e.g. fix/quick-chat-focus"]
    branch --> commit["Commits as Conventional Commits<br>checked by the commit-msg hook"]
    commit --> pr["Pull request to main<br>what changed, what was verified and what was not"]
    pr --> checks["Required checks<br>headless tests,<br>commit messages, dependency review"]
    checks --> review["Review<br>every conversation resolved,<br>a code owner's approval<br>for the files they own"]
    review --> merge["Merged into main<br>with a merge commit"]
    merge --> ship["Ships when cut or cherry-picked<br>onto release/X.Y"]
    checks -->|a check fails| commit
    review -->|changes asked| commit
```

When a pull request changes this flow or the release flow, it updates the diagram in the same pull request: this one, or the release flow in [release candidates](docs/internals/release-candidates.md#overall-flow).

- A pull request that changes a file listed in [.github/CODEOWNERS](.github/CODEOWNERS) needs a code owner's approval before it merges. The list holds what the project publishes: building, signing and publishing releases, the release notes and the changelog, what the packages hold and the licenses shipped in them, and the models the app offers for download. The user guide (`site/`), the workflow that publishes it (`.github/workflows/pages.yml`) and the repository's front page (the root `README.md` and `docs/readmes/`) are not in the list (decisions of 2026-12-09). Other files named README, such as `docs/release-notes/README.md`, follow the entry for their folder. Other pull requests need no approving review.
- Write every commit message as a [Conventional Commit](#commit-messages). The commit-msg hook and CI check them.
- Add or update tests for behavior changes, and describe what you verified and what you could not.
- For a change that is OS-specific or changes what is supported (packages, OS, runtimes), state in the pull request the platforms it affects, where it was checked (CI, or a real PC with OS, version and package), where it was not, and any backward-compatibility impact. CI passing does not count as a real-PC check. Keep the [support matrix](site/en/guide/support.md) and its [verification records](docs/internals/platform-verification.md) in step.
- Do not commit secrets, API keys, voice recordings or model files without a redistribution license.
- New or upgraded dependencies must have a compatible license; update [NOTICE.md](NOTICE.md) when bundled components change. The app's Rust crates are pinned in the root `Cargo.lock`, which the one Cargo workspace (`src-tauri/`, `tools/text-gates/` and every crate under `native/`) shares; a dependency that several crates use is declared once in `[workspace.dependencies]` in the root `Cargo.toml`. Python dependencies, used only by the development tools and tests since 0.6.0, live in `pyproject.toml` and `uv.lock` (`uv lock`).
- Models offered for download go into the download catalog with a pinned revision, file sizes, SHA-256 and the license shown before download: a speech, voice or OCR model into the model catalog (`native/model-catalog`), which the downloads (`native/ops/src/downloads/catalog.rs`) and chat reading (`native/ocr-runtime/src/models.rs`) both read, and a speech recognition or local translation model into the data of `native/ops/data/`. Do not make a model with a non-commercial or otherwise restrictive license a default.
- User-facing text goes into `locales/`. English (`en.yml`) and Japanese (`ja.yml`) are the only UI languages; update both in the same pull request, and do not fill a language you cannot translate with a guess. Korean and Chinese were dropped as UI languages in 0.2.0 (they remain translation languages).
- The UI reads its text with `tr!()` in CPUI and `t()` in React and does not write it into the code. `tools/text-gates/src/source.rs`, part of `python tools/dev.py check` and CI, fails on keys missing in one language, empty text, `{{variables}}` that differ between the languages, keys the UI names that do not exist, and new text hard-coded in the UI. Text that stays untranslated on purpose (product names, units) needs a reason: see [the i18n check](docs/development.md#checking-ui-text-and-translations).
- The brand assets are in `docs/brand/astarot/`. The app's icons and in-app logos are generated from them with `tools/astarot_app_assets.py`, and the README logos are the horizontal logo PNGs there; edit the sources in `docs/brand/astarot/`, not the generated files ([brand README](docs/brand/README.md)).

Automated checks on every pull request: the model-free contract tests and the Rust backend core tests on Linux and Windows, the commit-message check, dependency review (known vulnerabilities of `moderate` severity or higher in runtime dependencies; Rust crate licenses are checked by `cargo-deny` and bundled notice files by `tests/voice/`, while new npm or other dependencies require manual license checks), and CodeQL code scanning. Pull requests to `main` and `release/*` must pass the required checks of their rulesets before merging.

### CodeRabbit, SonarCloud and Bencher

Three outside services also report on pull requests. None of their checks is among the required checks.

- CodeRabbit reviews pull requests to the default branch (`main`) automatically, then reviews the commits pushed after that. On a branch that receives many commits, it pauses these reviews and posts a note with the commands that resume them. It does not review draft pull requests. Its settings are in `.coderabbit.yaml`: it writes its reviews in Japanese and uses the `chill` profile. The same file asks it to look for bugs, logic errors, security issues and behavior regressions rather than style. Treat its comments as you would a review from a person: read all of them, and fix what each one points out or reply on its thread with why not. The `main` and `release/*` rulesets require every conversation to be resolved, so a pull request with an unresolved CodeRabbit thread cannot be merged.
- SonarCloud analyzes pull requests and reports its quality gate result and the new findings in the `SonarCloud Code Analysis` check. Its settings, including which paths it analyzes, are in the SonarCloud project `kein5_astarot`, not in this repository. Fix each new finding that your change introduces, or sort it as a false positive or as accepted (not to be fixed), with the reason. In SonarCloud, a false positive takes the status False positive, and a finding left as it is takes Accepted. Setting a status needs permission on the SonarCloud project; if you do not have it, give the reason in the pull request.
- Bencher keeps the history of the voice pipeline latency that CI measures ([pipeline latency tracking](docs/internals/pipeline-latency-tracking.md)). On a pull request from a branch of this repository, the `Bencher Report (astarot)` check and a comment compare the pull request's times with its base branch (`main` for routine pull requests). The check is not a required check, so an alert does not block the merge. The warning that `latency-p95` has no threshold is by design (#738). When a pull request shows a Bencher alert, check whether the slowdown is real or comes from variation on the runner or a flaky measurement before you merge. The [ci-triage skill](skills/ci-triage/SKILL.md) has the steps, and issue #1073 tracks flaky tests.

## Commit messages

Commit messages follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/). The same rules apply to people and to AI agents ([AGENTS.md](AGENTS.md)).

```text
<type>(<scope>)!: <summary>

<body: what changed and why>

<footers, such as BREAKING CHANGE: or Changelog:>
```

- Write the summary as one line in English, in the imperative, starting in lower case, with no period. Say what changed for the person affected: `fix(tts): keep the queue when the server restarts`, not `fix: bug`.
- The scope is optional and names the area, such as `tts`, `asr`, `rvc`, `ocr`, `ui`, `flow`, `site`, `dev`, `ci` or `deps`.
- Mark a breaking change with `!` after the type or scope, and add a `BREAKING CHANGE:` footer that says what users or developers must do. A change is breaking when a setting, a file format, an IPC or OSC contract, or a supported platform stops working as before.

| Type | Use it for | CHANGELOG heading |
|---|---|---|
| `feat` | Something new that users can do | Features |
| `fix` | A bug users could hit | Bug Fixes |
| `perf` | Faster or lighter, with the same behavior | Performance |
| `refactor` | Code reorganized, with the same behavior | Refactoring |
| `docs` | Documentation, the user guide included | Documentation |
| `test` | Tests only | Tests |
| `build` | Packaging, bundles, dependencies (`build(deps)`) | Build & CI, Dependencies |
| `ci` | GitHub Actions | Build & CI |
| `chore` | Upkeep that fits nothing above | Maintenance |
| `style` | Formatting only | Maintenance |
| `revert` | Undoing an earlier commit (`revert: <its summary>`) | Maintenance |

Examples:

```text
feat(asr): label who speaks in game audio captions
fix(ui)!: accept only English and Japanese as UI languages

BREAKING CHANGE: UI_LANGUAGE accepts only "en" and "ja".
build(deps): update tauri
docs(site): add the page on using your own models

Changelog: user
```

### The commit-msg hook

The hook rejects a message that is not a Conventional Commit before the commit is made. It is one of the Git hooks in [`hk.pkl`](hk.pkl), run by [hk](https://hk.jdx.dev/), and is installed per clone:

1. Run `mise install`. It installs the versions in `mise.toml`: hk, [Cocogitto](https://docs.cocogitto.io/) 7 and the tools the pre-commit hook runs.
2. In the repository, run `python tools/dev.py setup --scope hooks` (or `mise run setup:hooks`). It runs `hk install`. With Git 2.54 or later the hooks go into the clone's Git config, and with an older Git into `.git/hooks`; either way every worktree of the clone shares them. Nothing else installs them.
3. To skip the hooks for one commit, run `HK=0 git commit ...`. To remove them from the clone, run `hk uninstall`.

The same command installs the pre-commit hook. It checks the staged changes for keys and tokens. In the files the commit changes, it checks the workflows, the UI's TypeScript and JavaScript, the spec's diagram pages against their sources, and the links in Markdown, reading those files as they are in the working tree, not as they are staged ([docs/development.md](docs/development.md#git-hooks)). Stage a rebuilt diagram page together with its sources: a page left unstaged passes the check, and the commit keeps the old page.

Without hk, `cog install-hook commit-msg` installs the same message check from [`cog.toml`](cog.toml) into `.git/hooks/commit-msg` (add `--overwrite` after `cog.toml` changes it). Install one or the other: with Git 2.54 or later both run, and the message is checked twice.

Merge commits pass, as `cog check` ignores them. `fixup!`, `squash!` and `amend!` commits pass locally so that `git rebase --autosquash` keeps working; squash them before you open a pull request, because CI rejects them. To check a message by hand, run `cog verify "feat(ui): ..."`.

CI checks the commits of every pull request (including those targeting `release/*`), and the commits pushed to `main` (and `develop` while `repo-checks.yml` keeps dual-branch compatibility), with `python tools/dev.py check --scope commits --base <base>`. Old history is not rewritten.

## Changelog and releases

[`CHANGELOG.md`](CHANGELOG.md) is the record of what each stable release changed. A stable section covers everything since the previous stable release, its betas included, so betas get no section of their own; their changes are in their GitHub pre-release notes. The section is written once, when the stable release is prepared, not on every commit. Do not edit it in a feature branch.

`CHANGELOG.md` is in English only, and so are the release notes from 0.7.0 (decision of 2026-11-29). The notes up to 0.6.0 keep their Japanese versions as they are.

### Preparing a release

1. On a pull request branch targeting `release/X.Y`, set the version in `package.json` (`X.Y.Z-beta.N` for a beta, `X.Y.Z` for a stable release or patch) and run `npm run update-version`.
2. For a stable release or patch only, run `npm run changelog` (`python tools/changelog.py write`). It reads the commits since the previous stable release tag through Cocogitto and adds the version's section at the top of `CHANGELOG.md`, naming the betas it includes. Read the section; if a line is unclear, fix it in the file. The tool will not overwrite a section that differs from what it would write unless you pass `--force`. For a beta, skip this step; `write` refuses a beta.
3. Commit as `chore(release): version X.Y.Z` (or `chore(release): version X.Y.Z-beta.N`) and open the pull request into `release/X.Y`. Release pull requests for stable releases fail if the `CHANGELOG.md` section is missing.
4. After merging the pull request into `release/X.Y` with a merge commit, run "Release: automatic draft" (`release-draft-auto.yml`) by hand on `release/X.Y`: it builds the Linux and Windows candidates at the branch tip (or uses successful manual ones already there) and then runs "Release: verified draft" with them, which checks them as before and makes a draft only ([release candidates](docs/internals/release-candidates.md#make-the-draft)). A stable draft's notes are made from its CHANGELOG section; a beta's from its commits since the previous release tag. Run `python tools/changelog.py print` or `release-notes` to see them beforehand.
5. For a stable release or patch, start `docs/release-notes/X.Y.Z.md` with `python tools/changelog.py scaffold-notes` (`mise run changelog:notes`), which lays out the headings of the [format](docs/release-notes/README.md) and lists the pull requests merged since the previous stable release (sorted as in the CHANGELOG section) without overwriting an existing file; rewrite it and commit it via a pull request into `release/X.Y` (never push directly to protected `release/*`). Merge that pull request before building the candidates in step 4 (or include the file in step 3's pull request); if `docs/release-notes/X.Y.Z.md` is merged into `release/X.Y` after candidates are built, `release/X.Y` moves to a new commit, so rebuild the candidates and draft at the new branch tip. Before publishing the draft, check that its tag is `vX.Y.Z` (or `vX.Y.Z-beta.N`) and that it targets the commit the candidates were built from. For a stable release or patch, replace its body with `docs/release-notes/X.Y.Z.md`; for a beta, review and edit the generated draft body directly on GitHub Releases following the [release notes format](docs/release-notes/README.md), including the required Code signing policy line at the end (betas have no `docs/release-notes/` file). Publishing creates the tag, which cannot be moved afterwards.
6. After a stable release is published, open a pull request into `main` to bring back `CHANGELOG.md` and the release notes (`docs/release-notes/X.Y.Z.md`) written on `release/X.Y` ([after publishing](docs/internals/release-candidates.md#after-publishing)). There is no back-merge pull request into `develop`.
7. After a stable release is published, also open a pull request into `main` that brings the support matrix (`site/*/guide/support.md`) and its records (`docs/internals/platform-verification.md`) up to the published version, with the real-machine checks made before publishing. Merge it after the release is out, since the guide is published from `main` ([steps](docs/internals/release-candidates.md#update-the-support-matrix-after-publishing)).

Running `write` again gives the same file. It stops if the tag `vX.Y.Z` already exists. Tags are created only by publishing a GitHub release; do not run `cog bump` and do not push tags by hand.

### What goes where

Each section, and each release's notes, lists "User-facing Changes" first and "Internal Changes" after. Headings without entries are left out.

| Group | Heading | Commits |
|---|---|---|
| User-facing | Breaking Changes | Any commit with `!` or `BREAKING CHANGE:` |
| User-facing | Features | `feat` |
| User-facing | Improvements | Other types marked `Changelog: user` |
| User-facing | Bug Fixes | `fix` |
| User-facing | Performance | `perf` |
| User-facing | Security | `fix(security)`, or any commit marked `Changelog: security` |
| Internal | Refactoring | `refactor` |
| Internal | Dependencies | any type with the `deps` scope |
| Internal | Build & CI | `build`, `ci`, and `feat`/`fix` with the `ci` or `build` scope |
| Internal | Tests | `test`, and `feat`/`fix` with the `test` or `tests` scope |
| Internal | Documentation | `docs` |
| Internal | Maintenance | `chore`, `style`, `revert`, and `feat`/`fix` with the `dev` or `tooling` scope |

Start from the type, then check what the change does for users. Add a `Changelog:` footer when the type alone would put a commit in the wrong place:

- `Changelog: user` lists it under User-facing (for example a dependency update that fixes a crash users see).
- `Changelog: security` lists it under Security.
- `Changelog: internal` keeps a `feat` or `fix` that only developers notice out of the user-facing headings.
- `Changelog: skip` leaves it out (noise such as a typo in a test name).

Release commits (`chore(release): ...`) and merge commits are left out. The same summary twice becomes one line with both commits linked.

Each line starts with its area in bold, such as `**ui:**`. It is the commit's scope. A commit without a scope gets a label that [tools/changelog_areas.toml](tools/changelog_areas.toml) gives it: first from a pattern in its summary, then from the area most of its files are in, then from its type. The label only names the area; it never moves a line to another heading. `write` and `print` list the lines labelled this way on stderr, with the rule that gave each label, so check those first when you read the section. When a label does not fit, give the commit a scope, or change the line in `CHANGELOG.md`.

### GitHub Releases

The CHANGELOG section is the full list of a stable release; the GitHub release helps users decide whether to update. Its text is written by hand in `docs/release-notes/X.Y.Z.md`, in English only from 0.7.0. From 0.5.0 it opens with two to four sentences on the biggest change, then gives each change that matters to users its own heading (one emoji and a short title), written in plain paragraphs with lists only where they help; the upgrade notes and known issues come last among these. It ends with one heading for internal changes, a short list in technical terms with the pull request number on each line. The format is in [docs/release-notes/README.md](docs/release-notes/README.md). The draft that `tools/changelog.py` starts (Highlights, Breaking Changes, Upgrade Notes, Known Issues and the changes) is replaced with these notes before publishing. Keep the two consistent: change the CHANGELOG first, then the release text.

### Troubleshooting

- If a hook cannot find `hk`, `cog` or another tool, run `mise install`. The hooks find the tools through mise's shims, so the versions are those in `mise.toml`. To stop checking in this clone, run `hk uninstall` (or, with `cog install-hook`, delete `.git/hooks/commit-msg`).
- If `cog install-hook` refuses to replace a hook, another hook is already there. Check it, then add `--overwrite`.
- If CI rejects a commit that the hook let through, it is a `fixup!`, `squash!` or `amend!` commit, or it was made without the hook. Rewrite your branch with `git rebase -i` before it is merged; never rewrite `main` or `release/*`.
- If the tool reports `changelog: no earlier release tag`, fetch the tags with `git fetch --tags`.
- If it reports `CHANGELOG.md already has a different section`, new commits arrived after you wrote the section, or someone edited it. Compare it with the output of `print`, then run `write --force`.

## Local setup and checks

The tool versions are pinned in `mise.toml`, and the routine steps are [mise](https://mise.jdx.dev/) tasks that run `tools/dev.py`. See [docs/development.md](docs/development.md):

```sh
mise install
mise run doctor
mise run setup:headless
mise run check:voice
```

## Relationship to VRCT

ASTAROT (formerly VRCT-VOX) is derived from [VRCT](https://github.com/misyaguziya/VRCT) and no longer tracks it. Send changes for ASTAROT here; report problems in upstream VRCT to its maintainers, and do not send them ASTAROT support requests.

---

# ASTAROT への貢献（日本語版）

Issue や PR は英語でも日本語でも構いません。セキュリティの脆弱性は [SECURITY.md](SECURITY.md) の手順で非公開に報告してください。

## ブランチとリリース

| ブランチ | 役割 | リリース |
|---|---|---|
| `main` | 既定のブランチかつ単一の本線。通常の PR はここへ出します（保護済み） | 直接は出しません。ここから `release/X.Y` を切ります |
| `release/X.Y` | マイナー系統ごとの短命のリリース用ブランチ（保護済み） | ベータ版（`X.Y.Z-beta.N`）、正式版（`X.Y.0`）、パッチ版（`X.Y.Z`） |
| `develop` | 読み取り専用（廃止予定）。`0.9.0` の公開まで残し、その後削除します | なし |

作業ブランチは `main` から作り（たとえば `fix/quick-chat-focus`）、PR は `main` へ出してください（ADR-020）。

あるマイナー系統の最初のベータで `main` から `release/X.Y` を切ります。ベータ版（`X.Y.Z-beta.N`）、正式版（`X.Y.0`）、パッチ版（`X.Y.Z`）はいずれも `release/X.Y` から出し、チャンネルは版の形式で判定します。最初のベータ（`X.Y.0-beta.1`）から正式版（`X.Y.0`）を公開するまでのあいだ、`release/X.Y` へマージしてよいのはベータで見つかった問題の修正とリリース準備の変更（版番号の更新、`CHANGELOG.md` の追記、リリースノート）だけです。`main` の開発は止まりません（[ベータ期間の変更凍結](docs/internals/release-candidates.md#ベータ期間の変更凍結)）。修正はまず `main` へ入れ、PR で `release/X.Y` へ cherry-pick します。正式版を公開する前に、ベータ期間のテレメトリ（`app_started` と `error` のイベント）を前の正式版と比べて、エラーが目立って増えていないことを確かめます（[テレメトリの確認](docs/internals/release-candidates.md#公開前にベータ期間のテレメトリを確かめる)）。各 `release/X.Y` ブランチは `X.Y` が最新の公開済み安定系統である間（次の系統のベータ期間を含む）は保持し、次の系統の正式版を公開した後に削除します。`develop` への戻し PR はありません。詳しくは[変更履歴とリリース](#変更履歴とリリース)と[配布候補とリリース下書き](docs/internals/release-candidates.md)を見てください。配布候補とリリース下書きの文書にはベータを含むリリースの流れ全体を描いた [1 つの図](docs/internals/release-candidates.md#全体の流れ)があります。

公開済みの版を急いで直したいのに `main` にもう次の系統の作業が入っているときは、その修正と `release/X.Y` のビルドに要る変更だけを `main` から `git cherry-pick -x` で取り込み、PR で `release/X.Y` へ入れます。手順（0.8 系統で必要時に `v0.8.0` から `release/0.8` を切る手順を含む）は[配布候補とリリース下書き](docs/internals/release-candidates.md#公開済みの版を急いで直す)にあります。

### ブランチのルールセット

リポジトリでは `main`、`release/*`、`develop` にそれぞれ異なる GitHub のルールセットを設定しています（ADR-020 の D3 と D8）。公開済みのリリースタグ（`release tags are immutable`）は移動も削除もできません。

| ルールセット | 対象 | push と削除 | PR の決まり | 必須チェック |
|---|---|---|---|---|
| `main: PR + required checks` | `main` | 直接 push、強制 push、削除を禁止 | マージコミットのみ（squash・rebase 不可）、`.github/CODEOWNERS` のパスにコードオーナーのレビュー、push で古い承認を取り消し、すべての会話スレッドを解決済み、ほかのファイルは承認 0 件 | `headless (ubuntu-latest)`、`headless (windows-latest)`、`commit-conventions`、`dependency-review`（`strict` オフ）、CodeQL（`errors` / `high_or_higher`） |
| `release/*: release branches` | `release/*` | 直接 push と強制 push を禁止。役目を終えた系統を消せるよう削除は許可 | マージコミットのみ、`.github/CODEOWNERS` のパスにコードオーナーのレビュー、push で古い承認を取り消し、すべての会話スレッドを解決済み、ほかのファイルは承認 0 件 | `Linux candidate (not a release)`、`Windows candidate (not a release)`（`strict` オフ） |
| `develop: read-only (deprecated)` | `develop` | 読み取り専用。`0.9.0` 公開まで作成・更新・強制 push・削除をすべて禁止 | 新規の PR やマージ不可 | なし |

加えて、`release` デプロイ環境は署名やリリース用の秘密情報を `release/*` ブランチに限り、`github-pages` は利用者ガイドを `main` からだけ配信します。かつての `experimental` ブランチは既定ブランチを `main` へ切り替えたときに削除しました。未完成の作業は利用者向けの画面から切り離した状態でのみ `main` へ入れます（ADR-020 の D5）。

## プルリクエスト

Issue から `main` に変更が入るまでの流れです。

```mermaid
flowchart TD
    issue["Issue：不具合の報告、案、作業<br>小さくはっきりした直しはブランチから始めてもよい"] --> branch["main から切った作業ブランチ<br>例：fix/quick-chat-focus"]
    branch --> commit["Conventional Commits の形のコミット<br>commit-msg フックが検査する"]
    commit --> pr["main への PR<br>変えたこと、確かめたことと確かめていないこと"]
    pr --> checks["必須の検査<br>headless 試験、<br>コミットメッセージ、依存のレビュー"]
    checks --> review["レビュー<br>会話はすべて解決済み、<br>コードオーナーが担当する<br>ファイルにはその承認"]
    review --> merge["マージコミットで<br>main へ統合"]
    merge --> ship["release/X.Y を切るか<br>cherry-pick して公開"]
    checks -->|検査が失敗| commit
    review -->|直しを求められた| commit
```

この流れやリリースの流れを変える PR では図も同じ PR で直します。直すのはこの図か、[配布候補とリリース下書き](docs/internals/release-candidates.md#全体の流れ)にあるリリースの流れの図です。

- [.github/CODEOWNERS](.github/CODEOWNERS) に載っているファイルを変える PR は、マージの前にコードオーナーの承認が要ります。一覧に載っているのはプロジェクトが公開するもので、リリースのビルドと署名と公開、リリースノートと変更履歴、配布物の中身とそこに入れるライセンス、アプリがダウンロードを提供するモデルです。利用者ガイド（`site/`）、それを公開するワークフロー（`.github/workflows/pages.yml`）、リポジトリの入口のページ（ルートの `README.md` と `docs/readmes/`）は、一覧に入っていません（2026-12-09 の決定）。`docs/release-notes/README.md` など、README という名前のほかのファイルは、そのフォルダーの項目に従います。ほかの PR には承認のレビューは要りません。
- コミットメッセージはすべて [Conventional Commits](#コミットメッセージ) の形式で書きます。commit-msg フックと CI が検査します。
- 振る舞いを変えるときはテストを足すか直します。PR には確かめたことと確かめられなかったことを書いてください。
- OS に依存する変更や、対応する範囲（配布形式、OS、ランタイム）を変える変更では、影響するプラットフォーム、確かめた環境（CI か、実機なら OS と版と配布形式）、確かめていない環境、後方互換性への影響を PR に書きます。CI の成功は実機での確認に数えません。[サポートマトリクス](site/ja/guide/support.md)と[検証の記録](docs/internals/platform-verification.md)も合わせて直します。
- 秘密の情報、API キー、再配布のライセンスがない音声の録音やモデルのファイルはコミットしません。
- 新しく足す依存と版を上げる依存は、互換性のあるライセンスでなければなりません。同梱するものが変わったら [NOTICE.md](NOTICE.md) を直します。アプリの Rust のクレートは、1つの Cargo のワークスペース（`src-tauri/`、`tools/text-gates/`、`native/` の下のすべてのクレート）が共有するルートの `Cargo.lock` で版を固定しています。いくつかのクレートが使う依存は、ルートの `Cargo.toml` の `[workspace.dependencies]` に1回だけ書きます。Python の依存は 0.6.0 から開発の道具とテストだけが使い、`pyproject.toml` と `uv.lock`（`uv lock`）にあります。
- ダウンロードできるモデルは、版、ファイルのサイズ、SHA-256、ダウンロードの前に示すライセンスを固定して、ダウンロードのカタログに登録します。読み上げ、声、OCR のモデルはモデルカタログ（`native/model-catalog`）に登録し、ダウンロード（`native/ops/src/downloads/catalog.rs`）とチャット読み取り（`native/ocr-runtime/src/models.rs`）の両方がそこを読みます。音声認識とローカル翻訳のモデルは `native/ops/data/` のデータに登録します。非商用のライセンスや、そのほかの制限のあるライセンスのモデルは既定にしません。
- 表示する文言は `locales/` に置きます。画面の言語は英語（`en.yml`）と日本語（`ja.yml`）だけです。両方を同じ PR で更新し、訳せない言語の文言を推測で埋めません。韓国語と中国語は 0.2.0 で画面の言語から外しました（翻訳の言語としては残っています）。
- UI は文言を CPUI の `tr!()` と React の `t()` で取り出し、コードに直接書きません。`python tools/dev.py check` と CI に含まれる `tools/text-gates/src/source.rs` は、片方の言語にないキー、空の文言、言語で食い違う `{{variables}}`、UI が参照する存在しないキー、UI に新しく直書きした文言があると失敗します。わざと訳さない文字列（製品名や単位など）には理由が要ります。書き方は [i18n の検査](docs/development.md#uiの文言と翻訳の検査)にあります。
- ブランドの素材は `docs/brand/astarot/` にあります。アプリのアイコンとアプリの中のロゴは `tools/astarot_app_assets.py` でそこから生成します。README のロゴはそこにある横長のロゴの PNG です。生成したファイルではなく `docs/brand/astarot/` の元のファイルを編集します（[ブランドの README](docs/brand/README.md)）。

すべての PR で次の検査が自動で動きます。Linux と Windows でのモデルを使わない契約のテストと Rust のバックエンドの中核のテスト、コミットメッセージの検査、依存のレビュー（実行時の依存における `moderate` 以上の既知の脆弱性。Rust クレートのライセンスは `cargo-deny`、同梱する通知ファイルの有無は `tests/voice/` が検査し、npm などそれ以外の依存のライセンス互換性は個別に確かめます）、CodeQL のコードスキャンです。`main` と `release/*` への PR はマージの前にそれぞれのルールセットの必須の検査に通らなければなりません。

### CodeRabbit、SonarCloud、Bencher

PR には外部の 3 つのサービスも結果を出します。3 つのサービスのチェックはどれも必須の検査に入っていません。

- CodeRabbit は既定ブランチ（`main`）への PR を自動でレビューし、そのあとに push したコミットもレビューします。コミットが次々に push されるブランチではこのレビューを一時停止し、再開のコマンドを書いた通知を PR に出します。下書き（draft）の PR はレビューしません。`.coderabbit.yaml` の設定で、CodeRabbit はレビューを日本語で書き、`chill` のプロファイルを使います。同じ設定で、スタイルではなく不具合、ロジックの誤り、セキュリティの問題、振る舞いの退行を見るように指示しています。コメントは人のレビューと同じように扱います。全部読み、指摘を直すか、直さない理由をそのスレッドに返信します。`main` と `release/*` のルールセットは会話がすべて解決済みであることを求めるので、CodeRabbit のスレッドが 1 つでも未解決なら PR はマージできません。
- SonarCloud は PR を静的解析し、品質ゲートの結果と新しい指摘を `SonarCloud Code Analysis` のチェックに出します。解析するパスを含む設定はこのリポジトリではなく SonarCloud のプロジェクト `kein5_astarot` にあります。自分の変更で新しく出た指摘は直すか、理由を付けて誤検出か対応しないものに仕分けます。SonarCloud では、誤検出は False positive、対応しないものは Accepted の状態にします。状態を変えるには SonarCloud のプロジェクトでの権限が要ります。権限がなければ、理由を PR に書きます。
- Bencher は CI が測る音声パイプラインの遅延を記録し続けます（[音声パイプラインの遅延の継続計測](docs/internals/pipeline-latency-tracking.md)）。このリポジトリのブランチからの PR では、`Bencher Report (astarot)` のチェックとコメントが PR の時間をその base のブランチ（通常の PR では `main`）と比べます。このチェックは必須の検査ではないので、アラートが出てもマージは止まりません。`latency-p95` にしきい値がないという警告は設計どおりです（#738）。PR に Bencher のアラートが出たら、性能の低下が本物か、ランナーのばらつきやフレーキーな計測によるものかを確かめてからマージします。手順は [ci-triage スキル](skills/ci-triage/SKILL.md) にあり、フレーキーな試験は Issue #1073 で追跡しています。

## コミットメッセージ

コミットメッセージは [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/) に従います。人にも AI エージェントにも同じ決まりを当てはめます（[AGENTS.md](AGENTS.md)）。

```text
<type>(<scope>)!: <summary>

<body: what changed and why>

<footers, such as BREAKING CHANGE: or Changelog:>
```

- 要約は英語の 1 行で書きます。命令形で書き、先頭を小文字にし、末尾にピリオドを付けません。影響を受ける人にとって何が変わったかを書きます。`fix: bug` ではなく `fix(tts): keep the queue when the server restarts` のように書きます。
- スコープは省略できます。`tts`、`asr`、`rvc`、`ocr`、`ui`、`flow`、`site`、`dev`、`ci`、`deps` のように変更の領域を示します。
- 互換性を壊す変更は種別かスコープのあとに `!` を付けて示し、利用者や開発者がしなければならないことを書いた `BREAKING CHANGE:` のフッターを付けます。設定、ファイルの形式、IPC や OSC の契約、対応するプラットフォームが前と同じに動かなくなる変更は、互換性を壊す変更です。

| 種別 | 使う場面 | CHANGELOG の見出し |
|---|---|---|
| `feat` | 利用者が新しくできるようになること | Features |
| `fix` | 利用者が出会いうる不具合 | Bug Fixes |
| `perf` | 振る舞いは同じまま、速くするか軽くする | Performance |
| `refactor` | 振る舞いは同じまま、コードを組み直す | Refactoring |
| `docs` | 文書（利用者向けのマニュアルを含む） | Documentation |
| `test` | テストだけ | Tests |
| `build` | パッケージの作成、バンドル、依存（`build(deps)`） | Build & CI, Dependencies |
| `ci` | GitHub Actions | Build & CI |
| `chore` | 上のどれにも当てはまらない保守 | Maintenance |
| `style` | 整形だけ | Maintenance |
| `revert` | 前のコミットの取り消し（`revert: <its summary>`） | Maintenance |

書き方の例です。

```text
feat(asr): label who speaks in game audio captions
fix(ui)!: accept only English and Japanese as UI languages

BREAKING CHANGE: UI_LANGUAGE accepts only "en" and "ja".
build(deps): update tauri
docs(site): add the page on using your own models

Changelog: user
```

### commit-msg フック

このフックは Conventional Commits の形でないメッセージをコミットができる前に拒否します。[`hk.pkl`](hk.pkl) にある Git のフックの 1 つで、[hk](https://hk.jdx.dev/) が動かします。フックは複製ごとに次の手順で入れます。

1. `mise install` を実行します。`mise.toml` に書いた版の hk、[Cocogitto](https://docs.cocogitto.io/) 7、pre-commit フックが動かす道具が入ります。
2. リポジトリの中で `python tools/dev.py setup --scope hooks`（または `mise run setup:hooks`）を実行します。このコマンドは `hk install` を実行します。Git 2.54 以降ではフックが複製の Git の設定に入り、それより古い Git では `.git/hooks` に入ります。どちらでも、その複製のすべての作業ツリーがフックを共有します。ほかの手順ではフックは入りません。
3. 1 回のコミットだけフックを飛ばすときは `HK=0 git commit ...` を実行します。複製からフックを外すときは `hk uninstall` を実行します。

同じコマンドで pre-commit フックも入ります。pre-commit フックは、ステージした変更のキーとトークンを検査します。コミットが変えるファイルについては、ワークフロー、UI の TypeScript と JavaScript、仕様の図のページとその元、Markdown のリンクを検査します。このときは、ステージした内容ではなく、作業ツリーにあるファイルを読みます（[docs/development.md](docs/development.md#gitのフック)）。作り直した図のページは、元の資料と一緒にステージします。ステージしないままのページは検査を通り、コミットには古いページが残ります。

hk を使わないときは、`cog install-hook commit-msg` が [`cog.toml`](cog.toml) から同じメッセージの検査を `.git/hooks/commit-msg` に入れます（`cog.toml` でこの検査が変わったあとは `--overwrite` を付けます）。両方は入れず、どちらか一方だけを入れてください。Git 2.54 以降では両方が動き、メッセージを 2 回検査します。

マージコミットは `cog check` が無視するので通ります。`fixup!`、`squash!`、`amend!` のコミットは、`git rebase --autosquash` を使えるように手元では通ります。ただし CI はこれらを拒否するので、PR を開く前にまとめます。メッセージを手で確かめるときは `cog verify "feat(ui): ..."` を実行します。

CI はすべての PR（`release/*` 宛てを含む）のコミットと、`main`（および `repo-checks.yml` が両ブランチ互換を保つ間の `develop`）に push したコミットを `python tools/dev.py check --scope commits --base <base>` で検査します。古い履歴は書き換えません。

## 変更履歴とリリース

[`CHANGELOG.md`](CHANGELOG.md) は正式版ごとに何が変わったかの記録です。正式版の節には前の正式版からの変更を、その間のベータの分も含めてすべて載せます。そのためベータには自分の節がなく、ベータの変更は GitHub のプレリリースのノートにあります。節はコミットのたびに書くのではなく正式版を準備するときに一度だけ書きます。機能のブランチでは編集しません。

`CHANGELOG.md` は英語だけで書きます。リリースノートも 0.7.0 から英語だけです（2026-11-29 の決定）。0.6.0 までのノートの日本語版は、そのまま残します。

### リリースの準備

1. `release/X.Y` 宛ての PR ブランチで `package.json` の版を設定し（ベータ版は `X.Y.Z-beta.N`、正式版とパッチ版は `X.Y.Z`）、`npm run update-version` を実行します。
2. 正式版とパッチ版のときだけ `npm run changelog`（`python tools/changelog.py write`）を実行します。このコマンドは前の正式版のタグからのコミットを Cocogitto で読み、その版の節を `CHANGELOG.md` の先頭に足します。節には含まれるベータの名前も入ります。足された節を読み、分かりにくい行があればファイルの中で直します。道具は自分が書く内容と違う節を `--force` を付けない限り上書きしません。ベータではこの手順を飛ばします。`write` はベータを拒否します。
3. `chore(release): version X.Y.Z`（ベータは `chore(release): version X.Y.Z-beta.N`）としてコミットし、`release/X.Y` への PR を開きます。正式版のリリースの PR は `CHANGELOG.md` の節がないと失敗します。
4. PR をマージコミットで `release/X.Y` へ統合したあと、`release/X.Y` で「Release: automatic draft」（`release-draft-auto.yml`）を手動実行します。このワークフローはブランチ先頭で Linux と Windows の候補をビルドし（手で動かして成功した候補がすでにあればそれを使います）、その候補で「Release: verified draft」を実行します。「Release: verified draft」は、これまでと同じように候補を検査し、下書きだけを作ります（[配布候補とリリース下書き](docs/internals/release-candidates.md#下書きを作る)）。正式版の下書きのノートはその CHANGELOG の節から、ベータのノートは前のリリースのタグからのコミットから作ります。前もって見るときは `python tools/changelog.py print` か `release-notes` を実行します。
5. 正式版とパッチ版では、`python tools/changelog.py scaffold-notes`（`mise run changelog:notes`）で `docs/release-notes/X.Y.Z.md` を書き始めます。このコマンドは[書式](docs/release-notes/README.md)の見出しを並べ、前の正式版から統合した PR を CHANGELOG の節と同じ分け方で一覧にします（既存のファイルは上書きしません）。内容を書き直したら、保護された `release/*` へ直接 push せず、`release/X.Y` への PR でコミットします。この PR は手順 4 で候補をビルドする前に統合します（手順 3 の PR に含めてもかまいません）。候補のビルド後に `docs/release-notes/X.Y.Z.md` を `release/X.Y` へ統合するとブランチ先頭が進むため、新しい先頭コミットで候補と下書きを作り直します。下書きを公開する前に、タグが `vX.Y.Z`（ベータは `vX.Y.Z-beta.N`）であることと、候補をビルドしたコミットを指していることを確かめます。正式版とパッチ版では本文を `docs/release-notes/X.Y.Z.md` に置き換え、ベータ版では生成された下書きの本文を[リリースノートの書式](docs/release-notes/README.md)（末尾に必須のコード署名ポリシーへのリンク行を含む）に沿って GitHub Releases 上でそのまま確認・編集します（ベータ版には `docs/release-notes/` のファイルを作りません）。公開するとタグができ、あとから動かせません。
6. 正式版を公開したあと、`release/X.Y` で書いた `CHANGELOG.md` とリリースノート（`docs/release-notes/X.Y.Z.md`）を `main` へ戻す PR を開きます（[公開したあと](docs/internals/release-candidates.md#公開したあと)）。`develop` への戻し PR はありません。
7. 正式版を公開したら、公開の前に実機で確かめた結果を使って、サポートマトリクス（`site/*/guide/support.md`）とその記録（`docs/internals/platform-verification.md`）を公開した版に合わせる PR も `main` へ開きます。マニュアルは `main` から公開するので、この PR はリリースが出たあとに統合します（[手順](docs/internals/release-candidates.md#公開したあとに対応環境の表を更新する)）。

`write` をもう一度実行しても同じファイルになります。`vX.Y.Z` のタグがすでにあると止まります。タグは GitHub のリリースを公開したときにだけできます。`cog bump` を実行せず、タグを手で push しません。

### どの見出しに載るか

各節と各リリースのノートは「User-facing Changes」を先に、「Internal Changes」をあとに並べます。項目のない見出しは省きます。

| 区分 | 見出し | コミット |
|---|---|---|
| 利用者向け | Breaking Changes | `!` か `BREAKING CHANGE:` が付いたすべてのコミット |
| 利用者向け | Features | `feat` |
| 利用者向け | Improvements | `Changelog: user` を付けたほかの種別 |
| 利用者向け | Bug Fixes | `fix` |
| 利用者向け | Performance | `perf` |
| 利用者向け | Security | `fix(security)`、または種別を問わず `Changelog: security` を付けたコミット |
| 内部 | Refactoring | `refactor` |
| 内部 | Dependencies | スコープが `deps` のすべての種別 |
| 内部 | Build & CI | `build`、`ci`、スコープが `ci` か `build` の `feat` と `fix` |
| 内部 | Tests | `test`、スコープが `test` か `tests` の `feat` と `fix` |
| 内部 | Documentation | `docs` |
| 内部 | Maintenance | `chore`、`style`、`revert`、スコープが `dev` か `tooling` の `feat` と `fix` |

まず種別から考え、次にその変更が利用者に何をするかを確かめます。種別だけではコミットが違う場所に入るときは、`Changelog:` のフッターを付けます。

- `Changelog: user` は利用者向けの区分に載せます（たとえば、利用者が目にする異常終了を直す依存の更新）。
- `Changelog: security` は Security に載せます。
- `Changelog: internal` は開発者だけが気づく `feat` や `fix` を利用者向けの見出しから外します。
- `Changelog: skip` は載せません（テストの名前の誤字のような、雑音になる変更）。

リリースのコミット（`chore(release): ...`）とマージコミットは載せません。同じ要約が 2 回あると、両方のコミットへのリンクを付けた 1 行になります。

各行の先頭には、`**ui:**` のように領域を太字で書きます。これはコミットのスコープです。スコープのないコミットには、[tools/changelog_areas.toml](tools/changelog_areas.toml) が決めるラベルを付けます。まず要約の中の決まった語から、次にファイルの多くがある領域から、最後にコミットの種別から決めます。ラベルは領域を示すだけで、行を別の見出しへ移すことはありません。`write` と `print` は、こうしてラベルを付けた行を、ラベルを決めた規則と一緒に標準エラーへ並べます。節を読むときは、その行から確かめます。ラベルが合わないときは、コミットにスコープを付けるか、`CHANGELOG.md` の行を直します。

### GitHub のリリース

CHANGELOG の節は正式版の変更をすべて並べた一覧で、GitHub のリリースは利用者が更新するかどうかを決める助けになります。その文章は `docs/release-notes/X.Y.Z.md` に手で書き、0.7.0 からは英語だけで書きます。0.5.0 からはいちばん大きな変更についての 2〜4 文で始めます。続いて、利用者にとって意味のある変更ごとに見出し（絵文字 1 つと短い題）を立て、普通の段落で書きます。箇条書きは役に立つところでだけ使います。これらの見出しの最後には更新するときの注意と既知の問題を置きます。最後に内部の変更の見出しを 1 つ置き、技術の言葉で短い一覧を書きます。一覧の各行には PR の番号を付けます。書式は [docs/release-notes/README.md](docs/release-notes/README.md) にあります。`tools/changelog.py` が作り始める下書き（Highlights、Breaking Changes、Upgrade Notes、Known Issues と変更）は、公開の前にこのノートで置き換えます。2 つは食い違わないようにします。先に CHANGELOG を直し、次にリリースの文章を直します。

### うまくいかないとき

- フックが `hk`、`cog` やほかの道具を見つけられないときは、`mise install` を実行します。フックは mise の shim を通して道具を見つけるので、版は `mise.toml` のものになります。この複製で検査をやめるときは `hk uninstall` を実行します（`cog install-hook` で入れたときは `.git/hooks/commit-msg` を消します）。
- `cog install-hook` がフックの置き換えを拒否するときは、別のフックがすでに入っています。中身を確かめてから `--overwrite` を付けます。
- フックが通したコミットを CI が拒否するときは、そのコミットは `fixup!`、`squash!`、`amend!` のコミットか、フックなしで作ったコミットです。統合される前に自分のブランチを `git rebase -i` で書き換えます。`main` と `release/*` は決して書き換えません。
- 道具が `changelog: no earlier release tag` と報告したら、`git fetch --tags` でタグを取得します。
- `CHANGELOG.md already has a different section` と報告したら、節を書いたあとに新しいコミットが入ったか、誰かが節を編集しています。`print` の出力と比べてから `write --force` を実行します。

## 手元の準備と検査

道具の版は `mise.toml` で固定しています。決まった手順は `tools/dev.py` を動かす [mise](https://mise.jdx.dev/) のタスクにしてあります。詳しくは [docs/development.md](docs/development.md) を見てください。

```sh
mise install
mise run doctor
mise run setup:headless
mise run check:voice
```

## VRCT との関係

ASTAROT（旧名 VRCT-VOX）は [VRCT](https://github.com/misyaguziya/VRCT) から派生したもので、いまは VRCT に追従していません。ASTAROT への変更はこのリポジトリへ送ってください。上流の VRCT の問題は VRCT の保守担当者へ報告し、ASTAROT のサポートの依頼は VRCT の保守担当者へ送らないでください。
