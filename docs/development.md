# Developing ASTAROT

[日本語版](#astarotの開発日本語版)

The versions of the development tools are pinned in `mise.toml` at the root of the repository. The routine steps are also [mise](https://mise.jdx.dev/) tasks.

```sh
mise install                 # install Node, Rust, Python, uv and Cocogitto at the versions in mise.toml
mise tasks                   # list the tasks
mise run doctor              # show missing tools and dependencies
mise run setup:headless      # install the Python dependencies for the tests that run without models
mise run setup:rust          # fetch locked dependencies for the offline text checks
mise run check               # light checks
```

Each task runs an existing CLI such as `python tools/dev.py`. Before that, mise puts the pinned versions of the tools at the front of PATH. Extra arguments go after the task name (for example `mise run check:voice --dry-run`). You can also call `python tools/dev.py` directly without mise. In that case, you match the versions of the tools on PATH yourself.

`doctor` shows what is missing. `setup` installs the dependencies you name. `check` defaults to `quick`, which runs the tests of the development CLI, Rust text gates and Ruff. Each subcommand's `--help` shows the detailed commands. The development CLI itself runs on nothing but the standard library of Python 3.11 or later.

| Task | What it runs |
| --- | --- |
| `doctor` | `python tools/dev.py doctor` |
| `check`, `check:all` | `python tools/dev.py check` (`quick`), `--scope all` |
| `check:voice`, `check:ui`, `check:rust`, `check:rustdoc`, `check:integration`, `check:workflows`, `check:crates`, `check:links`, `check:hooks` | `python tools/dev.py check --scope <name>` |
| `check:commits`, `check:secrets` | `python tools/dev.py check --scope <name> --base origin/HEAD` |
| `check:vulns` | `python tools/dev.py check --scope vulns` (queries osv.dev) |
| `setup:headless`, `setup:ui`, `setup:browser`, `setup:rust`, `setup:resources`, `setup:integration`, `setup:hooks` | `python tools/dev.py setup --scope <name>` |
| `spec` | Rebuilds the lists in the functional specifications (rewrites the core's list `tools/spec_core_catalog.json` and the core answers `tests/contracts/core_payloads.json`, then runs `python tools/spec_catalog.py --write` and `python tools/spec_diagrams.py --write`) |
| `adr` | Rebuilds the ADR index table (`python tools/adr_catalog.py --write`) |
| `component-map` | Rebuilds the [component map](spec/reference/component-map.md) (`python tools/component_map.py --write`) |
| `diagrams` | Rebuilds the [crate dependencies](spec/reference/crate-dependencies.md) and the [state machines](spec/reference/state-machines.md) (`python tools/spec_diagrams.py --write`) |
| `build:voice-gate`, `build:rvc-worker`, `build:voicevox-worker` | Builds the audio helper programs, the RVC worker and the VOICEVOX worker into `build/` |
| `build:windows`, `build:linux` | `python tools/build_windows.py --package ASTAROT.zip`, `python tools/build_linux.py` |
| `mutation:changed` | `python tools/mutation_changed.py`: mutation testing of only what your branch changed, in Rust ([Mutation testing for changed code](#mutation-testing-for-changed-code)). Not part of the checks |
| `changelog:print` | Shows the changes for the next release without writing them |
| `changelog:notes` | Creates the template of the release notes for a stable release at `docs/release-notes/<version>.md`. Does not overwrite an existing file ([release notes format](release-notes/README.md#starting-from-the-scaffold)) |

The lists in the functional specifications (the endpoints, error codes and setting keys in `docs/spec/reference/`) are generated from the code of the core and the UI. When you change an endpoint, an error code or a setting key, rebuild them with `mise run spec`. `check` also confirms that these lists are up to date. The specifications start at [docs/spec/README.md](spec/README.md).

The index table of the architecture decision records (ADRs) in [docs/adr/README.md](adr/README.md) is generated from the front matter at the top of each ADR. When you add an ADR or change its front matter, rebuild the table with `mise run adr`. Through `tests/devtools/test_adr_catalog.py`, `check` looks for duplicate numbers and checks the fields and their values, the evidence paths, the links and whether the table is out of date.

The [component map](spec/reference/component-map.md) shows the components inside ASTAROT and the repositories kept outside it, by code name, as a Mermaid diagram and tables. It sits in `docs/spec/reference/` with the other generated reference pages, and is generated from `tools/component_map.toml`, the only place where the map's names and roles are edited. After editing that file, rebuild the page with `mise run component-map`. Through `tests/devtools/test_component_map.py`, `check` checks the fields of the data file and whether the page is out of date. The tool also prints a warning, without failing, for each Cargo package in the repository that has no entry in the data file. A new crate then shows up instead of silently missing from the map.

The [crate dependencies](spec/reference/crate-dependencies.md) and the [state machines](spec/reference/state-machines.md) are diagram pages that `tools/spec_diagrams.py` generates into `docs/spec/reference/` ([design](design/reference-diagrams/README.md)). The crate dependencies are read from the Cargo manifests, with the C helper programs outside Cargo in `tools/crate_dependencies.toml`. They list every Cargo package, while the component map gives the code names. The state machines are drawn from the definitions in `tools/state_machines/`, and a test next to each state machine checks its definition against the code ([fields and tests](../tools/state_machines/README.md)): change a definition in the same pull request as the state machine and the test's driver. After changing a manifest, the data file or a definition, rebuild the pages with `mise run diagrams` (`mise run spec` runs it too). Through `tests/devtools/test_spec_diagrams.py`, `check` checks the sources and whether the pages are out of date, and where Cargo is installed it also compares the dependencies the tool reads with `cargo metadata`. The Git hook `spec-diagrams` runs the same check on a commit that changes a source, without writing a page.

Use mise tasks for development. Build the standalone signer from `tools/updater-sign` and sync the version with `python tools/update_version.py`.

npm used to have the same shortcuts, and they disagreed with mise (npm's `check:commits` did not pass `--base`, and the scope checks were named `test:*`). The npm shortcuts were replaced by these mise tasks.

| Former npm script | mise task |
| --- | --- |
| `npm run doctor` | `mise run doctor` |
| `npm run check`, `npm run check:all` | `mise run check`, `mise run check:all` |
| `npm run check:commits` | `mise run check:commits` |
| `npm run test:voice`, `npm run test:ui`, `npm run test:integration` | `mise run check:voice`, `mise run check:ui`, `mise run check:integration` |
| `npm run setup:headless`, `npm run setup:browser` | `mise run setup:headless`, `mise run setup:browser` |

`check:commits` compares against `origin/HEAD` (which points to `origin/main` in a fresh clone; after a default-branch switch, run `git remote set-head origin -a`). When your remote has another name, add `--base` after the task, as in `mise run check:commits --base <remote>/main`, and that one is used. `tests/devtools/test_dev_shortcuts.py` checks that the task names match the scopes and that the repository has no root npm manifest.

## Tools to install

Install mise with [the official instructions](https://mise.jdx.dev/getting-started.html), then run `mise trust` and `mise install` once in the repository. The tools at the versions in `mise.toml` go into mise's own storage. The same tools installed in the OS are left unchanged.

| Tool | Version | Notes |
| --- | --- | --- |
| Node.js | 26.13.1 | npm is the one that comes with Node |
| Rust | 1.100.1 | Installed through rustup (profile minimal, with clippy and rustfmt added). There is no `rust-toolchain.toml` |
| Python | 3.14.10 | Used for the build tools and the tests. `requires-python` in `pyproject.toml` gives the same minor version (3.14). From 0.5.0 the release package contains no Python |
| uv | 0.13.10 | |
| Cocogitto | 7.0.0 | The command is `cog` |
| Biome | 2.6.9 | Lint and formatting of JavaScript tools |
| actionlint | 1.7.12 | Checks how workflows are written |
| shellcheck | 0.11.0 | Checks the shell scripts in workflow `run:` steps (called from actionlint) |
| zizmor | 1.33.1 | Checks workflows for security problems |
| cargo-deny | 0.22.2 | Checks the licenses, banned crates and sources of Rust crates (known vulnerabilities are osv-scanner's) |
| cargo-nextest | 0.9.152 | Runs the Rust tests. The command is `cargo nextest`. It is not in mise's registry, so `[tool_alias]` in `mise.toml` takes it from the GitHub releases |
| cargo-llvm-cov | 0.9.2 | Measures the coverage of the Rust crates. `mise.toml` names it `cargo:cargo-llvm-cov`, and cargo builds it from source ([Rust coverage and mutation testing](#rust-coverage-and-mutation-testing)). The coverage job in CI runs it; `check` does not |
| cargo-mutants | 27.1.0 | Runs mutation testing on the Rust crates. `mise.toml` names it `cargo:cargo-mutants`, and cargo builds it from source. Run by hand and not part of `check` |
| gitleaks | 8.30.1 | Checks the history and the files for keys and tokens |
| osv-scanner | 2.7.1 | Checks the dependencies in the lock files for known vulnerabilities |
| lychee | 0.24.2 | Checks the links in the documents and the guide |
| hk | 2.14.0 | Runs the Git hooks |
| ast-grep | 0.51.3 | Searches and rewrites by syntax. Used for migration work and not part of `check` |
| syft | 1.57.2 | Creates the software bill of materials (SBOM) for a release. Not part of `check` |

`mise.toml` is the source of truth for the versions. The table above is a copy for explanation; if the two disagree, `mise.toml` is right. `mise.lock` records the download URL and SHA-256 of each prebuilt tool for Linux and Windows. Rust comes through rustup. For cargo-llvm-cov and cargo-mutants, the lock file pins the versions and Cargo verifies the crates. To change a version, edit `mise.toml` and rebuild `mise.lock` with `mise lock --platform linux-x64,windows-x64`. CI installs the same versions from these two files (see below). `tests/devtools/test_toolchain_pins.py` checks that the versions are fully pinned, that they match `mise.lock` and that no workflow decides a version outside mise.

Pick the latest version of a tool that has been public for at least 14 days (two weeks). This applies to the tools pinned in `mise.toml` (Biome included) and to development tools installed through npm or other means, both when you add a tool and when you upgrade one. The reason is to stay out of trouble when a fresh release is withdrawn, or hijacked and replaced. The rule was decided on 2026-11-20 in #828 (originally #582) and written here on 2026-11-21 in #832. Dependabot's version update proposals also wait until a release has been public for 14 days (`cooldown` in `.github/dependabot.yml`, decided on 2026-11-21 in #833). Security updates come out without waiting.

There is one exception (decision of 2026-12-09). When the check for known vulnerabilities fails, an update to the version that fixes that advisory does not wait for the 14 days, and it needs no decision of its own.

uv can find a Python installed outside mise first (including one that uv downloaded itself). The tasks that create environments (`setup:*`) set `UV_PYTHON_PREFERENCE=only-system` so that uv uses mise's Python on PATH. uv commands do not name a Python version (no `--python 3.14` or the like). uv picks the Python on PATH that matches `requires-python` in `pyproject.toml`, and `tools/dev.py` reads the version from `mise.toml`. To upgrade Python, edit `mise.toml`, `mise.lock`, `requires-python` in `pyproject.toml` and `uv.lock`. `tests/devtools/test_toolchain_pins.py` also checks that CI, the tasks, the bat files and `tools/dev.py` do not pass a version to uv. `mise.toml` has no uv settings under `[env]`. Values in `[env]` are passed on to every program that mise starts, so only the tasks that create environments set them, each for itself.

The only value in `[env]` is `ORT_DISABLE_TELEMETRY=1`. With nothing set, ONNX Runtime creates a `deviceid` and an event database in `~/.cache/Microsoft/DeveloperTools/.onnxruntime/` when it creates a session, and tries to send usage data to Microsoft. This value can safely pass to every program, so it lives in `[env]`. The child processes of `tools/dev.py`, the translation model export (`tools/translation_onnx/`) and the HuBERT export (`native/rvc-runtime/reference/export_hubert_onnx.py`) also set the same value themselves. When you use ONNX Runtime from another script without going through mise, set `ORT_DISABLE_TELEMETRY=1` first. The ONNX Runtime bundled with the app is turned off by the app itself at startup (`docs/spec/external-interfaces.md`).

`setup` does not run the OS package manager or any global installer. Automatic download of Python itself is also turned off, so without mise you install Python of the same minor version as `mise.toml` (3.14) beforehand. Without mise, follow each tool's official instructions:

| Tool | Official instructions |
| --- | --- |
| Python | [Python downloads](https://www.python.org/downloads/) |
| uv | [uv installation](https://docs.astral.sh/uv/getting-started/installation/) |
| Node.js / npm | [Node.js downloads](https://nodejs.org/en/download) |
| Rust / Cargo | [Rust installation](https://www.rust-lang.org/tools/install) |
| Cocogitto | [Cocogitto installation](https://docs.cocogitto.io/) |
| actionlint | [actionlint installation](https://github.com/rhysd/actionlint/blob/main/docs/install.md) |
| shellcheck | [ShellCheck installing](https://github.com/koalaman/shellcheck#installing) |
| zizmor | [zizmor installation](https://docs.zizmor.sh/installation/) |
| cargo-deny | [cargo-deny](https://embarkstudios.github.io/cargo-deny/) |
| cargo-nextest | [cargo-nextest installation](https://nexte.st/docs/installation/pre-built-binaries/) |
| cargo-llvm-cov | [cargo-llvm-cov installation](https://github.com/taiki-e/cargo-llvm-cov#installation) |
| cargo-mutants | [cargo-mutants installation](https://mutants.rs/installation.html) |
| gitleaks | [gitleaks](https://github.com/gitleaks/gitleaks#installing) |
| osv-scanner | [OSV-Scanner installation](https://google.github.io/osv-scanner/installation/) |
| lychee | [lychee installation](https://github.com/lycheeverse/lychee#installation) |
| hk | [hk getting started](https://hk.jdx.dev/getting_started.html) |
| ast-grep | [ast-grep quick start](https://ast-grep.github.io/guide/quick-start.html) |
| syft | [Syft installation](https://github.com/anchore/syft#installation) |

On Linux the portal tests in `native/platform` start a private bus with `dbus-daemon`. They run without a desktop session or a running portal.

## Preparing dependencies

`setup` takes one scope at a time. These commands use the network, so you can check them first with `--dry-run`. To prepare from the cache alone, add `--offline`.

| Scope | What it does and where it puts things |
| --- | --- |
| `headless` | Syncs only the `voice-test` group of `uv.lock` into `build/dev/headless-venv` |
| `ui` | Fetch locked Cargo dependencies for the workspace |
| `browser` | Syncs the `voice-ui-test` group of `uv.lock` into `build/dev/browser-venv`. Can also add to an existing venv |
| `rust` | Fetch locked Cargo dependencies for the workspace |
| `resources` | Stage available files in `build/_internal` |
| `integration` | Fetch locked Cargo dependencies for the workspace |
| `hooks` | Installs the Git hooks in `hk.pkl` into this clone with `hk install` ([Git hooks](#git-hooks)). No other scope installs them |

Each dedicated venv stores an ownership marker. If an existing directory or symbolic link without the marker is in the same place, `setup` stops and does not delete it. Every Python scope checks, with `tools/check_python_lock.py`, the SHA-256 of every archive in the lock and the full commit SHA of every Git dependency. It then writes a list with hashes and indirect dependencies from `uv.lock` to `build/dev/<scope>-requirements.txt` with `uv export`, and syncs the dedicated venv with `uv pip sync`. uv compares the hashes in the list and stops on a mismatch. It installs wheels only (`--no-build`), as CI does: building a source distribution would run the package's own scripts, so a Python or system that the lock's wheels do not cover stops the setup instead. Git dependencies need no archive hash; they use the pinned commit. When `--python` names an existing venv (`browser` only), the packages are added with `uv pip install -r` and no other package is removed. See [uv's environment selection](https://docs.astral.sh/uv/pip/environments/) and [locking and syncing dependencies](https://docs.astral.sh/uv/pip/compile/).

On Windows too, `headless`, `ui`, `browser`, `rust` and `resources` use the same entry point. The Python backend and the steps that built its environments (`mise run setup:app` and `bat\install.bat`, which created `.venv`, `.venv_cuda` and `.venv_linux`) were removed in 0.6.0 (#285). Only the dependencies of the tools and tests remain in `uv.lock`.

## Choosing what to check

```sh
python tools/dev.py check --scope tooling
python tools/dev.py check --scope text
python tools/dev.py check --scope voice
python tools/dev.py check --scope ui
python tools/dev.py check --scope rust --dry-run
python tools/dev.py check --scope integration
```

| Scope | What it covers |
| --- | --- |
| `tooling` | Tests `tests/devtools` with the standard library's unittest. This includes the [check of the bilingual documents](#checking-bilingual-documents) (`tools/bilingual_docs.py`). Then names, as a warning that does not stop the plan, the ADRs whose implementation was last checked long ago (`python tools/adr_catalog.py --stale`) |
| `text` | Rust text gates and their tests |
| `lint` | Checks `LINT_PATHS` in `tools/dev.py` (`tests/voice`, `tests/devtools` and the audio, distribution and development tools) with Ruff. No automatic fixes. The voice CI runs the same scope |
| `voice` | The contract tests without models, run with `tests/voice/pytest.ini`, and the two standalone tests in `tests/platform` |
| `ui` | Text gates, Biome lint and format |
| `rust` | First run `cargo check` on `native/app`. Test binaries that require features, including the RVC and VOICEVOX workers, separately with those features enabled. Run `cargo nextest run` and library doctests offline for `native/app-identity`, `native/net-transport`, `native/server-runner`, `native/speech-server`, `native/ops`, `native/audio-routing`, `native/adapters`, `native/translation`, `native/transcription`, `native/openvr-client`, `native/onnx-runtime`, `native/vr-overlay`, `native/voice-conversion`, `native/translate-onnx`, `native/tts`, `native/core`, `native/ocr-runtime`, `native/rvc-runtime`, `native/talk-ai`, `native/error-codes`, `native/graph-cli`, `native/model-catalog`, `native/llama-server`, `native/voicevox`, `native/platform`, `native/i18n`, `native/segal-cpui`, `native/ui`, `native/ui-vr`, `native/overlay`, `native/app` |
| `rustdoc` | Check links across the workspace with the transcription test doubles enabled |
| `integration` | CPUI settings through the core (`native/app/tests/settings_pages.rs`) |
| `workflows` | Checks the workflows and our own actions with actionlint (including shellcheck) and zizmor ([repository checks](#repository-checks)) |
| `crates` | Checks the licenses, the banned settings and the sources of the dependencies of the Cargo workspace with cargo-deny ([repository checks](#repository-checks)). Needs `setup --scope rust` first |
| `links` | Checks the links between the repository's Markdown files and the links to headings with lychee. Does not query external sites ([repository checks](#repository-checks)) |
| `refs` | Checks retired names, paths outside links, check scopes and settings keys. In `site/` it checks only retired names and paths |
| `hooks` | Checks the Git hook settings (`hk.pkl`) with `hk validate` ([Git hooks](#git-hooks)) |
| `quick` | `tooling`, `text`, `lint`. The default |
| `all` | The light checks plus UI, voice, Rust, rustdoc, integration, workflow, crate, link and hook checks (`GROUPS["all"]` in `tools/dev.py`). It takes a long time, so run it explicitly when integrating |
| `commits` | Checks the format of the new commits from `--base` to HEAD |
| `secrets` | Checks the new commits from `--base` to HEAD for keys and tokens with gitleaks ([repository checks](#repository-checks)) |
| `vulns` | Checks the dependencies in the lock files for known vulnerabilities with osv-scanner. It queries osv.dev, so it is not part of `all`. With `--base`, a finding fails it only if a lock file, a dependency manifest or `osv-scanner.toml` changed since then, and is a warning otherwise ([repository checks](#repository-checks)) |

For Python, the dedicated venv comes first, then an existing `.venv`. With `--python`, that executable is used. Running `all` without the dedicated venv does not silently skip missing dependencies. You can check first with `doctor --scope all`.

`doctor` and `check` do not fetch dependency packages or models, and do not start the app, the microphone, speech output or GPU inference. In child processes they remove the environment variables that start with `ASTAROT_` and `VRCT_`, extra pytest arguments and the automatic loading of external plugins, and they put Hugging Face offline. They also remove the variables that point Git at another repository (`GIT_DIR`, `GIT_WORK_TREE` and the like), so that Git always reads the checkout being checked. These settings keep tests from starting by mistake; they are not a network sandbox that contains arbitrary test code. The HTTP/UDP contract tests use temporary local ports. In a sandbox that forbids networking, those tests fail.

The run stops at the first failure. The exit codes are:

| Code | Meaning |
| --- | --- |
| `0` | The selected checks succeeded. With `--dry-run`, only that the plan was shown |
| `1` | A check or install command that ran failed. The child command's exit status is shown too |
| `2` | A problem with the arguments, a missing prerequisite, an ownership marker, the Git base or the like |
| `130` | Interrupted with Ctrl+C |

For machine processing, use `python tools/dev.py doctor --scope voice --json`. In an environment that is not set up, it returns `ok: false` and what to do.

### The Cargo workspace

The crates in `native/` and the text checks in `tools/text-gates` are the members of one Cargo workspace, the root `Cargo.toml` (#1353). They share one `Cargo.lock` and build into `target/` at the root. A dependency that two or more members use is declared once, with an exact version, in `[workspace.dependencies]`. Each member names it with `workspace = true` and adds the features it needs. `tests/devtools/test_cargo_workspace.py` checks this.

- Build and test one crate at a time, by its manifest or its package: `cargo nextest run --manifest-path native/core/Cargo.toml` or `cargo nextest run -p astarot-core`. Cargo then turns on only the features that the crate and its dependencies ask for, as `check --scope rust` and CI do. cargo-nextest runs each test in a process of its own, as `check --scope rust` does for every crate and CI does for `native/core`. CI runs the other crates with `cargo test`, which runs the tests of one test binary in one process, so a failure that comes from state those tests share shows up only that way. cargo-nextest runs no doctests. For a crate with a library (`src/lib.rs`), `cargo test --doc` with the same `--manifest-path` or `-p` runs them; without one, it tests the root's `default-members` instead. `--workspace` turns on the features of every member together. `ort`, for one, then gets both the ONNX Runtime that the crates' own tests link and the loading at run time that the app uses.
- `cargo build` and `cargo run` at the root build the CPUI app (`native/app`, selected by `default-members`).
- Cargo reads profiles only at the root. The crates whose tests ran optimized keep that through `[profile.dev.package.<package>]`, and the RVC worker is built with the `release-lto` profile (thin LTO, `tools/build_rvc_worker.py`). The app keeps Cargo's `release` profile.
- The `dev` profile (which `test` inherits) sets `debug = "line-tables-only"` for workspace crates and `debug = false` for external dependencies (#1849). This keeps file names and line numbers in `RUST_BACKTRACE=1` while trimming debug sections in test binaries and CI caches. Local variables are omitted from debug info; build with `CARGO_PROFILE_DEV_DEBUG=2` when you need to inspect them in workspace crates in a debugger (external dependencies still keep `debug = false`, so also pass `--config 'profile.dev.package."*".debug=2'` if you need debug info in them).
- cargo-nextest reads its settings only from `.config/nextest.toml` at the root.
- `native/test-fakes` holds the stand-ins that the tests of more than one crate share: outputs and a microphone in memory, downloads served from memory, small archives, and the sources of the stand-in workers in `tests/fixture/`. A crate whose tests start a stand-in worker builds the file as a `[[bin]]` of its own, because its tests find only its own binaries. The crate has no tests of its own, so it is not in `NATIVE_CRATES`. The tests of `native/core` and `native/voice-conversion` build it.

## Editing delivery plans offline

The experimental developer tool `astarot-graph` edits saved copies without starting ASTAROT. Packages omit it. The JSON interface may change. Run this example in a fresh shell on Linux. It creates two copies in a temporary directory and leaves both stopped.

```sh
(
set -e
cargo build --locked -p astarot-graph
ASTAROT_CONFIG_DIR=$(mktemp -d) || exit 1
[ -n "$ASTAROT_CONFIG_DIR" ] || exit 1
export ASTAROT_CONFIG_DIR
target/debug/astarot-graph plan save default --name Demo
target/debug/astarot-graph graph add 1 file.srt --set source=chat
target/debug/astarot-graph graph set 1 translate.tab=2 route.mic_chatbox.translate=false
target/debug/astarot-graph graph json 1 | target/debug/astarot-graph graph validate -
target/debug/astarot-graph plan save 1 --preset "$ASTAROT_CONFIG_DIR/demo.json"
target/debug/astarot-graph plan apply --preset "$ASTAROT_CONFIG_DIR/demo.json"
)
```

Use `--config-dir DIR` to override `ASTAROT_CONFIG_DIR`, then `VRCT_CONFIG_DIR`. With neither variable set, the tool looks beside its executable. Run `--help` for the command list. Use `--dry-run` to preview a change and `--expected-rev N` to reject a stale edit. If ASTAROT is running, reopen the list after saving. To apply the copy, the translation engine on its selected tab must match the engine on the same tab in the app.

If an ID and a name refer to different plans, use `id:2` or `name:2`. Use `id:0` for the default plan and `name:default` for a copy named `default`. The command `plan validate demo.json` looks for a saved plan first. Use `plan validate file:demo.json` to check the file even when a plan has that name.

With `--json`, read the result from stdout and keep stderr for advice. Exit code 0 means success, 2 means incorrect arguments and 3 means a missing or invalid plan or input. Code 4 means a conflict. Run `plan list` again before retrying an edit, or choose a new filename if the preset already exists. Code 5 means live mode is unavailable. Code 6 means the settings lock timed out or a file operation failed.

On Linux, if the destination moves after publication, the export still exits with 0. Check `warning.code` for `PresetPublished` and `warning.path` for the verified path. If the path is `null`, locate the file before exporting again. Without `--json`, the warning goes to stderr.

## Repository checks

Apart from the tests of the product code, some scopes check the repository itself. Every tool they use has its version pinned in `mise.toml`. Locally, install the tools with `mise install` before you run these scopes. If a tool is missing, `check` points to `mise install` and stops. In CI, one job in `repo-checks.yml` runs them, one step per scope. The later steps run even if an earlier step fails. The job also runs on the default branch (`main`) every day at 21:37 UTC (06:37 JST), so that an advisory published since the last push shows there.

| Scope | Tool | What it checks | Where exceptions go |
| --- | --- | --- | --- |
| `workflows` | actionlint, shellcheck, zizmor | How workflows are written, their expressions and types (actionlint). The shell scripts in `run:` (shellcheck, called by actionlint). Security problems in the workflows, our own actions and `dependabot.yml` (zizmor) | `.github/zizmor.yml`, or `# zizmor: ignore[<audit>] <reason>` on the line |
| `links` | lychee | Links between Markdown files outside `site/`, and links to headings (`#...`). Does not query external sites | `lychee.toml` |
| `refs` | `python -m tools.ref_gate.check` | Fails when the count for a reference and rule in one document exceeds the count in `tools/ref_gate/baseline.json`. For pull requests and merge groups, CI also checks the same documents against the target commit's baseline and exceptions when available. After fixing references, run the tool with `--update-baseline` and review the diff for additions | `tools/ref_gate/exceptions.yml` (give a reason for each entry) |
| `hooks` | hk | How the Git hook settings (`hk.pkl`) are written. That the version of the hk settings package that `hk.pkl` reads matches the hk version in `mise.toml` (`tests/devtools/test_toolchain_pins.py`) | None |
| `secrets` | gitleaks | Keys and tokens in the new commits from `--base` to HEAD. Found values are not printed (`--redact`) | `.gitleaks.toml` (rules), `.gitleaksignore` (fingerprints of past commits) |
| `vulns` | osv-scanner | Known vulnerabilities (osv.dev) in the dependencies in `uv.lock`, `package-lock.json` (`site/` and `site/motion/`) and the root and signer `Cargo.lock` files | `osv-scanner.toml` (exceptions, each with a reason and a review date) |
| `crates` | cargo-deny | For the Cargo workspace, every member at once: the licenses of the dependencies, their sources (crates.io and the allowed git repositories) and dependencies given without a version. Only the dependencies built for the two systems the app ships for (Windows and Linux on x64) are checked. A license, exception or source in `deny.toml` that no member uses fails the check too | `deny.toml` |

- actionlint checks `run:` scripts with the shellcheck pinned in `mise.toml` (0.11.0) (decided on 2026-11-21 in decision 3 of #833). What shellcheck finds differs between versions, so `doctor` accepts only the pinned version of shellcheck. The pyflakes check is turned off (there are no `shell: python` steps for pyflakes to read).
- With `GH_TOKEN` set, zizmor also runs the audits that query GitHub (whether a pinned commit really belongs to that action, and whether a version has known vulnerabilities). CI passes the workflow token (read-only). Locally, without `GH_TOKEN`, those audits are skipped.
- Every exception you add needs a reason.
- The licenses in `deny.toml` follow [the license register](internals/licensing.md). Permissive licenses (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 and others) are allowed for any crate; MPL-2.0 and CDLA-Permissive-2.0 are allowed only for the crates checked in the register. If a new dependency stops the check, record it in the register first, then add it to `deny.toml`. cargo-deny is not used for known vulnerabilities.
- For gitleaks, the 56 findings from the scan of the whole history (4,806 commits) on 2026-11-21 are excluded, split into rules (hashes in measurement results, WebSocket values in tests and encrypted keys) and a list of fingerprints of past commits. None of them were secrets. In CI, gitleaks reads only the commits that the pull request, push or merge queue added.
- osv-scanner does not read `tools/translation_onnx/requirements.txt`, because it cannot resolve torch's local version (`+cpu`); nothing from that file goes into the release package. An advisory that is not listed in `osv-scanner.toml` also fails the `vulns` step in CI (decided on 2026-11-21 in #835; for pull requests, see the next item). An advisory that cannot be fixed yet becomes an exception in `osv-scanner.toml`, with a reason and a review date (`ignoreUntil`). After that date the exception expires and the check fails, so either fix the problem or extend the exception with the reason it still cannot be fixed and a new date. As of 2026-11-21 there were 9 exceptions, and an update within the same major version fixes none of them (unmaintained crates, and `glib` 0.18 for GTK 3).
- Where the `vulns` step fails was decided on 2026-12-02. Pushes to main, the daily run and a run by hand check every lock file and fail on an advisory. A pull request fails only if it changes a lock file, a dependency manifest (`Cargo.toml`, `package.json` or `pyproject.toml`, wherever it is) or `osv-scanner.toml` since its base. On other pull requests an advisory shows as a warning and the step passes, because the pull request did not bring it in. CI passes the pull request's base with `--base`, and `check --scope vulns --base origin/main` decides the same way locally. When main or the daily run fails on an advisory, an agent or a maintainer opens a pull request that fixes it ([the ci-triage skill](../skills/ci-triage/SKILL.md)).
- lychee does not read `site/`. The guide's pages link to each other by route (such as `requirements`), not by file, and the check after the site build (`tools/check_site_anchors.mjs`) covers those links. When you delete a file that other files link to, replace the links in dated records with GitHub links pinned to a commit from before the deletion.
- In CI, only `crates` runs in a separate workflow, `rust-crates.yml`. It needs every dependency fetched, so it runs only for pull requests that change `Cargo.toml`, `Cargo.lock`, `deny.toml` or similar files, and for pushes to main.

## GitHub Actions workflows

The workflows are in `.github/workflows/`. The audit of 2026-11-29 (`docs/ci/workflow-audit-2026-11-29.md`, #1541) lists them, the chains between them and what depends on their names. These rules come from its decisions.

- A workflow's `name:` takes the form "<group>: <what>", without "ASTAROT", and the part after the colon starts in lower case unless it is a name. The groups are CI (the checks of a change), Release (the candidates, the draft, the back merge and the update channel), Publish (the badges, Bencher, Scorecard and the user guide) and Report (scheduled summaries). GitHub lists the workflows by name, so each group stands together in the Actions tab.
- `workflow_run` follows a workflow by its name. When you rename a workflow, rename it in its followers in the same pull request; `tests/voice/test_security_regressions.py` fails otherwise.
- The file names stay as they are. The README badges, the provenance check of `tools/prepare_release.py` and `tools/release_automation.py` name the files, and a renamed file starts a new history in the Actions tab.
- The rulesets require checks by job name, with the matrix value when there is one (`headless (ubuntu-latest)`). Rename such a job only together with the ruleset. `commit-conventions` is a job of `repo-checks.yml`, which checks the repository itself.
- The jobs that run in a matrix on both systems use `ubuntu-latest` and `windows-latest`, and the names of their checks contain these labels. The other Linux jobs name a fixed version (`ubuntu-24.04`), so that the Linux candidate and the tools do not change when GitHub moves its default. Scorecard uses `ubuntu-latest`, because its API accepts only the labels in its list. `pipeline-latency.yml` and `bencher-measures.yml` only send to Bencher, and may use either.
- The caches are saved on the default branch (`main`) only (`save-if` of `Swatinem/rust-cache`, `cache_save` of `jdx/mise-action`), and pull requests read them. A manual run of `build-linux.yml` or `release.yml` builds a release candidate and restores no cache. `tests/voice/test_security_regressions.py` checks both rules.

## Native UI tests

### Native screens through the core

Run `cargo test --locked -p astarot-app --test settings_pages` for the CPUI settings screens. These tests run in the Rust checks. They start the core with temporary settings and stand-ins for devices and services. CT-42 sends two changes to the same endpoint from separate language panels and checks the refusal and the fresh values. CT-43 operates the window name field off screen and checks what survives a page change and a restart.

The other tests in `native/app/tests/` cover the first run, messages, Stop and Mute, model consent and Talk AI settings.

### Rust coverage and mutation testing

Rust coverage is measured with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) and mutation testing with [cargo-mutants](https://mutants.rs/). Both have their versions pinned in `mise.toml` (`cargo:cargo-llvm-cov`, `cargo:cargo-mutants`; cargo builds them from source, so the first install takes a few minutes). As decided in [Issue #550](https://github.com/kein5/astarot/issues/550) and #871, they are used as follows.

- For coverage, the `rust-coverage` job in `voice-tests.yml` in CI measures the figures per crate for every pull request and every push to main, and shows them as a table in the job summary (Summary). There is no threshold, and CI does not fail when the figures drop. You can measure locally with the same tool (`tools/rust_coverage.py`).
- Mutation testing does not run in CI; you run it by hand. When to run it is in "When to run mutation testing" below.

```sh
mise install cargo:cargo-llvm-cov cargo:cargo-mutants
rustup component add llvm-tools --toolchain 1.100.1

# coverage (every crate, or narrow with --crate; the same table as the CI job)
python tools/rust_coverage.py
python tools/rust_coverage.py --crate native/ops
python tools/rust_coverage.py --check-ledger   # only the ledger of lines no test runs, against the sources
cargo llvm-cov --locked --manifest-path native/ops/Cargo.toml --summary-only
cargo llvm-cov report --manifest-path native/ops/Cargo.toml --show-missing-lines   # lines the previous run did not reach

# mutation testing (narrow to files; paths are from the Cargo workspace root)
cd native/ops && cargo mutants -j 4 --cargo-arg=--locked --output . -f native/ops/src/downloads/catalog.rs
cd native/core && PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants --in-place --cargo-arg=--locked --output . -f native/core/src/voice_settings.rs -- --lib
```

- Coverage is measured per crate, with that crate's own tests only. The crates share one workspace, but `cargo llvm-cov` with a crate's manifest reports only that crate's files. Code reached from the core's integration tests does not count in that crate's figure, and neither do the tests that need a real PipeWire (`--ignored`). So that coverage can be measured even when tests fail, `tools/rust_coverage.py` passes `--ignore-run-fail` and lists the failing crates in the table.
- `tools/rust_coverage.py` runs a crate's tests and its report as two steps (`cargo llvm-cov --no-report`, then `cargo llvm-cov report`). In between, llvm-profdata reads each profile (`*.profraw`). A profile it cannot read, such as one from a child process that was stopped while it wrote its profile, would stop the merge for the whole crate. So it is left out, and the Note column says how many were left out. A crate is listed as not measured only when none of its profiles can be read.
- Lines that no test runs on purpose (unreachable lines, guards against input the callers never pass, and lines that need a downloaded model or the ONNX Runtime library) are listed in `tools/rust_coverage_exclusions.toml`, each with the reason and a fingerprint of the lines' text. The main table still counts them, and the README badge uses its total. A second table, "Without the ledger's lines", gives the line figures without them. They are counted as llvm-cov counts lines: a line with a closure on it counts once for each function, so the number left out is larger than the number of those lines in LCOV. Lines of the kind `not-found` are left out of that figure too, but counted in a column of their own, because a search that did not reach them does not prove that no input does (decision of 2026-12-02).
- The ledger may name any crate of the workspace (`CARGO_MEMBERS` in `tools/dev.py`), not only the ones CI measures.
- When a change moves the lines of an entry or changes their text, the entry no longer matches the source. Its lines count again, and `python tools/rust_coverage.py --check-ledger` warns and names the entry, with the new lines when the same text has only moved. The developer CLI tests (`check --scope tooling`) run this check: a stale entry only warns, and an entry of the wrong form fails. Bring the entry up to date in the same change. For a new entry, leave out `fingerprint`, and the check prints the value to write.
- cargo-mutants does nothing unless all tests pass without mutations.
- Because the crates share one Cargo workspace, cargo-mutants matches `-f` and `examine_globs` against paths from the workspace root (for example `native/ops/src/downloads/catalog.rs`). Passing a crate-relative path such as `-f src/downloads/catalog.rs` matches nothing and exits with code 0 ("Found 0 mutants"). A crate-local `.cargo/mutants.toml` is also read only when passed with `--config .cargo/mutants.toml`, and without `--output .` cargo-mutants writes `mutants.out/` at the workspace root instead of the crate's folder (rotating `mutants.out.old/` and dropping earlier crate results on subsequent runs).
- By default, cargo-mutants copies the crate to a temporary folder and mutates the copy. In `native/core`, the relative paths to sibling crates differ between the normal dependencies and the test dependencies, so the copy does not build. It is therefore run with `--in-place` (mutating in place, one mutant at a time). Do not edit that crate's files while it runs.
- proptest writes failing inputs to `proptest-regressions/` and tries them first in the next run. Inputs that failed against mutated code are not worth keeping, so mutation testing runs with `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1`.
- When you run in parallel with `-j`, do not set `CARGO_TARGET_DIR`. cargo-mutants copies the crate for each parallel job and builds in the copy's target. With `CARGO_TARGET_DIR` set, the parallel jobs share one target and may run the tests on the build of a different mutant (on 2026-11-23, one run recorded the failure of a different mutant as "caught"). For `native/core`, which runs one mutant at a time with `--in-place`, you can leave it set. `mise run mutation:changed` removes `CARGO_TARGET_DIR` from what it passes on for parallel runs.
- Target pure logic, and leave out modules whose tests depend on time or waiting (their results vary from mutant to mutant). With `-- --lib`, only the unit tests run. Mutations that only the integration tests check go undetected, so when you report results, also state which tests ran.
- Results are in `mutants.out/`: `caught.txt` (detected), `missed.txt` (undetected), `timeout.txt` and `unviable.txt` (mutations that do not build; not in the denominator). Read the code for each undetected mutant and decide whether a test is missing or the mutant is equivalent, that is, no input changes the result.
- The boundaries of pure functions can be checked with property-based tests ([proptest](https://proptest-rs.github.io/proptest/)). Its version is pinned once in the root `Cargo.toml`, and a crate adds it to its test dependencies with `proptest = { workspace = true, features = ["std"] }`. Write properties that hold for any input, such as normalizing a normalized result again changes nothing, or saving and reading back gives the same value. Give each property a comment that says why it holds for any input. Keep proptest's default number of cases, so that the tests stay quick in CI; to try more inputs locally, set `PROPTEST_CASES`.

### Mutation testing for changed code

`mise run mutation:changed` runs cargo-mutants on changed Rust code.

```sh
mise run mutation:changed                                 # changes since the fork point from origin/HEAD (origin/main)
mise run mutation:changed -- --base astarot/main          # when you fetch main from a remote with another name
mise run mutation:changed -- --dry-run                    # only show what would run
```

- The changes are the diff from the fork point of `--base` and HEAD to the working tree. Uncommitted changes are included. New files count once you `git add` them.
- For Rust, cargo-mutants' `--in-diff` runs only the mutations inside the diff, for each crate in `NATIVE_CRATES` in `tools/dev.py` whose `src/` changed. As in the section above, `native/core` runs with `--in-place` and only its unit tests (`-- --lib`).
- Survived mutants do not make the run fail. Read each one and decide whether a test is missing or the mutant is equivalent. The run fails only when a tool could not run (for example, when tests fail without mutations).

### When to run mutation testing

Phase 3 of [Issue #550](https://github.com/kein5/astarot/issues/550) decided the following (2026-11-23, decision in PR #975). Mutation testing does not run in CI.

- For a pull request that changes the `src/` of a Rust crate, running `mise run mutation:changed` is recommended. It is not required. If you run it, write the numbers of Survived and NoCoverage mutants, and whether you read each one, in the "Verification" section of the pull request description (the pull-request skill). A pull request that does not run it does not have to say why (decision of 2026-12-09).
- Before a stable release, run all of the main Rust crates (the list below) (the release skill). Do not run it for betas.
  - Rust: run the whole list of main crates at each milestone (2026-11-23, decision in PR #982). The list is the pure logic, independent of time and waiting, that #871 and `native/translation/.cargo/mutants.toml` have targeted. To change the list, edit this table.

    | Crate | Targets | Tests run | Command (in the crate's folder) |
    |---|---|---|---|
    | `native/ops` | `catalog.rs`, `speechcpp.rs`, `translation_catalog.rs`, `verification.rs` and `user_models.rs` in `src/downloads/` | All | `cargo mutants -j 4 --cargo-arg=--locked --output . -f native/ops/src/downloads/catalog.rs -f native/ops/src/downloads/speechcpp.rs -f native/ops/src/downloads/translation_catalog.rs -f native/ops/src/downloads/verification.rs -f native/ops/src/downloads/user_models.rs` |
    | `native/core` | `src/voice_settings.rs`, `src/languages.rs` | Unit only | `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants --in-place --cargo-arg=--locked --output . -f native/core/src/voice_settings.rs -f native/core/src/languages.rs -- --lib` |
    | `native/tts` | `src/onset.rs` | Unit only | `cargo mutants -j 4 --cargo-arg=--locked --output . -f native/tts/src/onset.rs -- --lib` |
    | `native/transcription` | `src/diagnostics.rs` | Unit only | `cargo mutants -j 4 --cargo-arg=--locked --output . -f native/transcription/src/diagnostics.rs -- --lib` |
    | `native/translation` | `hepburn.rs` and `mod.rs` in `src/transliteration/` (`.cargo/mutants.toml`, which leaves out ten mutants that grow memory without bound) | All | `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants -j 3 --cargo-arg=--locked --output . --config .cargo/mutants.toml` |
    | `native/net-transport` | `src/url.rs`, `src/proxy.rs` (`--exclude-re` leaves out the two mutants of `percent_decoded` that grow memory without bound) | Unit only | `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants -j 2 --cargo-arg=--locked --output . -f native/net-transport/src/url.rs -f native/net-transport/src/proxy.rs --exclude-re 'replace \+= with \*= in percent_decoded' -- --lib` |
- Keep the results of full runs in issues. For now, comment on #550; after #550 is closed, open a record issue for each milestone. Do not put the results in the repository's documents. The figures depend on the measurement conditions (version, parallelism, hardware), and a document makes them easy to read as a guarantee. A report gives the target range and the conditions, and does not present the score as a guarantee of quality.

## Checking UI text and translations

Edit `locales/en.yml` and `locales/ja.yml` together. The build of `native/i18n` converts the YAML to Fluent. Run `cargo run --locked -p text-gates -- i18n` for missing keys, empty values, interpolation variables and untranslated Rust strings. Record the reason for each intentional exception in the gate's exception list. Linux CI checks translations against the Segal revision pinned in Cargo.toml. The four old frontend checks run only on test fixtures.

## Checking prose (docs/writing)

The rules for prose are set in [the Japanese writing guideline](writing/japanese-guideline.md) and [the English writing guideline](writing/english-guideline.md). `tools/text-gates/src/writing.rs` checks the rules among them that a pattern can catch. It is part of `check --scope text`, and it runs in `check` (the light checks) and in CI as well. It shows each finding with the file, the line and the rule, marked `error` or `warning`. Only an error fails the check. A warning leaves the exit code at 0, and CI shows it as a GitHub annotation.

```sh
cargo run --locked -p text-gates -- writing                      # check only
cargo run --locked -p text-gates -- writing --inventory          # count the findings by rule and by place
cargo run --locked -p text-gates -- writing --update-baseline    # rewrite the baseline after fixing violations
cargo run --locked -p text-gates -- writing --file <file>        # check text outside the repository, such as a PR description or a report (--user reads it as user-facing text)
```

- It reads the Markdown that git tracks, the manual's `.mdx` files and the text in `locales/*.yml`. It does not read code blocks, inline code, URLs, link targets, HTML or quotes (lines that start with `>`). Generated files and files brought in from elsewhere are left out through `tools/writing_gate/exceptions.yml`. Code comments fall under the guidelines, but the gate does not read them for now (decision of 2026-11-23).
- The rules are in `tools/text-gates/src/rules.rs`, and each one notes the guideline section it comes from. The Japanese rules apply to lines that contain kana, and the English rules to lines written only in Latin script. The rules for user-facing text apply to `site/`, `docs/readmes/`, the release notes and `locales/`.
- A heading that gives both languages puts English first ("Summary / 概要"; decision of 2026-11-23).
- The release notes (`docs/release-notes/<version>.md`, not its README) are also checked for line breaks, and in Japanese sections (the notes up to 0.6.0; from 0.7.0 the notes are in English only) for commas (`tools/text-gates/src/writing.rs`, decided on 2026-11-25 in PR #1157). A Japanese sentence with four or more 「、」 outside brackets, and a comma that only makes a pause after a short noun topic at the start of a sentence (「Windowsでは、」), are flagged; a comma after a condition or a purpose is not. A paragraph must be one line, blocks are separated by one blank line, a heading has a blank line before and after it, and no line ends in spaces or in 「：」. A beta's notes are not in the repository: copy them under `docs/release-notes/` for the check (`--file docs/release-notes/<file> --user`) and delete the copy afterwards.
- Where a document lists forms to avoid as bad examples, exclude those places with markers. A reason is required.

  ```md
  <!-- writing-exempt-start: lists forms to avoid as bad examples -->
  ...
  <!-- writing-exempt-end -->
  | サーバ | サーバー | <!-- writing-exempt: bad example -->
  ```

  A marker at the end of a line excludes that line; a marker on a line of its own excludes the next line.

- Errors and warnings (decision of 2026-12-02):
  - Errors: the form of an exemption (an entry of `exceptions.yml` without a path or a reason, a `writing-exempt` marker without a reason, a `writing-exempt-start` without its `writing-exempt-end`) and a new finding of the release notes' line breaks (`release-notes-breaks`). A broken exemption breaks the record of what the check leaves out, and a broken line can break the shape of the notes where they are pasted.
  - Warnings: a new finding of every other rule (orthography, terms and style, the release notes' commas included), and a count that went below the baseline. Fix what they point to in the text you write and in the documents you touch.
- The violations that existed when the check started are recorded in `tools/writing_gate/baseline.json` as counts per file, rule and word. A finding within those counts is not shown. When a count goes down, the check warns until the baseline is rewritten with `--update-baseline`. Rewrite it in the pull request that fixed the violations, or in a rewrite at a fixed interval that collects them (decision of 2026-12-02). `--update-baseline` puts every finding of that moment into the baseline, new warnings included, and lists the ones beyond the old baseline. Read that list and the diff of `baseline.json` before you commit it.
- Existing violations are fixed when you touch the document. `--file <document>` lists all of them, the ones in the baseline included (add `--user` for user-facing text). The plan of 2026-11-23 to fix them area by area, one pull request per area, was withdrawn on 2026-12-02.
- The rules that need a person's judgment are not checked: the role of the document, whether the conclusion comes first, the direction of the argument, whether revision changed the meaning, and the like. Check them with the final section of each guideline ("書いたあとの確認" in the Japanese one, "Checklist" in the English one), and write in the "Verification" section of the pull request description that you went through them and what came out (the pull-request skill).

## Checking bilingual documents

The English version of each document that people read is authoritative, and the Japanese version is made from it ([AGENTS.md, "English and Japanese"](../AGENTS.md#english-and-japanese)). `AGENTS.md`, the skills and `docs/agent-tools.md`, which only agents read, are in English only. The `jp-writing` skill alone has its title and its body in Japanese, and its description is in English, as every skill's is (decisions of 2026-12-09). `tools/bilingual_docs.py` checks the part of this rule that a machine can check: the structure. It runs in `check --scope tooling` through `tests/devtools/test_bilingual_docs.py`, so the light checks and CI run it too. On failure it shows the file, the line and what differs.

```sh
python tools/bilingual_docs.py --check
```

- It reads the root `*.md` and the Markdown in `docs/` and `skills/`. Each bilingual file has the English version, a `---` line and the Japanese version under `# <title>（日本語版）`, in that order, and a link from under the English title to the Japanese title.
- Below the two titles, the headings pair off one to one in the same order. Each pair has the same level, the same section number when the English heading starts with one, the same inline code and the same emoji. The English headings contain no kana.
- `AGENTS.md`, the skills and `docs/agent-tools.md` are not compared with anything (`AGENT_ONLY`, as path patterns). The check fails when one of them carries a Japanese version (a title ending in `（日本語版）`) or a heading in Japanese. The `jp-writing` skill is listed apart (`JAPANESE_ONLY`): its title does not end in `（日本語版）`, and its body is in Japanese. For every skill, the `jp-writing` skill included, the description in the front matter is not empty, is in English and stays within 1,024 characters. Unless it is quoted or a block (`>` or `|` and the indented lines after it), it holds no `: ` or ` #` and does not start with one of YAML's indicators (`[`, `]`, `{`, `}`, `,`, `#`, `&`, `*`, `!`, `%`, `@`, a backquote, a `|` or `>` that opens no block, or `-`, `?` or `:` before a space); a description that opens with a quote closes it at the end of the value. The check reads the value whole, over the lines it runs over, whether it is quoted, plain or a block, and whether it starts on the `description:` line or on the line after it. It does not parse the front matter as YAML, so other mistakes in it pass (a line indented with a tab is one), and it is stricter than YAML in places (a comment after the value, which YAML drops, fails it). The check tells Japanese by its kana (hiragana and katakana) alone, so a heading or a description written in kanji only, such as `## 設定`, passes it. It does not read the body text of these files either, so a paragraph in the other language passes it. Review covers the headings, the descriptions, the body text and the rest of the front matter.
- It cannot check whether the two versions say the same thing. A pattern cannot tell whether two sentences in different languages mean the same, so the check stops at the structure. The rule (change the English first, and the Japanese in the same pull request) and review cover the meaning. Read the two versions side by side before you open a pull request.
- The files outside the common form are listed in the tool with their reasons: legal texts and the code of conduct (`EXEMPT`), `CHANGELOG.md`, which is in English only, and the release notes, which are in English only from 0.7.0 and whose Japanese versions up to 0.6.0 are not checked (`ENGLISH_ONLY`, as path patterns; decision of 2026-11-29), the community files whose Japanese version sits one level down (`SHIFTED`), `README.md` and its Japanese version in `docs/readmes/` (`PAIRS`) and any section that exists only in Japanese until its English version is written (`JAPANESE_ONLY_SECTIONS`). When the file behind an entry changes, as when such a section gets its English version, the check fails until the entry is removed. A pattern in `ENGLISH_ONLY` or `AGENT_ONLY` that matches no file fails too.
- The UI text in `locales/` has its own check ([Checking UI text and translations](#checking-ui-text-and-translations)).

## Testing VR handling without VR hardware

From 0.5.0, the Rust core handles the VR overlays (`native/vr-overlay`, `native/openvr-client`). The core's tests use a fake SteamVR (`runtime::fake::FakeVr` in `native/vr-overlay`). It holds controller poses and buttons, and answers where the laser hits from the positions of the overlays that have been placed. The tests are `native/vr-overlay/tests/interaction.rs` and `native/core/tests/vr_overlay.rs`, and they are part of `check --scope rust`. Details are in [the crate's README](../native/vr-overlay/README.md).

The Python backend's fake SteamVR (`src-python/test/fake_openvr.py`), and `tools/run_with_fake_vr.py` and `tools/fake_vr_site`, which plugged it into the backend, were removed together with the backend in 0.6.0 (#285). The 0.5.0 app does not start the Python backend, so they were not connected to the app's VR. For now, there is no procedure for running the whole app against a fake SteamVR.

## EditorConfig and commit format

`.editorconfig` sets UTF-8, LF and a final newline. The base indentation is four spaces, and two for JSON/YAML/TOML/HTML/CSS/SCSS. Trailing spaces in Markdown, and the whitespace and final newline in patch/diff files, carry meaning, so they are not stripped across the board. The settings apply to the files you edit in an editor from now on. Biome formats the JavaScript tools covered by `biome.json`.

Cocogitto is a tool for Conventional Commits, and its command is `cog`. For example, `feat(dev): add developer checks` is a feature addition and `fix(tts): preserve cancellation state` is a bug fix. The format follows [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/).

```sh
# install the Git hooks into this clone (hk.pkl: commit-msg and pre-commit; runs hk install)
python tools/dev.py setup --scope hooks

# check only the message; no commit is created
cog verify "feat(dev): add developer checks"

# name a ref that exists locally as the base
python tools/dev.py check --scope commits --base origin/main

# show the changes for the next release without writing them
python tools/changelog.py print
```

The hook rejects a malformed message before the commit is made. It lets merge commits and `fixup!`, `squash!` and `amend!` commits through (CI rejects the latter). How to choose the type, how to install the hook, what to do when you are stuck, the changelog categories and the release steps are in "Commit messages" and "Changelog and releases" in [CONTRIBUTING.md](../CONTRIBUTING.md).

The CLI finds the common ancestor of the given ref and HEAD, and passes only the commits after it to `cog check`. If the base does not exist, it stops with exit code 2; it does not fetch automatically or switch to the whole history. In CI it runs after the base and head of the pull request have been fetched. It also stops when the fetch depth is too shallow to find the common ancestor.

There is no need to go back through the existing history to fix its format. `cog check` without arguments examines the whole history, so normally use the range given above. Merge commits are excluded in the settings; fixup commits are not. CI checks the commits of pull requests and the commits pushed to main. You can also refer to the official documentation on [checking history](https://docs.cocogitto.io/guide/check.html), [Git hooks](https://docs.cocogitto.io/guide/git_hooks.html) and [the changelog](https://docs.cocogitto.io/guide/changelog.html).

`tools/changelog.py` writes `CHANGELOG.md` when a stable release is being prepared. It lists stable releases only, and summarizes the changes since the previous stable release. Notes for a beta are made from the commits since the previous tag. Cocogitto's `cog changelog` parses the commits, and this script decides the split into user-facing and internal changes and the format. The heading for each type is in `[commit_types]` in `cog.toml`. The tests are in `tests/devtools/test_changelog.py`.

The development CLI does not install hooks on its own. To install them, a developer runs `setup --scope hooks` ([hk](#git-hooks)). Without hk, `cog install-hook commit-msg` installs the same check from `cog.toml` (on 2026-11-21, decision 2 of #837 moved this to hk). The development CLI also leaves out `cog edit`, which rewrites history, `cog bump`, which creates versions and tags, commit/push and publishing hooks. As before, the version is decided in `native/app/Cargo.toml` and applied with `python tools/update_version.py`, and the tag is created when the GitHub Releases draft is published.

## Git hooks

`hk.pkl` holds the settings for the Git hooks that hk runs. To use them, run `python tools/dev.py setup --scope hooks` (`mise run setup:hooks`, which runs `hk install`) once per clone. The development CLI does not install hooks during any other setup or check (decided on 2026-11-21 in #837). With Git 2.54 or later, the hooks go into the Git config (`hook.<name>.command`) without rewriting `.git/hooks/`. The installed hooks go through mise's shims, so hk and the tool for each step run at the versions in `mise.toml` (run `mise install` first).

| Hook | Step | What it checks |
| --- | --- | --- |
| pre-commit | gitleaks | Keys and tokens in the staged changes. Found values are not shown |
| pre-commit | actionlint (including shellcheck), zizmor | Changed workflows and our own actions. Same settings as `check --scope workflows` |
| pre-commit | Biome | Lint and formatting of changed JavaScript tools. Same settings as `check --scope ui` (`biome.json`); files outside the targets are not read. The rules not yet fixed are warnings, so they do not stop the commit |
| pre-commit | spec-diagrams | The diagram pages of the spec reference (`crate-dependencies.md`, `state-machines.md`) against their sources, as `check --scope tooling` checks them (`python tools/spec_diagrams.py --check`), when a commit changes a Cargo manifest, `native/`, the diagrams' data files or the pages. A commit that changes the sources without `mise run diagrams` stops here |
| pre-commit | lychee | Links in changed Markdown (except `site/`). Does not query external sites |
| commit-msg | cocogitto | Conventional Commits (`cog.toml`). Like the hook in `cog.toml`, lets `fixup!`, `squash!` and `amend!` commits through (CI rejects them) |

- No step rewrites files. To skip the hooks once, use `HK=0 git commit ...`.
- The commit message hook moved to hk (2026-11-21, decision 2 of #837). Without hk, you can also install it with `cog install-hook commit-msg`. In a clone with both installed, Git 2.54 or later checks the message twice (this does no harm). hk's commit-msg step lets `fixup!` and similar commits through for `git rebase --autosquash`, and that part is written in shell, so it runs with `sh` on Windows too.
- To run on every file, use `hk run pre-commit --all`. Even then, gitleaks reads only the staged changes. Check a range of commits with `check --scope secrets`.
- The steps other than gitleaks read the files as they are in the working tree, not as they are staged: `hk.pkl` leaves hk's `stash` at its default, `none`, so unstaged changes stay in place. A diagram page rebuilt with `mise run diagrams` but left unstaged lets spec-diagrams pass while the commit keeps the old page, so stage the pages with their sources.
- `check --scope hooks` checks `hk.pkl` with `hk validate`. The first time, it downloads the hk settings package at the pinned version from the GitHub releases.

## Use in CI and reproducibility

The CI workflows install Node, Rust, Python, uv, Cocogitto and the tools for the [repository checks](#repository-checks) with `jdx/mise-action` (pinned by commit SHA). The versions come from `mise.toml`, and the files to download and their SHA-256 come from `mise.lock`, so CI gets the same versions as a developer's machine. Each job picks only the tools it needs with `install_args`. The jobs that use uv set `UV_PYTHON_PREFERENCE=only-system` and `UV_PYTHON_DOWNLOADS=never`, so that uv uses mise's Python and does not download another one. `prepare-release.yml`, which handles the signing secrets, does not pass a token with write access to mise-action and uses no cache.

CI keeps preparation and checking apart. For example, after the dependencies are installed, it can call the same commands as below. On Windows, change the Python executable to `.venv\Scripts\python.exe`.

```sh
python tools/dev.py check --scope tooling
python tools/dev.py check --scope voice --python .venv/bin/python
python tools/dev.py check --scope lint --python .venv/bin/python
python tools/dev.py check --scope ui
python tools/dev.py check --scope integration
python tools/dev.py check --scope commits --base origin/main
```

This CLI does not compile the voice gate for you. In Linux CI, `tools/build_voice_gate.py` and the preparation of the OS dependencies it needs keep their existing steps. Browser tests, the native app, real GPUs, microphones and acceptance tests of the release package are also separate, explicit stages.

There are three Linux helper programs (`astarot-voice-gate`, `astarot-source-bridge`, `astarot-screen-capture`). `mise run build:voice-gate` below (`tools/build_voice_gate.py`) builds them into `build/`. The helpers in `build/` are used by the app started from source and by the Rust tests that run on a dedicated PipeWire graph (such as `voice_gate_private` in `native/audio-routing`; the Linux job of the voice CI). The Python tests in `check --scope voice` compile the helpers they use into a temporary folder themselves, so they do not depend on the helpers in `build/`. Both need a C compiler, pkg-config and the PipeWire development files (`libpipewire-0.3`).

The verified audio stack is PipeWire 1.6.10 and WirePlumber 0.5.18. The helpers cannot be compiled against the PipeWire API that comes with Ubuntu 24.04, so CI first builds the pinned version in an isolated place and then builds the helpers against it (`tools/ci/use_private_pipewire.sh`). The isolated setup in [the Linux build steps](internals/linux-build-pipeline.md) builds the needed version from official sources with pinned hashes. It does not change the host's audio services. It is an explicit step, separate from `setup --scope headless` for Python.

```sh
mise run build:voice-gate
mise run check:voice
```

To use RVC in the app started from source, also build the RVC worker into `build/` (this needs Rust, and it is the same on Windows and Linux). The worker does not carry ONNX Runtime; it loads it from the runtime that the app downloaded with the user's consent, so this build downloads nothing. The release builds (`tools/build_linux.py`, `tools/build.bat`) run it automatically.

```sh
mise run build:rvc-worker
```

In-app VOICEVOX (ADR-019) needs its worker in `build/` in the same way. The worker carries none of VOICEVOX's files; it loads the C API, VOICEVOX's ONNX Runtime and the dictionary that the app downloaded with the user's consent, so this build downloads nothing either. The release builds run it too.

```sh
mise run build:voicevox-worker
```

For the tests of `native/rvc-runtime` itself (`cargo test`), `ort` downloads ONNX Runtime at build time. The steps are in [the crate's README](../native/rvc-runtime/README.md).

The npm, Cargo and Python dependencies use `package-lock.json`, `Cargo.lock` and `uv.lock` respectively. For Python, what is verified is the distribution archives and the Git commits in the lock. The versions of Node, Rust, Python itself, uv and Cocogitto are pinned in `mise.toml`. The build dependencies added to the isolated environment during a source build, and the OS libraries, are not pinned. None of this guarantees bit-for-bit identical release packages or correct behavior on every machine. Verification records give the output of `doctor --json`, the scope that was run, the commit and the OS alongside the results.

### Retrying core tests in CI

The `core-integration` job in CI runs the tests of `native/core` with cargo-nextest's `ci` profile (`.config/nextest.toml`, the workspace's). It writes a JUnit report, and if any test passed on a retry, it lists those tests in the job summary and puts a warning on the run (`tools/ci/nextest_flaky_summary.py`).

- From 2026-11-23, no test is retried. Before that, 10 tests that sometimes failed on slow runners because they waited for a fixed time (#861) were retried up to twice. After the waiting was fixed, repeated runs on Linux and Windows confirmed that they no longer fail; this was recorded in #861 and the tests were taken off the list.
- If a test needs retries again, first write the reason in an issue, then add `[[profile.ci.overrides]]` (`filter` and `retries`) to `.config/nextest.toml`, with `package(astarot-core)` in the filter. Remove it once the issue records that the test no longer fails.
- `python tools/dev.py check --scope rust` on your machine runs with the default profile, so it does not retry.

### Weekly count of CI failures

"Report: weekly CI failures" (`.github/workflows/ci-failures.yml`) runs every Monday. It counts the CI failures of the 7 days up to the day before (UTC), so the weekly counts meet without a gap, and shows them in the job summary. It covers the runs for pushes to the default branch (`main`) and for pull requests. The first table gives, for each workflow and job, the number of failed attempts and the number that passed when the same run was rerun. Those that passed on a rerun are flaky tests or temporary outages. Then the run reads the logs of the failed jobs and lists the flaky tests by name ([Flaky tests](#flaky-tests)). Locally, `python3 -m tools.ci_failures --days 7` prints the same (you need to be logged in to `gh`); `--no-logs` gives the first table only.

### Flaky tests

A test is flaky when it failed and the same job then passed when the run was rerun: the same commit gave both results. CI does not retry failed tests (#1028). So each flaky test is found, given an owner and a deadline, and then fixed or quarantined (#1073).

#### How the weekly run finds them

The weekly run reads the logs of the failed jobs of the workflows that run tests and takes the names of the failed tests from the output of cargo test, cargo-nextest, pytest and unittest (`tools/flaky_tests.py`). A test counts as passed on a rerun only when the log of the try that passed does not name it as failed again: a step that may fail (`continue-on-error`) can fail inside a job that passes. It names a test by its file and its name in that file, for example `native/adapters/tests/obs.rs::the_page_refuses_invalid_tokens` or `tests/integration/startup.spec.ts::<title>`. It reads at most 300 logs a week in all, the failed jobs' and the passed tries', each once and those of the jobs that passed on a rerun first, because each log is one API request and `GITHUB_TOKEN` allows 1,000 an hour. A log it cannot read does not stop the rest; the summary counts the failed jobs' logs and the passed tries' logs it could not read, and a test whose passed try's log it could not read does not count as passed on a rerun. Each weekly run keeps its records as the artifact `flaky-tests` for 90 days, and the next runs read them back, so the list covers the last 28 days. A run that a weekly run read as failed can be rerun and pass after that weekly run. So each weekly run also reads again the runs created in the 3 days before its week, and keeps the failures it now finds passed on a rerun, and the failed jobs of later tries that the earlier run did not see.

#### The list, its owners and deadlines

The job summary lists the tests that passed on a rerun in the last 28 days, as far as the weekly runs' records reach (see the limits below). Each has an owner and a deadline:

The log reader also recognizes the retired browser suites in historical runs.
- The deadline is 14 days after the first failure that passed on a rerun. A test is past its deadline from the next day, counted on the day the weekly run runs (UTC).
- A test keeps that first day while it stays in the list, also once the failure is older than 28 days: each weekly run keeps the first day it gave each test, and the next runs read it back. A test that has not failed and passed on a rerun for 28 days leaves the list.

A second table lists the tests that failed on more than one branch in the week but never passed on a rerun. Most of them are a regression that reached several branches, so they get no deadline by themselves. A regression usually fails on one day or two, so the table puts first the tests that failed on more days. Look at them; add one that is flaky to the list by hand (`state = "open"`, below).

The list is not complete when records are missing. A weekly run that did not run, or did not keep its artifact, leaves out its week, and so do the logs a run did not read (the summary says how many). A test seen only there is not listed, and the deadline step can pass without it. The summary says how many earlier weekly runs' records it read; when that is fewer than the weeks in the 28 days, look for the missing weekly run in the Actions list. To see the tests of a missed week, run `python3 -m tools.ci_failures --days <days>` locally with enough days to reach back to the start of that week; the days end with yesterday, and `--days 28` covers every week the list reads.

#### By the deadline

The owner fixes the test or quarantines it, and records which in `tools/flaky_tests.toml` in the same pull request:

| Decision | What to do | Entry in `tools/flaky_tests.toml` |
|---|---|---|
| Fix | Find the cause and fix it. Wait for the event the test is about, not for a fixed time (the [testing skill](../skills/testing/SKILL.md), "Write tests that do not flake"). Run the test many times with a workflow on a temporary branch to show that it no longer fails (#861) | `state = "fixed"`, with `fixed` (the day the fix reached main) and `pull_request` |
| Quarantine | Link the tracking issue in the skip reason and record it in `tools/flaky_tests.toml`. |

- `#[ignore]` does not skip a test that a CI step runs with `--ignored` (the tests of the real OS key stores and of the private PipeWire graph). Quarantine such a test in the step that runs it.
- `state = "open"` with `deadline` and `reason` puts a test in the list that the logs did not show as flaky, or gives a test a later deadline. `owner` is needed only when the owner is not the side the file is on.
- The list leaves out what a fixed test failed up to its `fixed` day. If it fails and passes on a rerun after that day, it is listed again with a new deadline.

While a listed test is past its deadline and has no decision, the step "Fail while a flaky test is past its deadline" fails the weekly run with an error for each such test. The step also fails when the earlier weekly runs' records could not be read, or a request for a job log failed, because a test seen only there could be past its deadline; run the workflow again. Logs left unread by the limit only give a warning. `python3 tools/flaky_tests.py --check`, which the developer CLI tests run, checks the form of `tools/flaky_tests.toml` and that the file of a quarantined test holds the test and names its issue. It does not compare deadlines with the date, so it cannot turn a pull request red by itself.

#### Reporting the counts

Before a stable release, with the results of mutation testing, comment the week-by-week counts on the record issue (for now #550, as the [testing skill](../skills/testing/SKILL.md) says). `python3 tools/flaky_tests.py --trend` prints them from the weekly runs' artifacts of the last 90 days. To see what a job log you downloaded names as failed, run `python3 tools/flaky_tests.py --log <file>`.

A failure for which the log names no test (a build error, a step that timed out, a package that did not install) appears only in the first table.

### OpenSSF Scorecard

"Publish: OpenSSF Scorecard" (`.github/workflows/scorecard.yml`) runs [OpenSSF Scorecard](https://scorecard.dev/) on the default branch (`main`): on each push, every Wednesday, when a branch protection rule changes, and by hand. It publishes the score that the README badge shows ([the viewer](https://scorecard.dev/viewer/?uri=github.com/kein5/astarot)) and uploads the findings to code scanning in the Security tab. The run's artifacts also keep the results (SARIF) for 5 days.

The Scorecard API accepts the published results only from a workflow that keeps its rules ([Workflow Restrictions](https://github.com/ossf/scorecard-action#workflow-restrictions)), and only for the default branch. So, unlike the other workflows, the job runs on `ubuntu-latest`, a runner label that the API accepts, and has no `env`, no `defaults` and no `run` steps. `tests/voice/test_security_regressions.py` pins these rules. If the default branch changes from `main`, change the branch in the workflow too.

---

# ASTAROTの開発（日本語版）

開発に使うツールの版はリポジトリの直下にある `mise.toml` で固定しています。よく使う手順も [mise](https://mise.jdx.dev/) のタスクにしてあります。

```sh
mise install                 # mise.tomlの版のNode、Rust、Python、uv、Cocogittoを入れる
mise tasks                   # タスクの一覧
mise run doctor              # 足りないツールや依存を表示する
mise run setup:headless      # モデルなしの試験に使うPythonの依存を入れる
mise run setup:rust          # オフラインで文章と翻訳を検査するために依存を取得する
mise run check               # 軽量チェック
```

タスクの中身は `python tools/dev.py` などの既存のCLIです。miseはその前に固定した版のツールをPATHの先頭に置きます。追加の引数はタスク名の後ろに書きます（`mise run check:voice --dry-run` など）。miseを使わずに `python tools/dev.py` を直接呼んでもかまいません。そのときは、PATHにあるツールの版を自分で合わせます。

`doctor` は不足を表示します。`setup` は指定した依存関係を導入します。`check` の既定値は `quick` で、開発CLIの試験、Rust の翻訳・文章検査、Ruffを実行します。詳しいコマンドは各サブコマンドの `--help` で確認できます。開発CLI自体はPython 3.11以降の標準ライブラリだけで動きます。

| タスク | 中身 |
| --- | --- |
| `doctor` | `python tools/dev.py doctor` |
| `check`、`check:all` | `python tools/dev.py check`（`quick`）、`--scope all` |
| `check:voice`、`check:ui`、`check:rust`、`check:rustdoc`、`check:integration`、`check:workflows`、`check:crates`、`check:links`、`check:hooks` | `python tools/dev.py check --scope <名前>` |
| `check:commits`、`check:secrets` | `python tools/dev.py check --scope <名前> --base origin/HEAD` |
| `check:vulns` | `python tools/dev.py check --scope vulns`（osv.devに問い合わせる） |
| `setup:headless`、`setup:ui`、`setup:browser`、`setup:rust`、`setup:resources`、`setup:integration`、`setup:hooks` | `python tools/dev.py setup --scope <名前>` |
| `spec` | 機能仕様書の一覧を作り直す（中核の一覧`tools/spec_core_catalog.json`、中核の応答`tests/contracts/core_payloads.json`を書き直してから`python tools/spec_catalog.py --write`と`python tools/spec_diagrams.py --write`） |
| `adr` | ADR の索引の表を作り直す（`python tools/adr_catalog.py --write`） |
| `component-map` | [構成図](spec/reference/component-map.md#astarotの構成図日本語版)を作り直す（`python tools/component_map.py --write`） |
| `diagrams` | [クレートの依存](spec/reference/crate-dependencies.md#クレートの依存日本語版)と[状態機械](spec/reference/state-machines.md#状態機械日本語版)を作り直す（`python tools/spec_diagrams.py --write`） |
| `build:voice-gate`、`build:rvc-worker`、`build:voicevox-worker` | 音声の補助プログラム、RVCのワーカー、VOICEVOXのワーカーを `build/` にビルドする |
| `build:windows`、`build:linux` | `python tools/build_windows.py --package ASTAROT.zip`、`python tools/build_linux.py` |
| `mutation:changed` | `python tools/mutation_changed.py`。作業中の枝が変えた所だけを、Rustでミューテーションテストにかける（[変えた所のミューテーションテスト](#変えた所のミューテーションテスト)）。検証には含めない |
| `changelog:print` | 次のリリースの変更を、書き込まずに表示する |
| `changelog:notes` | 正式版のリリースノートの雛形を `docs/release-notes/<版>.md` に作る。既にあれば上書きしない（[リリースノートの書式](release-notes/README.md#雛形から書き始める)） |

機能仕様書の一覧（`docs/spec/reference/` のエンドポイント、エラーコード、設定キー）は中核と旧画面の凍結記録から生成します。エンドポイント、エラーコード、設定キーを変えたら `mise run spec` で作り直します。`check` はこの一覧が最新かどうかも確かめます。仕様書の入口は [docs/spec/README.md](spec/README.md) です。

設計判断の記録（ADR）の索引の表（[docs/adr/README.md](adr/README.md)）は、各 ADR の冒頭の front matter から生成します。ADR を足したり front matter を変えたりしたら `mise run adr` で作り直します。`check` は `tests/devtools/test_adr_catalog.py` で、番号の重複、項目と値、裏付けのパス、リンク、表の古さを確かめます。

[構成図](spec/reference/component-map.md#astarotの構成図日本語版)は、ASTAROT の中のコンポーネントと ASTAROT の外に置くリポジトリを、コードネームで Mermaid の図と表に示します。構成図はほかの生成した参照のページと同じ `docs/spec/reference/` にあり、`tools/component_map.toml` から生成します。構成図の名前と役割を直すのは、このファイルだけです。このファイルを直したら `mise run component-map` でページを作り直します。`check` は `tests/devtools/test_component_map.py` で、データファイルの項目とページの古さを確かめます。リポジトリの中の Cargo のパッケージのうちデータファイルにないものは、失敗にせず警告として表示します。新しいクレートが構成図から黙って漏れないようにするためです。

[クレートの依存](spec/reference/crate-dependencies.md#クレートの依存日本語版)と[状態機械](spec/reference/state-machines.md#状態機械日本語版)は、`tools/spec_diagrams.py` が `docs/spec/reference/` に生成する図のページです（[設計](design/reference-diagrams/README.md#仕様参照ページへの図の自動生成設計提案日本語版)）。クレートの依存は Cargo のマニフェストから読み、Cargo の外の C の補助プログラムと画面は `tools/crate_dependencies.toml` にあります。このページは Cargo のパッケージをすべて載せ、構成図はコードネームを載せます。状態機械は `tools/state_machines/` の定義から描き、各状態機械の隣の試験が定義をコードと照らし合わせます（[項目と試験](../tools/state_machines/README.md)）。定義は、状態機械と試験の駆動の関数と同じプルリクエストで直します。マニフェスト、データファイル、定義のどれかを変えたら、`mise run diagrams` でページを作り直します（`mise run spec` もこれを実行します）。`check` は `tests/devtools/test_spec_diagrams.py` で元の資料とページの古さを確かめ、Cargo が入っている環境では、道具が読む依存を `cargo metadata` とも比べます。Git のフック `spec-diagrams` は、元の資料を変えたコミットで、ページを書かずに同じ検査をします。

開発にはmiseタスクを使います。署名ツールは`tools/updater-sign`からビルドし、版は`python tools/update_version.py`で同期します。

以前はnpmにも同じ近道があり、miseと食い違っていました（npmの `check:commits` は `--base` を渡さず、範囲の検査の名前は `test:*` でした）。npmの近道は、次のmiseのタスクに替わりました。

| 以前のnpmのスクリプト | miseのタスク |
| --- | --- |
| `npm run doctor` | `mise run doctor` |
| `npm run check`、`npm run check:all` | `mise run check`、`mise run check:all` |
| `npm run check:commits` | `mise run check:commits` |
| `npm run test:voice`、`npm run test:ui`、`npm run test:integration` | `mise run check:voice`、`mise run check:ui`、`mise run check:integration` |
| `npm run setup:headless`、`npm run setup:browser` | `mise run setup:headless`、`mise run setup:browser` |

`check:commits` は、既定の `origin/HEAD`（新しくcloneした環境では `origin/main` を指します。既定ブランチを切り替えた後は `git remote set-head origin -a` を実行します）と比べます。リモートの名前が違うときは、`mise run check:commits --base <リモート>/main` のように後ろに `--base` を書くと、そちらが使われます。`tests/devtools/test_dev_shortcuts.py` が、タスク名と範囲の対応と、ルートにnpmのマニフェストがないことを確かめます。

## 用意するツール

miseを[公式の手順](https://mise.jdx.dev/getting-started.html)で入れ、リポジトリで一度 `mise trust` と `mise install` を実行します。`mise.toml` の版のツールがmiseの保存先に入ります。OSに入っている同じツールは変更しません。

| ツール | 版 | 補足 |
| --- | --- | --- |
| Node.js | 26.13.1 | npmはNodeに付属するもの |
| Rust | 1.100.1 | rustupを通して入れる（profileはminimal、clippyとrustfmtを追加）。`rust-toolchain.toml` は置かない |
| Python | 3.14.10 | ビルドの道具と試験に使う。`pyproject.toml` の `requires-python` には同じマイナー版（3.14）を書く。0.5.0から配布物にPythonは入らない |
| uv | 0.13.10 | |
| Cocogitto | 7.0.0 | コマンド名は `cog` |
| Biome | 2.6.9 | JavaScript の開発ツールの lint と整形 |
| actionlint | 1.7.12 | ワークフローの書き方を確かめる |
| shellcheck | 0.11.0 | ワークフローの `run:` のシェルのスクリプトを確かめる（actionlintから呼ばれる） |
| zizmor | 1.33.1 | ワークフローの安全の問題を確かめる |
| cargo-deny | 0.22.2 | Rustのクレートのライセンス、禁止したクレート、取得元を確かめる（既知の脆弱性はosv-scannerが見る） |
| cargo-nextest | 0.9.152 | Rustの試験を流す。コマンドは `cargo nextest`。miseのレジストリにないので、`mise.toml` の `[tool_alias]` でGitHubのリリースから取る |
| cargo-llvm-cov | 0.9.2 | Rustのクレートのカバレッジを測る。`mise.toml` では `cargo:cargo-llvm-cov` と書き、cargo がソースから組む（[Rustのカバレッジとミューテーションテスト](#rustのカバレッジとミューテーションテスト)）。CIのカバレッジのジョブが使い、`check` には入れない |
| cargo-mutants | 27.1.0 | Rustのクレートのミューテーションテストを回す。`mise.toml` では `cargo:cargo-mutants` と書き、cargo がソースから組む。手で回し、`check` には入れない |
| gitleaks | 8.30.1 | 履歴とファイルに鍵やトークンが入っていないかを確かめる |
| osv-scanner | 2.7.1 | ロックファイルの依存に既知の脆弱性がないかを確かめる |
| lychee | 0.24.2 | 文書とガイドのリンクを確かめる |
| hk | 2.14.0 | Gitのフックを動かす |
| ast-grep | 0.51.3 | 構文で探して書き換える。移行の作業に使い、`check` には入れない |
| syft | 1.57.2 | リリースの部品表（SBOM）を作る。`check` には入れない |

版の正本は `mise.toml` です。上の表は説明のために写したもので、食い違ったら `mise.toml` が正しいです。`mise.lock` はビルド済みのツールの取得元のURLとSHA-256をLinuxとWindowsのそれぞれについて記録しています。Rustはrustupで入れます。cargo-llvm-covとcargo-mutantsはロックファイルで版を固定し、Cargoがクレートを検証します。版を変えるときは `mise.toml` を書き換え、`mise lock --platform linux-x64,windows-x64` で `mise.lock` を作り直します。CIはこの2つのファイルから同じ版を入れます（後述）。`tests/devtools/test_toolchain_pins.py` は、版が完全に固定されていること、`mise.lock` と一致すること、ワークフローがmiseの外で版を決めていないことを確かめます。

道具の版は、公開から14日（2週間）以上たった最新の版から選びます。`mise.toml` で固定する道具（Biomeを含む）も、npmなどで入れる開発の道具も同じで、足すときも、版を上げるときも同じです。出たばかりの版が取り下げられたり、乗っ取られて差し替えられたりしたときに、巻き込まれないためです。この決まりは2026-11-20に #828 で決めたもので（元は #582）、2026-11-21に #832 で、ここに書きました。Dependabotの版の更新の提案も、公開から14日たつまで待ちます（`.github/dependabot.yml` の `cooldown`。2026-11-21に #833 で決めました）。セキュリティの更新は待たずに出ます。

例外が1つあります（2026-12-09の決定）。既知の脆弱性の検査が落ちたとき、その勧告を直す版への更新は、14日を待たず、個別の判断なしで認めます。

uvはmise以外で入れたPython（uvが自分で取得したものを含む）を先に見つけることがあります。環境を作るタスク（`setup:*`）は `UV_PYTHON_PREFERENCE=only-system` を付けて、PATHにあるmiseのPythonを使わせます。uvのコマンドにはPythonの版を書きません（`--python 3.14` などを付けない）。uvは `pyproject.toml` の `requires-python` に合うPythonをPATHから選び、`tools/dev.py` は `mise.toml` の版を読みます。Pythonの版を上げるときに書き換えるのは、`mise.toml`、`mise.lock`、`pyproject.toml` の `requires-python`、`uv.lock` です。`tests/devtools/test_toolchain_pins.py` は、CI、タスク、bat、`tools/dev.py` がuvに版を渡していないことも確かめます。`mise.toml` の `[env]` にはuvの設定を置いていません。`[env]` の値はmiseが起動するすべてのプログラムに引き継がれるため、環境を作るタスクだけが自分で設定します。

`[env]` に置いているのは `ORT_DISABLE_TELEMETRY=1` だけです。ONNX Runtimeは、何も設定しないとセッションを作った時点で `~/.cache/Microsoft/DeveloperTools/.onnxruntime/` に `deviceid` とイベントのデータベースを作り、Microsoftへ利用状況を送ろうとします。この値はすべてのプログラムに引き継がれてかまわないため、`[env]` に置きます。`tools/dev.py` の子プロセス、翻訳モデルの書き出し（`tools/translation_onnx/`）とHuBERTの書き出し（`native/rvc-runtime/reference/export_hubert_onnx.py`）も、自分で同じ値を設定します。miseを通さずにほかのスクリプトでONNX Runtimeを使うときは、先に `ORT_DISABLE_TELEMETRY=1` を設定してください。アプリに同梱するONNX Runtimeは、アプリが起動時に自分で止めます（`docs/spec/external-interfaces.md`）。

`setup` はOSのパッケージマネージャーやグローバルインストーラーを実行しません。Python本体の自動取得も無効にしているため、miseを使わない場合は、`mise.toml` と同じマイナー版のPython（3.14）を先に用意します。miseを使わない場合の各ツールの公式手順は次のとおりです。

| ツール | 公式手順 |
| --- | --- |
| Python | [Python downloads](https://www.python.org/downloads/) |
| uv | [uv installation](https://docs.astral.sh/uv/getting-started/installation/) |
| Node.js / npm | [Node.js downloads](https://nodejs.org/en/download) |
| Rust / Cargo | [Rust installation](https://www.rust-lang.org/tools/install) |
| Cocogitto | [Cocogitto installation](https://docs.cocogitto.io/) |
| actionlint | [actionlint installation](https://github.com/rhysd/actionlint/blob/main/docs/install.md) |
| shellcheck | [ShellCheck installing](https://github.com/koalaman/shellcheck#installing) |
| zizmor | [zizmor installation](https://docs.zizmor.sh/installation/) |
| cargo-deny | [cargo-deny](https://embarkstudios.github.io/cargo-deny/) |
| cargo-nextest | [cargo-nextest installation](https://nexte.st/docs/installation/pre-built-binaries/) |
| cargo-llvm-cov | [cargo-llvm-cov installation](https://github.com/taiki-e/cargo-llvm-cov#installation) |
| cargo-mutants | [cargo-mutants installation](https://mutants.rs/installation.html) |
| gitleaks | [gitleaks](https://github.com/gitleaks/gitleaks#installing) |
| osv-scanner | [OSV-Scanner installation](https://google.github.io/osv-scanner/installation/) |
| lychee | [lychee installation](https://github.com/lycheeverse/lychee#installation) |
| hk | [hk getting started](https://hk.jdx.dev/getting_started.html) |
| ast-grep | [ast-grep quick start](https://ast-grep.github.io/guide/quick-start.html) |
| syft | [Syft installation](https://github.com/anchore/syft#installation) |

Linuxでは、`native/platform`のポータル試験で`dbus-daemon`を使って試験専用のバスを起動します。デスクトップにログインしたり、ポータルを起動したりする必要はありません。

## 依存関係の準備

`setup` はスコープを1つずつ指定します。通信を伴うコマンドなので、先に `--dry-run` で確認できます。キャッシュだけで準備するときは `--offline` を付けます。

| スコープ | 実行内容と保存先 |
| --- | --- |
| `headless` | `uv.lock` の `voice-test` グループだけを `build/dev/headless-venv` に同期 |
| `ui` | ワークスペースの Cargo.lock に従って依存を取得 |
| `browser` | `uv.lock` の `voice-ui-test` グループを `build/dev/browser-venv` に同期。既存venvへの追加も可 |
| `rust` | ワークスペースの Cargo.lock に従って依存を取得 |
| `resources` | 用意できた資源を `build/_internal` に配置 |
| `integration` | ワークスペースの Cargo.lock に従って依存を取得 |
| `hooks` | `hk.pkl` のGitのフックを `hk install` でこの複製に入れる（[Gitのフック](#gitのフック)）。ほかのスコープでは入れない |

専用venvには所有マーカーを保存します。同じ場所にマーカーのない既存ディレクトリやシンボリックリンクがある場合は停止し、削除しません。Pythonのスコープはいずれも、`tools/check_python_lock.py`でロック全体のアーカイブのSHA-256とGit依存の完全なcommit SHAを検査します。続いて、`uv.lock` からハッシュと間接依存を含む一覧を `uv export` で `build/dev/<scope>-requirements.txt` に書き出し、専用venvへ `uv pip sync` で同期します。uvは一覧にあるハッシュを照合し、不一致なら停止します。CIと同じくホイールだけを入れます（`--no-build`）。ソース配布物からビルドするとそのパッケージのスクリプトが動くので、ロックのホイールが合わないPythonやシステムでは、ビルドせずに停止します。Git依存にはアーカイブのハッシュを要求せず、固定commitを使います。`--python` で既存venvを指定した場合（`browser` のみ）は `uv pip install -r` で追加し、ほかのパッケージは削除しません。[uvの環境指定](https://docs.astral.sh/uv/pip/environments/)と[依存の固定・同期](https://docs.astral.sh/uv/pip/compile/)を参照してください。

Windowsでも `headless`、`ui`、`browser`、`rust`、`resources` は同じ入口です。Pythonのバックエンドと、その環境を作る手順（`.venv`、`.venv_cuda`、`.venv_linux` を作っていた `mise run setup:app` と `bat\install.bat`）は0.6.0で消しました（#285）。`uv.lock` には道具と試験の依存だけが残っています。

## 検証する対象を選ぶ

```sh
python tools/dev.py check --scope tooling
python tools/dev.py check --scope text
python tools/dev.py check --scope voice
python tools/dev.py check --scope ui
python tools/dev.py check --scope rust --dry-run
python tools/dev.py check --scope integration
```

| スコープ | 内容 |
| --- | --- |
| `tooling` | 標準ライブラリのunittestで `tests/devtools` を検証。[2か国語の文書の検査](#2か国語の文書の検査)（`tools/bilingual_docs.py`）もここに含まれる。続けて、実装を確かめた日の古い ADR を、計画を止めない警告で挙げる（`python tools/adr_catalog.py --stale`） |
| `text` | Rust の翻訳・文章検査とそのテスト |
| `lint` | `tools/dev.py` の `LINT_PATHS`（`tests/voice`、`tests/devtools`、音声・配布・開発の道具）をRuffで検査。自動修正なし。voice CIも同じスコープを実行する |
| `voice` | `tests/voice/pytest.ini` を使ったモデルなしの契約試験と、`tests/platform`にある単体の試験2件 |
| `ui` | 翻訳・文章検査と Biome の lint・整形検査 |
| `rust` | 最初に`native/app`で`cargo check`を実行します。RVCやVOICEVOXのワーカーなど、機能フラグが必要な実行ファイルは、そのフラグを付けて個別に試験します。次のクレートで `cargo nextest run` とライブラリーの文書テストをオフラインで実行します。`native/app-identity`、`native/net-transport`、`native/server-runner`、`native/speech-server`、`native/ops`、`native/audio-routing`、`native/adapters`、`native/translation`、`native/transcription`、`native/openvr-client`、`native/onnx-runtime`、`native/vr-overlay`、`native/voice-conversion`、`native/translate-onnx`、`native/tts`、`native/core`、`native/ocr-runtime`、`native/rvc-runtime`、`native/talk-ai`、`native/error-codes`、`native/graph-cli`、`native/model-catalog`、`native/llama-server`、`native/voicevox`、`native/platform`、`native/i18n`、`native/segal-cpui`、`native/ui`、`native/ui-vr`、`native/overlay`、`native/app` |
| `rustdoc` | 音声認識のテスト用の代替実装を有効にして全クレートの文書リンクを検査 |
| `integration` | CPUI の設定画面から中核までの試験（`native/app/tests/settings_pages.rs`） |
| `workflows` | ワークフローと自前のアクションを、actionlint（shellcheckを含む）とzizmorで検査（[リポジトリの検査](#リポジトリの検査)） |
| `crates` | Cargoのワークスペースの依存のライセンス、禁止の設定、取得元を、cargo-denyで検査（[リポジトリの検査](#リポジトリの検査)）。先に `setup --scope rust` が要る |
| `links` | リポジトリのMarkdownのファイル同士のリンクと見出しへのリンクを、lycheeで検査。外部のサイトには問い合わせない（[リポジトリの検査](#リポジトリの検査)） |
| `refs` | 削除済みの名前、リンク以外のパス、検査範囲、設定キーを検査します。`site/` では削除済みの名前とパスだけを調べます |
| `hooks` | Gitのフックの設定（`hk.pkl`）を `hk validate` で検査（[Gitのフック](#gitのフック)） |
| `quick` | `tooling`、`text`、`lint`。既定値 |
| `all` | 軽量検査とUI、音声、Rust、rustdoc、結合、ワークフロー、クレート、リンク、フックの検査（`tools/dev.py` の `GROUPS["all"]`）。時間がかかるため統合時に明示実行 |
| `commits` | `--base` からHEADまでの新規コミット形式を検証 |
| `secrets` | `--base` からHEADまでの新規コミットに、鍵やトークンが入っていないかをgitleaksで検査（[リポジトリの検査](#リポジトリの検査)） |
| `vulns` | ロックファイルの依存の既知の脆弱性を、osv-scannerで検査。osv.devに問い合わせるので `all` には入れない。`--base` を付けると、そこからロックファイル、依存のマニフェスト、`osv-scanner.toml` のどれかが変わったときだけ失敗し、変わっていなければ警告にする（[リポジトリの検査](#リポジトリの検査)） |

Pythonは専用venvを優先し、次に既存の `.venv` を探します。`--python` があればその実行ファイルを使います。専用venvがない状態で `all` を実行しても、依存の不足を黙って省略しません。`doctor --scope all` で先に確認できます。

`doctor` と `check` は依存パッケージ・モデルを取得せず、アプリ、マイク、発声、GPU推論を起動しません。子プロセスでは `ASTAROT_` と `VRCT_` で始まる環境変数、pytest追加引数・外部pluginの自動読込みを除外し、Hugging Faceをofflineにします。Gitに別のリポジトリを指させる変数（`GIT_DIR`、`GIT_WORK_TREE` など）も除外し、Gitが検査する作業ツリーを読むようにします。これは試験の誤起動を防ぐ設定であり、任意のテストコードを封じるネットワークsandboxではありません。HTTP/UDP契約試験はローカルの一時ポートを使います。通信を禁止するsandboxではその試験が失敗します。

最初に見つかった失敗で停止します。終了コードは次のとおりです。

| コード | 意味 |
| --- | --- |
| `0` | 選択した検証の成功。`--dry-run` なら計画の表示成功のみ |
| `1` | 実行した検証・導入コマンドが失敗。子コマンドの終了値も表示 |
| `2` | 引数、不足する前提、所有マーカー、Git基点などの問題 |
| `130` | Ctrl+Cによる中断 |

機械処理には `python tools/dev.py doctor --scope voice --json` を使います。未整備環境では `ok: false` と対処方法を返します。

### Cargoのワークスペース

`native/` のクレート、文言と文章の検査（`tools/text-gates`）は、ルートの `Cargo.toml` の1つのCargoのワークスペースのメンバーです（#1353）。`Cargo.lock` は1つを共有し、ビルドはルートの `target/` に入ります。2つ以上のメンバーが使う依存は、`[workspace.dependencies]` に1回だけ、正確な版で書きます。各メンバーは `workspace = true` で指定し、要るフィーチャーを足します。`tests/devtools/test_cargo_workspace.py` がこれを確かめます。

- ビルドと試験は、クレートのマニフェストかパッケージを指定して、1つずつ行います（`cargo nextest run --manifest-path native/core/Cargo.toml` か `cargo nextest run -p astarot-core`）。そうすると、Cargoはそのクレートと依存が求めるフィーチャーだけを有効にします。`check --scope rust` とCIも同じです。cargo-nextestは試験を1つずつ別のプロセスで流します。`check --scope rust` はすべてのクレートを、CIは `native/core` をこの形で流します。CIはほかのクレートを `cargo test` で流し、1つの試験の実行ファイルの試験を1つのプロセスで流します。そのため、試験が共有する状態から来る失敗は、その形でしか出ません。cargo-nextestはdoctestを流しません。ライブラリ（`src/lib.rs`）のあるクレートは、同じ `--manifest-path` か `-p` を付けた `cargo test --doc` で流します。付けないと、ルートの `default-members` を試験します。`--workspace` を付けると、すべてのメンバーのフィーチャーがまとめて有効になります。たとえば `ort` は、クレート自身の試験がリンクするONNX Runtimeと、アプリが使う実行時の読み込みの両方を持つことになります。
- ルートでの `cargo build` と `cargo run` は、`default-members` で指定した CPUI アプリ（`native/app`）をビルドします。
- Cargoはプロファイルをルートでしか読みません。試験を最適化して流していたクレートは、`[profile.dev.package.<パッケージ>]` でそれを保ちます。RVCのworkerは `release-lto` のプロファイル（thin LTO、`tools/build_rvc_worker.py`）でビルドします。アプリはCargoの `release` のプロファイルのままです。
- `dev` プロファイル（`test` が引き継ぎます）は、ワークスペースのクレートを `debug = "line-tables-only"`、外部の依存を `debug = false` にしています（#1849）。`RUST_BACKTRACE=1` にファイル名と行番号を残しつつ、試験の実行ファイルとCIキャッシュのデバッグ情報を減らすためです。デバッガーでワークスペースのクレートのローカル変数を見たいときは、`CARGO_PROFILE_DEV_DEBUG=2` を付けてビルドします（外部の依存には `package."*"` の `debug = false` が残るため、外部の依存も見る場合は `--config 'profile.dev.package."*".debug=2'` を併せて渡します）。
- cargo-nextestは、設定をルートの `.config/nextest.toml` からだけ読みます。
- `native/test-fakes` には、2つ以上のクレートの試験が共有する偽物を置きます。メモリの中の出力とマイク、メモリから返すダウンロード、小さなアーカイブ、`tests/fixture/` の偽のworkerのソースです。偽のworkerを起動する試験のクレートは、そのファイルを自分の `[[bin]]` としてビルドします。試験が見つけられるのは自分のパッケージの実行ファイルだけだからです。このクレートには自身の試験がないので、`NATIVE_CRATES` には入れません。`native/core` と `native/voice-conversion` の試験がビルドします。

## アプリを起動せずに計画を編集する

開発用の実験ツール`astarot-graph`で、ASTAROTを起動せずに保存済みの計画の複製を編集できます。配布物には含めません。JSONの形式は変わることがあります。Linuxで新しいシェルを開いて次の例を実行すると、一時フォルダーに複製を2つ作ります。どちらも停止したままです。

```sh
(
set -e
cargo build --locked -p astarot-graph
ASTAROT_CONFIG_DIR=$(mktemp -d) || exit 1
[ -n "$ASTAROT_CONFIG_DIR" ] || exit 1
export ASTAROT_CONFIG_DIR
target/debug/astarot-graph plan save default --name Demo
target/debug/astarot-graph graph add 1 file.srt --set source=chat
target/debug/astarot-graph graph set 1 translate.tab=2 route.mic_chatbox.translate=false
target/debug/astarot-graph graph json 1 | target/debug/astarot-graph graph validate -
target/debug/astarot-graph plan save 1 --preset "$ASTAROT_CONFIG_DIR/demo.json"
target/debug/astarot-graph plan apply --preset "$ASTAROT_CONFIG_DIR/demo.json"
)
```

保存先は`--config-dir DIR`、`ASTAROT_CONFIG_DIR`、`VRCT_CONFIG_DIR`の順で決まります。どれも指定しないときは実行ファイルと同じフォルダーを使います。コマンドの一覧は`--help`で表示します。`--dry-run`で保存前に変更内容を確認できます。`--expected-rev N`を付けると、版が異なる場合は保存を中止します。ASTAROTの起動中に保存した場合は、計画の一覧を開き直してください。複製を適用するには、選択したタブの翻訳エンジンをアプリの同じタブの設定に合わせてください。

IDと名前が別の計画を指すときは、`id:2`や`name:2`のように指定します。既定の計画は`id:0`、`default`という名前の複製は`name:default`で選べます。`plan validate demo.json`は保存済みの計画を先に探します。同名の計画があってもファイルを検証するには`plan validate file:demo.json`を使います。

`--json`を付けると、標準出力に結果が、標準エラー出力に操作の案内が出ます。終了コード0は成功、2は引数の誤り、3は計画が見つからないか、計画や入力に誤りがあることを示します。4は競合です。編集をやり直す前に`plan list`で一覧を確認し、同名のプリセットがある場合は別のファイル名を選んでください。5はライブ接続が使えない場合に、6は設定のロック待ちが時間切れになった場合やファイル操作に失敗した場合に返ります。

Linuxでプリセットの公開後に保存先が移動しても、終了コードは0です。`warning.code`が`PresetPublished`なら、`warning.path`に確認できた保存先が入ります。値が`null`なら、再出力の前にファイルの場所を確認してください。`--json`を省くと標準エラー出力に警告が出ます。

## リポジトリの検査

製品のコードの試験とは別に、リポジトリそのものを検査するスコープがあります。道具はどれも `mise.toml` で版を固定しています。手元では `mise install` で入れてから実行します。入っていなければ、`check` は `mise install` を案内して止まります。CIでは `repo-checks.yml` の1つのジョブが、スコープごとに1つのステップで実行します。前のステップが失敗しても、後のステップは実行します。このジョブは、毎日21:37 UTC（日本時間6:37）にも既定のブランチ（`main`）で動きます。前のpushのあとに公開された勧告を、本線で見えるようにするためです。

| スコープ | 道具 | 確かめること | 例外の置き場所 |
| --- | --- | --- | --- |
| `workflows` | actionlint、shellcheck、zizmor | ワークフローの書き方、式、型（actionlint）。`run:` のシェルのスクリプト（actionlintが呼ぶshellcheck）。ワークフロー、自前のアクション、`dependabot.yml` の安全の問題（zizmor） | `.github/zizmor.yml`、または該当行の `# zizmor: ignore[<監査>] <理由>` |
| `links` | lychee | `site/` 以外のMarkdownのファイル同士のリンクと、見出しへのリンク（`#...`）。外部のサイトには問い合わせない | `lychee.toml` |
| `refs` | `python -m tools.ref_gate.check` | 文書ごとに同じ種類の同じ参照を数え、`tools/ref_gate/baseline.json` の件数を超えた場合だけ失敗します。PRとマージキューでは、取り込み先に基準と例外があれば、その設定でも同じ文書を検査します。参照を直したら `--update-baseline` を付けて実行し、差分に新たな指摘が混じっていないか確認します | `tools/ref_gate/exceptions.yml`（項目ごとに理由を書く） |
| `hooks` | hk | Gitのフックの設定（`hk.pkl`）の書き方。`hk.pkl` が読むhkの設定のパッケージの版と、`mise.toml` のhkの版がそろっていること（`tests/devtools/test_toolchain_pins.py`） | なし |
| `secrets` | gitleaks | `--base` からHEADまでの新規コミットの鍵やトークン。見つけた値は出力に出さない（`--redact`） | `.gitleaks.toml`（規則）、`.gitleaksignore`（過去のコミットの指紋） |
| `vulns` | osv-scanner | `uv.lock`、`package-lock.json`（`site/` と `site/motion/`）、ルートと署名ツールの `Cargo.lock` の依存の既知の脆弱性（osv.dev） | `osv-scanner.toml`（例外。理由と見直す日を書く） |
| `crates` | cargo-deny | Cargoのワークスペースのすべてのメンバーをまとめて、依存のライセンス、取得元（crates.ioと、許可したgitのリポジトリ）、版を書かない依存を見る。配布する2つのシステム（WindowsとLinuxのx64）で組む依存だけを見る。どのメンバーも使わないライセンス、例外、取得元が `deny.toml` にあっても失敗する | `deny.toml` |

- actionlintは、`mise.toml` で固定したshellcheck（0.11.0）で `run:` のスクリプトを確かめます（2026-11-21に #833 の判断3で決定）。版によって見つけるものが変わるので、`doctor` は固定した版のshellcheckだけを通します。pyflakesの検査は切っています（pyflakesが見る `shell: python` のステップがないため）。
- zizmorは、`GH_TOKEN` があるとGitHubに問い合わせる監査（固定したコミットが本当にそのアクションのものか、既知の脆弱性のある版か）も行います。CIではワークフローのトークン（読み取りだけ）を渡します。手元では、`GH_TOKEN` がなければその監査を飛ばします。
- 例外を足すときは、理由を必ず書きます。
- `deny.toml` のライセンスは[ライセンス台帳](internals/licensing.md)に合わせています。許容型（MIT、Apache-2.0、BSD、ISC、Zlib、Unicode-3.0など）はどのクレートにも認め、MPL-2.0とCDLA-Permissive-2.0は台帳で確かめたクレートだけに認めます。新しい依存で検査が止まったら、台帳に記録してから `deny.toml` に足します。既知の脆弱性はcargo-denyでは見ません。
- gitleaksは、2026-11-21に履歴全体（4,806コミット）を調べたときの56件を、規則（計測結果のハッシュ、試験のWebSocketの値と暗号化した鍵）と、過去のコミットの指紋の一覧に分けて外しています。どれも秘密ではありませんでした。CIでは、PR、push、マージキューが足したコミットだけを見ます。
- osv-scannerは `tools/translation_onnx/requirements.txt` を読みません。torchのローカルの版（`+cpu`）を解決できないためで、そこから配布物に入るものはありません。`osv-scanner.toml` に載っていない通知があると、CIの `vulns` のステップも失敗します（2026-11-21に #835 で決定。PRでの扱いは次の項目）。いま直せない通知は、`osv-scanner.toml` に理由と見直す日（`ignoreUntil`）を書いて例外にします。その日を過ぎると例外が切れて検査が失敗するので、直すか、まだ直せない理由と新しい日を書いて例外を延ばします。2026-11-21の時点の例外は9件で、どれも同じメジャー版の中の更新では直らないものです（保守が終わったクレートと、GTK 3の `glib` 0.18）。
- `vulns` のステップがどこで失敗するかは、2026-12-02に決めました。mainへのpush、毎日の定期の実行、手動の実行では、すべてのロックファイルを見て、勧告があれば失敗します。PRでは、基点からロックファイル、依存のマニフェスト（場所を問わず `Cargo.toml`、`package.json`、`pyproject.toml`）、`osv-scanner.toml` のどれかを変えたときだけ失敗します。ほかのPRでは、勧告は警告として出て、ステップは通ります。そのPRが持ち込んだものではないためです。CIはPRの基点を `--base` で渡します。手元でも `check --scope vulns --base origin/main` で同じように判定します。mainか定期の実行が勧告で落ちたら、エージェントか保守担当者が、勧告を直すPRを出します（[ci-triageスキル](../skills/ci-triage/SKILL.md)）。
- lycheeは `site/` を読みません。ガイドのページはファイルではなく道筋（`requirements` など）でつながっているためで、そのリンクはサイトのビルドのあとの検査（`tools/check_site_anchors.mjs`）が確かめます。リンク先のファイルを消したときは、日付の入った記録の中のリンクを、消す前のコミットに固定したGitHubのリンクに替えます。
- CIでは `crates` だけを別のワークフロー `rust-crates.yml` で実行します。すべての依存の取得が要るので、`Cargo.toml`、`Cargo.lock`、`deny.toml` などを変えたPRと、mainへのpushだけで動きます。

## GitHub Actionsのワークフロー

ワークフローは`.github/workflows/`にあります。2026-11-29の監査（`docs/ci/workflow-audit-2026-11-29.md`、#1541）に、一覧、ワークフローのつながり、名前に頼っているものがあります。次の決まりは、その判断から来ています。

- ワークフローの`name:`は「<まとまり>: <何をするか>」の形にし、「ASTAROT」は付けません。コロンの後は、名前でなければ小文字で始めます。まとまりは、CI（変更の検査）、Release（候補、下書き、mainからの戻し、更新のチャネル）、Publish（バッジ、Bencher、Scorecard、利用者のガイド）、Report（定期の要約）です。GitHubはワークフローを名前の順に並べるので、Actionsのタブでまとまりごとに並びます。
- `workflow_run`は、追うワークフローを名前で見つけます。ワークフローの名前を変えるときは、追う側も同じPRで直します。直さないと`tests/voice/test_security_regressions.py`が落ちます。
- ファイル名は変えません。READMEのバッジ、`tools/prepare_release.py`の来歴の検査、`tools/release_automation.py`がファイル名を使い、ファイル名を変えるとActionsのタブで履歴が分かれるためです。
- ルールセットは、必須のチェックをジョブ名で指定します（matrixがあればその値も入り、`headless (ubuntu-latest)`のようになります）。そのジョブの名前は、ルールセットと一緒にしか変えません。`commit-conventions`は、リポジトリそのものを検査する`repo-checks.yml`のジョブです。
- 両方のOSでmatrixを組むジョブは`ubuntu-latest`と`windows-latest`を使い、そのチェックの名前にもこの名前が入ります。ほかのLinuxのジョブは固定の版（`ubuntu-24.04`）を指定し、GitHubが既定の版を変えても、Linux候補や道具が変わらないようにします。ScorecardはAPIが一覧の名前しか受け付けないので`ubuntu-latest`です。`pipeline-latency.yml`と`bencher-measures.yml`はBencherに送るだけなので、どちらでも構いません。
- キャッシュは既定のブランチ（`main`）でだけ保存し（`Swatinem/rust-cache`の`save-if`、`jdx/mise-action`の`cache_save`）、PRはそれを読みます。`build-linux.yml`と`release.yml`の手動の実行はリリース候補を作るので、キャッシュを戻しません。`tests/voice/test_security_regressions.py`が両方の決まりを確かめます。

## ネイティブ画面の試験

### ネイティブ画面から中核を通る試験

CPUI の設定画面は `cargo test --locked -p astarot-app --test settings_pages` で試験します。Rust の検査でも実行します。設定の保存先を一時フォルダーにし、機器と外部サービスを代替して中核を起動します。CT-42 では、2つの言語設定画面から同じエンドポイントへ変更を送り、拒否の通知と読み直した値を確かめます。CT-43 では画面をメモリー上に描き、ウィンドウ名を入力して、ページの移動後と再起動後に残る値を確かめます。

`native/app/tests/` のほかの試験では、初回設定、メッセージ、停止とミュート、モデル取得の同意、トーク AI の設定を扱います。

### Rustのカバレッジとミューテーションテスト

Rustのカバレッジは [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov)、ミューテーションテストは [cargo-mutants](https://mutants.rs/) で測ります。どちらも `mise.toml` で版を固定しています（`cargo:cargo-llvm-cov`、`cargo:cargo-mutants`。cargo でソースから組むので、初めの1回は数分かかります）。[Issue #550](https://github.com/kein5/astarot/issues/550) と #871 の決定で、使い方は次のとおりです。

- **カバレッジ**: CIの `voice-tests.yml` の `rust-coverage` のジョブが、PRと、mainへのpushごとに、クレートごとの数字を測り、ジョブの要約（Summary）に表で出します。しきい値はなく、数字が下がってもCIは失敗しません。手元でも同じ道具で測れます（`tools/rust_coverage.py`）。
- **ミューテーションテスト**: CIでは回さず、手で回します。回す場面は下の「ミューテーションテストを回す場面」にあります。

```sh
mise install cargo:cargo-llvm-cov cargo:cargo-mutants
rustup component add llvm-tools --toolchain 1.100.1

# カバレッジ（全部のクレート、または --crate で絞る。CIのジョブと同じ表）
python tools/rust_coverage.py
python tools/rust_coverage.py --crate native/ops
python tools/rust_coverage.py --check-ledger   # 試験が通さない行の台帳だけを、ソースと照らす
cargo llvm-cov --locked --manifest-path native/ops/Cargo.toml --summary-only
cargo llvm-cov report --manifest-path native/ops/Cargo.toml --show-missing-lines   # 直前の実行の、通らなかった行

# ミューテーションテスト（ファイルを絞る。パスはCargoワークスペースのルートから書く）
cd native/ops && cargo mutants -j 4 --cargo-arg=--locked --output . -f native/ops/src/downloads/catalog.rs
cd native/core && PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants --in-place --cargo-arg=--locked --output . -f native/core/src/voice_settings.rs -- --lib
```

- カバレッジはクレートごとに、そのクレートの試験だけで測ります。クレートは1つのワークスペースにまとまっていますが、クレートのマニフェストを指定した `cargo llvm-cov` は、そのクレートのファイルだけを報告します。中核の統合試験から通っているコードも、そのクレートの数字には入りません。実機のPipeWireが要る試験（`--ignored`）も入りません。試験が落ちても測れるよう、`tools/rust_coverage.py` は `--ignore-run-fail` を付け、落ちたクレートは表に書きます。
- `tools/rust_coverage.py` は、クレートの試験と集計を2つの段に分けて流します（`cargo llvm-cov --no-report` のあとに `cargo llvm-cov report`）。その間に、llvm-profdata で各プロファイル（`*.profraw`）を読みます。読めないプロファイル（プロファイルを書いている途中で止められた子プロセスのものなど）が1つでもあると、そのクレートの集計全体が止まります。そのため読めないものは外し、外した数を表の Note の列に書きます。読めるプロファイルが1つもないときだけ、そのクレートを測れなかったものとして表に書きます。
- 試験がわざと通さない行（どの入力でも届かない行、呼び出し元が渡さない入力への守り、取得したモデルか ONNX Runtime のライブラリが要る行）は、`tools/rust_coverage_exclusions.toml` に、理由とその行の文字列の指紋（`fingerprint`）と一緒に書きます。最初の表はこれらの行も数え、READMEのバッジもその合計を使います。2つ目の表（Without the ledger's lines）が、これらの行を除いた行の数字です。数え方は llvm-cov と同じです。クロージャーのある行は関数ごとに数えるので、除いた行の数は、LCOVで数えた行の数より多くなります。種類が `not-found` の行もこの数字からは除きますが、行数は別の列に分けて出します。探しても届かなかったというだけで、どの入力でも届かないことの証明にはならないからです（2026-12-02 の決定）。
- 台帳には、CI が測るクレートだけでなく、ワークスペースのどのクレート（`tools/dev.py` の `CARGO_MEMBERS`）の項目も書けます。
- 変更で台帳の項目の行が動いたり、その行の文字列が変わったりすると、その項目はソースと合わなくなります。合わない項目の行は数字に戻り、`python tools/rust_coverage.py --check-ledger` が警告を出して項目を示します。同じ文字列が動いただけのときは、新しい行番号も示します。この検査は開発用CLIの試験（`check --scope tooling`）が流します。ずれた項目は警告だけで、形の誤った項目は失敗にします。項目は、行を動かした変更の中で直してください。新しい項目は `fingerprint` を書かずに検査を流すと、書く値を示します。
- cargo-mutants は、変異のない状態で試験がすべて通らないと何もしません。
- クレートは1つのCargoワークスペースを共有するため、cargo-mutants は `-f` と `examine_globs` をワークスペースのルートからのパス（たとえば `native/ops/src/downloads/catalog.rs`）で照合します。クレートからの相対パス（`-f src/downloads/catalog.rs` など）を書くと1件も一致せず、終了コード0（Found 0 mutants）で終わります。クレート内の `.cargo/mutants.toml` も `--config .cargo/mutants.toml` で指定したときだけ読まれます。また、`--output .` を付けないと結果がクレートのフォルダーではなくワークスペースのルートの `mutants.out/` に書かれ、続けて別クレートを回すと `mutants.out.old/` の回転で前の結果が消えます。
- cargo-mutants は既定でクレートを一時フォルダーに写して変異させます。`native/core` は、兄弟のクレートへの相対パスが通常の依存と試験用の依存で食い違い、写したものがビルドできません。そのため `--in-place`（その場で1件ずつ変異させる）で回します。回している間は、そのクレートのファイルを編集しないでください。
- proptest は、落ちた入力を `proptest-regressions/` に書き残し、次の実行で先に試します。変異させたコードで落ちた入力は残す意味がないので、ミューテーションテストは `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1` を付けて回します。
- `-j` で並列に回すときは、`CARGO_TARGET_DIR` を設定しません。cargo-mutants は並列の作業ごとにクレートを写し、写した先の target でビルドします。`CARGO_TARGET_DIR` があると、並列の作業が 1 つの target を共有し、別の変異のビルドで試験を流すことがあります（2026-11-23 に、別の変異の失敗を「検出」と記録した回がありました）。`--in-place` で 1 件ずつ回す `native/core` は、設定したままでかまいません。`mise run mutation:changed` は、並列の回では `CARGO_TARGET_DIR` を外して渡します。
- 対象は純粋なロジックにし、時刻や待ちに頼る試験のあるモジュールは外します（ミュータントごとに結果がぶれるため）。`-- --lib` を付けると単体の試験だけを流します。統合試験だけが確かめている変異は検出されないので、結果を報告するときは流した試験の範囲も書きます。
- 結果は `mutants.out/` の `caught.txt`（検出）、`missed.txt`（未検出）、`timeout.txt`、`unviable.txt`（ビルドできない変異。分母に入れない）にあります。未検出は1件ずつコードを読み、試験の不足か、どの入力でも結果が変わらない等価なミュータントかを判断します。
- 純粋な関数の境界は、プロパティベーステスト（[proptest](https://proptest-rs.github.io/proptest/)）で確かめられます。版はルートの `Cargo.toml` で 1 か所に固定してあり、クレートは `proptest = { workspace = true, features = ["std"] }` で試験用の依存に加えます。正規化の結果をもう一度正規化しても変わらないこと、保存して読み戻すと同じになることなど、入力を選ばない性質を書きます。性質ごとに、どんな入力でも成り立つ理由をコメントに書きます。CI で試験が長くならないように、ケースの数は proptest の既定のままにします。手元でもっと多くの入力を試すときは `PROPTEST_CASES` を指定します。

### 変えた所のミューテーションテスト

`mise run mutation:changed`は変更したRustコードにcargo-mutantsを実行します。

```sh
mise run mutation:changed                                 # origin/HEAD（origin/main）との分岐点からの変更
mise run mutation:changed -- --base astarot/main          # main を別の名前のリモートで取っているとき
mise run mutation:changed -- --dry-run                    # 何を回すかだけを表示する
```

- 変更は、`--base` と HEAD の分岐点から作業ツリーまでの差分です。コミットしていない変更も入ります。新しいファイルは `git add` してから数えられます。
- Rust: `tools/dev.py` の `NATIVE_CRATES` のうち `src/` が変わったクレートごとに、cargo-mutants の `--in-diff` で差分の中の変異だけを回します。`native/core` は、上の節のとおり `--in-place` で単体の試験（`-- --lib`）だけを流します。
- Survived があっても失敗にはしません。1件ずつ読み、試験の不足か等価なミュータントかを判断します。道具が回せなかったとき（変異のない状態で試験が落ちるなど）だけ失敗します。

### ミューテーションテストを回す場面

[Issue #550](https://github.com/kein5/astarot/issues/550) の Phase 3 で、次のように決まりました（2026-11-23、PR #975 の判断）。CIでは回しません。

- **PR**: Rustのクレートの `src/` を変えたPRでは、`mise run mutation:changed` を回すことを勧めます。必須ではありません。回したら、PRの本文の「確認したこと」に、Survived と NoCoverage の件数と、それを1件ずつ読んだかどうかを書きます（pull-requestスキル）。回さなかったPRは、その理由を書かなくてかまいません（2026-12-09の決定）。
- **正式版の前**: Rustの主なクレート（下の一覧）の全部を回します（releaseスキル）。ベータでは回しません。
  - Rust: 主なクレートの一覧を、節目ごとに全部回します（2026-11-23、PR #982 の判断）。一覧は、#871 と `native/translation/.cargo/mutants.toml` で対象にしてきた、時刻や待ちに頼らない純粋なロジックです。一覧を変えるときは、この表を直します。

    | クレート | 対象 | 流す試験 | コマンド（クレートのフォルダーで） |
    |---|---|---|---|
    | `native/ops` | `src/downloads/` の `catalog.rs`、`speechcpp.rs`、`translation_catalog.rs`、`verification.rs`、`user_models.rs` | 全部 | `cargo mutants -j 4 --cargo-arg=--locked --output . -f native/ops/src/downloads/catalog.rs -f native/ops/src/downloads/speechcpp.rs -f native/ops/src/downloads/translation_catalog.rs -f native/ops/src/downloads/verification.rs -f native/ops/src/downloads/user_models.rs` |
    | `native/core` | `src/voice_settings.rs`、`src/languages.rs` | 単体だけ | `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants --in-place --cargo-arg=--locked --output . -f native/core/src/voice_settings.rs -f native/core/src/languages.rs -- --lib` |
    | `native/tts` | `src/onset.rs` | 単体だけ | `cargo mutants -j 4 --cargo-arg=--locked --output . -f native/tts/src/onset.rs -- --lib` |
    | `native/transcription` | `src/diagnostics.rs` | 単体だけ | `cargo mutants -j 4 --cargo-arg=--locked --output . -f native/transcription/src/diagnostics.rs -- --lib` |
    | `native/translation` | `src/transliteration/` の `hepburn.rs`、`mod.rs`（`.cargo/mutants.toml`。メモリを際限なく使う 10 個の変異は外す） | 全部 | `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants -j 3 --cargo-arg=--locked --output . --config .cargo/mutants.toml` |
    | `native/net-transport` | `src/url.rs`、`src/proxy.rs`（`--exclude-re` で、メモリを際限なく使う `percent_decoded` の 2 個の変異は外す） | 単体だけ | `PROPTEST_DISABLE_FAILURE_PERSISTENCE=1 cargo mutants -j 2 --cargo-arg=--locked --output . -f native/net-transport/src/url.rs -f native/net-transport/src/proxy.rs --exclude-re 'replace \+= with \*= in percent_decoded' -- --lib` |
- **結果の置き場**: 全体を回した結果は Issue に残します。いまは #550 にコメントし、#550 を閉じたあとは、節目ごとに記録の Issue を立てます。リポジトリの文書には置きません。数字は計測した条件（版、並列数、機材）に左右され、文書に置くと保証のように読まれやすいためです。報告には対象の範囲と条件を添え、スコアを品質の保証として書きません。

## UIの文言と翻訳の検査

`locales/en.yml` と `locales/ja.yml` を一緒に更新します。`native/i18n` のビルドで YAML から Fluent に変換します。`cargo run --locked -p text-gates -- i18n` でキーの欠落、空の値、埋め込み変数と Rust の未翻訳文字列を確認します。意図的に訳さない場合は検査の除外リストに理由を残します。Linux の CI は Cargo.toml で固定した Segal の翻訳も確認します。旧画面専用の検査4件は試験用の入力だけに適用します。

## 文章の検査（docs/writing）

文章の決まりの正本は [日本語の文章ルール](writing/japanese-guideline.md) と [英語の文章ルール](writing/english-guideline.md) です。そのうち形で確かめられる決まりを、`tools/text-gates/src/writing.rs` が検査します。`check --scope text` に含まれ、`check`（軽量チェック）とCIでも動きます。見つけたものごとに、ファイル、行、決まりと、`error` か `warning` かを表示します。失敗にするのはエラーだけです。警告だけなら終了コードは 0 のままで、CIでは GitHub の注記として出ます。

```sh
cargo run --locked -p text-gates -- writing                      # 検査だけ
cargo run --locked -p text-gates -- writing --inventory          # 見つかったものを決まりごと、場所ごとに数える
cargo run --locked -p text-gates -- writing --update-baseline    # 違反を直したあとに基準を書き直す
cargo run --locked -p text-gates -- writing --file <ファイル>     # PRの本文や報告のように、リポジトリの外の文章を確かめる（--user で利用者向けとして読む）
```

- 読むのは、gitが管理する Markdown、マニュアルの `.mdx`、`locales/*.yml` の文言です。コードブロック、インラインのコード、URL、リンクの行き先、HTML、引用（`>` の行）は読みません。生成するファイルと外から持ってきたファイルは `tools/writing_gate/exceptions.yml` で外します。コードのコメントは、ガイドラインの対象ですが、いまは読みません（2026-11-23 の決定）。
- 決まりは `tools/text-gates/src/rules.rs` にあり、それぞれがガイドラインのどの節から来たかを書いています。日本語の決まりは仮名を含む行に、英語の決まりはラテン文字だけの行に当てます。利用者向けの決まりは、`site/`、`docs/readmes/`、リリースノート、`locales/` に当てます。
- 両方の言語を並べる見出しは、英語を先に書きます（「Summary / 概要」。2026-11-23 の決定）。
- リリースノート（`docs/release-notes/<版>.md`。README は除く）は改行も検査し、日本語の節（0.6.0 までのノート。0.7.0 からは英語のみ）は読点も検査します（`tools/text-gates/src/writing.rs`。2026-11-25 に PR #1157 で決定）。括弧の外に「、」が4つ以上ある日本語の文と、文の頭の短い名詞の主題のあとの間を置くだけの読点（「Windowsでは、」）を指摘します。条件や目的のあとの読点は指摘しません。段落は1行に書き、ブロックの間は空行1つにし、見出しの前後に空行を置き、行末に空白も「：」も置きません。ベータ版のノートはリポジトリにないので、`docs/release-notes/` の下にコピーして検査し（`--file docs/release-notes/<ファイル> --user`）、終わったらコピーを消します。
- 文書の中で、悪い例として避ける形を挙げる所は、目印で外します。理由が要ります。

  ```md
  <!-- writing-exempt-start: 悪い例として避ける形を挙げている -->
  ...
  <!-- writing-exempt-end -->
  | サーバ | サーバー | <!-- writing-exempt: 悪い例 -->
  ```

  行の末尾に置いた目印はその行を、それだけの行に置いた目印は次の行を外します。

- エラーと警告は次のように分けます（2026-12-02 の決定）。
  - エラーにするのは、例外の形の誤り（`exceptions.yml` の項目に path か reason がない、`writing-exempt` の目印に理由がない、`writing-exempt-start` に `writing-exempt-end` がない）と、リリースノートの改行の新しい違反（`release-notes-breaks`）です。例外の形の誤りは検査から外すものの記録を崩し、改行の違反はノートを貼り付けた先での形を崩すおそれがあるためです。
  - 警告にするのは、ほかの決まり（表記、用語、文体。リリースノートの読点も含む）の新しい違反と、基準より減った件数です。指摘されたものは自分で書いた文章と触った文書の中で直します。
- 検査を始めたときにあった違反は `tools/writing_gate/baseline.json` に、ファイルと決まりと語ごとの件数で記録してあります。その件数を超えない分は表示しません。件数が減ったときは、`--update-baseline` で基準を書き直すまで警告を出します。基準は違反を直したPRの中で書き直すか、決まった間隔でまとめて書き直します（2026-12-02 の決定）。`--update-baseline` はその時点のすべての指摘を基準に入れるので、新しい警告も入ります。前の基準を超えて入れたものは一覧に出します。その一覧と `baseline.json` の差分を読んでからコミットします。
- 既存の違反は文書を触ったついでに直します。基準に入っているものも含めて一覧にするには、`--file <文書>` を使います（利用者向けの文書には `--user` を添えます）。場所ごとに別のPRで直すという 2026-11-23 の計画は、2026-12-02 に取り下げました。
- 文書の立場、結論が先にあるか、論の向き、推敲で意味を変えていないかのように、人が判断する決まりは検査しません。ガイドラインの最後の確認の節（「書いたあとの確認」「Checklist」）で確かめ、PRの本文の「確認したこと」に、通したことと結果を書きます（pull-requestスキル）。

## 2か国語の文書の検査

人が読む文書は英語版を正本とし、日本語版は英語版から作ります（[AGENTS.md の「English and Japanese」](../AGENTS.md#english-and-japanese)）。エージェントだけが読む `AGENTS.md`、スキル、`docs/agent-tools.md` は英語版のみです。`jp-writing` スキルだけは題と本文を日本語で書き、description はほかのスキルと同じく英語で書きます（2026-12-09の決定）。この決まりのうち機械で確かめられる構成の部分を、`tools/bilingual_docs.py` が検査します。`tests/devtools/test_bilingual_docs.py` を通して `check --scope tooling` に含まれるので、軽量チェックとCIでも動きます。失敗するとファイルと行と、食い違った所を表示します。

```sh
python tools/bilingual_docs.py --check
```

- 読むのは、ルートの `*.md` と、`docs/` と `skills/` の Markdown です。2か国語のファイルはどれも、英語版、`---` の行、`# <題>（日本語版）` で始まる日本語版の順に並び、英語版の題の下から日本語版の題へリンクします。
- 2つの題より下の見出しは、同じ順に1つずつ対になります。対の見出しは、階層が同じで、英語の見出しが番号で始まればその番号が同じで、インラインのコードと絵文字も同じです。英語版の見出しには仮名を使いません。
- `AGENTS.md`、スキル、`docs/agent-tools.md` は、何とも比べません（`AGENT_ONLY`。パスのパターンで挙げます）。日本語版（`（日本語版）` で終わる題）か日本語の見出しがあると、検査が失敗します。`jp-writing` スキルは別に挙げてあります（`JAPANESE_ONLY`）。題は `（日本語版）` で終わらず、本文は日本語です。どのスキルも（`jp-writing` スキルも含みます）、front matter の description を空にせず、英語で書き、1,024 文字に収めます。引用符で囲まず、ブロック（`>` か `|` と、そのあとの字下げした行）でもないときは、`: ` と ` #` を入れず、YAML の記号（`[`、`]`、`{`、`}`、`,`、`#`、`&`、`*`、`!`、`%`、`@`、バッククォート、ブロックを始めない `|` と `>`、空白の前の `-`、`?`、`:`）で始めません。引用符で始めた description は、値の終わりで同じ引用符を閉じます。検査は、引用符で囲んだ値も、囲まない値も、ブロックの値も、複数の行にわたる全体を読みます。値が `description:` の次の行から始まるときも同じです。front matter を YAML として解析するわけではないので、ほかの間違いは通ります（タブで字下げした行がその例です）。YAML より厳しい所もあります（値のあとのコメントは、YAML では捨てられますが、検査は失敗にします）。この検査は、日本語かどうかを仮名（ひらがなとカタカナ）だけで見分けます。`## 設定` のように漢字だけで書いた見出しや description は通ります。本文も読まないので、本文にもう一方の言語の段落が入っても通ります。見出し、description、本文、front matter のほかの部分は、レビューで確かめます。
- 2つの版が同じことを言っているかは確かめられません。言語の違う2つの文が同じ意味かを形で判断することはできないので、検査は構成までです。意味は、決まり（まず英語を変え、日本語を同じPRで合わせる）とレビューで担います。PRを出す前に、2つの版を読み比べます。
- 共通の形の外にあるファイルは、理由と一緒に道具の中に挙げてあります。法的な文書と行動規範（`EXEMPT`）、英語だけで書く `CHANGELOG.md` と、0.7.0 から英語だけで書くリリースノート（`ENGLISH_ONLY`。パスのパターンで挙げ、0.6.0 までのノートの日本語版は検査しません。2026-11-29 の決定）、日本語版を1段下げて置くコミュニティのファイル（`SHIFTED`）、`README.md` と `docs/readmes/` の日本語版（`PAIRS`）、英語版を書くまでのあいだ日本語版にだけある節（`JAPANESE_ONLY_SECTIONS`）です。その節に英語版を書いたときのように、項目の元のファイルが変わると、項目を消すまで検査が失敗します。どのファイルにも当たらない `ENGLISH_ONLY` と `AGENT_ONLY` のパターンも失敗にします。
- 画面の文言（`locales/`）には専用の検査があります（[UIの文言と翻訳の検査](#uiの文言と翻訳の検査)）。

## VRの機器なしでVRの処理を試す

0.5.0からVRのオーバーレイはRustの中核（`native/vr-overlay`、`native/openvr-client`）が扱います。中核の試験は偽のSteamVR（`native/vr-overlay` の `runtime::fake::FakeVr`）を使います。コントローラの姿勢とボタンを持ち、置いたオーバーレイの位置からレーザーの当たりを答えます。試験は `native/vr-overlay/tests/interaction.rs` と `native/core/tests/vr_overlay.rs` で、`check --scope rust` に含まれます。詳しくは[クレートのREADME](../native/vr-overlay/README.md)にあります。

Pythonのバックエンドの偽のSteamVR（`src-python/test/fake_openvr.py`）と、それをバックエンドに差し込む `tools/run_with_fake_vr.py` と `tools/fake_vr_site` は、0.6.0でバックエンドと一緒に消しました（#285）。0.5.0のアプリはPythonのバックエンドを起動しないので、これらはアプリのVRにはつながっていませんでした。アプリ全体を偽のSteamVRで動かす手順は、今のところありません。

## EditorConfigとコミット形式

`.editorconfig` はUTF-8、LF、末尾改行を指定します。基本の字下げは空白4個、JSON/YAML/TOML/HTML/CSS/SCSSは2個です。Markdownの末尾空白、patch/diffの空白と末尾改行は意味があるため、一律削除を避けています。適用はエディターで今後編集するファイルが対象です。UIのTypeScriptとJavaScriptは、Biomeは`biome.json`が対象にするJavaScriptのツールを整形します。

CocogittoはConventional Commitsを扱うツールで、コマンド名が `cog` です。例えば `feat(dev): add developer checks` は機能追加、`fix(tts): preserve cancellation state` は不具合修正を表します。形式は[Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/)に従います。

```sh
# この複製にGitのフックを入れる（hk.pkl。commit-msgとpre-commit。中身は hk install）
python tools/dev.py setup --scope hooks

# メッセージだけを検証。コミットは作らない
cog verify "feat(dev): add developer checks"

# 基点はローカルに存在するrefを明示する
python tools/dev.py check --scope commits --base origin/main

# 次のリリースの変更を、書き込まずに表示する
python tools/changelog.py print
```

フックは不正な形のメッセージをコミットの前に拒否します。マージのコミットと、`fixup!`・`squash!`・`amend!` のコミットは通します（後者はCIで拒否されます）。種別の選び方、フックの入れ方、困ったときの対処、CHANGELOGの分類とリリースの手順は [CONTRIBUTING.md](../CONTRIBUTING.md) の「Commit messages」と「Changelog and releases」にあります。

CLIは指定refとHEADの共通祖先を求め、その後のコミットだけを `cog check` に渡します。基点がない場合は終了コード2で止まり、自動fetchや全履歴への切替はしません。CIでは対象PRのbase/headを取得した状態で実行します。取得深さが足りず共通祖先が見つからない場合も停止します。

既存履歴を遡って形式を直す必要はありません。引数なしの `cog check` は全履歴を調べるため、通常は上記の範囲指定を使います。merge commitは設定で除外し、fixup commitは除外しません。CIはPRのコミットと、mainへpushされたコミットを検査します。[履歴検証](https://docs.cocogitto.io/guide/check.html)、[Gitフック](https://docs.cocogitto.io/guide/git_hooks.html)、[changelog](https://docs.cocogitto.io/guide/changelog.html)の公式手順も参照できます。

`CHANGELOG.md` は正式版のリリースを準備するときに `tools/changelog.py` が書きます。載せるのは正式版だけで、前の正式版からの変更をまとめます。ベータ版のノートは、前のタグからのコミットで作ります。コミットの解析はCocogittoの `cog changelog` に任せ、利用者向けと内部向けの分類と書式をこのスクリプトが決めます。種別ごとの見出しは `cog.toml` の `[commit_types]` にあります。試験は `tests/devtools/test_changelog.py` です。

開発CLIはフックを自動では入れません。入れるときは、開発者が `setup --scope hooks`（[hk](#gitのフック)）を実行します。hkを使わないときは、`cog install-hook commit-msg` で `cog.toml` の同じ検査を入れられます（2026-11-21、#837の判断2でhkに寄せました）。履歴を書き換える `cog edit`、版とタグを作る `cog bump`、commit/push、公開hookも開発CLIに含めません。版は今までどおり `native/app/Cargo.toml` で決めて `python tools/update_version.py` で反映し、タグはGitHub Releasesの下書きを公開したときにできます。

## Gitのフック

`hk.pkl` は、hkで動かすGitのフックの設定です。使うときは、複製ごとに一度 `python tools/dev.py setup --scope hooks`（`mise run setup:hooks`。中身は `hk install`）を実行します。開発CLIは、ほかの準備やチェックではフックを入れません（2026-11-21、#837で決定）。Git 2.54以降では、`.git/hooks/` を書き換えずにGitの設定（`hook.<名前>.command`）として入ります。入ったフックはmiseのshimを通るので、hkも各手順の道具も `mise.toml` の版で動きます（先に `mise install`）。

| フック | 手順 | 確かめること |
| --- | --- | --- |
| pre-commit | gitleaks | ステージした変更の鍵やトークン。見つけた値は表示しない |
| pre-commit | actionlint（shellcheckを含む）、zizmor | 変えたワークフローと自前のアクション。`check --scope workflows` と同じ設定 |
| pre-commit | Biome | 変更した JavaScript ツールのlintと整形。`check --scope ui` と同じ設定（`biome.json`）で、対象外のファイルは読まない。まだ直していない規則は警告なので、コミットは止まらない |
| pre-commit | spec-diagrams | 仕様の参照の図のページ（`crate-dependencies.md`、`state-machines.md`）と、その元。`check --scope tooling` と同じ検査（`python tools/spec_diagrams.py --check`）で、Cargoのマニフェスト、`native/`、図のデータのファイル、ページを変えたコミットで動く。元を変えて `mise run diagrams` をしていないコミットは、ここで止まる |
| pre-commit | lychee | 変えたMarkdown（`site/` を除く）のリンク。外部のサイトには問い合わせない |
| commit-msg | cocogitto | Conventional Commits（`cog.toml`）。`cog.toml` のフックと同じく、`fixup!`、`squash!`、`amend!` のコミットは通す（CIは拒否する） |

- どの手順もファイルを書き換えません。1回だけ飛ばすときは `HK=0 git commit ...` です。
- コミットメッセージのフックはhkに寄せました（2026-11-21、#837の判断2）。hkを使わないときは `cog install-hook commit-msg` でも入れられます。両方を入れた複製では、Git 2.54以降ではメッセージを2回確かめます（害はありません）。hkのcommit-msgは、`git rebase --autosquash` のために `fixup!` などのコミットを通す手順をシェルで書いているので、Windowsでも `sh` で動かします。
- すべてのファイルに流すときは `hk run pre-commit --all` です。gitleaksはそのときもステージした変更だけを見ます。コミットの範囲は `check --scope secrets` で確かめます。
- gitleaks以外の手順は、ステージした内容ではなく、作業ツリーにあるファイルを読みます。`hk.pkl` はhkの `stash` を既定の `none` のままにしているので、ステージしていない変更はそのまま残ります。`mise run diagrams` で作り直した図のページをステージしないままにすると、spec-diagramsは通り、コミットには古いページが残ります。ページは元の資料と一緒にステージします。
- `check --scope hooks` は `hk.pkl` を `hk validate` で確かめます。初回は、固定した版のhkの設定のパッケージをGitHubのリリースから取得します。
## CIでの利用と再現性

CIのワークフローはNode、Rust、Python、uv、Cocogitto、それに[リポジトリの検査](#リポジトリの検査)の道具を `jdx/mise-action`（コミットSHAで固定）で入れます。版は `mise.toml`、取得するファイルとSHA-256は `mise.lock` から読むので、開発者の手元と同じ版になります。ジョブごとに必要なツールだけを `install_args` で選びます。uvを使うジョブは `UV_PYTHON_PREFERENCE=only-system` と `UV_PYTHON_DOWNLOADS=never` を付け、miseのPythonを使わせて、uvが別のPythonを取得しないようにします。署名の秘密情報を扱う `prepare-release.yml` では、書き込みのできるトークンをmise-actionに渡さず、キャッシュも使いません。

CIでは準備と検証を分けます。例えば、依存を導入した後は次のように同じコマンドを呼べます。WindowsではPython実行ファイルを `.venv\Scripts\python.exe` に変更します。

```sh
python tools/dev.py check --scope tooling
python tools/dev.py check --scope voice --python .venv/bin/python
python tools/dev.py check --scope lint --python .venv/bin/python
python tools/dev.py check --scope ui
python tools/dev.py check --scope integration
python tools/dev.py check --scope commits --base origin/main
```

このCLIはvoice gateのコンパイルを代行しません。Linux CIの `tools/build_voice_gate.py` と必要なOS依存の準備は既存の手順を維持します。ブラウザ試験、ネイティブアプリ、実GPU、マイク、配布物の受け入れ試験も別の明示的な工程です。

Linuxの補助プログラムは3つです（`astarot-voice-gate`、`astarot-source-bridge`、`astarot-screen-capture`）。次の `mise run build:voice-gate`（`tools/build_voice_gate.py`）が、これらを `build/` に作ります。`build/` の補助を使うのは、ソースから起動したアプリと、専用のPipeWireのグラフで流すRustの試験（`native/audio-routing` の `voice_gate_private` など。voice CIのLinuxのジョブ）です。`check --scope voice` のPythonの試験は、使う補助を一時フォルダーに自分でコンパイルするので、`build/` の補助には頼りません。どちらにも、Cコンパイラー、pkg-config、PipeWireの開発ファイル（`libpipewire-0.3`）が要ります。

検証済みの音声基盤はPipeWire 1.6.10とWirePlumber 0.5.18です。Ubuntu 24.04標準のPipeWireのAPIでは補助をコンパイルできないので、CIは固定の版を隔離した場所に作ってから組みます（`tools/ci/use_private_pipewire.sh`）。[Linuxビルド手順](internals/linux-build-pipeline.md)の隔離セットアップは、固定ハッシュの公式ソースから必要な版を作ります。ホストの音声サービスは変更しません。Python用の `setup --scope headless` とは別の明示操作です。

```sh
mise run build:voice-gate
mise run check:voice
```

ソースから起動したアプリでRVCを使うときは、RVCのワーカーも `build/` にビルドします（Rustが必要です。WindowsとLinuxのどちらでも同じです）。ワーカーはONNX Runtimeを持たず、アプリが同意のうえで取得した実行環境から読み込むので、このビルドは何もダウンロードしません。配布物のビルド（`tools/build_linux.py`、`tools/build.bat`）はこれを自動で実行します。

```sh
mise run build:rvc-worker
```

アプリ内のVOICEVOX（ADR-019）も、同じようにワーカーを `build/` に置きます。ワーカーはVOICEVOXのファイルを持たず、アプリが同意のうえで取得したC API、VOICEVOX用のONNX Runtime、辞書を読み込むので、このビルドも何もダウンロードしません。配布物のビルドもこれを実行します。

```sh
mise run build:voicevox-worker
```

`native/rvc-runtime` 自体の試験（`cargo test`）は、ビルド時に `ort` がONNX Runtimeを取得します。手順は[クレートのREADME](../native/rvc-runtime/README.md)にあります。

npm、Cargo、Pythonの依存はそれぞれ `package-lock.json`、`Cargo.lock`、`uv.lock` を使います。Pythonの検証対象はロックにある配布アーカイブとGitのcommitです。Node、Rust、Python本体、uv、Cocogittoの版は `mise.toml` で固定します。ソースビルド時に隔離環境へ追加されるビルド依存とOSライブラリは固定しません。同じビット列の配布物や全機種での動作を保証するものではありません。検証記録には `doctor --json` の結果、実行scope、commit、OSを併記します。

### CIでの中核の試験の再試行

CIの `core-integration` は、`native/core` の試験をcargo-nextestの `ci` プロファイルで流します（ワークスペースの `.config/nextest.toml`）。JUnitの報告を書き、再試行で通った試験があれば、ジョブの要約に一覧で出して、実行に警告を付けます（`tools/ci/nextest_flaky_summary.py`）。

- 2026-11-23からは、どの試験も再試行しません。それまでは、決まった時間で待つために遅いランナーでときどき落ちる試験（#861）の10個を、2回まで再試行していました。待ち方を直したあと、LinuxとWindowsで続けて流して落ちないことを確かめ、#861に記録して一覧から外しました。
- また再試行させる試験が出たら、先にIssueに理由を書き、`.config/nextest.toml` に `[[profile.ci.overrides]]`（`filter` と `retries`）を足します。`filter` には `package(astarot-core)` も入れます。落ちなくなったとIssueに記録したら外します。
- 手元の `python tools/dev.py check --scope rust` は既定のプロファイルで流すので、再試行しません。

### CIの失敗の週ごとの集計

「Report: weekly CI failures」（`.github/workflows/ci-failures.yml`）は毎週月曜に動きます。前の日まで（UTC）の7日間のCIの失敗を数えるので、週ごとの集計は隙間なくつながります。結果はジョブの要約に出します。対象は既定のブランチ（`main`）へのpushとPRの実行です。最初の表は、ワークフローとジョブごとに、落ちた試行の数と、同じ実行の再実行で通った数を出します。再実行で通ったものは、揺らぐ試験か一時的な障害です。続けて、落ちたジョブのログを読み、揺らぐ試験を名前で一覧にします（[揺らぐ試験](#揺らぐ試験)）。手元では `python3 -m tools.ci_failures --days 7` で同じものが出ます（`gh` のログインが要ります）。`--no-logs` を付けると最初の表だけを出します。

### 揺らぐ試験

落ちたあと、実行の再実行で同じジョブが通った試験を、揺らぐ試験と呼びます。同じコミットで両方の結果が出たということです。CIは落ちた試験を再試行しません（#1028）。そこで、揺らぐ試験を見つけ、担当と期限を付け、直すか隔離します（#1073）。

#### 週ごとの実行が見つける方法

週ごとの実行は、試験を流すワークフローの落ちたジョブのログを読み、cargo test、cargo-nextest、pytest、unittestの出力から、落ちた試験の名前を取り出します（`tools/flaky_tests.py`）。再実行で通ったと数えるのは、通った試行のログがその試験をまた「落ちた」と出していないときだけです。失敗してもよい手順（`continue-on-error`）は、通ったジョブの中でも落ちることがあるためです。試験は、ファイルとファイルの中の名前で呼びます。たとえば `native/adapters/tests/obs.rs::the_page_refuses_invalid_tokens` や `tests/integration/startup.spec.ts::<題>` です。ログは、落ちたジョブのものと通った試行のものを合わせて1週に300件まで、それぞれ1回だけ、再実行で通ったジョブのものから読みます。ログ1件がAPIの要求1回で、`GITHUB_TOKEN` は1時間に1,000回までだからです。読めないログがあっても残りは読み続けます。読めなかった落ちたジョブのログと通った試行のログの数は要約に出し、通った試行のログを読めなかった試験は、再実行で通ったと数えません。各回の記録は成果物 `flaky-tests` として90日残り、次からの回がそれを読み戻すので、一覧は直近28日を見ます。週ごとの実行が落ちたと読んだ実行が、そのあとで再実行されて通ることもあります。そこで各回は、その週の前の3日に作られた実行も読み直し、再実行で通ったと分かった失敗と、前の回が見なかった後の試行で落ちたジョブを記録に残します。

#### 一覧と担当と期限

ジョブの要約に、直近28日に再実行で通った試験を、週ごとの実行の記録が届く範囲で並べます（下の限りを見ます）。どの試験にも担当と期限が付きます。

過去のログに限り、旧画面の試験も分類します。
- 期限は、再実行で通った最初の失敗から14日後です。期限の翌日から、期限を過ぎたものとして扱います。日付は週ごとの実行が動いた日（UTC）で数えます。
- 一覧に残っている間は、その失敗が28日より古くなっても、試験は最初の日を保ちます。各回が試験ごとの最初の日を残し、次からの回がそれを読み戻すためです。28日の間、落ちて再実行で通ることがなかった試験は、一覧から外れます。

2つ目の表には、その週に2つ以上のブランチで落ち、一度も再実行で通らなかった試験を並べます。多くは、いくつかのブランチに広がった退行なので、それだけでは期限を付けません。退行はたいてい1日か2日の間だけ落ちるので、表は落ちた日の多い試験を先に並べます。目を通し、揺らぐものは手で一覧に足します（下の `state = "open"`）。

記録が欠けると、一覧はすべてを覆いません。週ごとの実行が動かなかったり成果物を残せなかったりすると、その週が抜けます。実行が読めなかったログ（要約に数が出ます）も同じです。そこにだけ出た試験は一覧に入らず、期限の手順もその試験なしで通ることがあります。要約には、読んだ前の回の数が出ます。28日の中の週の数より少ないときは、Actionsの一覧で抜けた週ごとの実行を探します。抜けた週の試験を見るには、手元で `python3 -m tools.ci_failures --days <日数>` を、その週の始まりまで届く日数で流します。日数は前の日までを数え、`--days 28` なら一覧が読むすべての週を覆います。

#### 期限までにすること

担当は試験を直すか隔離し、どちらにしたかを同じPRで `tools/flaky_tests.toml` に書きます。

| 決めたこと | すること | `tools/flaky_tests.toml` の項目 |
|---|---|---|
| 直す | 原因を見つけて直します。決まった時間でなく、試験が確かめる出来事を待ちます（[testingスキル](../skills/testing/SKILL.md)の「揺らがない試験を書く」）。一時的なブランチのワークフローで試験を何度も流し、もう落ちないことを示します（#861） | `state = "fixed"`。`fixed`（直しがmainに入った日）と `pull_request` |
| 隔離する | 飛ばす理由に追跡用のIssueを書き、`tools/flaky_tests.toml`に記録します。 |

- CIの手順が `--ignored` で流す試験（OSの本物の鍵の保管場所や、専用のPipeWireのグラフの試験）は、`#[ignore]` では飛ばせません。その試験は、流している手順の中で隔離します。
- `state = "open"` に `deadline` と `reason` を付けると、ログからは揺らぐと分からなかった試験を一覧に入れたり、試験の期限を延ばしたりできます。`owner` は、担当がファイルのある側と違うときだけ書きます。
- 直した試験については、`fixed` の日までの失敗を一覧に入れません。その日のあとで落ちて再実行で通ったら、新しい期限で一覧に戻ります。

一覧の試験が期限を過ぎ、決めたことが書かれていない間は、「Fail while a flaky test is past its deadline」の手順が週ごとの実行を失敗にし、その試験ごとにエラーを出します。前の回の記録が読めなかったときと、ジョブのログの要求が失敗したときも、この手順は失敗します。そこにだけある試験が期限を過ぎているかもしれないためです。ワークフローを流し直します。上限で読まなかったログは、警告を出すだけです。開発CLIの試験が流す `python3 tools/flaky_tests.py --check` は、`tools/flaky_tests.toml` の形と、隔離した試験のファイルにその試験とIssueの番号があることを確かめます。期限と日付は比べないので、この検査が時間の経過だけでPRを赤くすることはありません。

#### 数の報告

正式版の前に、ミューテーションテストの結果と一緒に、週ごとの数を記録のIssue（いまは#550。[testingスキル](../skills/testing/SKILL.md)のとおり）にコメントします。`python3 tools/flaky_tests.py --trend` が、直近90日の週ごとの実行の成果物から数を出します。手元に落としたジョブのログで落ちた試験の名前を見るには、`python3 tools/flaky_tests.py --log <ファイル>` を使います。

ログが試験の名前を出さない失敗（ビルドの誤り、時間切れになった手順、入らなかったパッケージ）は、最初の表にだけ出ます。

### OpenSSF Scorecardによる計測

「Publish: OpenSSF Scorecard」（`.github/workflows/scorecard.yml`）が、既定のブランチ（`main`）で[OpenSSF Scorecard](https://scorecard.dev/)を実行します。実行するのは、pushのたび、毎週水曜、ブランチの保護の規則が変わったとき、手動で動かしたときです。READMEのバッジが表示する点数を公開し（[結果の画面](https://scorecard.dev/viewer/?uri=github.com/kein5/astarot)）、指摘をSecurityタブのcode scanningに上げます。結果（SARIF）は、実行のアーティファクトにも5日間残ります。

ScorecardのAPIが受け付けるのは、決まり（[Workflow Restrictions](https://github.com/ossf/scorecard-action#workflow-restrictions)）を守ったワークフローが出した、既定のブランチの結果だけです。そのため、ほかのワークフローと違い、ジョブはAPIが受け付けるランナーの名前の`ubuntu-latest`で動かし、`env`、`defaults`、`run`のステップを持ちません。この決まりは`tests/voice/test_security_regressions.py`で固定しています。既定のブランチを`main`から変えるときは、ワークフローのブランチも変えます。
