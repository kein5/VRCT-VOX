---
name: release-notes
description: Steps for writing, revising and checking ASTAROT's release notes (docs/release-notes/<version>.md for a stable release, the prerelease body for a beta). The notes are in English only (decision of 2026-11-29). Covers the pull requests in range, checking UI text and settings locations, wording for users (avoiding the developer's point of view), revising, and the prose check and updating the draft. Use when writing or revising notes for a stable release or a beta, preparing a beta's notes or checking the facts in notes. The version bump and publishing themselves are in the release skill.
---

# Writing release notes

Release notes are the text users read to decide whether to update, written by hand, whereas `CHANGELOG.md` (`tools/changelog.py`) lists every change from the commits; when the two disagree, fix `CHANGELOG.md` first, then the notes. [The release notes format](../../docs/release-notes/README.md) is the authoritative source for the format, and this skill covers only the steps for writing them. The steps for the version bump, the draft and publishing are in the [release skill](../release/SKILL.md). The notes are in English only, with no Japanese version, for stable releases and betas alike (decision of 2026-11-29). The notes up to 0.6.0 keep their Japanese versions as they are.

## 1. Decide the range

1. Decide which pull requests the notes cover. Under `release/X.Y` branches (ADR-020), earlier release tags live on their own `release/X.Y` branches rather than as ancestors of `main` or the next `release/X.Y` branch, so the previous tag is the highest earlier release tag by semantic version:
   - Stable release or patch: the pull requests merged from the previous stable release's tag up to the commit being released, excluding commits already cherry-picked into that previous release
   - Beta: the pull requests merged from the previous release tag by semantic version (the previous beta, or the previous stable release for the first beta) up to the commit being released, excluding commits already cherry-picked into it
2. Compare the range with `python tools/changelog.py print` (for both stable releases and betas) alongside `git log --first-parent --merges <previous tag>..<commit>`. `changelog.py` drops commits that already shipped in `<previous tag>` via `git cherry-pick -x` or patch-id, whereas raw `git log` still lists their `main` pull requests. For a stable release or patch, start `docs/release-notes/<version>.md` with `python tools/changelog.py scaffold-notes` (`mise run changelog:notes`), which lists the pull requests in range under `## 🔧 Internal changes` in three groups (compatibility-changing, user-facing and internal-only) without overwriting an existing file. When running `print` or `scaffold-notes` before `package.json` is bumped, pass `--version <version>` (otherwise both default to `package.json`'s current version and fail if its tag already exists).
3. Candidates and the draft are built from the tip of `release/X.Y` after the version bump pull request is merged. When you drafted the notes earlier, add any pull requests that merged beforehand (and, for a stable release or patch, update the `CHANGELOG.md` date anchor in `docs/release-notes/<version>.md` if `scaffold-notes` ran before `changelog.py write` and the section's date differs, landing that update on `release/X.Y` via pull request before building the candidates) before putting the notes in the draft.
4. Check where the notes go. For a stable release or patch, write `docs/release-notes/<version>.md` on `release/X.Y`, use it as the body of the GitHub release, and bring it back into `main` with `CHANGELOG.md` after publishing (the release skill). For a beta, write the notes neither in `docs/release-notes/` nor in `CHANGELOG.md`; they are only the body of the prerelease.

## 2. Gather the facts

Do not write from the pull request descriptions alone. What a description plans can differ from the code that was merged. Check the following for each pull request.

- Whether users can see the change. If they cannot, move it to "Internal changes".
- What users can now do, or what was fixed. For a fix, also note what happened before.
- UI text. For each key, note the wording in `locales/en.yml`. For an item that was renamed, also note its previous name from `locales/en.yml` at the previous version's tag.
- Settings locations. Check in `native/ui` which item on which page it is. Also check whether it is inside the "More settings" fold.
- Conditions and limits: the supported OS, only while another setting is on, and what has not been checked.
- Data sent and consent: what is sent to outside services and when, and what users are asked to confirm.

When there are many pull requests, you may hand the listing of facts to another agent. Even then, have it check UI text by the keys in `locales` and settings locations in `native/ui`.

Do not write about a feature that is not implemented as if it were. When only the parts went in and there is no screen yet (such as Talk AI in 0.7.0-beta.1 and 0.7.0-beta.2), write what went in and what cannot be used yet.

## 3. Put the notes together

The structure follows the authoritative format. Only the main points are listed here.

- Write the notes in English only, under the title `# ASTAROT <version>`. Do not add a Japanese version, a link to one or a divider (`---`) for one. A beta's notes are in English only too (decision of 2026-11-29, which replaces the bilingual beta notes of the decision of 2026-11-25).
- Write the opening paragraph without a heading, in 2 to 4 sentences, about the biggest change in the version. If there is a privacy or security fix, mention it in the opening paragraph too.
- For each change that matters to users, make a heading of "one emoji + a short title" and write the body in paragraphs. Use a list only when you list three or more things.
- Do not add a `## Breaking Changes` heading (unlike `CHANGELOG.md` and the initial draft skeleton). Describe user-visible changes under their item headings, put what is no longer compatible and what users must do when updating from the previous stable release under `## ⚠️ When you update`, and put limitations and what could not be checked before publishing (on real machines, with headsets and so on) under `## 🐞 Known issues`. Place both after the other items and before the internal changes, and leave out either section when there is nothing to write.
- Under `## 🔧 Internal changes`, make each item one short line and end it with the pull request numbers. Write the numbers as `(#1, #2)`, and combine consecutive numbers as in `#1121〜#1123`.
- At the end of the section, a stable release puts a link to this version's section of `CHANGELOG.md`. A beta puts a note that it is not in `CHANGELOG.md` and a link to the page that compares it with the previous version's tag. Both then end with the Code signing policy line that the format gives.

In a beta's notes, write these three things in the paragraph after the opening paragraph.

- That bugs may remain, because it is a beta
- How to get it (that it arrives through the in-app update from the previous beta, that it does not arrive on the stable channel and how to switch "Update channel")
- Where to report bugs (Issues)

## 4. Write for users

Readers have no knowledge of audio processing or programming. Follow "User-facing text" in `docs/writing/english-guideline.md`. In particular, keep to the following.

- Do not use words from the developer's point of view. Do not call the user's PC "this PC" or "the host"; write "your PC". Mention names such as crates, endpoints and sidecars only when they affect what users do.
- Name who acts. When you can write "ASTAROT saves" instead of "the settings are saved", write that.
- Quote UI text exactly as `locales/en.yml` has it. Write a settings location in the form "Settings" → "page" → "item", and include "More settings" when it is inside the fold.
- Be specific about what cannot be done, the data that is sent and consent.
- Give measured values with their conditions. Do not write that every PC gets the same result.
- Do not write people's names, who was in charge or the environment used for development. Do not write the maintainer's nickname either. Refer to a decision by its date, as in "by the decision of 2026-11-24".
- Write "not verified" or "expected" for what has not been checked. Do not make a statement more certain than it is.

## 5. Revise

1. Revise the notes with the English writing guideline and humanizer ([docs/agent-tools.md](../../docs/agent-tools.md)). When humanizer flags the emoji at the start of a heading, keep it, because it is part of the format.
2. Read the notes again against the facts you gathered in section 2: the same conditions, limits and UI names.
3. Keep each paragraph on one line, with one blank line between paragraphs. The prose check in section 6 checks the line breaks.

## 6. Check

1. Pass the prose check with `--user`. The check treats a file as release notes only when its path starts with `docs/release-notes/`: it then allows emoji in headings and also checks the form of line breaks (`tools/text-gates/src/writing.rs`).

   ```sh
   cargo run --locked -p text-gates -- writing --file docs/release-notes/<version>.md --user
   ```

   A beta's notes are not kept in the repository, so copy them into `docs/release-notes/` in the worktree for the check and delete them right after. Do not commit them.
2. Check that the text the notes quote in "" is in `locales/en.yml` exactly as written. Check names from before a change in `locales/en.yml` at the previous version's tag.
3. For a stable release, check the links with `python tools/dev.py check --scope links`. Some links to the comparison page and to the release cannot be opened until the release is published.

## 7. Put the notes into the draft

When the notes are ready, replace the body of the draft with the steps in section 4 of the release skill ("Before publishing").

```sh
gh api -X PATCH repos/{owner}/{repo}/releases/<id> -F body=@<notes file>
```

After replacing it, read the body again and check that the title and the numbers in the internal changes are in place, and that no Japanese version has come in with it. A maintainer checks the release before it is published.
