# Tests and quality measurements

[日本語版](#テストと品質計測の概要日本語版)

This document is the authoritative description of the shields in `README.md` and `docs/readmes/README.ja.md` that show test status, line coverage and mutation score. It covers what each shield means, which tests fall in each kind, how they are measured, where the JSON comes from and how it is updated.

## The three kinds of tests and what falls in each

ASTAROT counts its tests in three kinds: unit tests, integration tests and E2E tests. The Python tests that check the developer tools and the packaging contracts are not in these three. They are listed as a separate group.

| Kind | Tests | What they check | Where they run | When they update |
|---|---|---|---|---|
| Unit tests | The tests in the Rust sources (`native/*/src`, `src-tauri/src`) and the Vitest tests of the UI logic (`src-ui/logics/**/*.test.*`) | The behavior of one function, state machine, settings parser, routing calculation and the like | CI (`voice-tests.yml`, `app-tests-windows.yml`, `build-linux.yml`) | Voice tests on pushes to main. Windows Tauri on matching pushes and pull requests. Linux candidates on pull requests after scope checks. Both builds also run manually |
| Integration tests | Rust's `native/*/tests` (`core-integration`, `crates`, and the PipeWire tests in `headless`) and the Vitest tests of UI components and routes (`src-ui/views/**/*.test.*`, `packages/segal/`) | Several parts together: modules, the real core, fake services, PipeWire and UI components | CI (`voice-tests.yml`) | Each push to `main` |
| E2E tests | The screen tests through the real core and Playwright (`tests/integration/`), the update tests with the real Windows installer (`tests/installer/`), the acceptance tests on the real app (`tools/native_acceptance.py`) and the SERGULATH suite on real hardware (a Windows PC and a Steam Frame) | A whole sequence in the real app, the real installer and a real headset | CI (`voice-tests.yml`, `installer-update-tests.yml`) and real hardware | Playwright on pushes to main and pull requests. Installer tests on matching pull requests and manual runs. The acceptance tests on the real app and SERGULATH run at milestones, such as after a beta is published and before a stable release (they do not update on each push) |
| Developer tools and packaging contracts (separate group) | `tests/devtools/`, `tests/voice/`, `tools/i18n_gate/i18n_gate.test.mjs`, `tools/writing_gate/writing_gate.test.mjs` | The developer CLI, the catalogs, the packaging policy, the licenses, and the gates for documents and UI text | CI (`voice-tests.yml`) | Each push to `main` |

## Counts by kind (as of 2026-11-24, `develop`)

The counts are kept in this table, not on the shields. Record each result on real hardware with its environment and the date of the check.

| Kind | Suite | Count (approximate) | Where it runs |
|---|---|---:|---|
| Unit tests | UI logic (`src-ui/logics/**/*.test.*`) | 126 files, 1,224 tests | CI (Linux, Windows) |
| Unit tests | The tests in the Rust sources (`native/*/src`, 18 crates at that snapshot; current list in `NATIVE_CRATES` of `tools/dev.py`) | 929 (`#[test]` and `#[tokio::test]` definitions) | CI (Linux, Windows) |
| Unit tests | The tests in the Tauri app's sources (`src-tauri/src`) | 123 | CI (Windows `app-tests-windows.yml`, Linux `build-linux.yml`) |
| Integration tests | UI components and routes (`src-ui/views/**/*.test.*`) | 143 files, 950 tests | CI (Linux, Windows) |
| Integration tests | Rust integration tests (`native/*/tests`, 15 crates) | 837 (`#[test]` and `#[tokio::test]` definitions) | CI (Linux, Windows) |
| E2E tests | Playwright and the real core (`tests/integration/*.spec.ts`) | 11 (Chromium, WebKit) | CI (Linux, Windows) |
| E2E tests | Update scenarios with the Windows installer (`tests/installer/`) | 1 suite (the real NSIS installer) | CI (Windows `installer-update-tests.yml`) |
| E2E tests | Acceptance tests on the real app (`tools/native_acceptance.py`, `tests/platform/`) | 5 groups, 23 tests | Real hardware (Linux desktop) |
| E2E tests | SERGULATH suite on real hardware (`kein5/sergulath`) | Depends on the suite's definition | Real hardware (Windows PC and Steam Frame) |
| Developer tools and packaging contracts (separate group) | `tests/devtools/` | 319 | CI (Linux, Windows) |
| Developer tools and packaging contracts (separate group) | `tests/voice/` | 201 | CI (Linux, Windows) |
| Developer tools and packaging contracts (separate group) | `tools/i18n_gate/`, `tools/writing_gate/` | 2 files, 29 tests | CI (Linux, Windows) |

### When the E2E results on real hardware update, and how current they are

The SERGULATH suite and `tools/native_acceptance.py` run on real hardware (a Windows PC and a Steam Frame, or a Linux desktop), so they do not update on each push to `main`. They run at milestones, such as the check on real hardware after a beta is published and before a stable release.

The first E2E shield is added once the results of a SERGULATH run on real hardware are recorded. As of 2026-12-03 no result is recorded for any version from `0.7.0-beta.1` to `0.7.0` (none in the issues and pull requests of this repository, in [Issue #550](https://github.com/kein5/astarot/issues/550) or in `docs/testing/badges/`), so the README has no E2E shield. When the results on real hardware get old, the shield's text carries the date of the last check, so that readers can tell how current it is (for example, `passing (2026-11-24)`).

## Line coverage and mutation score

The scores do not guarantee quality. They are a measure for finding what the tests miss.

| Measure | Scope | First or baseline value | Date and conditions | Source |
|---|---|---|---|---|
| UI line coverage | `src-ui/**/*.{js,jsx,ts,tsx}` (without the tests, the test harness, the type declarations and `.css.ts`) | 83.2% (12,219 of 14,682 lines) | 2026-11-24, `develop` `711b2a793`, `npm run test:coverage` (Vitest v8) | Updated by CI (`voice-tests.yml` → `publish-badges.yml`) |
| Rust line coverage | `NATIVE_CRATES` in `tools/dev.py` (17 crates in the baseline run) | 79.9% (12,634 lines not run) | 2026-11-24, PR #1076, `tools/rust_coverage.py` (`cargo-llvm-cov`, ubuntu-latest) | Updated by CI (`voice-tests.yml` → `publish-badges.yml`) |
| Rust mutation score | Only the core files on the fixed list (the table in "When to run mutation testing" in `docs/development.md`) | 96.0% (Killed 911, Timeout 14, Survived 39, Unviable 33) | 2026-11-23, `develop` `a38cb65dd`, `cargo-mutants` 27.1.0, Rust 1.100.0, Linux x86_64 | [Issue #550](https://github.com/kein5/astarot/issues/550), updated by hand at milestones |
| UI mutation score | All of `src-ui/` in scope (`mutator.config.mjs`) | 74.7% (Killed 27,795, Timeout 48, RuntimeError 2, Survived 5,495, NoCoverage 3,945) | 2026-11-29, `develop` `1ac52591c`, mutator 0.2.0 (`npm run test:mutation -- --full-dry-run`), Linux x86_64; the full run before the 0.7.0 stable release | [Issue #550](https://github.com/kein5/astarot/issues/550), updated by hand at milestones |

## Where the shield JSON comes from and how it is updated

The shields for test status, line coverage and mutation score add no outside service: they read JSON on GitHub (the `shields.io` endpoint format). The SonarCloud shields (code quality and maintainability) and the OpenSSF Scorecard shield in the README show the analysis of those services and are not described here. Scorecard's workflow is described in [Development](../development.md#openssf-scorecard). A shield that has no value yet (the E2E results on real hardware) is not added ahead of time.

### 1. JSON that CI updates (the `badges` branch)

- **Location**: the top level of the `badges` branch (`https://raw.githubusercontent.com/kein5/astarot/badges/<file name>`).
- **Files**: `coverage-ui.json`, `coverage-rust.json`, `tests-unit.json`, `tests-integration.json`, and `metadata.json`, which records the source and the time.
- **How they are made and published** (in this order)
  1. On a push to `main` (or a manual run), `.github/workflows/voice-tests.yml` runs `headless` (`npm run test:coverage` and `tools/test_badges.py ui`) and `rust-coverage` (`tools/rust_coverage.py --json` and `tools/test_badges.py rust-coverage`), and uploads the JSON as artifacts.
  2. When `voice-tests.yml` completes, `.github/workflows/publish-badges.yml` runs. `tools/test_badges.py publish` collects the artifacts, the result of each job and the latest completed result of `app-tests-windows.yml`, and writes them to the `badges` branch through the GitHub Git Data API. It makes no commit when nothing changed.
- **Making them again by hand**: the `badges` branch already exists, and each run of `publish-badges.yml` updates its files. To make them again by hand, run `gh workflow run publish-badges.yml --repo kein5/astarot --ref main -f run_id=<run ID of voice-tests>`.

A passing badge requires tests that ran in both UI groups, core JUnit results from both systems and successful jobs on both systems, including the integration job that tests the browser host and runs Playwright. A mixed job failure alone leaves the result incomplete. Only a reported failure in a group marks that group as failing. The unit badge also needs Windows Tauri results for the same commit and shows whether the SHA matches. Missing coverage replaces the old badge with `unavailable`. Rust coverage shows measured crates over target crates and flags test failures.

### 2. JSON updated by hand at milestones (`docs/testing/badges/`)

- **Location**: `docs/testing/badges/` on the `main` branch (`https://raw.githubusercontent.com/kein5/astarot/main/docs/testing/badges/<file name>`). Changes go through pull requests, which keep the history and the grounds for each measurement.
- **Current files**: `docs/testing/badges/mutation-rust.json` (the mutation score of the core files on the fixed Rust list, 96.0%, measured on 2026-11-23) and `docs/testing/badges/mutation-ui.json` (the mutation score of all of `src-ui/`, 74.7%, measured on 2026-11-29).
- **How to update** (in this order)
  1. Run the milestone measurement ("When to run mutation testing" in `docs/development.md`, or the E2E tests on real hardware) and record the result in [Issue #550](https://github.com/kein5/astarot/issues/550) or the place set for it.
  2. Update `message` (for E2E, with the date of the check) and `color` in `docs/testing/badges/<target>.json`. Update the value, date and conditions in this document's table at the same time, and open a pull request.
  3. For a shield whose value is in for the first time (the E2E tests `tests-e2e.json`), turn on its shield in `README.md` and `docs/readmes/README.ja.md` in that same pull request.

---

# テストと品質計測の概要（日本語版）

この文書は、`README.md`と`docs/readmes/README.ja.md`に表示するテスト状態・行カバレッジ・ミューテーション率の各シールドの意味、テストの種類ごとの内訳、計測条件、JSONの生成元と更新手順をまとめた正本です。

## テストの3区分と対応づけ

ASTAROTのテストは、単体テスト・結合テスト・E2Eテストの3種類に分けて集計します。開発ツールや配布契約を確かめるPythonテストは、この3種類には入れず別区分として一覧に載せます。

| 区分 | 対象 | 確認する範囲 | 実行の場所 | 更新のタイミング |
|---|---|---|---|---|
| 単体テスト | Rustのソース内テスト（`native/*/src`、`src-tauri/src`）、画面側ロジックのVitest（`src-ui/logics/**/*.test.*`） | 関数・状態機械・設定パース・ルーティング計算などの単体振る舞い | CI（`voice-tests.yml`、`app-tests-windows.yml`、`build-linux.yml`） | 音声試験はmainへのpushごと。WindowsのTauriは対象のパスを変えたpushとPR、Linux候補は範囲を確認したPRで実行。両方とも手動実行も可能 |
| 結合テスト | Rustの`native/*/tests`（`core-integration`、`crates`、`headless`のPipeWire試験）、画面側部品・経路のVitest（`src-ui/views/**/*.test.*`、`packages/segal/`） | 複数モジュール・実コア・偽サービス・PipeWire・画面部品の組み合わせ | CI（`voice-tests.yml`） | `main`へのpushごと |
| E2Eテスト | 実コア＋Playwright画面試験（`tests/integration/`）、Windows実インストーラー更新試験（`tests/installer/`）、実アプリ受け入れ試験（`tools/native_acceptance.py`）、SERGULATH実機スイート（Windows PC＋Steam Frame） | 実アプリ・実インストーラー・実ヘッドセットでの一連の動作 | CI（`voice-tests.yml`、`installer-update-tests.yml`）および実機 | PlaywrightはmainへのpushとPRで実行。インストーラーは対象のパスを変えたPRと手動実行のみ。実アプリ受け入れとSERGULATHはベータ公開後・安定版前などの節目で実行（pushごとには更新されません） |
| 開発ツール・配布契約（別区分） | `tests/devtools/`、`tests/voice/`、`tools/i18n_gate/i18n_gate.test.mjs`、`tools/writing_gate/writing_gate.test.mjs` | 開発CLI、カタログ、配布物ポリシー、ライセンス、文章・文言ゲート | CI（`voice-tests.yml`） | `main`へのpushごと |

## 件数の内訳（2026-11-24時点、`develop`）

件数はシールドには載せず、この表で管理します。実機の確認結果は環境と確認日を添えて記録します。

| 区分 | スイート | 件数（目安） | 実行の場所 |
|---|---|---:|---|
| 単体テスト | 画面側ロジック（`src-ui/logics/**/*.test.*`） | 126ファイル・1,224件 | CI（Linux・Windows） |
| 単体テスト | Rustソース内テスト（`native/*/src`、計測時点18クレート。現在の一覧は`tools/dev.py`の`NATIVE_CRATES`） | 929件（`#[test]`・`#[tokio::test]`定義数） | CI（Linux・Windows） |
| 単体テスト | Tauriアプリ本体ソース内テスト（`src-tauri/src`） | 123件 | CI（Windows`app-tests-windows.yml`・Linux`build-linux.yml`） |
| 結合テスト | 画面側部品・経路（`src-ui/views/**/*.test.*`） | 143ファイル・950件 | CI（Linux・Windows） |
| 結合テスト | Rust結合テスト（`native/*/tests`、15クレート） | 837件（`#[test]`・`#[tokio::test]`定義数） | CI（Linux・Windows） |
| E2Eテスト | Playwright＋実コア（`tests/integration/*.spec.ts`） | 11件（Chromium・WebKit） | CI（Linux・Windows） |
| E2Eテスト | Windowsインストーラー更新シナリオ（`tests/installer/`） | 1スイート（NSIS実インストーラー） | CI（Windows`installer-update-tests.yml`） |
| E2Eテスト | 実アプリ受け入れテスト（`tools/native_acceptance.py`・`tests/platform/`） | 5グループ・23件 | 実機（Linuxデスクトップ） |
| E2Eテスト | SERGULATH実機スイート（`kein5/sergulath`） | スイート定義に依存 | 実機（Windows PC＋Steam Frame） |
| 開発ツール・配布契約（別区分） | `tests/devtools/` | 319件 | CI（Linux・Windows） |
| 開発ツール・配布契約（別区分） | `tests/voice/` | 201件 | CI（Linux・Windows） |
| 開発ツール・配布契約（別区分） | `tools/i18n_gate/`・`tools/writing_gate/` | 2ファイル・29件 | CI（Linux・Windows） |

### 実機E2Eの更新タイミングと鮮度

SERGULATH実機スイートと`tools/native_acceptance.py`は実機（Windows PC＋Steam Frame、またはLinuxデスクトップ）で実行するため、`main`へのpushごとには自動更新されません。ベータ公開後の実機確認や安定版リリース前などの節目で実行します。

E2Eシールドは、SERGULATH実機スイートの結果を記録した時点で初版を追加します。2026-12-03の時点で、`0.7.0-beta.1`から`0.7.0`までのどの版についても結果の記録はなく（このリポジトリのIssueとPR、[Issue #550](https://github.com/kein5/astarot/issues/550)、`docs/testing/badges/`のどこにもありません）、READMEにE2Eシールドはありません。実機結果が古くなる場合は、シールドの文言に最後の確認日を含めて鮮度を追えるようにします（例：`passing (2026-11-24)`）。

## 行カバレッジとミューテーション率

スコアは品質の保証ではなく、テストの抜けを見つけるための指標です。

| 指標 | 対象 | 初回・基準の計測値 | 計測日・条件 | 出所 |
|---|---|---|---|---|
| 画面側の行カバレッジ | `src-ui/**/*.{js,jsx,ts,tsx}`（試験・基盤・型宣言・`.css.ts`を除く） | 83.2%（12,219 / 14,682行） | 2026-11-24、`develop` `711b2a793`、`npm run test:coverage`（Vitest v8） | CI自動更新（`voice-tests.yml`→`publish-badges.yml`） |
| Rustの行カバレッジ | `tools/dev.py`の`NATIVE_CRATES`（初回計測時点17クレート） | 79.9%（未実行12,634行） | 2026-11-24、PR #1076、`tools/rust_coverage.py`（`cargo-llvm-cov`、ubuntu-latest） | CI自動更新（`voice-tests.yml`→`publish-badges.yml`） |
| Rustのミューテーション率 | 固定一覧の中核ファイルのみ（`docs/development.md`の「ミューテーションテストを回す場面」の表） | 96.0%（Killed 911、Timeout 14、Survived 39、Unviable 33） | 2026-11-23、`develop` `a38cb65dd`、`cargo-mutants` 27.1.0、Rust 1.100.0、Linux x86_64 | [Issue #550](https://github.com/kein5/astarot/issues/550)、節目で手動更新 |
| 画面側のミューテーション率 | `src-ui/`対象全体（`mutator.config.mjs`） | 74.7%（Killed 27,795、Timeout 48、RuntimeError 2、Survived 5,495、NoCoverage 3,945） | 2026-11-29、`develop` `1ac52591c`、mutator 0.2.0（`npm run test:mutation -- --full-dry-run`）、Linux x86_64。0.7.0安定版の前の全体の計測 | [Issue #550](https://github.com/kein5/astarot/issues/550)、節目で手動更新 |

## シールドJSONの生成元と更新手順

テスト状態・行カバレッジ・ミューテーション率のシールドは外部サービスを増やさず、GitHub上のJSON（`shields.io`のエンドポイント形式）を読みます。READMEのSonarCloudのシールド（コードの品質と保守性）とOpenSSF Scorecardのシールドは、それぞれのサービスの解析結果を表示するもので、この文書では扱いません。Scorecardのワークフローは[開発の文書](../development.md#openssf-scorecardによる計測)にあります。値がまだ無いシールド（実機E2E）は先行して付けません。

### 1. CI自動更新のJSON（`badges`ブランチ）

- **置き場所**：`badges`ブランチの直下（`https://raw.githubusercontent.com/kein5/astarot/badges/<ファイル名>`）。
- **対象ファイル**：`coverage-ui.json`、`coverage-rust.json`、`tests-unit.json`、`tests-integration.json`、および出所と日時を記録する`metadata.json`。
- **生成と公開の仕組み**（次の順で更新します）
  1. `.github/workflows/voice-tests.yml`が`main`へのpush（または手動実行）で`headless`（`npm run test:coverage`と`tools/test_badges.py ui`）と`rust-coverage`（`tools/rust_coverage.py --json`と`tools/test_badges.py rust-coverage`）を実行し、JSONをアーティファクトとして出力します。
  2. `voice-tests.yml`の完了を受けて`.github/workflows/publish-badges.yml`が動き、`tools/test_badges.py publish`でアーティファクトと各ジョブの合否・`app-tests-windows.yml`の最新結果を集計し、GitHub Git Data APIで`badges`ブランチへ書き込みます（変更が無ければコミットしません）。
- **手動で作り直す**：`badges`ブランチはすでにあり、`publish-badges.yml`が動くたびにそのファイルを更新します。手動で作り直すときは`gh workflow run publish-badges.yml --repo kein5/astarot --ref main -f run_id=<voice-testsのrun ID>`を実行します。

バッジが合格を示すには、画面のロジックと画面部品の両方で試験が動き、両OSで中核のJUnit結果がそろい、対象のジョブが成功する必要があります。ブラウザー用ホストとPlaywrightを試す結合ジョブも対象です。複数の種類の試験を含むジョブが失敗し、どの種類で失敗したか分からない場合は集計未完了と表示します。単体試験には同じコミットのWindows版Tauriの結果も必要で、SHAが一致するかを表示します。カバレッジを取得できない場合は古い値を消して未取得と表示します。Rustでは測定したクレート数と対象数を示し、試験に失敗した場合はその旨を添えます。

### 2. 節目・手動更新のJSON（`docs/testing/badges/`）

- **置き場所**：`main`ブランチの`docs/testing/badges/`配下（`https://raw.githubusercontent.com/kein5/astarot/main/docs/testing/badges/<ファイル名>`）。PRを通じて変更履歴と計測根拠を残します。
- **現在のファイル**：`docs/testing/badges/mutation-rust.json`（Rust中核ファイル固定一覧のミューテーション率、96.0%、2026-11-23計測）と`docs/testing/badges/mutation-ui.json`（`src-ui/`全体のミューテーション率、74.7%、2026-11-29計測）。
- **更新手順**（次の順で更新します）
  1. 節目計測（`docs/development.md`の「ミューテーションテストを回す場面」または実機E2E）を実行し、結果を[Issue #550](https://github.com/kein5/astarot/issues/550)や所定の記録先へ残します。
  2. `docs/testing/badges/<対象>.json`の`message`（E2Eは確認日を含む）と`color`を更新し、この文書の表の計測値・計測日・条件も同時に更新してPRを出します。
  3. 初めて値がそろったシールド（E2Eテスト`tests-e2e.json`）は、そのPRで`README.md`と`docs/readmes/README.ja.md`のシールドも有効化します。
