---
name: pull-request
description: Steps for bringing an ASTAROT change from a branch into main. Covers the worktree and branch, verification, commits, the pull request to main, its description and "Decisions needed", what not to write in public text, CI, the conditions for merging and who decides to merge (pull requests that need a code owner review), the order of stacked pull requests, hotfixes cherry-picked to release/X.Y and cleaning up. Use when starting a change, committing, opening a pull request, writing its description, waiting for CI, checking whether it can be merged, merging it, stacking pull requests or backporting a hotfix to a release branch. Not for version bumps, drafts or publishing (release skill) or ADRs (adr skill).
---

# From a branch to main

Every change goes into main through a pull request. Do not commit or push directly to main or `release/*`. Releases and patches ship from `release/X.Y` branches (the release skill).

## 1. Start

1. Check the branch, HEAD and uncommitted changes (`git status`, `git log -1`). Do not delete or revert changes you did not make.
2. Create your own worktree and branch from `origin/main`.

   ```sh
   git fetch origin
   git worktree add ../<repository-name>-<topic> -b <type>/<issue-number>-<topic> origin/main
   ```

   Name the branch after the commit type and the topic (`fix/quick-chat-focus`, `feat/614-settings-descriptions`, `docs/hotfix-release-path`).
3. When other work uses the same clone, do not switch the branch of another worktree; edit and commit only in your own worktree. Check `git branch --show-current` right before you commit. Do not use `git stash`, because all worktrees share one list of stashes.
4. First read the ADRs related to the behavior you change (the adr skill).

## 2. Verify and commit

- Run the light checks (`python tools/dev.py check`) and the scopes for the areas you changed. Choose the scopes by the table in "Entry points for development and verification" in `AGENTS.md`.
- When you change behavior, add or fix tests.
- When you write or revise a document, pass the prose check that the light checks include (`tools/text-gates/src/writing.rs`). Check the rules that a pattern cannot catch against the final checks section of the guidelines in `docs/writing/`, and write in "Verification" in the description that you ran these checks and what they showed. Checking the pull request description itself, with `cargo run --locked -p text-gates -- writing --file <description-file>`, is recommended. It is not required, and its result does not have to go into the description (decision of 2026-12-09).
- When you change the UI logic (`src-ui/logics`, `src-ui/views`, `packages/segal/src`) or the `src/` of a Rust crate, running mutation testing with `mise run mutation:changed` is recommended (it is not required). In "Verification" in the pull request description, write the counts of Survived and NoCoverage and whether you read them one by one. If you did not run it, you do not have to say why (decision of 2026-12-09). The authoritative rule is "When to run mutation testing" in `docs/development.md`.
- Commit in steps. Put only what you changed for one reason into one commit.
- Write commit messages in English, in the Conventional Commits form. The rules for the type, the scope and the footers are in "Commit messages" in `CONTRIBUTING.md`. Before you commit, check the message with `cog verify "<message>"`, and pass `python tools/dev.py check --scope commits --base origin/main` over all the commits together.
- CI stops `fixup!`, `squash!` and `amend!` commits, so fold them in before you open the pull request.
- Update the text shown in the UI in `locales/en.yml` and `locales/ja.yml` in the same pull request.
- To record a decision, add an ADR following the adr skill.

## 3. What not to write in public text

Pull requests, issues, commits, release notes and documents are public. Do not write the following in their body, comments or title.

- People's names, who is in charge, who decided and which worker or session did the work
- Information about the development environment. This covers machine names, local paths, the names of working folders, the names of the agents and editors used for the work and the configuration of your own hardware.
- Recognized text, sentences read aloud, the content of chats and the content of recorded audio. When you paste logs or test output too, remove the text and audio content.

Do write the information that the results depend on. This covers the kind and version of the OS, the package format and the kind of GPU used for a measurement.

In text for users, do not call the user's environment "this PC". Write something like "your PC".

Before you post or update, search the text for people's names and local paths.

## 4. Open a pull request to main

1. Right before you push, run `git fetch origin` and check that there are no conflicts.

   ```sh
   git merge-tree --write-tree origin/main HEAD
   ```

   Parallel work moves main often. Also check whether a pull request on the same files or the same topic has been merged before yours (`gh pr list --state merged --search "<topic>"`). If the same change is already in, use it and remove your duplicate.
2. Push and open the pull request. Make the title one English sentence in the Conventional Commits form, the same as the commit that represents the change.

   ```sh
   git push -u origin <branch>
   gh pr create --base main --title "<type>(<scope>): <summary>" --body-file <description-file>
   ```

3. Write the description following `.github/pull_request_template.md`. It is in Japanese, with the key points in English at the top of the summary (decision of 2026-12-02). The headings give both languages, English first, as in the template. The Japanese follows `docs/writing/japanese-guideline.md`, and the English follows `docs/writing/english-guideline.md`. Issue bodies and comments that agents write take the same form (`AGENTS.md`). Descriptions written before the decision keep their split form and are not rewritten.

   | Section | What to write |
   |---|---|
   | `## Summary / 概要` | First the key points in English, in a few sentences: what changed and why, whether a code owner review is needed (4 below), and each item of "Decisions needed" in one line with its number, or that there are none. Then, in Japanese, what changed and why. Link issues with `Refs #NNN` or `Fixes #NNN` |
   | `## Decisions needed / 判断が要ること` | The points a maintainer decides, numbered, in the form given in 5. If there are none, omit the section or write 「なし」 |
   | `## Verification / 確認したこと` | The checks you ran and their results, and the checks you did not run and why. Mutation testing that you did not run needs no reason (section 2). Separate passed, failed, skipped, not run and missing environment. CI passing does not count as a check on a real PC |
   | `## Unrelated check failures / 変更と無関係なチェックの失敗` | The checks that are not required and that you leave failing when you merge, each with the evidence that its failure is unrelated to this pull request, as given in 6. Until then, or if there are none, write 「なし」 |
   | `## Platforms / 対応環境` | For a change that depends on the OS. Otherwise 「影響なし」 |
   | `## Checklist / チェックリスト` | The template's items |

   Apart from the headings, only the key points at the top of the summary are in English. Write the other sections in Japanese only.

4. Check whether the files you changed are in the list in `.github/CODEOWNERS`. The list gives only paths from the root, so the command below tells you. If it prints nothing, none of them are in the list.

   ```sh
   git diff --name-only origin/main...HEAD | awk '
     NR == FNR { if ($1 ~ /^\//) owned[substr($1, 2)]; next }
     { for (p in owned) if ($0 == p || (p ~ /\/$/ && index($0, p) == 1)) { print; break } }
   ' .github/CODEOWNERS -
   ```

   If any are, start the English key points with "This PR requires a code owner review." and the Japanese summary with 「コードオーナーのレビューが要るPRです。」, and list the files the command printed. For merging, follow "Who decides to merge" in 6.

## 5. Record what needs a decision

Write the points you cannot decide yourself as open items under `## Decisions needed / 判断が要ること` in the pull request description, in Japanese. In the English key points of the summary, give each item one line with the same number. Where you can go on without stopping, go on with a provisional choice and then write the point down. Confirm points that cannot be undone later, such as deleting data or publishing externally, before you act on them.

Write the following for each item.

- What needs to be decided
- The options, and what each one changes
- The option this pull request takes now, and why
- What to change in this pull request once it is decided

To refer to an item from elsewhere in the description, write its number, as in 「（判断が要ること 2）」. Once it is decided, delete the item or move it to `## Decisions made / 決まったこと`, and bring the pull request's changes and the English key points in line.

## 6. CI and the conditions for merging

- Look at the checks with `gh pr checks <number>`. Right after a push, the checks may not be listed yet.
- If a check fails, read the log (`gh run view <run-id> --log-failed`) and fix the cause. In the UI tests, the end of the log may be the output of another test. Find the name of the failed test in the check's annotations (`gh api repos/{owner}/{repo}/check-runs/<check-run-id>/annotations`). When the cause does not seem to lie in the pull request's changes, sort it out with the ci-triage skill.
- Read every CodeRabbit and human review comment. Fix what each one points out, or reply on its thread with why not, and resolve the conversation ("CodeRabbit, SonarCloud and Bencher" in `CONTRIBUTING.md`). The `main` and `release/*` rulesets require every conversation to be resolved before merging.

Merge only after you have confirmed these five things (decision of 2026-12-02).

1. The checks are for the latest head.
2. Every check has finished. Take the newest result for each check name: a rerun lists several results with the same name, so do not judge by an old result. Do not merge while a check is queued or in progress. A `cancelled` result is not a result, so rerun the job and judge by the new one (the ci-triage skill).
3. The required checks of the base branch's ruleset are all `success`. `gh pr checks <number> --required` lists them. On main they are the tests without models on Linux and Windows (`headless`), the commit message check and the dependency review, plus CodeQL. The ruleset is the authoritative list, and this skill does not copy it. A required check that is not `success` stops the merge, even when its failure looks unrelated to the pull request.
4. Each of the other checks is `success`, `neutral` or `skipped`, or it failed for a reason unrelated to the pull request's changes and the description records it as given in "Unrelated check failures" below.
5. `mergeable` is `MERGEABLE`, and `mergeStateStatus` is `CLEAN`. When the only checks that did not pass are the ones recorded under 4, `UNSTABLE` is also acceptable.

```sh
sha=$(gh pr view <number> --json headRefOid --jq .headRefOid)
gh api "repos/{owner}/{repo}/commits/$sha/check-runs?per_page=100" --jq '
  .check_runs | group_by(.name) | map(max_by(.started_at))
  | .[] | "\(.conclusion // .status)\t\(.name)"'
gh pr checks <number> --required
gh pr view <number> --json headRefOid,mergeable,mergeStateStatus
```

Also check that `headRefOid` from the last command is the same SHA as the one used in the first. If it differs, a push came in while you were checking, so start again from the beginning. `mergeable` and `mergeStateStatus` are `UNKNOWN` until GitHub has finished computing them, so in that case wait a while and read them again.

- Merge with a merge commit (`gh pr merge <number> --merge`). Do not use squash or rebase.
- If main moved just before the merge, also check that the changes do not conflict in meaning (the same setting key, the same section of the spec).

### Unrelated check failures

A check that is not required may stay failed at the merge only when its failure has nothing to do with the pull request's changes. Before you merge, do the following for each such check.

1. Confirm with evidence that the failure is unrelated, following 1 and 6 of the ci-triage skill. Compare the files the pull request changes with where the check stopped in its log. "I did not change it" alone is not evidence. Evidence looks like this: the check stopped on an advisory for a lock file the pull request does not change, or the same check fails with the same error on the latest main.
2. Record it under `## Unrelated check failures / 変更と無関係なチェックの失敗` in the description: the name of the check, a link to the failed run, the cause in one line and the evidence that it is unrelated. If an issue or a pull request fixes the cause, link it too.

If you cannot confirm that a failure is unrelated, do not merge. Fix it, or write it under "Decisions needed" and leave it to a maintainer. When a later run of the check passes, delete its entry.

### Who decides to merge

Who decides to merge depends on the files the pull request changes.

| Files the pull request changes | Who decides to merge | Record of approval |
|---|---|---|
| At least one file listed in `.github/CODEOWNERS` | The code owner | Approval in a GitHub review, which the ruleset requires |
| Only other files | The worker entrusted with merging | An instruction in the chat |

`.github/CODEOWNERS` lists the files that affect what is published. These are the steps for building, signing and publishing a release, the release notes and the CHANGELOG, the contents of the packages, the bundled licenses and the catalog of models the app recommends downloading. The user guide (`site/`), the workflow that publishes it (`.github/workflows/pages.yml`) and the repository's front page (the root `README.md` and `docs/readmes/`) are not in the list (decisions of 2026-12-09). Other files named README, such as `docs/release-notes/README.md`, follow the entry for their folder. The authoritative list is `.github/CODEOWNERS`; this skill does not copy it.

Handle a pull request that changes code owner files as follows.

- Do not merge until the code owner has approved it on GitHub and the conditions for merging above are met. This holds even when you have been entrusted with merging. If the coordinator directing your work entrusts you with merging, that does not replace the code owner's approval.
- A push after the approval removes the approval. Get it approved again.
- Do not use an operation that merges past the ruleset (`gh pr merge --admin`, or merging in the web interface while ignoring the rules). Only the code owner does that.
- When the account that opened the pull request is the code owner's, GitHub does not request a review, and that account cannot approve it either. In that case the code owner merges past the ruleset. The worker says in the description and in the report that the pull request needs a code owner review, and stops.

Handle a pull request that changes only other files as follows.

- Merge only when you have been entrusted with merging. If you have not, report that the conditions are met and stop.
- The coordinator to whom the maintainer handed the directing of the work may decide whether to entrust merging. There is no need to ask the maintainer each time.
- An instruction in the chat takes the place of approval for the merge. Approval in a GitHub review is not required.

## 7. Stacked pull requests

A pull request that builds on the changes of another pull request (its prerequisite) states the order at the start of its description (for example, "This pull request is stacked on #676. Merge #676 first."). There are two ways to open it.

- Use the prerequisite's branch as the base (`gh pr create --base <prerequisite-branch>`). The diff shows only this pull request's changes.
- Use main as the base and stack the commits on the prerequisite's branch. Until the prerequisite is merged, its changes also show in the diff, so list in the description the commits this pull request adds.

Follow these rules for the order.

- Merge in order, starting with the prerequisite. Do not merge a later pull request first.
- For a pull request based on the prerequisite's branch, change the base to main before you merge the prerequisite (`gh pr edit <number> --base main`). A merged branch is deleted, so a pull request based on it may be closed.
- When you push to the prerequisite, bring the changes into the stacked branch too (`git merge <prerequisite-branch>`).
- Because pull requests are merged with merge commits, the stacked branch's commits can be used as they are after the prerequisite is merged. No rebase is needed.

## 8. Hotfixes

When you fix a bug in a published version or an active beta while main already holds work for the next version, backport the fix to `release/X.Y` (ADR-020). The authoritative description is "Urgent fixes to a published version" in `docs/internals/release-candidates.md`.

1. First merge the fix through a pull request to main, as usual.
2. Cut a branch from `origin/release/X.Y`. If `origin/release/X.Y` does not exist yet for a series that predates `release/*` branches, create `release/X.Y` from its published tag, push it, and merge a pull request into `release/X.Y` that cherry-picks the `release/*` workflow and release-tooling commits from `main` before cutting the hotfix branch (for `0.8`, `docs/internals/release-candidates.md` starts from `git branch release/0.8 v0.8.0 && git push -u origin release/0.8`).

   ```sh
   git fetch origin
   git worktree add ../<repository-name>-hotfix-<version> -b fix/<issue-number>-backport-X.Y origin/release/X.Y
   ```

3. Bring in the commits of the main pull request with `git cherry-pick -x <commit>`. Leave out merge commits that brought main into the pull request's branch. Bring in only the fix and the changes needed to build on `release/X.Y`.
4. Check with `git diff` (and tests) that the cherry-picked fix diff and behavior match the change merged into main, allowing expected series-specific differences when main already carries work for the next version.
5. Open a pull request against `release/X.Y`, listing the main pull requests you brought in and why. For the version bump, release notes, candidate build and publishing on `release/X.Y`, follow the release skill.

## 9. Clean up

After the merge, delete the worktree and the local branch. The merge deletes the remote branch.

```sh
git worktree remove <worktree-path>
git branch -d <branch>
git worktree list
```
