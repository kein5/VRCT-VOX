---
date: 2026-12-05
status: accepted
era: rust-core
validity: current
implementation_status: implemented
implementation_checked: 2026-12-05
evidence:
  - docs/adr/adr-020-trunk-based-development.md
  - docs/internals/release-candidates.md
  - CONTRIBUTING.md
  - tools/prepare_release.py
  - tools/release_automation.py
  - tools/changelog.py
---
# ADR-020: Adopt trunk-based development on main and ship releases from release/X.Y branches

[日本語版](#adr-020-mainを本線とするトランクベース開発へ移行しreleasexyブランチからリリースを出す日本語版)

> **Implementation update (2026-12-14).** Use main for integration and release/X.Y for releases. The develop transition has ended.

Decision owners: the repository maintainers
Related: Issue #1792 (migration to trunk-based development), [ADR-016](adr-016-user-guide-site-on-rspress.md), [CONTRIBUTING.md](../../CONTRIBUTING.md), [release candidates and drafts](../internals/release-candidates.md), [cross-cutting specification](../spec/cross-cutting.md)
Status: Accepted (2026-12-03, recorded in Issue #1792). Written after the 0.8.0 release shipped on 2026-12-05.

This ADR applies to the `kein5/astarot` repository. The premises at the time of writing are ASTAROT 0.8.0 on the Rust core layout (`rust-core`).

> **Decision note** (2026-12-11, PR #2155, which switches the candidate and release builds to the CPUI app of ADR-021): The maintainers decided that the betas of 0.9.0 ship the CPUI app only. Its migration (ADR-021) has not ended, so these betas connect unfinished work to the screens their users see. The maintainers accepted this as an exception to D5 (section 2, item 4) for the betas of 0.9.0 only. The betas are for checking the CPUI app on real PCs before a stable release ships it. D5 itself does not change. D5 covers the CPUI app too (decided in PR #2157, which added this note): apart from what the CPUI app already connects at 0.9.0-beta.1, unfinished CPUI work enters `main` disconnected from the screens that ship. The scope of the exception, and what decides whether the stable 0.9.0 ships the CPUI app, are in the decision note at the top of [ADR-021](adr-021-native-ui-on-cpui.md). The body below is kept as the record of the time it was written.

## 1. Context

Up to 0.8.0, ASTAROT used a two-branch Git Flow model: `develop` was the default branch where daily pull requests merged and where beta pre-releases were built, while `main` held only published stable releases. Each stable release cut a `release/X.Y.Z` branch, merged it into `main` through a pull request, and then opened a back-merge pull request from `main` back into `develop`.

As checked against the repository's rulesets, workflows and merge history on 2026-12-03, that two-branch setup creates four recurring costs:

1. **Beta freezes stall daily integration.** From the first beta (`X.Y.Z-beta.1`) until the stable release (`X.Y.Z`) is published and back-merged, `develop` accepts only fixes for beta issues. Between 2026-11-27 and 2026-12-03, `develop` received 32 to 98 merges per day, so freezing the single integration branch piles up unrelated pull requests.
2. **Back-merge pull requests add manual friction.** A back-merge opened with the Actions token starts no checks until a person closes and reopens it or pushes to it, and version lines conflict whenever `develop` has moved on.
3. **The existing `main` ruleset cannot serve as a high-frequency trunk.** On 2026-12-03, `main` required six status checks (including the Linux and Windows candidate builds, with Windows job timeouts totaling 105 minutes) and a strict up-to-date branch check, while not requiring code-owner review. Requiring full candidate builds and strict branch updates on 32 to 98 pull requests per day would block integration.
4. **Release automation relies on a stable branch tip.** Candidate workflows are dispatched against a branch tip and refuse to start if the branch moved past the target commit. Running up to five hours of candidate builds directly on a busy trunk tip would regularly collide with incoming merges.

The repository also kept an `experimental` branch that had no commits ahead of `develop` since 2026-11-16, while the experimental features page in the app is always shown in Settings on stable builds and is restricted by specification to hardware-verified features. That page cannot serve as a staging area for unfinished work.

## 2. Decision

1. **Make `main` the single trunk and default branch, keeping merge commits (D1).** All routine changes enter `main` through pull requests merged with merge commits. Squash and rebase merges remain disabled so existing commit-history checks and changelog generation keep working without change.
2. **Ship betas, stable releases and patches from short-lived `release/X.Y` branches (D2).** At the first beta of a minor series, cut `release/X.Y` from `main`. Betas (`X.Y.0-beta.N`), the stable release (`X.Y.0`) and patches (`X.Y.Z`) all build candidates and drafts from `release/X.Y`, with the channel decided from the version format. Fixes land on `main` first and are cherry-picked to `release/X.Y`. The beta change freeze applies only to `release/X.Y`, leaving `main` open for ongoing work. Back-merge pull requests from `main` to `develop` are removed. Each `release/X.Y` branch stays open while `X.Y` is the latest published stable series (including while the next series is in beta) and is deleted after the next series' stable release ships. For the already-shipped `0.8` series, if a patch is needed before `0.9.0` ships, cut `release/0.8` on demand from the `v0.8.0` tag and cherry-pick the `release/*` workflow and release-tooling commits from `main` onto `release/0.8` (because `v0.8.0` pre-dates the `release/*` workflow support).
3. **Split branch protection between `main` and `release/*` (D3).**
   - `main` requires pull requests with merge commits, code-owner review, the four fast required checks (Linux and Windows headless tests, commit conventions, dependency review) and CodeQL, with strict up-to-date checking disabled.
   - `release/*` requires pull requests with merge commits, code-owner review, and the Linux and Windows candidate checks.
   - The `release` deployment environment restricts release signing and administration-read secrets to `release/*` branches.
4. **Keep unfinished work off the user-facing UI on `main` (D5).** Unfinished features may merge into `main` only while disconnected from user-facing screens and controls. The existing experimental features page keeps its current role for hardware-verified features. A separate developer-only build or runtime switch is added only if disconnected integration proves insufficient.
5. **Publish user documentation from `main` and continue Bencher history from `develop` (D6, D7).** User documentation deploys to GitHub Pages on merges to `main`, matching the previous behavior on `develop`. Bencher latency tracking on `main` starts from `develop`'s history rather than discarding past baselines.
6. **Retire `develop` and `experimental` in stages without breaking history (D8).** During migration, workflows run on both `develop` and `main` based on the repository's default branch. At the switch, `experimental` is deleted and `develop` becomes read-only. After `0.9.0` ships, `develop` is deleted. Published releases, tags and immutable release assets are never rewritten.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep Git Flow (`develop` + `main`) | Continue integrating on `develop` and promoting to `main` on stable release | Beta freezes keep stalling daily merges, back-merges add manual steps and version conflicts, and two long-lived branches duplicate CI and workflow conditions |
| Ship directly from `main` tags without `release/*` branches (D2b) | Tag betas and stable releases on `main` and dispatch candidate builds by tag or commit SHA | Candidate builds take up to five hours while `main` moves dozens of times a day; releasing directly from `main` would require rewriting dispatch and provenance checks and still could not isolate beta freezes or patches |
| Switch merge method to squash merges (D1b) | Squash each pull request into one commit on `main` | Requires new checks enforcing Conventional Commits on pull request titles and breaks commit-level changelog links; changing the merge method alongside the branch model increases migration risk |
| Keep strict up-to-date checks or candidate builds on `main` (D3b) | Retain `main`'s pre-migration ruleset when making `main` the trunk | At 32 to 98 merges per day, strict up-to-date checks force constant re-runs, and requiring 105-minute Windows candidate builds blocks every pull request; GitHub merge queues are unavailable on personal User accounts |
| Use the experimental features page to hide unfinished work (D5c) | Gate unfinished trunk commits behind the existing experimental settings page or show a beta-only tier | The page is always visible in stable builds and its specification restricts entries to hardware-verified features; adding and removing a feature touches both UI and core schemas |
| Deploy user documentation only on stable releases (D6b) | Trigger GitHub Pages deployment only when a stable release publishes | Delays documentation fixes and corrections to existing guides until the next release |
| Start Bencher latency history over on `main` (D7b) | Create an empty `main` branch in Bencher instead of starting from `develop` | Threshold alerts stay inactive until at least 10 new runs accumulate, leaving a blind spot across the switch |

## 4. Consequences

Daily work on `main` no longer stops during beta periods. Back-merge pull requests and their version conflicts disappear. Release automation keeps its non-moving branch tip guarantee on `release/X.Y`.

Fixes for an active beta or published series must be cherry-picked from `main` to `release/X.Y`. Release tags created on `release/X.Y` are not ancestors of `main`, so changelog range detection must account for cross-branch tags (section 7). External links and badges pointing to `develop` must be updated before `develop` is deleted after `0.9.0`.

During migration, workflows and developer tools must work on both `develop` and `main` before the default branch changes, and no repository setting switches until dual-branch workflows and `release/*` tooling are in place.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Dual-branch CI | Workflows and caches follow the default branch on both `develop` and `main` | Workflow security tests, `actionlint`, `zizmor`, and CI runs on pull requests |
| Release branch boundaries | Only `release/X.Y` branches with matching versions can build drafts and use `release` environment secrets | Release candidate and automation unit tests, plus workflow security tests |
| Branch protection | `main` enforces the four fast checks, CodeQL and code-owner review without strict mode; `release/*` enforces candidate checks and code-owner review | GitHub ruleset inspection at the switch and required-check tests |
| No broken public links | README badges, user guide links and GitHub Pages work after `develop` is retired | Offline link check (`lychee`) and Pages build checks before deleting `develop` |

## 6. Revisit triggers

- When keeping unfinished work disconnected from the UI on `main` causes repeated regressions or blocks multi-PR features, evaluate adding a developer-only switch (D5b).
- If the repository moves to a GitHub organization where merge queues are available, re-evaluate whether stricter pre-merge checks on `main` become practical.
- If multiple minor series ever need concurrent long-term maintenance beyond the latest published version, revisit the `release/X.Y` retention rule.

## 7. Open questions

- **D4 (where version bumps and `CHANGELOG.md` sections are written):** Two options remain open, writing them on `release/X.Y` and bringing `CHANGELOG.md` and release notes back to `main` via a pull request, or writing them on `main` first. This will be decided in Issue #1792 after the release-branch migration pull request estimates the exact tool changes required for changelog range detection and cherry-pick deduplication.

> **Decision note** (2026-12-06, Issue #1792): D4 was settled on writing version bumps, `CHANGELOG.md` sections and release notes on `release/X.Y` (with cross-branch tag discovery and cherry-pick deduplication in `tools/changelog.py`, #1867) and bringing `CHANGELOG.md` and the release notes back to `main` via a pull request after publishing ([CONTRIBUTING.md](../../CONTRIBUTING.md#preparing-a-release)).

---

# ADR-020: mainを本線とするトランクベース開発へ移行しrelease/X.Yブランチからリリースを出す（日本語版）

> **実装の追記（2026-12-14）。** 統合にはmain、公開にはrelease/X.Yを使います。developからの移行は終わりました。

Decision owners: リポジトリの保守担当者
Related: Issue #1792（トランクベース開発への移行）、[ADR-016](adr-016-user-guide-site-on-rspress.md)、[CONTRIBUTING.md](../../CONTRIBUTING.md)、[配布候補とリリース下書き](../internals/release-candidates.md)、[横断的な仕様](../spec/cross-cutting.md)
Status: 採用（2026-12-03、Issue #1792に記録）。2026-12-05の0.8.0公開の後に作成。

このADRは`kein5/astarot`リポジトリに適用します。書いた時点の前提は、Rust中核構成（`rust-core`）上のASTAROT 0.8.0です。

> **決定の注記**（2026-12-11、PR #2155。候補とリリースのビルドをADR-021のCPUIのアプリに切り替える）：保守担当者は、0.9.0のベータをCPUIのアプリだけで出すと決めました。CPUIのアプリの移行（ADR-021）は終わっていないので、このベータは、未完成の作業を利用者の見る画面につなぎます。保守担当者は、これを0.9.0のベータだけのD5（2節の4）の例外として認めました。ベータは、正式版で出す前にCPUIのアプリを実機で確かめるためのものです。D5そのものは変えません。D5はCPUIのアプリにも当てはまります（この注記を足したPR #2157で決定）。0.9.0-beta.1の時点でつながっているものを除き、未完成のCPUIの作業は、配布する画面から切り離して`main`へ入れます。例外の範囲と、0.9.0の正式版でCPUIのアプリを出すかを何で決めるかは、[ADR-021](adr-021-native-ui-on-cpui.md#adr-021-デスクトップと-vr-の-ui-を-webview-の-react-から-cpui-による-rust-ネイティブへ移す日本語版)の冒頭の決定の注記にあります。以下の本文は、書いた時点の記録として残します。

## 1. Context（背景）

0.8.0までのASTAROTは2本立てのGit Flowで運用しており、`develop`を既定のブランチとして日々のPR統合とベータ版の公開に使い、`main`は公開済みの正式版だけを保持する構成でした。正式版を出すたびに`release/X.Y.Z`ブランチを切って`main`へPRで統合し、公開後に`main`を`develop`へ戻すPRを別に開く流れです。

2026-12-03にリポジトリのルールセット、ワークフロー、マージ履歴を確認したところ、この2本立てには4つの負担が繰り返し生じています。

1. **ベータ期間の凍結が日々の統合を止めます。** ある版の最初のベータ（`X.Y.Z-beta.1`）から正式版（`X.Y.Z`）の公開と戻し統合が終わるまで、`develop`はベータの不具合修正しか受け入れられません。2026-11-27から2026-12-03の`develop`には1日あたり32から98件のマージが入っており、唯一の統合ブランチを凍結すると無関係なPRが滞留します。
2. **戻しPRが手動の作業と衝突を生みます。** Actionsのトークンで開いた戻しPRは人が閉じ直すかpushするまで検査が始まらず、`develop`の版が先に進んでいると版の行が衝突します。
3. **従来の`main`のルールセットは高頻度の本線に使えません。** 2026-12-03時点で`main`は6件の必須検査（Windowsのジョブ上限だけで計105分かかるLinuxとWindowsの配布候補ビルドを含む）と厳密な追いつき（strict）を要求する一方、コードオーナーのレビューは求めていませんでした。1日32から98件のPRすべてに候補ビルドと追いつきを求めると統合が止まります。
4. **リリースの自動化はブランチ先頭が動かない前提です。** 候補のワークフローはブランチ先頭に対して手動実行（dispatch）され、先頭が対象コミットから進むと開始を拒否します。最大5時間かかる候補ビルドを忙しい本線の先頭で待つと、後続のマージと衝突します。

また、`experimental`ブランチは2026-11-16以降`develop`より先のコミットがなく、アプリ内の実験的機能のページは安定版の設定画面にも常に表示され、仕様上も実機確認済みの機能に限っています。そのため、このページは未完成の作業を隠す用途には使えません。

## 2. Decision（決定）

1. **`main`を単一の本線かつ既定ブランチとし、マージコミット方式を保ちます（D1）。** 通常の変更はすべて`main`へのPRからマージコミットで統合します。既存のコミット履歴検査とCHANGELOG生成をそのまま動かすため、squashとrebaseは引き続き無効にします。
2. **ベータ版、正式版、パッチ版はいずれも短命の`release/X.Y`ブランチから出します（D2）。** あるマイナー版の最初のベータを出すときに`main`から`release/X.Y`を切ります。ベータ（`X.Y.0-beta.N`）、正式版（`X.Y.0`）、パッチ（`X.Y.Z`）のすべてで`release/X.Y`から候補と下書きを作り、チャンネルは版の形式で判定します。修正は先に`main`へ入れ、`release/X.Y`へcherry-pickします。ベータ期間の変更凍結は`release/X.Y`だけにかけ、`main`の開発は止めません。`main`から`develop`への戻しPRは廃止します。各`release/X.Y`ブランチは、`X.Y`が最新の公開済み安定系統である間（次の系統のベータ期間を含む）は保持し、次の系統の正式版を公開した後に削除します。すでに公開済みの`0.8`系統に`0.9.0`公開前のパッチが必要になった場合は、必要になった時点で`v0.8.0`タグから`release/0.8`を切り、`v0.8.0`時点では`release/*`未対応のため`main`の`release/*`対応ワークフローおよびリリース用ツールのコミットも`release/0.8`へcherry-pickして候補と下書きを作れる状態にします。
3. **ブランチ保護を`main`と`release/*`で分けます（D3）。**
   - `main`はマージコミットによるPR、コードオーナーのレビュー、軽量な必須検査4件（LinuxとWindowsのheadless試験、コミット規約、依存レビュー）とCodeQLを必須とし、strictな追いつき要求は外します。
   - `release/*`はマージコミットによるPR、コードオーナーのレビュー、LinuxとWindowsの配布候補検査を必須とします。
   - `release`デプロイ環境は、署名や管理設定読み取りの秘密情報を`release/*`ブランチだけに制限します。
4. **`main`に入れる未完成の作業は利用者向けUIにつなぎません（D5）。** 未完成の機能は画面や操作から切り離した形でのみ`main`へ統合します。既存の実験的機能のページは実機確認済み機能という役割を保ちます。開発者専用の切り替えは、切り離し運用で不足が出た場合にだけ後から導入します。
5. **利用者ガイドは`main`から配信し、Bencherの履歴は`develop`から引き継ぎます（D6、D7）。** 利用者ガイドは従来の`develop`と同様に`main`へのマージでGitHub Pagesへ配信します。Bencherの遅延計測では、`main`の履歴を白紙から始めず`develop`の履歴を起点に引き継ぎます。
6. **履歴を壊さず段階的に`develop`と`experimental`を廃止します（D8）。** 移行期間中はリポジトリの既定ブランチに応じてワークフローが`develop`と`main`の両方で動くようにします。切り替え時に`experimental`を削除し、`develop`を読み取り専用にします。`0.9.0`の公開後に`develop`を削除します。公開済みのリリース、タグ、不変の資産は書き換えません。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| Git Flow（`develop` + `main`）の維持 | `develop`で統合し正式版ごとに`main`へ昇格する運用を続ける | ベータ凍結が日々のマージを止め続け、戻しPRの手動作業と版の衝突が残り、2本の長命ブランチでCI条件も重複します |
| `release/*`なしで`main`のタグから直接出す（D2b） | `main`にタグを打ち、タグやコミットSHA指定で候補ビルドを起動する | 最大5時間の候補ビルド中に`main`が1日数十足進むため起動と来歴検証の全面改修が要り、ベータ凍結やパッチの分離もできません |
| マージ方式をsquashへ変える（D1b） | PRを1コミットにまとめて`main`へ入れる | PR題名のConventional Commits検査が別に要り、コミット単位のCHANGELOGリンクとも噛み合いません。ブランチ運用と同時に変えると移行リスクが増えます |
| `main`にstrict要求や候補ビルドを残す（D3b） | 移行前の`main`ルールセットのまま本線にする | 1日32から98件のマージでstrict要求が再実行を連発させ、105分のWindows候補ビルドが全PRを止めます。個人UserアカウントではGitHubのMerge Queueも使えません |
| 実験的機能のページで未完成機能を隠す（D5c） | 未完成の作業を既存の実験的機能ページやベータ限定段の後ろに置く | 設定ページは安定版にも常時出て誰でも有効化でき、仕様も実機確認済みに限っています。追加と削除のたびにUIと中核のスキーマ両方へ手が入ります |
| 利用者ガイドを正式版公開時のみ配信する（D6b） | 正式版の公開をきっかけにGitHub Pagesへ配信する | 既存ガイドの誤記修正や案内更新が次の版まで反映されません |
| Bencherの履歴を`main`で白紙から始める（D7b） | `develop`を起点にせず空の`main`ブランチで計測を始める | 10件たまるまでしきい値警告が動かず、切り替え前後の変化を見落とします |

## 4. Consequences（影響）

ベータ期間中も`main`への日々の統合が止まらず、戻しPRとそれに伴う競合もなくなります。`release/X.Y`が先頭固定の性質を保つため、既存の候補起動の仕組みを引き継げます。

一方で、ベータ期間中や公開済み系統への修正は`main`から`release/X.Y`へcherry-pickする手間がかかります。`release/X.Y`に打つタグは`main`の祖先にならないため、CHANGELOGの範囲判定で別枝のタグを扱う対応が要ります（7節）。`0.9.0`後に`develop`を削除する前に、`develop`を指す外部リンクやバッジも更新する必要があります。

移行期間中は、既定ブランチを切り替える前にワークフローと開発用ツールが`develop`と`main`の両方で正常に動く状態を作り、両対応と`release/*`対応が整うまでリポジトリ設定は切り替えません。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 両ブランチ対応のCI | ワークフローとキャッシュが`develop`と`main`の両方で既定ブランチに従う | ワークフローのセキュリティ試験、`actionlint`、`zizmor`、PR上のCI実行 |
| releaseブランチの境界 | 版が一致する`release/X.Y`だけが下書きを作成でき、`release`環境の秘密情報を使える | 配布候補とリリース自動化の単体試験、ワークフローのセキュリティ試験 |
| ブランチ保護 | `main`がstrictなしで軽量検査4件・CodeQL・コードオーナーレビューを必須とし、`release/*`が候補検査とコードオーナーレビューを必須とする | 切り替え時のGitHubルールセット確認と必須検査の試験 |
| 公開リンクの維持 | `develop`削除後もREADMEのバッジ、利用者ガイドのリンク、GitHub Pagesが切れない | `develop`削除前のオフラインリンク検査（`lychee`）とPagesビルド検査 |

## 6. Revisit triggers（見直す条件）

- `main`で未完成機能をUIから切り離して入れる運用で回帰が繰り返される、または複数PRにまたがる機能開発が詰まる場合は、開発者専用の切り替え（D5b）の導入を検討します。
- リポジトリがGitHub Organizationへ移りMerge Queueを使えるようになった場合は、`main`のマージ前検査の強化を再評価します。
- 最新の公開版より前の複数マイナー系統を同時に長期保守する必要が生じた場合は、`release/X.Y`の保持方針を見直します。

## 7. 未決のこと

- **D4（版上げと`CHANGELOG.md`の節を書く場所）:** `release/X.Y`で書いて`CHANGELOG.md`とリリースノートをPRで`main`へ戻す案と、`main`で先に書く案の2つが残っています。リリースブランチ移行PRでCHANGELOGの範囲判定とcherry-pick重複除外に必要なツール変更量を見積もったうえで、Issue #1792で決定します。

> **決定の注記**（2026-12-06、Issue #1792）：D4は、版上げ・`CHANGELOG.md`の節・リリースノートを`release/X.Y`で書き（`tools/changelog.py`で別ブランチのタグ探索とcherry-pickの重複除外に対応、#1867）、公開後に`CHANGELOG.md`とリリースノートをPRで`main`へ戻す案に決まりました（[CONTRIBUTING.md](../../CONTRIBUTING.md#リリースの準備)）。
