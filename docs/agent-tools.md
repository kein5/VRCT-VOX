# Tools agents use

This document lists which tools the agents working in this repository use, and in which situations. Each entry gives what the tool does, when to use it and the authoritative source for its rules (plus the pinned version and install step when the repository has no lock file for it). The rules themselves are in those sources and are not copied here. When a source and this document disagree, follow the source.

The tools fall into two groups.

- Recommended: tools with a track record, used whenever the work calls for them
- On trial: tools that have been tried, where full adoption is not yet decided

How to install the tools and how to set up their connections differ from one working environment to another, so this document does not cover them except where a tool's pinned source is recorded here.

## Recommended

For skills installed separately, the links below identify reference versions. Copy the linked skill directory, including its supporting files, into your agent's skills directory. Keep UI and prose skills with the same name in separate locations. For tsuzuri, follow its installation instructions below.

### impeccable for UI audits

- Get [pbakaus/impeccable 4.13.11](https://github.com/pbakaus/impeccable/tree/d1820ca390ed5b71e9368bedfff946e2848848dd/.agents/skills/impeccable) for UI work.
- What it does: audits and critiques the UI. It finds problems in the look, the operation and the accessibility.
- When to use it: when you build, fix or finish screens (`native/ui/`) or the user-facing site. Audit the current state before a change, and critique the result after it.
- Source: [DESIGN.md](../DESIGN.md) and `.impeccable/design.json`.

### unslop for removing an AI-made look

- Get [heydamir/unslop at `1d13095`](https://github.com/heydamir/unslop/tree/1d13095e4bef6ad6c74f1dd828d84c4ba309a4dc/skills/unslop) for UI work. Keep its CC BY 4.0 credit. The [bundled pstack skill](../skills/unslop/SKILL.md) edits prose.
- What it does: finds and removes a look that seems AI-made. Targets include purple gradients, glows, gradient text, emoji labels and uneven spacing.
- When to use it: to finish UI work, together with the impeccable audit.
- Source: [DESIGN.md](../DESIGN.md). When unslop's suggestions and DESIGN.md disagree, follow DESIGN.md.

### Nielsen's 10 usability heuristics

- What it is: Jakob Nielsen's 10 usability heuristics (the system status is visible, users can undo an action, and so on). One of the viewpoints for evaluating a UI.
- When to use it: in a UI audit, as a viewpoint alongside impeccable. Say which heuristic each finding falls under.
- Source: the rules for operation and behavior are in [DESIGN.md](../DESIGN.md) and [PRODUCT.md](../PRODUCT.md). The heuristics are a viewpoint and do not replace those rules.

### tsuzuri for planning Japanese documents

- What it does: records a Japanese document's requirements, structure and sentence-by-sentence writing intent before drafting ([MaryCache/tsuzuri](https://github.com/MaryCache/tsuzuri)).
- When to use it: before drafting developer documents, user-facing text, or pull request and issue text in Japanese (not for short notes, ordinary replies, or English-only release notes and changelogs).
- Source: the jp-writing skill ([skills/jp-writing/SKILL.md](../skills/jp-writing/SKILL.md)) for when and how to run it (for installation, follow the pinned commit below rather than the bare repository name) and [docs/writing/japanese-guideline.md](writing/japanese-guideline.md) for the prose rules. When tsuzuri's conventions and the Japanese writing guideline disagree, follow the guideline.
- Version and installation: `tsuzuri` is pinned to `v1.0.0` (`1ee82cb91424ad793fca0d64f55a9d6c271805c4`, published `2026-11-23T10:06:50Z`, the earliest release in `MaryCache/tsuzuri`), and the `skills` CLI is pinned to `1.9.0` (published `2026-11-16`). Before reading `~/.claude/skills/tsuzuri/SKILL.md` (`$CLAUDE_CONFIG_DIR/skills/tsuzuri/SKILL.md` when `CLAUDE_CONFIG_DIR` is set), check `~/.agents/.skill-lock.json` (`$XDG_STATE_HOME/skills/.skill-lock.json` when `XDG_STATE_HOME` is set) and confirm that `skills.tsuzuri.commit` is `1ee82cb91424ad793fca0d64f55a9d6c271805c4`. When `tsuzuri` is not installed, has no lock entry, or points to another commit, skip it until 14 full days have passed since `v1.0.0` was published (`2026-12-07T10:06:50Z`, per "Versions of the tools" in [docs/development.md](development.md)), and after that install or replace it with `npx skills@1.9.0 add https://github.com/MaryCache/tsuzuri/tree/1ee82cb91424ad793fca0d64f55a9d6c271805c4 -g -a claude-code --skill tsuzuri -y` rather than an unpinned command or `npx skills update` (`-a claude-code` writes to Claude Code's skill directory even when run from Codex or another agent; pass additional `-a <agent>` flags alongside it if needed). When updating either `skills` or `MaryCache/tsuzuri`, pick the latest release that has been public for at least 14 days (except for security fixes), review the diff from the previous pinned version or commit (`SKILL.md` and bundled files), and update the version, 40-character commit SHA and release date here in a pull request.

### humanizer and yomiyasu

- For English, use the root folder of [blader/humanizer 4.0.0](https://github.com/blader/humanizer/tree/71aef30c9260c0404c5292473a198af81af4c535) as the `humanizer` skill directory.
- For Japanese, get [nanaism/yomiyasu 3.3.0](https://github.com/nanaism/yomiyasu/tree/ddf365b5d5b36a7aa4ffab798dce1b694dbb1afd/skills/yomiyasu).
- What they do: revise text. Use humanizer for English and yomiyasu for Japanese.
- When to use them: when you finish writing text that people read, such as documents, UI text, release notes and pull request descriptions.
- Source: [docs/writing/english-guideline.md](writing/english-guideline.md) for English and [docs/writing/japanese-guideline.md](writing/japanese-guideline.md) for Japanese. When a tool's findings and the writing rules disagree, follow the writing rules.

### Cua Driver on a real Windows machine

- What it does: on a real Windows machine, reads the structure of the app's screens (the accessibility tree) and operates it. It can read setting values and what is shown without bringing the window to the front or taking the focus.
- When to use it: in verification on the real app, to confirm that setting values take effect and what the screens show. It is not for the inside of the VR UI.
- Source: the steps for checking a release on a real Windows PC, including the check of the settings screen with `cua-driver` and the form of the report, are in the real-machine-check skill ([skills/real-machine-check/SKILL.md](../skills/real-machine-check/SKILL.md)). Outside those steps, report as "Verification and completion reports" in [AGENTS.md](../AGENTS.md) says. GUI tests on a real Linux machine are covered in [docs/internals/linux-build-pipeline.md](internals/linux-build-pipeline.md). Do not copy conversation text or audio content that you read into records or reports.

### Mermaid diagrams

- What it is: diagrams written inside Markdown. GitHub shows them as they are.
- When to use it: when you present a proposed or actual change to the architecture as the connections between components or as the flow of processing.
- Source: follow the style of the diagrams in the developer specification ([docs/spec/overview.md](spec/overview.md), [docs/spec/sequences.md](spec/sequences.md)). How to choose a diagram for the specification is in [docs/spec/README.md](spec/README.md).

### Mutation testing

- Use cargo-mutants to check which changes to Rust code the tests catch.
- Run `mise run mutation:changed` for changes to Rust crates.
- See [Mutation testing for changed code](development.md#mutation-testing-for-changed-code).

### External skills bundled from pstack

A checkout of this repository includes the following skills in [skills/](../skills/). Both agent directories point there. Read the local copy of each skill. Its source is [backnotprop/pstack at `94ebba6275c36a116d99b2057deb94ae8123bcd4`](https://github.com/backnotprop/pstack/tree/94ebba6275c36a116d99b2057deb94ae8123bcd4/skills) ([MIT license](pstack-LICENSE)).

- Task planning and review: `poteto-mode`, `architect`, `arena`, `interrogate`, `blast-radius`.
- Understanding and refining requests: `how`, `why`, `in-your-own-words`, `reframe`, `sharpen`.
- Writing and maintaining verification steps: `create-verification-skill`, `maintain-verification-skill`.
- Editing prose: `unslop`.

The local poteto-mode guide links to the Antigravity instructions at the pinned source.

### External pstack skills for poteto-mode

At the start of each [poteto-mode](../skills/poteto-mode/SKILL.md) task, fetch the pinned pstack commit above into a separate directory. Check out that commit before reading the skills. The repository owner decides when to change the pinned commit.

This repository does not bundle the following principle skills. Read each applicable `skills/<name>/SKILL.md` in full from that checkout. Use the `benchmark-checklist` skill from the same checkout when checking performance measurements.

- `principle-attack-the-premise`
- `principle-boundary-discipline`
- `principle-build-the-lever`
- `principle-encode-lessons-in-structure`
- `principle-exhaust-the-design-space`
- `principle-experience-first`
- `principle-explain-the-number`
- `principle-fix-root-causes`
- `principle-foundational-thinking`
- `principle-guard-the-context-window`
- `principle-laziness-protocol`
- `principle-make-operations-idempotent`
- `principle-migrate-callers-then-delete-legacy-apis`
- `principle-minimize-reader-load`
- `principle-model-the-domain`
- `principle-never-block-on-the-human`
- `principle-outcome-oriented-execution`
- `principle-prove-it-works`
- `principle-redesign-from-first-principles`
- `principle-separate-before-serializing-shared-state`
- `principle-sequence-verifiable-units`
- `principle-subtract-before-you-add`
- `principle-test-behavior-not-implementation`
- `principle-type-system-discipline`

### Other skills that poteto-mode can call

Use the following skills from the same pstack checkout when a playbook calls for them. They are separate from the bundled copies.

- Planning, implementation and review: `figure-it-out`, `swarm`, `tdd`, `no-comments`, `typescript-best-practices`.
- Writing and reporting: `technical-writing`, `show-me-your-work`, `ketchup`.
- Setup and optional formal verification: `setup-pstack`, `create-formal-verification-skill`, `maintain-formal-verification-skill`.

The [poteto-mode guide](../skills/poteto-mode/SKILL.md) also describes optional tools for specific hosts. These reference versions identify where to get them. The guide gives alternatives when they are absent.

- Cursor Team Kit 1.2.0 provides `deslop`, `control-ui` and `control-cli`. Open the [cursor/plugins snapshot](https://github.com/cursor/plugins/tree/ddb8f8d2a0ba1b73f23431b5f03c80a3dfc6a108/cursor-team-kit) and load the `cursor-team-kit` plugin from that checkout.
- For [skill authoring](../skills/poteto-mode/playbooks/authoring-a-skill.md), copy the linked [Anthropic skill-creator directory at `c82f95b`](https://github.com/anthropics/skills/tree/c82f95bc9d46711013adb11f692bcd915f559ce0/skills/skill-creator) into your agent's skills directory. Cursor also has a built-in `create-skill` command.

## On trial

None at the moment.
