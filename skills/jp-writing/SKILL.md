---
name: jp-writing
description: Use when asked to write or revise Japanese text for ASTAROT, such as developer documents, text for users, and pull request and issue text. Not for short notes or ordinary replies, or for release notes, which are in English only.
---

# ASTAROTの日本語文書を書く

1. 執筆や推敲を始める前に、[日本語の文章ルール](../../docs/writing/japanese-guideline.md)と[英語の文章ルール](../../docs/writing/english-guideline.md)を読みます。両方の言語を併記するときは英語、日本語の順に並べます。法的な文書、リリースノート、変更履歴は英語のみで書きます（[リリースノートの書式](../../docs/release-notes/README.md)）。
2. 下書きは`~/.claude/skills/tsuzuri/SKILL.md`を読み、tsuzuriで要件定義、設計、一文ごとの執筆意図の記録を行ってから書きます。手元にtsuzuriがなく、導入する場合は`npx skills add MaryCache/tsuzuri`を使います。tsuzuriを使えない場合は、この工程を飛ばして理由を報告します。
3. 日本語の言い回しはyomiyasuで推敲します。日本語の文章ルールを優先します。
4. リポジトリのルートで`cargo run --locked -p text-gates -- writing`を実行します。この実行はGitが追跡しているファイルだけを読むので、新しい文書は`git add`で加えてから実行します。PR本文など、リポジトリの外に置く文章を`cargo run --locked -p text-gates -- writing --file <ファイル>`で検査することは、勧めますが必須ではありません（2026-12-09の決定）。利用者向け文面には`--user`を添えます。
5. 各文の読点を数え、日本語の文章ルールの「読点」に沿って一つずつ必要性を確かめます。「段落と論証」と「書式」に沿って段落ごとの話題、空行、改行位置を確認します。
