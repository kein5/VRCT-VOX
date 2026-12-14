<!-- Write the description in Japanese, and add the key points in English at the top of the summary (the pull-request skill).
     本文は日本語で書き、概要の冒頭に英語の要点を添える（pull-requestスキル）。 -->

## Summary / 概要

<!-- English first: the key points in a few sentences. What changes and why, whether a code owner review is needed, and each decision needed in one line with its number (or that there are none).
     続けて日本語で、何をなぜ変えたかを書く。Issueは「Fixes #123」または「Refs #123」でつなぐ。 -->

## Decisions needed / 判断が要ること

<!-- 保守担当者が決める点を番号付きで並べる。なければ省略するか「なし」と書く。 -->

## Critical changes / 重要な変更

<!-- Keep one row per behavior only for changes to stop and mute, audio routing, model download consent, settings migration, or distribution and updates. Otherwise omit this section.
     停止とミュート、音声経路、モデル取得への同意、設定移行、配布と更新のいずれかの動作を変える場合だけ、動作ごとに1行書きます。それ以外はこの節を削除できます。 -->

| 維持する動作 | 失敗時の挙動 | 確認方法と結果 |
|---|---|---|
| | | |

## Verification / 確認したこと

<!-- 実行したテストと手動確認、確認できなかったこと。成功、失敗、スキップ、未実行、環境不足を分ける。CIの成功は実機の確認ではない。 -->

## Unrelated check failures / 変更と無関係なチェックの失敗

<!-- 必須でないチェックを失敗したままマージするときに書く。チェックごとに、名前、失敗した実行へのリンク、1行の原因、このPRの変更と無関係だと言える根拠を書く（pull-requestスキルの6）。必須のチェックはここに書いても、失敗したままではマージできない。マージするまでと、該当するチェックがないときは「なし」と書く。 -->

## Platforms / 対応環境

<!-- OSに依存する変更や対応範囲を変える変更のときに書く。なければ「影響なし」と書く。
     影響するOS、確かめた環境（CIか、実機ならOSと版と配布形式）、確かめていない環境、後方互換性への影響。CIの成功は実機の確認ではない。
     対応範囲が変わる場合は、対応環境の表（site/*/guide/support.md）と docs/internals/platform-verification.md も更新する。 -->

## Checklist / チェックリスト

- [ ] コミットがConventional Commits（`feat:`、`fix:`、`docs:` など）に従っている（CIで検査）。
- [ ] 振る舞いの変更に対するテストを追加・更新した。
- [ ] 秘密情報、APIキー、録音データ、非公開モデルファイルを含まない。
- [ ] ライセンスへの影響を確認した（新規・更新の依存関係、同梱物、`NOTICE.md`）。
- [ ] 利用者向けの文言を必要に応じてローカライズした（`locales/en.yml`、`locales/ja.yml`）。
- [ ] 宛先ブランチが適切である（通常の変更は`main`、公開済みの版やベータへの修正・リリースは`release/X.Y`）。
