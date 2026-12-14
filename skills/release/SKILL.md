---
name: release
description: Steps for releasing an ASTAROT version. Covers the release/X.Y branch, the beta change freeze on that branch, cherry-picking fixes from main, version bump, CHANGELOG, release notes (docs/release-notes), candidate builds, the draft from prepare-release.yml, checks before publishing (tag_name, real PCs, telemetry), publishing, checks after it (latest, the Worker's latest.json, asset count), the support matrix and verification records, retiring old release branches and stopping delivery. Use when asked to prepare, draft, publish, check or halt a release (beta, stable or hotfix), bump a version or write release notes. Not for ordinary pull requests (pull-request skill).
---

# Releasing a version

Versions are published on GitHub Releases. A workflow makes the draft, and the maintainer publishes it after checking the draft.

- Do not create tags by hand, and do not push them. Do not use `cog bump` either. GitHub creates the tag when the draft is published.
- Do not delete or move published releases and tags.
- `docs/internals/release-candidates.md` is authoritative for the overall diagram and the detailed description of each stage.

| Kind | Branch | Version | GitHub Releases |
|---|---|---|---|
| Beta | `release/X.Y` cut from `main` | `X.Y.Z-beta.N` | A pre-release. Not made the latest |
| Stable release | `release/X.Y` | `X.Y.0` | Made the latest |
| Patch / hotfix | `release/X.Y` | `X.Y.Z` (`Z >= 1`) | Made the latest |

Follow the steps in this order.

1. The release branch (`release/X.Y`, with the beta change freeze on that branch only)
2. Building the candidates
3. The draft
4. Checks before publishing (tag_name, real PCs and, for a stable release, the beta period's telemetry)
5. Publishing
6. Checks after publishing (make_latest, releases/latest, the Worker's latest.json and the asset count)
7. Updating the support matrix and the verification records (stable releases and patches)
8. Post-release cleanup (retiring the previous `release/X.(Y-1)` branch)

## 1. The release branch

Cut `release/X.Y` from `origin/main` when starting the first beta of a minor series (`X.Y.0-beta.1`), and reuse `origin/release/X.Y` for later betas, the stable release (`X.Y.0`) and patches (`X.Y.Z`) of that series (ADR-020). For a series that predates `release/*` branches (such as `0.8` before `0.9.0` ships), create `release/0.8` from `v0.8.0` only when `origin/release/0.8` does not exist yet, push it, merge a pull request into `release/0.8` that cherry-picks the `release/*` workflow and release-tooling commits from `main`, and reuse `origin/release/0.8` for subsequent patches ("Urgent fixes to a published version" in `release-candidates.md`).

```sh
git fetch origin --tags
# First beta of a new minor series (creates release/X.Y from main)
git worktree add ../<repository-name>-release-<X.Y> -b release/X.Y origin/main
# First patch of a pre-release/* series when origin/release/X.Y does not exist yet
git worktree add ../<repository-name>-release-<X.Y> -b release/X.Y v<X.Y>.0
# Existing release/X.Y (later betas, stable release and subsequent patches)
git worktree add ../<repository-name>-release-<X.Y> -b <work-branch> origin/release/X.Y
```

When creating a new `release/X.Y`, push it to `origin` first; after that, bring changes onto `release/X.Y` through pull requests into `release/X.Y` (passing the required checks, including the candidate checks).

- **Beta (`X.Y.Z-beta.N`):** On a PR branch targeting `release/X.Y`, set `native/app/Cargo.toml` to `X.Y.Z-beta.N`, run `python tools/update_version.py`, commit `chore(release): version X.Y.Z-beta.N` and merge into `release/X.Y` with a merge commit. Do not write a beta in `CHANGELOG.md` or in `docs/release-notes/`; its changes go in the pre-release notes.
- **Fixes during the beta period and patches (`X.Y.Z`):** Land the fix on `main` first through an ordinary PR, then cherry-pick its commits onto a PR branch targeting `release/X.Y` with `git cherry-pick -x <commit>` (leaving out merge commits). Confirm with `git diff` that the cherry-picked files match `main`.
- **Stable release (`X.Y.0`) and patches (`X.Y.Z`):**
  1. Set `version` in `native/app/Cargo.toml` to `X.Y.Z`, and apply it to each file with `python tools/update_version.py`.
  2. Write this version's section in `CHANGELOG.md` with `python tools/changelog.py write`. Read the section, and fix lines that are hard to understand in the file. The section is in English only (decision of 2026-11-29); do not add a Japanese section.
  3. Make 1 and 2 one commit, `chore(release): version X.Y.Z`.
  4. Create the scaffold of `docs/release-notes/X.Y.Z.md` with `python tools/changelog.py scaffold-notes` (`mise run changelog:notes`), and rewrite it with the steps of the release-notes skill (see 9). Commit it as `docs(release): add the X.Y.Z release notes`.
  5. Open a pull request into `release/X.Y` (`gh pr create --base release/X.Y`). In its description, write the changes it includes, what you checked and what needs a decision.
  6. Merge the pull request into `release/X.Y` with a merge commit after the maintainer has reviewed it. The `CHANGELOG.md` section links to the commits on the branch, so do not use squash or rebase.

For a stable release, run the full mutation testing (the list of the main Rust crates) before merging the release pull request into `release/X.Y`, and comment the results on the issue that keeps the record (for now, #550). The commands and the rough times are in "When to run mutation testing" in `docs/development.md`. Do not run it for a beta.

If you add commits after the version bump, rewrite the section with `python tools/changelog.py write --force`. Before rewriting, compare it with the output of `python tools/changelog.py print`.

During the beta period, the change freeze applies only to `release/X.Y`: only fixes for problems found in the betas and release-preparation changes (version bumps, `CHANGELOG.md` updates and release notes) may merge into `release/X.Y`, while `main` stays open for ongoing work ("Change freeze during the beta period" in `release-candidates.md`).

## 2. Building the candidates

For betas, stable releases and patches alike, run "Release: automatic draft" (`release-draft-auto.yml`) by hand on `release/X.Y`. It builds the Linux and Windows candidates at the tip of `release/X.Y` and goes straight on to the draft in 3. Its progress appears in that job's Summary.

```sh
gh workflow run release-draft-auto.yml --ref release/X.Y
gh run list --workflow release-draft-auto.yml --limit 3
gh run watch <run-id>
```

- The workflows that build the candidates are `build-linux.yml` for Linux and `release.yml` for Windows. Build both from the same commit on `release/X.Y`. Candidates are kept for 7 days.
- If the run stops, fix the cause on `release/X.Y`, then run the same workflow by hand on `release/X.Y` again (`gh workflow run release-draft-auto.yml --ref release/X.Y`). Candidates that succeeded at the same commit are reused as they are.

## 3. The draft

"Release: verified draft" (`prepare-release.yml`) makes the draft. The automatic flow in 2 calls it, so you do not usually run it by hand. The workflow checks the candidates' origin, commit, branch (`release/X.Y` matching the version series), version, SHA-256 and build provenance, adds the updater signatures and `latest.json`, and then makes the draft for `v<version>`. A stable release (`X.Y.Z`) is made with `--latest`, and a beta (`X.Y.Z-beta.N`) with `--prerelease --latest=false`.

When you run it by hand, pass the run IDs of the candidates built from the same commit on the same `release/X.Y` branch.

```sh
gh workflow run prepare-release.yml --ref release/X.Y -f linux_run=<run-id> -f windows_run=<run-id>
```

When the draft is ready, note its id and contents.

```sh
gh api 'repos/{owner}/{repo}/releases?per_page=10' \
  --jq '.[] | select(.draft) | {id, tag_name, target_commitish, name, assets: (.assets | length)}'
```

## 4. Before publishing

1. Replace the body with the notes: `docs/release-notes/X.Y.Z.md` for a stable release, and for a beta, the notes written with the steps of the release-notes skill (see 9).

   ```sh
   gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@docs/release-notes/X.Y.Z.md
   ```

2. PATCH the draft with `tag_name` and `target_commitish` stated explicitly, then read it back to check. The commands and the values to check are in "Rewrite the tag name just before publishing" in `release-candidates.md`. If a tag with the same name already exists, stop and tell the maintainer.
   Keep `latest.json` in the draft. The exclusion applied only to the 0.9.0 beta.
3. Follow [Decide whether to publish](../../docs/internals/release-candidates.md#decide-whether-to-publish) and the Windows and Linux procedures below it. Hash the draft packages before testing. Fill in the [acceptance record](../../docs/internals/platform-verification.md#candidate-acceptance-record) on a separate branch from `main`. Put gaps and support limits under `## 🐞 Known issues` in the beta draft or, for a stable release or patch, in `docs/release-notes/X.Y.Z.md` on `release/X.Y` through a PR. If the candidate commit changes, rebuild both candidates, prepare a new signed draft and repeat the pre-publication checks. Use the updated file for the stable draft body and compare them before publication. Bring that same file back to `main` in step 8.
4. For a stable release, compare the errors during the beta period (`X.Y.Z-beta.N`) with the previous stable release, using the `app_started` and `error` events of ASTAROT's own telemetry system (`vrct-vox-telemetry`). Check that there is no notable rise in the rate of `error` against `app_started`, in the breakdown by `error_code` or in the skew by `os` and `os_version` (the detailed steps are in "Check the beta period's telemetry before publishing" in `release-candidates.md`). If there is a notable rise or a new error with no explanation, hold the release, and check again with the next beta, which fixes the cause. A hotfix has no beta period before it, so check the trend after publishing instead.
5. Send the record for maintainer review. Immediately before publication, the maintainer checks the final hashes against the manifests and record, the ZIP against the hash built into the installer, and the updater signatures against the final packages. Record the decision. [Stop on a mismatch, rebuild the affected candidate, recreate the signed draft and retest](../../docs/internals/release-candidates.md#rewrite-the-tag-name-just-before-publishing).

## 5. Publishing

The maintainer publishes. When you are asked to publish, publish with a PATCH that states `make_latest` explicitly as a string (`"true"` for a stable release, `"false"` for a beta). The command is at the end of "Rewrite the tag name just before publishing" in `release-candidates.md`.

## 6. After publishing

Check the four points in "Check after publishing" in `release-candidates.md`.

1. The tag's commit is the same as the commit the candidates were built from
2. `releases/latest` is `vX.Y.Z` for a stable release, and stays at the previous stable release for a beta (the result of `make_latest`)
3. For a stable release, the update-check Worker's `latest.json` returns `X.Y.Z`. For a release published without `latest.json`, the stable and the beta `latest.json` both still return the version they returned before, and the newest run of `update-channels.yml` logs "The beta channel points at v<previous>; it already did."
4. The number and names of the assets match the list of the candidates (the expected count is "(the sum of the `assets` counts of the two candidates) + (the number of Windows ZIP assets) + 5", or "+ 4" for a release without `latest.json`)

If anything differs, fix it or tell the maintainer.

## 7. Update the support matrix and the verification records

After publishing a stable release or a hotfix version, update the user-facing support matrix (`site/ja/guide/support.md` and `site/en/guide/support.md`) and the evidence behind it, `docs/internals/platform-verification.md`, to match the published version (#516). The steps are in "Update the support matrix after publishing" in `release-candidates.md`.

1. Cut a branch such as `docs/support-matrix-X.Y.Z` from `main`.
2. Add the results of the real-PC checks you noted in step 3 of 4 to the evidence list, and update the version and date at the top of the Japanese and English tables, the rows of package formats and the real-PC columns. Do not mark a cell that has only an earlier version's record as checked on this version.
3. Run `python tools/dev.py check --scope voice` (`tests/voice/test_support_matrix.py`) and the build of `site/`.
4. Open a pull request into `main`. The site is published from `main`, so merge it after the version is published.

For a beta, do not change the tables. When you check a beta on a real PC, add it only to the real-PC records in the evidence list.

## 8. Post-release cleanup

Releases ship from `release/X.Y`. Bring the stable changelog and release notes back to `main`.

1. Keep `release/X.Y` while `X.Y` is the latest published stable series (including while the next series is in beta) so patches (`X.Y.Z`) can ship from it.
2. Delete the previous series' branch (`release/X.(Y-1)`) after the next series' stable release is published and no further patches are planned for it.
3. For a stable release or patch, bring `CHANGELOG.md` and `docs/release-notes/X.Y.Z.md` written on `release/X.Y` back into `main` through a pull request (this can go together with step 7; Issue #1792, D4).

## 9. Release notes

Write the release notes for both stable releases and betas with the steps of the [release-notes skill](../release-notes/SKILL.md). It covers how to collect the pull requests in the range, how to check the facts, how to put the notes together, revising, the checks and putting the notes into the draft. `docs/release-notes/README.md` is authoritative for the format.

- For a stable release, write `docs/release-notes/<version>.md` on the release branch (step 4 of 1) and use it as the body of the GitHub release.
- For a beta, write the notes neither in `docs/release-notes/` nor in `CHANGELOG.md`, and use them only as the body of the pre-release. The notes of stable releases and betas alike are in English only (decision of 2026-11-29, which replaces the bilingual beta notes of the decision of 2026-11-25).
- If the notes disagree with `CHANGELOG.md`, fix `CHANGELOG.md` first, then fix the notes.

## 10. Stopping delivery when a problem is found

When a serious bug is found in a published version, do not delete the published release and tag. Instead, stop delivery to users who have not updated by pointing it back at the previous version. Do not downgrade automatically; release the fix as a new patch version (`X.Y.(Z+1)`) (roll forward). "Stop delivery when a problem is found" in `release-candidates.md` is authoritative for the commands and the detailed cautions.

1. PATCH `make_latest=true` onto the release of the last safe stable version (`v<previous>`), and point `releases/latest`, the stable Worker's `/latest.json` and the official site's download back at the previous version.
2. To stop delivery on the beta channel as well, replace `beta/latest.json` on the `updater-channels` branch with the previous version's `latest.json` and push (`update-channels.yml` does not point it back automatically).
3. At the top of the faulty version's release notes, add what the problem is, that delivery is stopped, and guidance for users who already updated. The 0.9.0 CPUI beta can install verified updates for Windows installer, writable AppImage and Linux tar.gz builds with a matching CPUI manifest entry. For manual updates (Windows ZIP, read-only AppImage or no matching entry, including betas published without `latest.json`), say where the fix is, how to install it by hand and how to check its build provenance first (`gh attestation verify` with the fix's workflow and the commit its files were built from, which its tag points at), there and at the top of the fix's notes.
4. After the fix is in `main`, if a newer minor beta (`X'.Y'.0-beta.N`) is already published and affected, cherry-pick the fix onto `release/X'.Y'` and publish the fixed beta (`X'.Y'.0-beta.(N+1)`) first so `update-channels.yml` does not point `beta/latest.json` back at an unfixed beta; then cherry-pick onto `release/X.Y` and publish a new patch version (`X.Y.(Z+1)`).
   A CPUI beta published without `latest.json` goes after the fix that has `latest.json`, never before it: while the faulty version is the newest published release with `latest.json`, publishing a release without it points `beta/latest.json` back at the faulty version ("Publish without latest.json" in `release-candidates.md`).
