# Automatic diagram generation for specification reference pages

[日本語版](#仕様参照ページへの図の自動生成設計提案日本語版)

> **Archive.** The paths, commands and pending work below describe the project at the time of writing. For the CPUI app, see `native/app` and `native/ui`.

This document proposes a design for generating architecture and behavior diagrams in `docs/spec/reference/` from the codebase and structured definitions, and keeping them current through automated checks. It covers which diagram types to adopt, what source of truth each diagram uses, how generation and freshness verification fit into the repository workflow and how to split implementation into issues.

- Status: decided on 2026-11-29 (option A for each of `★1` to `★6`) and implemented through #1517, #1527, #1528, #1531 and #1536. Section 4 lists where the implementation differs from this proposal
- Scope: generated diagrams under `docs/spec/reference/`, generator tools under `tools/`, verification in `tools/dev.py` and CI
- Out of scope: implementing the generators, modifying existing hand-written specifications or opening implementation issues
- Baseline: inspected against `develop` at commit `c291ed159` (2026-11-29)

## 1. Current state of generated reference documents

### 1.1 Existing generation pipelines

As of 2026-11-29, `docs/spec/reference/` contains four generated Markdown files maintained by two distinct pipelines.

| File | Contents | Source of truth | Generator and task | Freshness check |
|---|---|---|---|---|
| `ipc-endpoints.md` | 525 requests, 92 notifications, 660 UI routes | `native/core` (`tests/spec_catalog.rs` → `tools/spec_core_catalog.json`) and `src-ui` (`routeManifest.test.ts` → `src-ui/logics/ipc/route_manifest.json`) | `tools/spec_catalog.py --write` (`mise run spec`) | `native/core/tests/spec_catalog.rs` (`core-integration`), `routeManifest.test.ts` (`ui`), `tests/devtools/test_spec_catalog.py` (`tooling`) |
| `error-codes.md` | 115 error codes and UI handling flags | `native/error-codes/src/codes.rs` (via `spec_core_catalog.json`) and `src-ui/logics/errors/backendErrorRoutes.ts` | `tools/spec_catalog.py --write` (`mise run spec`) | Same as above |
| `config-keys.md` | 203 settings keys (157 persisted, 46 runtime or readonly) | `native/core/src/config/schema.rs` and `spec_core_catalog.json` | `tools/spec_catalog.py --write` (`mise run spec`) | Same as above |
| `component-map.md` | 9 internal codename components, 4 external repositories and 4 relations (Mermaid flowchart and tables) | `tools/component_map.toml` | `tools/component_map.py --write` (`mise run component-map`) | `tests/devtools/test_component_map.py` (`tooling`) |

Both pipelines share the same operating model. Generated files are committed to Git, developers regenerate them with a `mise` task when changing the source, and automated tests fail in CI when the committed files drift from the generated output (contract CT-05 in [docs/spec/contracts.md](../../spec/contracts.md)).

### 1.2 CI and repository constraints

Any diagram generation mechanism in ASTAROT has to respect five constraints verified in the repository.

- Windows `headless` CI has no Rust toolchain. In `.github/workflows/voice-tests.yml`, the `headless` job installs `rust` only on Linux (`install_args` installs `node python uv cocogitto biome` on Windows). Checks that run in `python tools/dev.py check --scope tooling` must therefore rely on the Python standard library alone (`tomllib`, `json`, `pathlib`) without invoking `cargo`. Any step that compiles or executes Rust belongs in `check --scope rust` or `core-integration`, matching how `native/core/tests/spec_catalog.rs` splits snapshot export from `tools/spec_catalog.py`.
- Bilingual documentation is enforced across `docs/`. `tools/bilingual_docs.py --check` runs in `tooling` and requires every Markdown file under `docs/` to hold an authoritative English section followed by a matching Japanese section unless the file is registered in `EXEMPT` or `ENGLISH_ONLY`. The three `spec_catalog.py` tables are listed in `EXEMPT` as Japanese-only; `component-map.md` generates both languages in one file and needs no exemption.
- GitHub renders Mermaid in `docs/spec/reference/`, while `site/` (Rspress) does not configure a Mermaid plugin. `docs/spec/reference/` is developer documentation viewed on GitHub and in local Markdown viewers. `component-map.py` already handles Mermaid 11 and 12 rendering quirks: it sets `elk.lineHops: false` in front matter so dashed lines stay dashed in Mermaid 12, keeps subgraph headers on one line for Mermaid 11, escapes `#amp;`, `#quot;`, `#lt;` and `#gt;`, rejects Mermaid keywords as node IDs and emits `accTitle`, `accDescr` and full text tables beside the diagram.
- `hk.pkl` pre-commit hooks never modify tracked files. The hook configuration states that each step only checks staged files and changes nothing on disk.
- Cargo workspace builds expect `build.rs` scripts not to edit tracked files outside `OUT_DIR`. Mutating `docs/spec/reference/` during `cargo build` or `vite build` leaves dirty working trees during routine builds, tests and `git bisect`.

### 1.3 Candidate subjects found in the codebase

Inspection of `develop` (`c291ed159`) and active work shows three concrete areas with structural or state-transition complexity that existing reference tables do not visualize.

1. Cargo workspace crate graph (`Cargo.toml`, #1353). The root workspace holds 23 Cargo packages (`src-tauri` and 22 crates under `native/`) connected by 60 normal internal dependency edges, 2 platform-specific edges (`astarot-ocr-runtime` to `astarot-openvr-client` under Linux and Windows `target` tables) and 2 dev-dependency edges. Five crates are leaf foundations with no internal dependencies (`astarot-app-identity`, `astarot-error-codes`, `astarot-model-catalog`, `astarot-net-transport`, `astarot-onnx-runtime`), three are entrypoints or standalone binaries with no internal reverse dependencies (`astarot`, `astarot-browser-core-bridge`, `astarot-rvc-runtime`), and `astarot-core` depends on 17 workspace crates. Running `python tools/component_map.py --check` prints warnings for 15 Cargo packages not listed in `tools/component_map.toml`, because `component-map.md` tracks codenames (#689) and external repositories rather than Cargo dependencies. Outside Cargo, three Linux C helpers sit under `native/voice-gate`, `native/source-bridge` and `native/screen-capture`.
2. State machines across Rust crates and UI startup. Seven state machines govern lifecycle, mute safety, async cancellation or protocol order:
   - Bundled server lifecycle (`native/speech-server/src/server.rs` `State`: `Stopped`, `Preparing`, `Ready`, `Stopping`, `Failed`, wrapped by generation-guarded slots in `native/speech-server/src/servers.rs` and reused by `native/llama-server/src/lib.rs`)
   - Managed voice route mute control (`native/audio-routing/src/voice_route.rs` `VoiceRoute`, combining durable intent, OS gate observation, `ready`, `pending`, `preparing`, `closed` and `revision` generation)
   - Talk AI conversation (`native/talk-ai/src/conversation.rs` `Phase`: `Opening { asked }`, `Listening`, `Answering(Answer)`, `Stopped`, driven by a pure `Conversation::step(Input) -> Vec<Effect>`)
   - Tray companion hexagram (tracked under #1352 as `src-tauri/src/companion/machine.rs`, moving the hexagram's `Off`, `Starting`, `In` and `Out` states into a generation-numbered machine; not yet merged into `develop` at `c291ed159`)
   - Realtime ASR session (`native/transcription/src/realtime/session.rs`: `idle`, `starting`, `ready`, `stopping`, `closed`, `failed`)
   - Model download job (`native/ops/src/downloads/manager.rs`: `queued`, `downloading`, `verifying`, `cancelling`, `ready`, `applied`, `cancelled`, `failed`)
   - UI startup phase (`src-ui/logics/common/startupPhase.ts`: `starting`, `failed`, `ready`, `stopped`)
3. Scoped boundary data models and lock hierarchy:
   - Typed configuration groups (`native/core/src/config/typed.rs` `GROUPS`): 17 structs (14 `Saved`, 2 `Live`, 1 `Fixed`) partitioning all 203 settings keys, with a unit test guaranteeing that every schema key belongs to one group.
   - UI boundary IPC codecs (`src-ui/logics/ipc/codecs/` and `native/core/tests/ui_payloads.rs`): 5 read endpoints (`/get/data/model_download_catalog`, `/get/data/voice_settings`, `/get/data/speech_server_settings`, `/get/data/direct_voice_state`, `/get/data/realtime_asr_settings`) validated at the UI boundary.
   - Core lock order (`native/core/src/controller/lock_order.rs` `Level`: `Shutdown`, `TalkSession`, `Credentials`, `Language`, `VrWindows`) and immediate endpoints (`native/core/src/dispatch.rs` `IMMEDIATE_ENDPOINTS`).

## 2. Evaluation of diagram types

### 2.1 Comparison of diagram types

| Diagram type | Recommendation | Mermaid syntax | Source of truth | Readability risk |
|---|---|---|---|---|
| Cargo crate dependency diagram | Adopt (Phase 1) | `flowchart TB` | Workspace `Cargo.toml` manifests (pure Python `tomllib`, cross-checked with `cargo metadata --no-deps --offline` in Rust checks) | Medium (60 edges can tangle unless grouped by layer and optionally reduced) |
| State machine diagrams | Adopt (Phase 2) | `stateDiagram-v2` | Structured transition spec verified by executable tests against the real state machines | Low (each machine is small, 4 to 8 states, drawn as its own diagram) |
| Scoped data-model class diagrams | Conditional (Phase 3, see `★2`) | `classDiagram` | `native/core/src/config/typed.rs` (`GROUPS`) and/or `src-ui/logics/ipc/codecs/` | Low if strictly scoped to boundary types; high if expanded to internal types |
| Core lock-order diagram | Optional subsection | `flowchart LR` | `native/core/src/controller/lock_order.rs` and `dispatch.rs` | Very low (5 lock levels and 8 immediate endpoints) |
| Full-codebase class diagram | Reject | `classDiagram` | Automated AST dump across Rust and TypeScript | Very high (hundreds of internal structs and helper types make diagrams unreadable and noisy in diffs) |
| Sequence diagrams | Reject for auto-generation; keep hand-written | `sequenceDiagram` | Hand-written in [docs/spec/sequences.md](../../spec/sequences.md) | High if auto-generated (static call graphs mix helper calls with protocol messages; runtime traces flake) |

### 2.2 Crate dependency diagram (`crate-dependencies.md`)

A generated Cargo crate dependency diagram provides immediate value with zero manual upkeep. `component-map.md` intentionally lists only codename components and external repositories, leaving 15 workspace crates out of the picture. Reading `[workspace].members` from root `Cargo.toml` and each member's `[dependencies]` and `[target.*.dependencies]` yields the exact internal dependency graph directly from source manifests.

To prevent 23 nodes and 60 edges from collapsing into an unreadable tangle in Mermaid, the renderer should apply three layout rules.

1. Group crates into architectural subgraphs (Entrypoints, Core hub, Domain crates, Foundation leaf crates) derived deterministically from graph topology or a small optional role metadata table.
2. Separate normal dependencies (solid arrows) from platform-conditional dependencies (dashed arrows with target labels such as `linux / windows`) and omit self- or dev-dependencies from the main diagram while still listing them in the text table.
3. Apply transitive reduction (or show a separate Core-to-domain view and domain-to-foundation view) when direct edges to leaf crates (`astarot-app-identity`, `astarot-error-codes`, `astarot-net-transport`) create excessive crossings, while keeping the full unreduced adjacency list in the accompanying Markdown table.

Illustrative preview of a layered crate dependency view (simplified subset):

```mermaid
flowchart TB
  subgraph entrypoints["Entrypoints and workers"]
    astarot["astarot<br/>src-tauri"]
    bridge["astarot-browser-core-bridge"]
    rvc_rt["astarot-rvc-runtime"]
  end
  subgraph hub["Core"]
    core["astarot-core"]
  end
  subgraph domain["Domain crates (subset)"]
    speech["astarot-speech-server"]
    llama["astarot-llama-server"]
    audio["astarot-audio-routing"]
    asr["astarot-transcription"]
    ocr["astarot-ocr-runtime"]
  end
  subgraph foundation["Foundation leaf crates"]
    identity["astarot-app-identity"]
    errors["astarot-error-codes"]
    net["astarot-net-transport"]
    onnx["astarot-onnx-runtime"]
    catalog["astarot-model-catalog"]
  end
  astarot --> core
  bridge --> core
  core --> speech
  core --> llama
  core --> audio
  core --> asr
  core --> ocr
  llama --> speech
  asr --> audio
  rvc_rt --> onnx
  ocr --> onnx
  ocr --> catalog
  speech --> net
  audio --> errors
```

### 2.3 State machine diagrams (`state-machines.md`)

State machine diagrams give the highest engineering payoff because subtle concurrency and safety bugs in ASTAROT live in state transitions: generation guards that prevent stale stops or late window calls from overriding newer state (`SpeechServers`, `VoiceRoute`, #1352 hexagram `Machine`), fail-closed mute guarantees (`CT-23` in [docs/spec/contracts.md](../../spec/contracts.md)) and protocol setup ordering (`Conversation` in `native/talk-ai`).

Pure static AST extraction is not viable as the primary source for state machines in this codebase. Only two machines (`talk-ai::Conversation` and #1352 `companion::machine::Machine`) concentrate all transitions in one enum and one `match`-based step module. Others (`SpeechServer`, `VoiceRoute`, `downloads::Manager`, `realtime::Session`) spread transitions across mutex-guarded structs, worker loops and helper methods, or use `&'static str` status tags. Scraping `match` arms statically would miss guards, generation increments and error transitions, and would break whenever internal helper functions are refactored.

Instead, the recommended approach pairs a small structured transition definition with executable conformance tests.

- Each state machine defines its states, initial state, terminal states and labeled transitions (including guards such as `generation == current`) in a declarative specification (either a Rust transition descriptor next to the implementation that a test exports to JSON on `WRITE=1`, or a TOML file under `tools/state_machines/`).
- A unit test in the owning crate checks two things against the real code: every declared state matches an actual enum variant or status constant (no ghost states), and every declared transition corresponds to a tested transition path on the real state machine (catching drift when guards or states change).
- A Python stdlib renderer converts the verified definition into one `stateDiagram-v2` block plus a transition table (From, Event, Guard, To, Effect) per machine.

Illustrative preview of `native/speech-server/src/server.rs` (`State`) and `native/talk-ai/src/conversation.rs` (`Phase`):

```mermaid
stateDiagram-v2
  [*] --> Stopped
  Stopped --> Preparing: start() [single-use]
  Preparing --> Ready: /health & /v1/models ok
  Preparing --> Stopping: stop()
  Preparing --> Failed: spawn / timeout / readiness error
  Ready --> Stopping: stop()
  Ready --> Failed: child exited unexpectedly
  Stopping --> Stopped: child exited cleanly
  Stopping --> Failed: cleanup unconfirmed
```

```mermaid
stateDiagram-v2
  [*] --> Opening
  Opening --> Opening: SessionOpened [!asked] / UpdateSession
  Opening --> Listening: SessionReady / Ready
  Listening --> Answering: ResponseStarted / new Answer
  Answering --> Listening: ResponseDone & all audio played
  Answering --> Listening: Interrupt or Interrupted / StopPlayback, Truncate
  Answering --> Answering: ResponseStarted / replace Answer
  Opening --> Stopped: Stop
  Listening --> Stopped: Stop
  Answering --> Stopped: Stop
```

### 2.4 Scoped data-model class diagrams (`data-models.md`)

Full-codebase class diagrams are rejected because generating boxes for hundreds of internal structs produces unreadable graphs and noisy PR diffs. However, a tightly scoped class diagram can still be useful at two well-defined boundaries.

- Typed configuration groups (`native/core/src/config/typed.rs`): 17 structs grouped under `Kind::Saved` (14), `Kind::Live` (2) and `Kind::Fixed` (1), summarizing how the 203 keys in `config-keys.md` partition into domain configs (`AudioConfig`, `TranslationConfig`, `OverlayConfig` and others) without duplicating all 203 fields inside one giant box.
- UI boundary IPC payloads (`src-ui/logics/ipc/codecs/`): the 5 decoded response shapes (`modelDownloadCatalog`, `voiceSettings`, `speechServerSettings`, `directVoiceState`, `realtimeAsrSettings`) that form the checked contract between Rust and TypeScript.

Because `config-keys.md` and `ipc-endpoints.md` already cover the complete field-level lists, scoped class diagrams have lower urgency than crate dependencies and state machines. Whether to include them in the initial rollout is left open in `★2`.

### 2.5 Diagrams not recommended for automatic generation

- Sequence diagrams. [docs/spec/README.md](../../spec/README.md) adopts the principle from arc42 section 6 and C4 Dynamic diagrams that runtime flows should stay limited to a small set of representative scenarios (currently 6 in [docs/spec/sequences.md](../../spec/sequences.md)). Static call-graph generation cannot distinguish protocol-level exchanges across process boundaries from internal helper calls, and recording runtime traces introduces nondeterminism and test fragility. Keep `docs/spec/sequences.md` hand-written.
- Full-codebase class or call-graph diagrams. They duplicate IDE symbol navigation poorly, degrade rapidly above roughly 25 to 30 nodes in Mermaid and create diff churn on internal refactors that do not change architecture.

## 3. Proposed architecture

### 3.1 Two-stage pipeline (extraction and rendering)

To preserve fast, Rust-free checks on Windows `headless` CI while keeping Rust-backed accuracy, the generator follows the same two-stage boundary used by `spec_catalog.py`.

```mermaid
flowchart LR
  subgraph sources["Sources of truth"]
    cargo["Cargo.toml manifests<br/>(23 workspace members)"]
    sm_code["State machines and tests<br/>(Rust / TypeScript)"]
    sm_def["Transition specs<br/>(TOML or Rust tables)"]
  end
  subgraph stage1["Stage 1: Extraction and conformance"]
    rust_test["Rust / TS tests<br/>(WRITE=1 updates snapshot,<br/>default asserts match)"]
  end
  subgraph stage2["Stage 2: Deterministic Python stdlib renderer"]
    gen["tools/spec_diagrams.py<br/>(--write / --check)"]
  end
  subgraph outputs["Committed reference pages"]
    dep_md["docs/spec/reference/crate-dependencies.md"]
    sm_md["docs/spec/reference/state-machines.md"]
  end
  subgraph gates["Verification gates"]
    tooling["check --scope tooling<br/>(Linux and Windows, no Rust)"]
    rust_ci["check --scope rust / core-integration"]
    hooks["Optional hk.pkl pre-commit<br/>(read-only check)"]
  end
  cargo --> gen
  sm_code --> rust_test
  sm_def --> rust_test
  rust_test -->|"snapshot JSON"| gen
  sm_def --> gen
  gen --> dep_md
  gen --> sm_md
  dep_md --> tooling
  sm_md --> tooling
  rust_test --> rust_ci
  dep_md --> hooks
  sm_md --> hooks
```

Key properties of this split:

- Manifest-only diagrams (`crate-dependencies.md`) need no Stage 1 snapshot at all. `tools/spec_diagrams.py` reads `Cargo.toml` files directly with Python `tomllib`, identical to `tools/component_map.py`, so `--check` runs in milliseconds on both Linux and Windows without Rust installed. A separate Rust or Cargo check can cross-verify the parsed graph against `cargo metadata --no-deps --format-version 1 --offline` (measured at about 64 ms on Linux in this workspace).
- Code-verified diagrams (`state-machines.md`, and optional `data-models.md`) separate conformance checking from Markdown rendering. Rust tests verify the snapshot JSON (or transition table) in `core-integration` and `check --scope rust`, while `tools/spec_diagrams.py --check` renders and compares Markdown in `check --scope tooling`.

### 3.2 Generation trigger and freshness checks

The original request asks for diagrams to be generated and placed automatically on every build of the relevant code. Comparing that against the repository's existing workflow yields three options (left open for decision in `★1`).

| Option | How files are updated | Advantages | Drawbacks |
|---|---|---|---|
| A. Committed files + `mise` regenerate task + CI freshness gate (Recommended) | Developer runs `mise run diagrams` (or `mise run spec`); CI fails on drift (`tooling` + `rust`); optional `hk.pkl` pre-commit check catches stale diagrams before commit | Matches CT-05 (`spec_catalog.py`, `component_map.py`, `adr_catalog.py`); GitHub renders diagrams and PR diffs directly; never dirties a working tree during `cargo check` or `git bisect`; works offline on Windows `headless` without Rust | Requires running the regenerate command after changing manifests or state machines |
| B. Generate into `docs/spec/reference/` inside Cargo `build.rs` / Vite build | Every `cargo build` or `vite build` rewrites tracked Markdown in `docs/spec/reference/` | Always runs on every local build without a separate command | Violates Cargo's rule that `build.rs` writes only inside `OUT_DIR`; mutates tracked files during read-only builds and `git bisect`; risks rebuild loops; couples Cargo builds to Python or duplicates rendering logic in Rust |
| C. Generate at build time into untracked `build/` or CI artifacts only | Build scripts write diagrams to `build/diagrams/`; CI uploads artifacts or publishes to a separate site | Zero generated diffs in Git | Diagrams disappear from `docs/spec/reference/` on GitHub; PR reviewers cannot inspect architectural diffs; `docs/spec/README.md` cannot link to them under offline `lychee` link checks |

Under Option A, developers still get early feedback if `hk.pkl` runs a fast read-only check (`python tools/spec_diagrams.py --check`) whenever a commit touches `Cargo.toml` or state machine definition files, matching how `hk.pkl` already checks `lychee`, `biome` and `actionlint` without modifying files.

### 3.3 Mermaid conventions and accessibility

Every generated diagram page should follow the conventions established by `tools/component_map.py`:

- Top header comment naming the generator script, the source of truth and the exact regeneration command (`Do not edit by hand; run ...`).
- Deterministic ordering (sorted nodes, sorted edges, LF newlines) so unrelated edits never shuffle lines or produce noisy diffs.
- Mermaid 11 and 12 safety: `elk: { lineHops: false }` front matter on flowcharts with dashed links, single-line subgraph titles, proper escaping (`#amp;`, `#quot;`, `#lt;`, `#gt;`) and reserved-keyword validation for node IDs.
- Accessibility metadata (`accTitle` and `accDescr`) in every Mermaid block, paired with complete Markdown text tables carrying the same information for screen readers, text search and plain-text code review.
- Unit tests under `tests/devtools/` covering malformed inputs, escaping, keyword rejection, deterministic LF output and relative link targets, matching `tests/devtools/test_component_map.py`.

### 3.4 File layout and commands

Under the recommended choices (`★1` Option A, `★2` Option A, `★5` Option A):

- Generator entry point: `tools/spec_diagrams.py` (or a small package `tools/spec_diagrams/` with `tools/spec_diagrams.py` as CLI entry point), Python 3.11+ standard library only, supporting `--write` and `--check` (and `--only <diagram>` for targeted runs).
- Data and snapshots:
  - Crate dependencies read `Cargo.toml` directly (with an optional small metadata file only if non-Cargo helpers or custom layer overrides are chosen in `★6`).
  - State machines read `tools/spec_diagrams.json` (exported by Rust tests with `VRCT_SPEC_DIAGRAMS_WRITE=1`) or `tools/state_machines.toml` (depending on `★3`).
- Generated pages under `docs/spec/reference/`:
  - `docs/spec/reference/crate-dependencies.md`
  - `docs/spec/reference/state-machines.md`
  - (Optional per `★2`: `docs/spec/reference/data-models.md`)
- `mise.toml` tasks:
  - `mise run diagrams` runs `python tools/spec_diagrams.py --write` (and the snapshot test step if Rust-exported snapshots are adopted).
  - Optionally call `python tools/spec_diagrams.py --write` at the end of `mise run spec` so one command refreshes all generated files in `docs/spec/reference/`.
- Verification wiring:
  - `tests/devtools/test_spec_diagrams.py` runs inside `python tools/dev.py check --scope tooling`.
  - Rust conformance/snapshot tests run inside `check --scope rust` and `core-integration`.
  - Update `docs/spec/README.md`, `docs/spec/contracts.md` (CT-05), `docs/development.md` and `skills/docs/SKILL.md` once implemented.

## 4. Decisions needed

The following six decisions remain open for the maintainer. Implementation should wait until these choices are settled.

Decided on 2026-11-29: option A for each of the six, with the issues in section 5 filed as #1517, #1527, #1528, #1531 and #1536 (Candidate Issue 5 was left out under `★2`). The options below are kept as they were proposed. The implementation differs from them as follows.

- `★3`: the definitions are TOML files, one per state machine, in `tools/state_machines/`. No JSON snapshot is exported: the conformance tests read the files with the `toml` crate.
- `★4`: the tray companion's hexagram has five states. `Leaving` came with #1500, after this proposal listed four.
- `★6`: the parts outside Cargo have a small diagram of their own on `crate-dependencies.md`, so that their lines do not cross the crates' diagram. The warning of `tools/component_map.py` for packages without a code name stays as it was (decision 4 of #1391).

### ★1 Generation trigger and placement of generated files

What needs to be decided: whether generated diagrams are committed in `docs/spec/reference/` and checked for freshness in CI, rewritten during every Cargo/Vite build, or written only as untracked build artifacts.

- Option A (Recommended): Commit generated Markdown under `docs/spec/reference/`, regenerate via `mise run diagrams` (and `mise run spec`), verify freshness in CI (`tooling` and `rust`) and optionally add a read-only `hk.pkl` pre-commit check. Keeps GitHub rendering, PR diff review, CT-05 consistency and clean Cargo `OUT_DIR` boundaries.
- Option B: Run generation automatically inside Cargo `build.rs` and Vite build hooks, writing directly into `docs/spec/reference/`. Runs without an extra command, but mutates tracked files during routine builds and violates Cargo build-script best practices.
- Option C: Generate at build time into untracked `build/` outputs or CI artifacts only. Eliminates generated diffs in Git, but removes GitHub viewing and breaks static links from `docs/spec/README.md`.

### ★2 Initial set of diagram types

What needs to be decided: which diagram types to build in the first release of the mechanism.

- Option A (Recommended): Adopt 2 types first — Cargo crate dependency diagram (`crate-dependencies.md`) and curated state machine diagrams (`state-machines.md`). Keep `component-map.md` and hand-written `sequences.md` unchanged, and defer scoped class/data-model diagrams until the pipeline is proven.
- Option B: Adopt 3 types in the first release — add scoped data-model class diagrams (`data-models.md` covering the 17 config groups in `native/core/src/config/typed.rs` and the 5 boundary codecs in `src-ui/logics/ipc/codecs/`).
- Option C: Start with 1 type only — Cargo crate dependency diagram (`crate-dependencies.md`) first, deferring state machine diagrams to a later phase.

### ★3 Source of truth for state machine diagrams

What needs to be decided: how state machine definitions are authored and kept aligned with the Rust and TypeScript code.

- Option A (Recommended): Declarative transition specification paired with executable conformance tests (either co-located Rust transition tables exported via test snapshot to JSON, or `tools/state_machines.toml` verified by Rust/TS unit tests that check every state variant and transition path against the real implementation). Balances diagram readability with strong drift detection.
- Option B: Standalone declarative TOML (`tools/state_machines.toml`) with lightweight symbol checks only (verifying enum or state constant names exist, without running transition behavior checks). Lower initial effort, but transition guards can drift from code.
- Option C: Pure static AST parsing of Rust and TypeScript source files (`syn` or `tree-sitter`). Avoids writing a transition spec, but breaks easily on mutex-guarded multi-field states (`VoiceRoute`) and exposes internal control-flow noise.

### ★4 Initial state machines in scope

What needs to be decided: which state machines to include in the initial `state-machines.md`.

- Option A (Recommended): Start with 4 core and high-risk machines — bundled server lifecycle (`native/speech-server`, shared with `native/llama-server`), managed voice route mute control (`native/audio-routing/src/voice_route.rs`), Talk AI conversation (`native/talk-ai/src/conversation.rs`) and tray companion hexagram (`src-tauri/src/companion/machine.rs`, once #1352 merges into `develop`).
- Option B: Include all 7 identified state machines initially (adding realtime ASR session in `native/transcription`, model download job in `native/ops` and UI startup phase in `src-ui/logics/common/startupPhase.ts`).
- Option C: Pilot with 2 strictly enum-driven machines first (`speech-server::State` and `talk-ai::Phase`) before modeling multi-field or in-flight machines.

### ★5 Language format of generated diagram pages

What needs to be decided: whether newly generated pages in `docs/spec/reference/` are bilingual or single-language.

- Option A (Recommended): Bilingual in one file (English authoritative first, Japanese second, English labels inside Mermaid blocks, localized headings, prose, tables and `accTitle`/`accDescr`), matching `component-map.md`. Passes `tools/bilingual_docs.py --check` with no `EXEMPT` entry.
- Option B: Japanese-only, matching `ipc-endpoints.md`, `config-keys.md` and `error-codes.md`. Simpler templates, but adds new files to `EXEMPT` in `tools/bilingual_docs.py`.
- Option C: English-only. Minimizes template maintenance, but adds `ENGLISH_ONLY` or `EXEMPT` entries and departs from `component-map.md`.

### ★6 Relationship with `component-map.md` and non-Cargo components

What needs to be decided: how `crate-dependencies.md` relates to `component-map.md`, and whether non-Cargo components appear in `crate-dependencies.md`.

- Option A (Recommended): Keep `component-map.md` focused on codenames (#689) and external repositories, add `crate-dependencies.md` as a separate page for the 23 Cargo workspace packages and include an explicit small section (or secondary nodes) for the 3 Linux C helpers (`voice-gate`, `source-bridge`, `screen-capture`) and `src-ui` so the build boundary is clear. Revisit whether `component_map.py`'s warning for unmapped Cargo packages should stay as-is or narrow to codename-bearing crates.
- Option B: Merge the Cargo crate dependency diagram into `component-map.md` as a second diagram section on the same page.
- Option C: Keep the pages separate and restrict `crate-dependencies.md` strictly to the 23 Cargo workspace packages (leaving C helpers and `src-ui` in `docs/spec/overview.md` only).

## 5. Proposed issue breakdown for implementation

Once `★1` to `★6` are decided, implementation can be split into small, independently reviewable issues and pull requests. No issues have been filed yet. (Filed on 2026-11-29 as #1517, #1527, #1528, #1531 and #1536.)

### 5.1 Dependency order

```mermaid
flowchart LR
  I1["Issue 1: Shared generator CLI<br/>and Mermaid rendering helpers"]
  I2["Issue 2: Cargo crate dependency<br/>diagram (crate-dependencies.md)"]
  I3["Issue 3: State machine schema<br/>and conformance tests"]
  I4["Issue 4: State machine diagrams<br/>(state-machines.md)"]
  I5["Issue 5: Scoped data-model<br/>class diagrams (if ★2 = B)"]
  I6["Issue 6: Spec index, mise tasks,<br/>CI and hk hook integration"]
  I1 --> I2
  I1 --> I3
  I3 --> I4
  I1 -.->|"conditional on ★2"| I5
  I2 --> I6
  I4 --> I6
  I5 -.-> I6
```

### 5.2 Candidate issues

| Order | Proposed issue title | Scope and deliverables | Depends on |
|---|---|---|---|
| 1 | `feat(dev): add shared Mermaid diagram generator framework for spec reference` | Core CLI (`tools/spec_diagrams.py --write/--check`), Mermaid 11/12 escaping and accessibility helpers, bilingual page renderer scaffolding, `tests/devtools/test_spec_diagrams.py` unit tests | Decisions `★1`, `★5` |
| 2 | `feat(dev): generate Cargo workspace crate dependency diagram in docs/spec/reference/` | Parse root `Cargo.toml` and 23 workspace members with Python `tomllib`, layered Mermaid `flowchart TB` with platform-cfg dashed edges, full dependency table, `docs/spec/reference/crate-dependencies.md`, cross-check against `cargo metadata --no-deps --offline` | Issue 1, decision `★6` |
| 3 | `test(core): add state machine transition descriptors and conformance checks` | Define transition specifications and executable conformance tests for the state machines selected in `★4` (and optional JSON snapshot export if `★3` Option A uses Rust snapshots) | Decisions `★3`, `★4` |
| 4 | `feat(dev): generate state machine diagrams in docs/spec/reference/` | Render `stateDiagram-v2` blocks and transition tables into `docs/spec/reference/state-machines.md`, wire freshness check into `tooling` | Issue 1, Issue 3 |
| 5 | `feat(dev): generate scoped config and IPC data-model diagrams` (conditional) | Extract the 17 typed config groups (`native/core/src/config/typed.rs`) and 5 IPC codecs (`src-ui/logics/ipc/codecs/`), render `classDiagram` into `docs/spec/reference/data-models.md` | Issue 1, decision `★2` = Option B |
| 6 | `docs(spec): wire generated diagram tasks, CT-05 contract and documentation` | Add `mise run diagrams` (and `mise run spec` integration if chosen), optional `hk.pkl` pre-commit check, update `docs/spec/README.md`, `docs/spec/contracts.md`, `docs/development.md` and `skills/docs/SKILL.md` | Issues 2 and 4 (and 5 if adopted) |

---

# 仕様参照ページへの図の自動生成設計提案（日本語版）

> **過去の記録です。** 以下のパス、コマンド、未完了の作業は執筆当時のものです。CPUI版の実装は`native/app`と`native/ui`にあります。

この文書は、`docs/spec/reference/`にアーキテクチャや振る舞いの図をコードや構造化定義から生成して配置し、自動検査で鮮度を保つ仕組みの設計を提案します。採用する図の種類、図ごとの正本の持ち方、生成と鮮度検査をリポジトリの運用へ組み込む方式、実装に向けたIssue分解案をまとめます。

- 状態：2026-11-29に決定し（`★1`〜`★6`はすべて案A）、#1517、#1527、#1528、#1531、#1536で実装しました。この提案と実装の違いは第4章にあります
- 対象範囲：`docs/spec/reference/`配下に生成する図、`tools/`配下の生成ツール、`tools/dev.py`およびCIでの検査
- 対象外：生成ツールの実装、既存の手書き仕様書の改訂、実装Issueの起票
- 調査基準：`develop`のコミット`c291ed159`（2026-11-29）

## 1. 生成参照ドキュメントの現状

### 1.1 既存の生成パイプライン

2026-11-29時点で、`docs/spec/reference/`には2つの方式で生成・維持される4件のMarkdownファイルがあります。

| ファイル | 内容 | 正本（入力元） | 生成ツールとタスク | 鮮度検査 |
|---|---|---|---|---|
| `ipc-endpoints.md` | 要求525件、通知92件、UIルート660件 | `native/core`（`tests/spec_catalog.rs`→`tools/spec_core_catalog.json`）と`src-ui`（`routeManifest.test.ts`→`src-ui/logics/ipc/route_manifest.json`） | `tools/spec_catalog.py --write`（`mise run spec`） | `native/core/tests/spec_catalog.rs`（`core-integration`）、`routeManifest.test.ts`（`ui`）、`tests/devtools/test_spec_catalog.py`（`tooling`） |
| `error-codes.md` | エラーコード115件とUIの個別処理の有無 | `native/error-codes/src/codes.rs`（`spec_core_catalog.json`経由）と`src-ui/logics/errors/backendErrorRoutes.ts` | `tools/spec_catalog.py --write`（`mise run spec`） | 同上 |
| `config-keys.md` | 設定キー203件（保存対象157件、実行時・読み取り専用46件） | `native/core/src/config/schema.rs`と`spec_core_catalog.json` | `tools/spec_catalog.py --write`（`mise run spec`） | 同上 |
| `component-map.md` | 内部コードネーム9件、外部リポジトリ4件、つながり4件（Mermaidのflowchartと表） | `tools/component_map.toml` | `tools/component_map.py --write`（`mise run component-map`） | `tests/devtools/test_component_map.py`（`tooling`） |

どちらの方式も共通の運用を取っています。生成したMarkdownをGitにコミットし、正本を変えたら開発者が`mise`タスクで再生成し、コミット済みの内容とずれていればCIが失敗します（[docs/spec/contracts.md](../../spec/contracts.md#契約日本語版)の契約CT-05）。

### 1.2 CIとリポジトリの制約

ASTAROTで図の自動生成を導入するときは、リポジトリで確認した次の5つの制約を守る必要があります。

- Windowsの`headless`ジョブにはRustツールチェーンが入っていません。`.github/workflows/voice-tests.yml`の`headless`ジョブはLinuxだけに`rust`を入れ、Windowsでは`node python uv cocogitto biome`だけを入れます。そのため`python tools/dev.py check --scope tooling`で動かす検査は、`cargo`を呼ばずにPython標準ライブラリ（`tomllib`、`json`、`pathlib`）だけで完結させる必要があります。Rustをコンパイルまたは実行する処理は、`native/core/tests/spec_catalog.rs`と`tools/spec_catalog.py`の分離と同じく`check --scope rust`または`core-integration`に分けます。
- `docs/`配下では2か国語化の規則が検査されます。`tooling`で動く`tools/bilingual_docs.py --check`は、`EXEMPT`や`ENGLISH_ONLY`に登録されていない`docs/`配下のMarkdownすべてに、英語版を正本として日本語版を同じ見出し構造で並べることを求めます。`spec_catalog.py`が作る3件の一覧は日本語のみとして`EXEMPT`に載せていますが、`component-map.md`は1ファイルに日英両方を生成して例外登録を不要にしています。
- `docs/spec/reference/`のMermaid図はGitHubが直接描画し、`site/`（Rspress）にはMermaidプラグインが入っていません。`docs/spec/reference/`はGitHubや手元のMarkdownビューアーで読む開発者向け資料です。`component-map.py`はMermaid 11と12の描画差をすでに吸収しており、破線が実線に変わるのを防ぐ`elk.lineHops: false`、Mermaid 11向けの1行サブグラフ見出し、`#amp;`・`#quot;`・`#lt;`・`#gt;`のエスケープ、予約語ノードIDの拒否、`accTitle`・`accDescr`および図と等価なテキスト表の併記を採用しています。
- `hk.pkl`のpre-commitフックは追跡中のファイルを書き換えません。各ステップはステージ済みの差分を検査するだけで、ディスク上のファイルを変更しない方針です。
- Cargoワークスペースのビルドは、`build.rs`が`OUT_DIR`の外の追跡ファイルを書き換えない前提です。`cargo build`や`vite build`のたびに`docs/spec/reference/`を書き換えると、通常のビルドやテスト、`git bisect`の途中で作業ツリーが汚れます。

### 1.3 コードベースで確認した図の候補

`develop`（`c291ed159`）と進行中の作業を調べた結果、既存の参照表だけでは構造や遷移を追いにくい対象が3つ見つかりました。

1. Cargoワークスペースのクレート依存グラフ（`Cargo.toml`、#1353）。ルートのワークスペースは23個のCargoパッケージ（`src-tauri`と`native/`配下の22クレート）で構成され、内部の通常依存が60本、OS条件付き依存（LinuxおよびWindowsの`target`節にある`astarot-ocr-runtime`から`astarot-openvr-client`への依存）が2本、dev依存が2本あります。内部依存を持たない基盤リーフクレートが5個（`astarot-app-identity`、`astarot-error-codes`、`astarot-model-catalog`、`astarot-net-transport`、`astarot-onnx-runtime`）、他クレートから依存されない入口・独立バイナリが3個（`astarot`、`astarot-browser-core-bridge`、`astarot-rvc-runtime`）あり、`astarot-core`は17個のワークスペース内クレートに依存します。`python tools/component_map.py --check`を実行すると、`tools/component_map.toml`に載っていない15個のCargoパッケージについて警告が出ます。`component-map.md`はCargo依存ではなくコードネーム（#689）と外部リポジトリを載せる図だからです。Cargoの外にも、Linux向けC補助プログラムが3つ（`native/voice-gate`、`native/source-bridge`、`native/screen-capture`）あります。
2. RustクレートとUI起動にある状態機械。ライフサイクル、ミュート安全性、非同期キャンセル、プロトコル順序を担う状態機械が7つあります。
   - 同梱サーバーのライフサイクル（`native/speech-server/src/server.rs`の`State`：`Stopped`、`Preparing`、`Ready`、`Stopping`、`Failed`。`native/speech-server/src/servers.rs`の世代管理スロットで包まれ、`native/llama-server/src/lib.rs`でも同じ`State`を共有）
   - 管理対象音声ルートのミュート制御（`native/audio-routing/src/voice_route.rs`の`VoiceRoute`。永続化した意図、OSゲートの観測、`ready`、`pending`、`preparing`、`closed`、世代番号`revision`を組み合わせる）
   - Talk AIの会話状態機械（`native/talk-ai/src/conversation.rs`の`Phase`：`Opening { asked }`、`Listening`、`Answering(Answer)`、`Stopped`。純粋関数`Conversation::step(Input) -> Vec<Effect>`で遷移）
   - トレイコンパニオンの六芒星状態機械（#1352の`src-tauri/src/companion/machine.rs`で`Off`、`Starting`、`In`、`Out`を世代番号付きで直列化する設計。`c291ed159`時点の`develop`には未マージ）
   - リアルタイム音声認識セッション（`native/transcription/src/realtime/session.rs`：`idle`、`starting`、`ready`、`stopping`、`closed`、`failed`）
   - モデルダウンロードのジョブ（`native/ops/src/downloads/manager.rs`：`queued`、`downloading`、`verifying`、`cancelling`、`ready`、`applied`、`cancelled`、`failed`）
   - UIの起動フェーズ（`src-ui/logics/common/startupPhase.ts`：`starting`、`failed`、`ready`、`stopped`）
3. 境界に絞ったデータモデルとロック順序。
   - 型付き設定グループ（`native/core/src/config/typed.rs`の`GROUPS`）：17個の構造体（`Saved` 14個、`Live` 2個、`Fixed` 1個）で全203個の設定キーを分割しており、単体テストで全キーの網羅を保証しています。
   - UI境界のIPCコーデック（`src-ui/logics/ipc/codecs/`と`native/core/tests/ui_payloads.rs`）：UI入口で型検査する5件の読み取りエンドポイント（`/get/data/model_download_catalog`、`/get/data/voice_settings`、`/get/data/speech_server_settings`、`/get/data/direct_voice_state`、`/get/data/realtime_asr_settings`）。
   - 中核のロック順序（`native/core/src/controller/lock_order.rs`の`Level`：`Shutdown`、`TalkSession`、`Credentials`、`Language`、`VrWindows`）と即時エンドポイント（`native/core/src/dispatch.rs`の`IMMEDIATE_ENDPOINTS`）。

## 2. 図の種類の評価

### 2.1 図の種類ごとの比較

| 図の種類 | 推奨判断 | Mermaidの記法 | 正本（入力元） | 可読性のリスク |
|---|---|---|---|---|
| Cargoクレート依存図 | 採用（第1段階） | `flowchart TB` | ワークスペースの各`Cargo.toml`（Python標準の`tomllib`で解析し、Rust検査側で`cargo metadata --no-deps --offline`と照合） | 中（60本の辺はそのままだと絡みやすいため、層別グループ化と必要に応じた推移簡約が必要） |
| ステートマシン図 | 採用（第2段階） | `stateDiagram-v2` | 実コードの状態機械に対して実行可能な適合テストで検証する構造化遷移定義 | 低（各状態機械は4〜8状態と小さく、個別の図に分けられる） |
| 対象を絞ったデータモデルのクラス図 | 条件付き採用（第3段階、`★2`で判断） | `classDiagram` | `native/core/src/config/typed.rs`（`GROUPS`）および`src-ui/logics/ipc/codecs/` | 境界の型に絞れば低。内部型まで広げると高 |
| 中核のロック順序図 | 任意の付随節 | `flowchart LR` | `native/core/src/controller/lock_order.rs`と`dispatch.rs` | 極低（5段階のロックと8件の即時エンドポイント） |
| コード全体のクラス図 | 不採用 | `classDiagram` | Rust・TypeScript全体のASTダンプ | 極高（数百個の内部構造体や補助型が並び、図が読めず差分も荒れる） |
| シーケンス図 | 自動生成は不採用（手書きを維持） | `sequenceDiagram` | [docs/spec/sequences.md](../../spec/sequences.md#シーケンス日本語版)で手書き維持 | 自動生成すると高（静的解析では補助関数とプロトコル通信を区別できず、実行時トレースは不安定） |

### 2.2 クレート依存図（`crate-dependencies.md`）

Cargoのクレート依存図は、手動の保守コストを増やさずに即効性の高い価値を出せます。`component-map.md`は意図的にコードネーム付き要素と外部リポジトリだけに絞っているため、15個のワークスペース内クレートが図に表れません。ルートの`Cargo.toml`の`[workspace].members`と各メンバーの`[dependencies]`・`[target.*.dependencies]`を読めば、正確な内部依存グラフをマニフェストから直接得られます。

23ノード・60エッジがMermaid上で絡まって読めなくなるのを防ぐため、レンダラーには3つのレイアウト規則を入れます。

1. グラフ構造（または最小限の役割メタデータ）からクレートを層別のサブグラフ（入口・ワーカー、中核ハブ、機能ドメインクレート、基盤リーフクレート）へ機械的に分類します。
2. 通常依存を実線矢印、OS条件付き依存を破線矢印（`linux / windows`などのラベル付き）に分け、自己依存とdev依存は主図から省いて併記のテキスト表に載せます。
3. 基盤リーフクレート（`astarot-app-identity`、`astarot-error-codes`、`astarot-net-transport`）への直接辺で線の交差が増えすぎるときは、図では推移簡約（または中核からドメイン、ドメインから基盤の2図分割）を適用し、完全な隣接一覧は併記のMarkdown表に残します。

層別クレート依存図のイメージ（一部抜粋の例示）です。

```mermaid
flowchart TB
  subgraph entrypoints["Entrypoints and workers"]
    astarot["astarot<br/>src-tauri"]
    bridge["astarot-browser-core-bridge"]
    rvc_rt["astarot-rvc-runtime"]
  end
  subgraph hub["Core"]
    core["astarot-core"]
  end
  subgraph domain["Domain crates (subset)"]
    speech["astarot-speech-server"]
    llama["astarot-llama-server"]
    audio["astarot-audio-routing"]
    asr["astarot-transcription"]
    ocr["astarot-ocr-runtime"]
  end
  subgraph foundation["Foundation leaf crates"]
    identity["astarot-app-identity"]
    errors["astarot-error-codes"]
    net["astarot-net-transport"]
    onnx["astarot-onnx-runtime"]
    catalog["astarot-model-catalog"]
  end
  astarot --> core
  bridge --> core
  core --> speech
  core --> llama
  core --> audio
  core --> asr
  core --> ocr
  llama --> speech
  asr --> audio
  rvc_rt --> onnx
  ocr --> onnx
  ocr --> catalog
  speech --> net
  audio --> errors
```

### 2.3 ステートマシン図（`state-machines.md`）

ステートマシン図は、ASTAROTの不具合防止と仕様把握の面で最も価値が高い候補です。古い停止指示や遅延したウィンドウ操作が新しい状態を上書きしないための世代番号ガード（`SpeechServers`、`VoiceRoute`、#1352の六芒星`Machine`）、フェイルクローズドなミュート保証（[docs/spec/contracts.md](../../spec/contracts.md#契約日本語版)のCT-23）、セッション確立順序（`native/talk-ai`の`Conversation`）といった重要な不変条件が状態遷移に集まっているためです。

このコードベースでは、ソースコードの純粋な静的AST解析をステートマシン図の主源にする方式は現実的ではありません。1つの列挙型と1つの`match`遷移モジュールに収まるのは`talk-ai::Conversation`と#1352の`companion::machine::Machine`の2つだけです。残りの`SpeechServer`、`VoiceRoute`、`downloads::Manager`、`realtime::Session`は、Mutex保護された複数フィールドやワーカーループ、`&'static str`の状態名にまたがって遷移します。`match`分岐を静的に拾うだけではガード条件や世代インクリメントを取りこぼし、内部の補助関数を整理するたびに解析が壊れます。

そこで、小さな構造化遷移定義と実行可能な適合テストを組み合わせる方式を推奨します。

- 各状態機械の状態一覧、初期状態、終了状態、ラベル付き遷移（`generation == current`などのガードを含む）を宣言的に定義します（実装の隣に置くRustの遷移テーブルを`WRITE=1`のテストでJSON書き出しする形、または`tools/state_machines/`配下のTOML定義）。
- 対象クレートの単体テストが実コードに対して2点を検証します。1つ目は宣言されたすべての状態が実在の列挙子または状態定数と一致すること（幽霊状態の防止）、2つ目は宣言された各遷移が実状態機械のテスト済み遷移経路と一致すること（ガードや遷移の変更に伴う乖離の検出）です。
- Python標準ライブラリのレンダラーが、検証済みの定義から状態機械ごとに`stateDiagram-v2`ブロックと遷移表（遷移元、イベント、ガード、遷移先、副作用）を生成します。

`native/speech-server/src/server.rs`（`State`）と`native/talk-ai/src/conversation.rs`（`Phase`）のイメージです。

```mermaid
stateDiagram-v2
  [*] --> Stopped
  Stopped --> Preparing: start() [single-use]
  Preparing --> Ready: /health & /v1/models ok
  Preparing --> Stopping: stop()
  Preparing --> Failed: spawn / timeout / readiness error
  Ready --> Stopping: stop()
  Ready --> Failed: child exited unexpectedly
  Stopping --> Stopped: child exited cleanly
  Stopping --> Failed: cleanup unconfirmed
```

```mermaid
stateDiagram-v2
  [*] --> Opening
  Opening --> Opening: SessionOpened [!asked] / UpdateSession
  Opening --> Listening: SessionReady / Ready
  Listening --> Answering: ResponseStarted / new Answer
  Answering --> Listening: ResponseDone & all audio played
  Answering --> Listening: Interrupt or Interrupted / StopPlayback, Truncate
  Answering --> Answering: ResponseStarted / replace Answer
  Opening --> Stopped: Stop
  Listening --> Stopped: Stop
  Answering --> Stopped: Stop
```

### 2.4 対象を絞ったデータモデルのクラス図（`data-models.md`）

コード全体を対象にしたクラス図は、数百個の内部構造体が1枚に並んで読めなくなり、内部リファクタリングのたびに差分が荒れるため採りません。一方で、明確な境界に絞ったクラス図なら次の2か所では小さく保てます。

- 型付き設定グループ（`native/core/src/config/typed.rs`）：`Kind::Saved`（14個）、`Kind::Live`（2個）、`Kind::Fixed`（1個）の計17構造体を示し、`config-keys.md`の203キーがどのドメイン構造体（`AudioConfig`、`TranslationConfig`、`OverlayConfig`など）にまとまるかを一覧できます。全203フィールドを1箱に展開せず、構造体名とキー数・分類の俯瞰にとどめます。
- UI境界のIPCペイロード（`src-ui/logics/ipc/codecs/`）：RustとTypeScriptの契約として入口でデコードする5件の応答型（`modelDownloadCatalog`、`voiceSettings`、`speechServerSettings`、`directVoiceState`、`realtimeAsrSettings`）。

フィールド単位の詳細はすでに`config-keys.md`と`ipc-endpoints.md`にあるため、優先度はクレート依存図とステートマシン図より下がります。初期スコープに含めるかは`★2`で判断します。

### 2.5 自動生成に向かない図

- シーケンス図。[docs/spec/README.md](../../spec/README.md#astarot-機能仕様書日本語版)はarc42第6節とC4 Dynamic図の考え方を採り、実行時の流れは代表的な少数場面に絞る方針です（現在は[docs/spec/sequences.md](../../spec/sequences.md#シーケンス日本語版)の6場面）。静的な呼び出しグラフの抽出ではプロセス境界をまたぐ重要なプロトコル通信と内部の補助関数呼び出しを区別できず、実行時トレースの記録は不安定さと雑音を招きます。`docs/spec/sequences.md`は手書きを維持します。
- コード全体のクラス図・呼び出しグラフ。IDEのシンボル参照の代わりにならず、Mermaidではおおむね25〜30ノードを超えると急激に読みにくくなり、設計を変えない内部変更でも差分が増えます。

## 3. 提案アーキテクチャ

### 3.1 二段階パイプライン（抽出と描画の分離）

Windowsの`headless`ジョブでRustなしの高速検査を保ちつつ、Rust実装に裏付けられた正確さを確保するため、`spec_catalog.py`と同じ二段階の境界を採ります。

```mermaid
flowchart LR
  subgraph sources["Sources of truth"]
    cargo["Cargo.toml manifests<br/>(23 workspace members)"]
    sm_code["State machines and tests<br/>(Rust / TypeScript)"]
    sm_def["Transition specs<br/>(TOML or Rust tables)"]
  end
  subgraph stage1["Stage 1: Extraction and conformance"]
    rust_test["Rust / TS tests<br/>(WRITE=1 updates snapshot,<br/>default asserts match)"]
  end
  subgraph stage2["Stage 2: Deterministic Python stdlib renderer"]
    gen["tools/spec_diagrams.py<br/>(--write / --check)"]
  end
  subgraph outputs["Committed reference pages"]
    dep_md["docs/spec/reference/crate-dependencies.md"]
    sm_md["docs/spec/reference/state-machines.md"]
  end
  subgraph gates["Verification gates"]
    tooling["check --scope tooling<br/>(Linux and Windows, no Rust)"]
    rust_ci["check --scope rust / core-integration"]
    hooks["Optional hk.pkl pre-commit<br/>(read-only check)"]
  end
  cargo --> gen
  sm_code --> rust_test
  sm_def --> rust_test
  rust_test -->|"snapshot JSON"| gen
  sm_def --> gen
  gen --> dep_md
  gen --> sm_md
  dep_md --> tooling
  sm_md --> tooling
  rust_test --> rust_ci
  dep_md --> hooks
  sm_md --> hooks
```

この分離には次の利点があります。

- マニフェストだけで完結する図（`crate-dependencies.md`）には第1段階のスナップショットが要りません。`tools/spec_diagrams.py`が`tools/component_map.py`と同じくPythonの`tomllib`で`Cargo.toml`を直接読むため、RustのないWindows環境を含めて数ミリ秒で`--check`が終わります。別途RustまたはCargoの検査側で`cargo metadata --no-deps --format-version 1 --offline`（Linux環境での計測は約64 ms）と突合すれば、ワークスペース継承や別名依存の見落としも防げます。
- コード検証を伴う図（`state-machines.md`、および選択時の`data-models.md`）は、適合検査とMarkdown描画を分けます。Rustのテストが`core-integration`と`check --scope rust`でスナップショットJSON（または遷移表）を検証し、`tools/spec_diagrams.py --check`が`check --scope tooling`でMarkdownの一致を確かめます。

### 3.2 生成のタイミングと鮮度検査

元の要望には「該当コードのビルドのたびに自動生成して配置する」とあります。これをリポジトリ既存の運用と比べると、次の3案が対比できます（判断は`★1`に残します）。

| 案 | 更新のしかた | 利点 | 欠点 |
|---|---|---|---|
| A. リポジトリへコミット＋`mise`再生成タスク＋CI鮮度検査（推奨） | 開発者が`mise run diagrams`（または`mise run spec`）を実行し、CI（`tooling`・`rust`）が差分を検出。任意で`hk.pkl`のpre-commit検査も併用 | CT-05（`spec_catalog.py`、`component_map.py`、`adr_catalog.py`）と一貫する。GitHubで図とPR差分をそのまま読める。通常の`cargo check`や`git bisect`で作業ツリーを汚さない。RustなしのWindows `headless`でも動く | マニフェストや状態機械を変えたあとに再生成コマンドの実行が要る |
| B. Cargoの`build.rs`やViteビルド内で`docs/spec/reference/`へ自動書き出し | `cargo build`や`vite build`のたびに追跡中のMarkdownを書き換える | 別途コマンドを打たなくてもビルド時に毎回更新される | `build.rs`は`OUT_DIR`内だけへ書くというCargoの原則に反する。読み取り専用の確認や`git bisect`で作業ツリーが汚れ、再ビルドループの恐れがある。CargoビルドがPythonに依存するか、描画処理をRust側へ二重実装することになる |
| C. ビルド時に未追跡の`build/`やCI成果物へだけ出力 | ビルドスクリプトが`build/diagrams/`へ出力し、CI成果物や別サイトへ載せる | Git履歴に生成物の差分が出ない | GitHub上の`docs/spec/reference/`で図を見られず、PRレビューで構造変化の差分を追えない。`docs/spec/README.md`からリンクするとオフラインの`lychee`検査が通らない |

案Aを採る場合でも、`hk.pkl`のpre-commitフックに読み取り専用の`python tools/spec_diagrams.py --check`を足せば、`Cargo.toml`や状態機械定義を変えたコミット時点で即座に更新漏れへ気づけます。`hk.pkl`がすでに持つ「ファイルを書き換えずに検査だけする」方針とも合致します。

### 3.3 Mermaidの規約とアクセシビリティ

新しく生成する図ページは、すべて`tools/component_map.py`が確立した規約にそろえます。

- 先頭の生成注記コメントに、生成スクリプト、正本ファイル、再生成コマンドを明記します（手で編集しない旨を記載）。
- ノード・辺の並び順を決定論的にソートし、改行をLFに統一して無関係な差分を防ぎます。
- Mermaid 11および12での互換性を保つため、破線を持つflowchartに`elk: { lineHops: false }`を付け、サブグラフ見出しを1行に収め、`#amp;`・`#quot;`・`#lt;`・`#gt;`をエスケープし、Mermaidの予約語をノードIDに使わせません。
- すべてのMermaidブロックに`accTitle`と`accDescr`を入れ、スクリーンリーダー、全文検索、テキスト差分レビューのために図と同じ内容のMarkdown表を併記します。
- `tests/devtools/test_component_map.py`と同じ水準で、不正入力、エスケープ、予約語拒否、LF固定、相対リンク先の実在を確かめる単体テストを`tests/devtools/`に置きます。

### 3.4 ファイル配置とコマンド

推奨案（`★1`案A、`★2`案A、`★5`案A）を採った場合の構成は次のとおりです。

- 生成ツールの入口：`tools/spec_diagrams.py`（規模が増える場合は`tools/spec_diagrams/`配下にモジュール分割し、`tools/spec_diagrams.py`をCLI入口とする）。Python 3.11以上の標準ライブラリのみで動作し、`--write`、`--check`、および個別対象の`--only <図の名前>`を備えます。
- 入力データとスナップショット
  - クレート依存図は`Cargo.toml`を直接読み込みます（`★6`で非Cargo補助プログラムや層の上書きを入れる場合だけ小さな補助データを持つ）。
  - ステートマシン図は`★3`の選択に応じて、Rustテストが`VRCT_SPEC_DIAGRAMS_WRITE=1`で書き出す`tools/spec_diagrams.json`、または`tools/state_machines.toml`を読み込みます。
- `docs/spec/reference/`配下の生成ページ
  - `docs/spec/reference/crate-dependencies.md`
  - `docs/spec/reference/state-machines.md`
  - （`★2`で選択した場合のみ）`docs/spec/reference/data-models.md`
- `mise.toml`のタスク
  - `mise run diagrams`で`python tools/spec_diagrams.py --write`（Rustスナップショット方式ならその書き出しテストも含む）を実行します。
  - 必要であれば`mise run spec`の末尾からも呼び出し、1コマンドで`docs/spec/reference/`全体を最新化できるようにします。
- 検査の接続先
  - `tests/devtools/test_spec_diagrams.py`を`python tools/dev.py check --scope tooling`へ組み込みます。
  - Rustの適合テストおよびスナップショット検査を`check --scope rust`と`core-integration`で実行します。
  - 実装時に`docs/spec/README.md`、`docs/spec/contracts.md`（CT-05）、`docs/development.md`、`skills/docs/SKILL.md`を更新します。

## 4. 判断が要ること

次の6点は保守担当者の判断が必要です。これらが決まってから実装へ進みます。

2026-11-29に、6点ともすべて案Aに決まりました。第5章のIssueは、#1517、#1527、#1528、#1531、#1536として起票しました（候補Issue 5は`★2`により外しました）。下の選択肢は提案したときのまま残します。実装との違いは次のとおりです。

- `★3`：定義は、状態機械ごとに1つのTOMLを`tools/state_machines/`に置きました。JSONのスナップショットは書き出さず、適合試験が`toml`クレートでファイルを読みます。
- `★4`：トレイのコンパニオンの六芒星の状態は5つです。`Leaving`は、この提案が4つを挙げたあとの#1500で入りました。
- `★6`：Cargoの外の部品は、クレートの図に線が交差しないよう、`crate-dependencies.md`の中に専用の小さな図を置きました。コードネームのないパッケージへの`tools/component_map.py`の警告は、そのままです（#1391の判断4）。

### ★1 生成のタイミングと生成物の置き方

決めること：生成した図を`docs/spec/reference/`へコミットしてCIで鮮度検査するか、CargoやViteのビルドごとに書き換えるか、未追跡のビルド成果物にとどめるか。

- 案A（推奨）：生成したMarkdownを`docs/spec/reference/`へコミットし、`mise run diagrams`（および`mise run spec`）で再生成し、CI（`tooling`・`rust`）で鮮度を検査します。任意で`hk.pkl`に読み取り専用のpre-commit検査を足します。GitHubでの表示、PR差分レビュー、CT-05との一貫性、Cargoの`OUT_DIR`原則をすべて保てます。
- 案B：Cargoの`build.rs`やViteビルドのフック内で毎回`docs/spec/reference/`を書き換えます。別コマンドは不要になりますが、通常のビルドで追跡ファイルが書き換わり、Cargoビルドスクリプトの原則と衝突します。
- 案C：ビルド時に未追跡の`build/`やCI成果物へだけ出力します。Gitに生成物の差分は出ませんが、GitHub上で図を見られず、`docs/spec/README.md`からのリンクも`lychee`検査を通らなくなります。

### ★2 最初に採用する図の種類

決めること：仕組みの最初の導入でどの種類の図を作るか。

- 案A（推奨）：まず2種類を採用します。Cargoクレート依存図（`crate-dependencies.md`）と厳選したステートマシン図（`state-machines.md`）です。`component-map.md`と手書きの`sequences.md`はそのまま保ち、対象を絞ったクラス図・データモデル図は運用実績を見てから検討します。
- 案B：最初から3種類を採用します。クレート依存図とステートマシン図に加えて、対象を絞ったデータモデルのクラス図（`data-models.md`：`native/core/src/config/typed.rs`の17設定グループと`src-ui/logics/ipc/codecs/`の5件の境界コーデック）も作ります。
- 案C：まず1種類（Cargoクレート依存図`crate-dependencies.md`のみ）で小さく始め、仕組みが定着してからステートマシン図へ広げます。

### ★3 ステートマシン図の源の持ち方

決めること：ステートマシン図の定義をどこに置き、RustおよびTypeScriptの実装との一致をどう確かめるか。

- 案A（推奨）：宣言的な遷移定義と実行可能な適合テストを組み合わせます（実装の近くに置くRustの遷移テーブルをテストからJSONへ書き出す形、または`tools/state_machines.toml`に対して各状態列挙子の実在と遷移経路を単体テストで検証する形）。図の読みやすさと乖離検出の強さを両立できます。
- 案B：独立した宣言的TOML（`tools/state_machines.toml`）に軽量のシンボル存在チェックだけを付けます（列挙子名や定数名の存在だけを確認し、遷移挙動は検証しない）。初期コストは低い反面、ガード条件の変更による乖離を見逃す恐れがあります。
- 案C：RustやTypeScriptのソースコードを静的AST解析（`syn`や`tree-sitter`）で直接抽出します。別定義は不要ですが、Mutex保護された複数フィールドを持つ状態機械（`VoiceRoute`など）で壊れやすく、内部実装の雑音が図に出やすくなります。

### ★4 最初のステートマシン図の対象範囲

決めること：最初の`state-machines.md`にどの状態機械を載せるか。

- 案A（推奨）：重要度と複雑さの高い4つから始めます。同梱サーバーのライフサイクル（`native/speech-server`、`native/llama-server`と共有）、管理対象音声ルートのミュート制御（`native/audio-routing/src/voice_route.rs`）、Talk AIの会話状態機械（`native/talk-ai/src/conversation.rs`）、およびトレイコンパニオンの六芒星状態機械（`src-tauri/src/companion/machine.rs`、#1352の`develop`取り込み後）です。
- 案B：調査で見つかった7つすべてを初回から載せます（上の4つに、リアルタイム音声認識セッション`native/transcription`、モデルダウンロードのジョブ`native/ops`、UI起動フェーズ`src-ui/logics/common/startupPhase.ts`を追加）。
- 案C：純粋に列挙型で表現された2つ（`speech-server::State`と`talk-ai::Phase`）だけで先行検証し、複数フィールド型の状態機械は後続で扱います。

### ★5 新しく生成する図ページの言語形式

決めること：`docs/spec/reference/`に新しく生成する図ページを2か国語にするか、単一言語にするか。

- 案A（推奨）：`component-map.md`と同じく1ファイル2か国語にします（英語版を正本として先に置き、日本語版を後に続け、Mermaid図のラベルは英語、見出し・説明文・テキスト表・`accTitle`/`accDescr`は各言語で出力）。`tools/bilingual_docs.py --check`を`EXEMPT`なしで通ります。
- 案B：`ipc-endpoints.md`、`config-keys.md`、`error-codes.md`と同じく日本語のみにします。テンプレートは単純になりますが、新しいファイルごとに`tools/bilingual_docs.py`の`EXEMPT`へ追加する必要があります。
- 案C：英語のみにします。保守の手間は最小ですが、`ENGLISH_ONLY`または`EXEMPT`への登録が必要になり、`component-map.md`の方針と分かれます。

### ★6 `component-map.md`との役割分担と非Cargo要素の扱い

決めること：`crate-dependencies.md`と`component-map.md`の役割分担、およびCargo外の要素を`crate-dependencies.md`に含めるかどうか。

- 案A（推奨）：`component-map.md`はコードネーム（#689）と外部リポジトリの地図に専念させ、`crate-dependencies.md`を23個のCargoワークスペースパッケージの依存図として別ページに置きます。ビルド境界を明示するため、Linux向けC補助プログラム3つ（`voice-gate`、`source-bridge`、`screen-capture`）と`src-ui`も補助的な節またはノードとして示します。`component_map.py`が出す未登録クレートの警告は、そのまま残すかコードネーム対象クレートへ絞るかを併せて見直します。
- 案B：Cargoクレート依存図を`component-map.md`の第2の図セクションとして統合します。
- 案C：ページは分けつつ、`crate-dependencies.md`は厳密に23個のCargoワークスペースパッケージだけに限定します（C補助プログラムと`src-ui`は`docs/spec/overview.md`の記述に任せます）。

## 5. 実装に向けたIssue分解案

`★1`〜`★6`が決まったら、実装は小さくレビューしやすい単位のIssueとPRに分けます。この段階ではIssueは起票していません（2026-11-29に#1517、#1527、#1528、#1531、#1536として起票しました）。

### 5.1 依存関係

```mermaid
flowchart LR
  I1["Issue 1: Shared generator CLI<br/>and Mermaid rendering helpers"]
  I2["Issue 2: Cargo crate dependency<br/>diagram (crate-dependencies.md)"]
  I3["Issue 3: State machine schema<br/>and conformance tests"]
  I4["Issue 4: State machine diagrams<br/>(state-machines.md)"]
  I5["Issue 5: Scoped data-model<br/>class diagrams (if ★2 = B)"]
  I6["Issue 6: Spec index, mise tasks,<br/>CI and hk hook integration"]
  I1 --> I2
  I1 --> I3
  I3 --> I4
  I1 -.->|"conditional on ★2"| I5
  I2 --> I6
  I4 --> I6
  I5 -.-> I6
```

### 5.2 候補Issue一覧

| 順 | 提案するIssueの題 | 対象範囲と成果物 | 前提 |
|---|---|---|---|
| 1 | `feat(dev): add shared Mermaid diagram generator framework for spec reference` | 共通CLI（`tools/spec_diagrams.py --write/--check`）、Mermaid 11/12向けのエスケープとアクセシビリティ補助、2か国語ページ描画の土台、`tests/devtools/test_spec_diagrams.py`の単体テスト | 判断`★1`、`★5` |
| 2 | `feat(dev): generate Cargo workspace crate dependency diagram in docs/spec/reference/` | ルートの`Cargo.toml`と23メンバーをPythonの`tomllib`で解析し、OS条件付き破線辺を含む層別Mermaid `flowchart TB`と完全な依存表を`docs/spec/reference/crate-dependencies.md`へ生成、`cargo metadata --no-deps --offline`との突合テストを追加 | Issue 1、判断`★6` |
| 3 | `test(core): add state machine transition descriptors and conformance checks` | `★4`で選んだ状態機械の遷移定義と、実コードに対する実行可能な適合テストを追加（`★3`案AでRustスナップショットを採る場合はJSON書き出しも含む） | 判断`★3`、`★4` |
| 4 | `feat(dev): generate state machine diagrams in docs/spec/reference/` | `stateDiagram-v2`と遷移表を`docs/spec/reference/state-machines.md`へ描画し、`tooling`へ鮮度検査を組み込む | Issue 1、Issue 3 |
| 5 | `feat(dev): generate scoped config and IPC data-model diagrams`（条件付き） | 型付き設定17グループ（`native/core/src/config/typed.rs`）とIPC境界コーデック5件（`src-ui/logics/ipc/codecs/`）を抽出し、`docs/spec/reference/data-models.md`へ`classDiagram`を生成 | Issue 1、判断`★2`＝案B |
| 6 | `docs(spec): wire generated diagram tasks, CT-05 contract and documentation` | `mise run diagrams`（選択時は`mise run spec`統合も）と任意の`hk.pkl` pre-commit検査を追加し、`docs/spec/README.md`、`docs/spec/contracts.md`、`docs/development.md`、`skills/docs/SKILL.md`を更新 | Issue 2とIssue 4（採用時はIssue 5も） |
