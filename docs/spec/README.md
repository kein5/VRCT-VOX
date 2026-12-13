# ASTAROT functional specification

[日本語版](#astarot-機能仕様書日本語版)

The entry point to the documents that describe ASTAROT's features, API, data and promised behavior. Every document can be reached from here.

The product's purpose and users are in `PRODUCT.md`, its look and operation in `DESIGN.md`, and how development works in `AGENTS.md` and `docs/development.md`. Under the policies those documents set, this specification describes "what works how, now". Shared behavior applies to both 0.8.x Tauri and the 0.9.0 CPUI beta. Where they differ, follow the description for your version.

## Documents

| Document | Contents | Kind | How it is made |
|---|---|---|---|
| [Overview](overview.md) | Components, relations with outside systems, screens and pages | Explanation | Hand-written |
| [IPC protocol](ipc-protocol.md) | The form of messages between the UI and the backend (the Rust core from 0.5.0, the Python sidecar up to 0.4), status codes, startup, locks, monitoring | Rules | Hand-written |
| [Cross-cutting behavior](cross-cutting.md) | Errors, saving, consent, secrets, internationalization, stop and mute, handling during initialization | Rules | Hand-written |
| [Error convention](error-convention.md) | How the Rust crates represent a failure: the stable codes and their table, each crate's own codes, the causes for the diagnostic log | Rules | Hand-written |
| [Data formats and storage](data-and-persistence.md) | The main data formats, `config.json`, log and model files, environment variables | Reference | Hand-written |
| [External interfaces](external-interfaces.md) | OSC, WebSocket, OBS, cloud services, speech servers, windows, Tauri commands and events, hotkeys | Reference | Hand-written |
| [Use cases](use-cases.md) | What the user does, and the screens and endpoints involved | Scenarios | Hand-written |
| [Sequences](sequences.md) | Startup, changing settings, sending chat, transcription, TTS and stopping it, registering an API key | Scenarios | Hand-written |
| [Realtime path: states and ordering](realtime-path.md) | The threads, states, generations and ordering assumptions of speech recognition, the message pipeline and Talk AI's audio. The risky orderings and past incidents are in a dated record | Reference | Hand-written |
| [Read-decide-write atomicity](atomicity.md) | The rules for a flow that reads a value, decides from it and writes, how to choose its lock, and the exceptions. The inventories of these flows are dated records in `docs/records/` | Rules | Hand-written |
| [Contracts](contracts.md) | Promises that must not change, and the tests that check them | Rules | Hand-written |
| [What is kept when something fails](failure-recovery.md) | The state left when an update of settings, models or the app fails partway, who is responsible for updates for each way of installing, and what is not guaranteed | Rules | Hand-written |
| [SteamVR subtitle images](overlay-subtitle-rendering.md) | Subtitle wrapping, raster budgets and local font fallback | Rules | Hand-written |
| [Open issues](open-issues.md) | Mismatches found in the research, and what is not decided | Record | Hand-written |
| [Glossary](glossary.md) | The mapping between UI words and code names | Reference | Hand-written |
| [IPC endpoint list](reference/ipc-endpoints.md) | Every endpoint, its kind, its handling before initialization, the UI receiver | Reference | Generated |
| [Error code list](reference/error-codes.md) | Every error code, its class, the default message, whether the UI handles it | Reference | Generated |
| [Settings key list](reference/config-keys.md) | Every settings key, its type and validation, the default value, how it is saved | Reference | Generated |
| [Component map](reference/component-map.md) | The components inside ASTAROT and the repositories kept outside it, by code name | Reference | Generated |
| [Crate dependencies](reference/crate-dependencies.md) | The packages of the Cargo workspace by layer, the dependencies between them, and the C helper programs and the UI outside Cargo | Reference | Generated |
| [State machines](reference/state-machines.md) | The states and transitions of the bundled servers, the Talk AI conversation, the tray companion's hexagram and the managed voice route's mute control | Reference | Generated |

## Where to start for a task

| Task | Where to read |
|---|---|
| Find out what an endpoint does | Find the endpoint in the [IPC endpoint list](reference/ipc-endpoints.md), then follow its route in `native/core/src/controller/routes.rs` to the core module (`native/core/src/controller/`). The Python implementation up to 0.5.x ([`src-python/controller.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py)) was removed in 0.6.0, so read it at a 0.5.x tag |
| Add a new setting | [Settings key list](reference/config-keys.md), [Saving settings](cross-cutting.md#saving-settings), [Data formats and storage](data-and-persistence.md) |
| Add a new error | [Error convention](error-convention.md#adding-a-failure), [Error handling](cross-cutting.md#error-handling), [Error code list](reference/error-codes.md) |
| Follow the flow of a feature | From [Use cases](use-cases.md) to [Sequences](sequences.md) |
| Work with an outside app | [External interfaces](external-interfaces.md) |
| Write code that reads a value, decides from it and writes (a setting, a session, a connection) | [Read-decide-write atomicity](atomicity.md) |
| Check that a change does not break anything | [Contracts](contracts.md) |

## Update rules

- The three lists in `reference/` are generated by `tools/spec_catalog.py`. Do not edit them by hand. The inputs are `tools/spec_core_catalog.json`, which the core (`native/core`) writes out, the validation expressions of the settings keys (`keys()` in `native/core/src/config/schema.rs`), and the browser contracts in `tests/contracts/route_manifest.json` and `tests/contracts/ui.json`. When the browser changes, review the affected entries against the Rust and Vitest tests. Each list gives the English version first and the Japanese version after the divider, with the same tables in both.
- The component map in `reference/` (`component-map.md`) is generated by `tools/component_map.py` from `tools/component_map.toml`, the only place where its names and roles are edited. Do not edit the page by hand. After editing the data file, run `mise run component-map`.
- The diagram pages in `reference/` are generated by `tools/spec_diagrams.py` ([design](../design/reference-diagrams/README.md)). Do not edit them by hand. `crate-dependencies.md` is read from the Cargo manifests, with the parts outside Cargo in `tools/crate_dependencies.toml`; it lists every Cargo package, while the component map gives the code names (#689) and the repositories outside ASTAROT. `state-machines.md` is drawn from the definitions in `tools/state_machines/`, and a test next to each state machine checks its definition against the code ([fields and tests](../../tools/state_machines/README.md)). Change a definition in the same pull request as the state machine and its test. After changing a manifest, the data file or a definition, run `mise run diagrams`.
- When you change the core's endpoints, notifications, error codes or settings keys, run `mise run spec` in the same change to rebuild the JSON and the lists. It runs these commands:

  ```sh
  VRCT_SPEC_CATALOG_WRITE=1 VRCT_UI_PAYLOADS_WRITE=1 cargo test --manifest-path native/core/Cargo.toml --test spec_catalog --test ui_payloads
  python tools/spec_catalog.py --write
  python tools/spec_diagrams.py --write
  ```

- When the lists are out of date, these tests fail:
  - The core test `native/core/tests/spec_catalog.rs` checks that the JSON matches the core. It runs in the `core-integration` CI job.
  - The UI test `src-ui/logics/ipc/routeManifest.test.ts` checks that `route_manifest.json` lists the routes the UI receives on, each with the function that takes its answer (#1326). It runs with the UI tests in `python tools/dev.py check`.
  - `tests/devtools/test_spec_catalog.py` in `python tools/dev.py check` checks that the lists match what is built from the JSON and the UI code.
  - `tests/devtools/test_spec_diagrams.py` in `python tools/dev.py check` checks that the diagram pages match their sources. Where Cargo is installed, it also compares the dependencies the tool reads with those of `cargo metadata`. The Git hook `spec-diagrams` (`hk.pkl`) runs the same check, without writing a page, on a commit that changes a source.
  - The test named under each state machine on `state-machines.md` checks that its definition matches the code. It runs with that crate's tests in CI.
- The UI checks the shape of the core's answers that its pages take apart where they come in (`src-ui/logics/ipc/codecs/`, #1334), and of the messages the main window and the VR UI send each other. The settings whose value is an object are among them: their later answers go through the check their value at start-up goes through. The core test `native/core/tests/ui_payloads.rs` writes the core's own answers to those reads, to the writes of those settings and to the few requests it names with what the UI sends, on fake devices, inputs and speech server, and the notices it sends for the conversation log from a running core. It writes them to `tests/contracts/core_payloads.json` and fails when the committed file differs, and the UI's `contract.test.ts` decodes each of them. When one of these answers changes (the model catalog included), `mise run spec` writes the file again.
- Fix the hand-written documents in the same pull request as the change that altered the behavior. Keep each document small and about one feature, do not write the same thing in two places, and connect documents with links.
- When you find a statement that disagrees with the implementation, check which one is right. If you cannot decide, write it in [Open issues](open-issues.md).
- Give the location of a file or function by file name and name, not by line number, because line numbers change quickly.
- Do not copy a count or a list of what the code or a generated page defines, such as "the seven routes" or a table of the endpoints of one kind. Link the list in `reference/`, or name the constant or the function that holds it. A copied count stays the same when someone adds an item, and no test fails.
- Describe the behavior as it is now. Do not write how far the work has got ("not yet", "still") in a statement of behavior; name the issue that tracks the part that is not done.
- Where a document says what the removed Python backend did, write it as the origin of the current behavior ("ported from the Python backend"), in its own sentence and in the past tense, apart from the statement of what the code does now.
- `AGENTS.md`, "Facts in documents and comments", gives these rules outside the specification: the rules on copied counts and on the Python backend for all documents and code comments, and the rule on how far the work has got for code comments only.

## Ideas this specification adopted

To decide how to structure the documents, we looked at primary sources on how to make specifications and API documents (2026-11-02; the research notes are kept locally in `~/research/functional-spec-practices/`). What we adopted, and the sources, are listed below.

| Idea | Its form in this specification | Source |
|---|---|---|
| Arrange reference documents to match the structure of the product, and write only facts in them. Do not mix them with explanations or procedures | The lists (reference) are separate from the rules and scenario documents | [Diátaxis: Reference](https://diataxis.fr/reference/) |
| An API reference generated from the product's code stays faithful to the code. But a generated reference alone is not enough as documentation | Endpoints, error codes and settings keys are generated; the protocol and the behavior are written by hand | [Diátaxis: Reference](https://diataxis.fr/reference/), [LSP 3.17 Meta Model](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) |
| The most common documentation problems are being ambiguous, incomplete, wrong or out of date | Generation and checks keep the lists from going out of date, and undecided points are written separately in the open issues | [Uddin & Robillard, How API Documentation Fails (IEEE Software, 2015)](https://www.cs.mcgill.ca/~martin/papers/ieeesw2015.pdf), [Aghajani et al., Software Documentation Issues Unveiled (ICSE 2019)](https://emadpres.github.io/pdfs/icse2019.pdf) |
| Split a message convention into a common base protocol (the form of messages, the difference between requests and notifications, the form of errors) and descriptions of the individual messages. Notifications get no response | Split into the [IPC protocol](ipc-protocol.md) and the lists, with requests and notifications kept apart | [LSP 3.17 Base Protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/), [JSON-RPC 2.0](https://www.jsonrpc.org/specification), [AsyncAPI 3.0.0](https://www.asyncapi.com/docs/reference/specification/v3.0.0) |
| Put rules that span several components in one place | [Cross-cutting behavior](cross-cutting.md) was set up | [arc42 §8 Crosscutting Concepts](https://docs.arc42.org/section-8/) |
| For runtime flows, pick representatives from the important scenes, the interactions with the outside, startup and shutdown, and errors. Writing many of them is not what matters | [Sequences](sequences.md) is limited to six scenes and includes the error branches | [arc42 §6 Runtime View](https://docs.arc42.org/section-6/), [C4 Dynamic diagram](https://c4model.com/diagrams/dynamic) |
| A specification includes real usage scenarios and open issues. An overview that works as a table of contents comes first | [Use cases](use-cases.md), [Open issues](open-issues.md), the list on this page | [Spolsky, Painless Functional Specifications Part 2](https://www.joelonsoftware.com/2000/10/03/painless-functional-specifications-part-2-whats-a-spec/) |
| Large documents do not get updated. Small, split documents have a chance of being updated | Split into small documents per feature, reachable from this page | [Nygard, Documenting Architecture Decisions](https://www.cognitect.com/blog/2011/11/15/documenting-architecture-decisions) |
| Handle documents with the same tools as code (Git, review, automated tests), so that a change without documentation can be stopped | The check of the lists is part of `check` | [Write the Docs: Docs as Code](https://www.writethedocs.org/guide/docs-as-code/) |
| Keep a contract with tests that check the promises of the interaction with the other side | Each [contract](contracts.md) names the tests that check it | [Fowler, ContractTest](https://martinfowler.com/bliki/ContractTest.html), [Robinson, Consumer-Driven Contracts](https://martinfowler.com/articles/consumerDrivenContracts.html) |

What the research could not settle:

- We found no study that measured how much generation or contract tests reduce the drift of documents. The decisions above rest on the claims of the primary sources and on studies of documentation problems.
- The primary source of the use case format (Cockburn's template) could not be obtained. The use cases take a simple form: the trigger, the main flow, what happens when it goes wrong, and what is involved.

---

# ASTAROT 機能仕様書（日本語版）

ASTAROTの機能、API、データ、振る舞いの約束をまとめた文書の入口。ここから全部の文書に行ける。

製品の目的と利用者は`PRODUCT.md`、見た目と操作は`DESIGN.md`、開発の進め方は`AGENTS.md`と`docs/development.md`にある。この仕様書は、それらが決めた方針のもとで「いま何がどう動くか」を書く。共通の仕様は0.8.xのTauri版と0.9.0ベータのCPUI版の両方に当てはまる。動作が異なる箇所には対象の版を記す。

## 文書の一覧

| 文書 | 書いてあること | 種類 | 作り方 |
|---|---|---|---|
| [全体像](overview.md) | 構成要素、外のシステムとの関係、画面とページ | 説明 | 手書き |
| [IPCプロトコル](ipc-protocol.md) | UIとバックエンド（0.5.0からはRustの中核、0.4まではPythonのサイドカー）の間のメッセージの形、状態コード、起動、ロック、監視 | 決まり | 手書き |
| [横断的な振る舞い](cross-cutting.md) | エラー、保存、同意、秘密情報、国際化、停止とミュート、初期化中の扱い | 決まり | 手書き |
| [エラーの規約](error-convention.md#エラーの規約日本語版) | Rustのクレートが失敗をどう表すか。安定したコードとその表、クレートごとのコード、診断のログに行く原因 | 決まり | 手書き |
| [データ形式と保存](data-and-persistence.md) | 主なデータの形、`config.json`、ログやモデルのファイル、環境変数 | 参照 | 手書き |
| [外部インターフェース](external-interfaces.md) | OSC、WebSocket、OBS、クラウド、音声サーバー、ウィンドウ、Tauriのコマンドとイベント、ホットキー | 参照 | 手書き |
| [ユースケース](use-cases.md) | 利用者がすることと、関係する画面・エンドポイント | シナリオ | 手書き |
| [シーケンス](sequences.md) | 起動、設定の変更、チャットの送信、文字起こし、読み上げと停止、APIキーの登録 | シナリオ | 手書き |
| [リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版) | 音声認識、メッセージの処理、おしゃべりAIの音声のスレッド、状態、世代、順序の前提。危うい順序と過去の事故は、日付つきの記録にある | 参照 | 手書き |
| [読み→判断→書き込みの原子性](atomicity.md#読み判断書き込みの原子性日本語版) | 値を読み、それをもとに判断して書く流れの決まり、ロックの選び方、例外。流れの棚卸しは`docs/records/`の日付つきの記録 | 決まり | 手書き |
| [契約](contracts.md) | 変えてはいけない約束と、確かめているテスト | 決まり | 手書き |
| [失敗したときに保つもの](failure-recovery.md) | 設定、モデル、アプリの更新が途中で失敗したときに残る状態、入れ方ごとの更新の責任、保証しないこと | 決まり | 手書き |
| [SteamVRの字幕の画像](overlay-subtitle-rendering.md) | 字幕の折り返し、ラスターの上限、ローカルのフォントへの代替 | 決まり | 手書き |
| [未決事項](open-issues.md) | 調べて見つかった食い違いと、決まっていないこと | 記録 | 手書き |
| [用語集](glossary.md) | 画面の言葉とコードの名前の対応 | 参照 | 手書き |
| [IPCエンドポイント一覧](reference/ipc-endpoints.md) | 全エンドポイント、種別、初期化前の扱い、UIの受信先 | 参照 | 生成 |
| [エラーコード一覧](reference/error-codes.md) | 全エラーコード、分類、既定の文言、UIの処理の有無 | 参照 | 生成 |
| [設定キー一覧](reference/config-keys.md) | 全設定キー、型と検証、既定値、保存のしかた | 参照 | 生成 |
| [構成図](reference/component-map.md#astarotの構成図日本語版) | ASTAROTの中のコンポーネントと、ASTAROTの外に置くリポジトリ（コードネームで示す） | 参照 | 生成 |
| [クレートの依存](reference/crate-dependencies.md#クレートの依存日本語版) | Cargoのワークスペースのパッケージを層ごとに並べたものと、その間の依存、Cargoの外のCの補助プログラムと画面 | 参照 | 生成 |
| [状態機械](reference/state-machines.md#状態機械日本語版) | 同梱サーバー、おしゃべりAIの会話、トレイのコンパニオンの六芒星、管理対象の音声ルートのミュート制御の状態と遷移 | 参照 | 生成 |

## 目的別の入口

| したいこと | 読むところ |
|---|---|
| あるエンドポイントが何をするか知る | [IPCエンドポイント一覧](reference/ipc-endpoints.md)でエンドポイントを見つけ、`native/core/src/controller/routes.rs`の経路から中核のモジュール（`native/core/src/controller/`）を読む。0.5.xまでのPythonの実装（[`src-python/controller.py`](https://github.com/kein5/astarot/blob/v0.5.2/src-python/controller.py)）は0.6.0で消したので、0.5.xのタグで読む |
| 新しい設定を足す | [設定キー一覧](reference/config-keys.md)、[設定の保存](cross-cutting.md#設定の保存)、[データ形式と保存](data-and-persistence.md) |
| 新しいエラーを足す | [エラーの規約](error-convention.md#失敗を足すとき)、[エラーの扱い](cross-cutting.md#エラーの扱い)、[エラーコード一覧](reference/error-codes.md) |
| 機能の流れを追う | [ユースケース](use-cases.md)から[シーケンス](sequences.md)へ |
| 外部のアプリと連携する | [外部インターフェース](external-interfaces.md) |
| 値を読み、それをもとに判断して書くコード（設定、セッション、接続）を書く | [読み→判断→書き込みの原子性](atomicity.md#読み判断書き込みの原子性日本語版) |
| 変更が何かを壊さないか確かめる | [契約](contracts.md) |

## 更新の決まり

- `reference/`の3つの一覧は`tools/spec_catalog.py`が生成する。手で編集しない。入力は、中核（`native/core`）が書き出した`tools/spec_core_catalog.json`、設定キーの検証の式（`native/core/src/config/schema.rs`の`keys()`）、ブラウザー版の契約を記録した`tests/contracts/route_manifest.json`と`tests/contracts/ui.json`である。ブラウザー版を変更したら、影響する項目をRustとVitestの試験に照らして確認する。どの一覧も英語版を先に置き、区切りのあとに日本語版を続け、表は両方の版に載せる。
- `reference/`の構成図（`component-map.md`）は、`tools/component_map.py`が`tools/component_map.toml`から生成する。構成図の名前と役割を直すのは、このデータファイルだけである。ページは手で編集しない。データファイルを直したら`mise run component-map`を実行する。
- `reference/`の図のページは、`tools/spec_diagrams.py`が生成する（[設計](../design/reference-diagrams/README.md#仕様参照ページへの図の自動生成設計提案日本語版)）。手で編集しない。`crate-dependencies.md`はCargoのマニフェストから読み、Cargoの外の部品は`tools/crate_dependencies.toml`にある。このページはCargoのパッケージをすべて載せ、構成図はコードネーム（#689）とASTAROTの外のリポジトリを載せる。`state-machines.md`は`tools/state_machines/`の定義から描き、各状態機械の隣の試験が定義をコードと照らし合わせる（[項目と試験](../../tools/state_machines/README.md)）。定義は、状態機械とその試験と同じプルリクエストで直す。マニフェスト、データファイル、定義のどれかを変えたら`mise run diagrams`を実行する。
- 中核のエンドポイント、通知、エラーコード、設定キーを変えたら、同じ変更で`mise run spec`を実行し、JSONと一覧を作り直す。中身は次のとおりである。

  ```sh
  VRCT_SPEC_CATALOG_WRITE=1 VRCT_UI_PAYLOADS_WRITE=1 cargo test --manifest-path native/core/Cargo.toml --test spec_catalog --test ui_payloads
  python tools/spec_catalog.py --write
  python tools/spec_diagrams.py --write
  ```

- 一覧が古いと、次の試験が落ちる。
  - 中核の試験`native/core/tests/spec_catalog.rs`: JSONが中核と一致するかを確かめる。CIの`core-integration`で流れる。
  - UIの試験`src-ui/logics/ipc/routeManifest.test.ts`: `route_manifest.json`が、UIが受け取る経路と、それぞれの応答を受け取る関数を並べているかを確かめる（#1326）。`python tools/dev.py check`のUIの試験と一緒に流れる。
  - `python tools/dev.py check`の`tests/devtools/test_spec_catalog.py`: 一覧がJSONとUIのコードから作ったものと一致するかを確かめる。
  - `python tools/dev.py check`の`tests/devtools/test_spec_diagrams.py`: 図のページが元の資料と一致するかを確かめる。Cargoが入っている環境では、道具が読む依存を`cargo metadata`の依存とも比べる。Gitのフック`spec-diagrams`（`hk.pkl`）も、元の資料を変えたコミットで、ページを書かずに同じ検査をする。
  - `state-machines.md`の各状態機械の下に挙げた試験: 定義がコードと一致するかを確かめる。CIでそのクレートの試験と一緒に流れる。
- UIは、画面が分けて読む中核の答えと、メイン画面とVR UIが送り合うメッセージを、受け取る入口で形を確かめる（`src-ui/logics/ipc/codecs/`、#1334）。値がオブジェクトの設定もその中に入り、あとから届く答えも、起動時の値と同じ検査を通る。中核の試験`native/core/tests/ui_payloads.rs`は、その読み取り、それらの設定の書き込み、UIが送る値を添えて挙げた少しの要求への中核自身の答えを、偽の機器、入力、音声サーバーの上で書き出す。会話ログへの知らせは、動いている中核から書き出す。書き出す先は`tests/contracts/core_payloads.json`で、コミットされたものと違えば落ちる。UIの`contract.test.ts`は、その答えを1つずつ読み解く。これらの答えが変わったら（モデルのカタログを含む）、`mise run spec`でファイルを作り直す。
- 手書きの文書は、振る舞いを変えた変更と同じプルリクエストで直す。文書は機能ごとに小さく保ち、同じことを2か所に書かず、リンクでつなぐ。
- 実装と食い違う記述を見つけたら、どちらが正しいかを確かめる。決められなければ[未決事項](open-issues.md)に書く。
- ファイルや関数の場所は、行番号ではなくファイル名と名前で書く。行番号はすぐに変わるためである。
- コードや生成するページが定める物の数や一覧（「7つの経路」、ある種類のエンドポイントの表など）を写さない。`reference/`の一覧へリンクするか、一覧を持つ定数や関数の名前を書く。写した数は、要素が足されても変わらず、試験も落ちない。
- 振る舞いは今の姿で書く。振る舞いの文に作業の進み具合（「まだ」「いまのところ」）を書かず、終わっていない部分はそれを追うIssueを挙げる。
- 消したPythonのバックエンドがしていたことを書くときは、今の振る舞いの由来として、過去形の別の文にする（「Pythonのバックエンドから移した」）。今のコードがすることを書いた文と混ぜない。
- `AGENTS.md`の「Facts in documents and comments」が、仕様の外での決まりを定める。件数の写しとPythonのバックエンドの決まりはすべての文書とコードのコメントに、作業の進み具合の決まりはコードのコメントにだけ当てはまる。

## この仕様書が採り入れた考え方

文書の構成を決めるために、仕様書・API文書の作り方の原典を調べた（2026-11-02。調査の記録は手元の`~/research/functional-spec-practices/`にある）。採り入れたことと、その出典は次のとおり。

| 考え方 | この仕様書での形 | 出典 |
|---|---|---|
| 参照の文書は製品の構造に合わせて並べ、事実だけを書く。説明や手順と混ぜない | 一覧（参照）と、決まり・シナリオの文書を分けた | [Diátaxis: Reference](https://diataxis.fr/reference/) |
| APIの参照は製品のコードから生成すると、コードに忠実なまま保てる。ただし生成した参照だけでは文書として足りない | エンドポイント、エラーコード、設定キーは生成し、プロトコルと振る舞いは手で書いた | [Diátaxis: Reference](https://diataxis.fr/reference/)、[LSP 3.17のMeta Model](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) |
| 文書の問題で多いのは、あいまい、不完全、誤り、古い、である | 生成と検査で古くなるのを防ぎ、未決のことは未決事項に分けて書いた | [Uddin & Robillard, How API Documentation Fails (IEEE Software, 2015)](https://www.cs.mcgill.ca/~martin/papers/ieeesw2015.pdf)、[Aghajani et al., Software Documentation Issues Unveiled (ICSE 2019)](https://emadpres.github.io/pdfs/icse2019.pdf) |
| メッセージの規約は、共通の基本プロトコル（メッセージの形、要求と通知の違い、エラーの形）と、個々のメッセージの説明に分ける。通知には応答を返さない | [IPCプロトコル](ipc-protocol.md)と一覧に分け、要求と通知を区別した | [LSP 3.17 Base Protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)、[JSON-RPC 2.0](https://www.jsonrpc.org/specification)、[AsyncAPI 3.0.0](https://www.asyncapi.com/docs/reference/specification/v3.0.0) |
| 複数の構成要素にまたがる決まりは1か所にまとめる | [横断的な振る舞い](cross-cutting.md)を設けた | [arc42 §8 Crosscutting Concepts](https://docs.arc42.org/section-8/) |
| 実行時の流れは、重要な場面、外部とのやり取り、起動と停止、エラーから代表を選んで書く。数を多く書くことは重要ではない | [シーケンス](sequences.md)を6場面に絞り、エラーの分岐を入れた | [arc42 §6 Runtime View](https://docs.arc42.org/section-6/)、[C4 Dynamic diagram](https://c4model.com/diagrams/dynamic) |
| 仕様には実際の利用場面と、未決事項を書く。冒頭に目次となる全体像を置く | [ユースケース](use-cases.md)、[未決事項](open-issues.md)、このページの一覧 | [Spolsky, Painless Functional Specifications Part 2](https://www.joelonsoftware.com/2000/10/03/painless-functional-specifications-part-2-whats-a-spec/) |
| 大きな文書は更新されない。小さく分けた文書なら更新される見込みがある | 機能ごとの小さな文書に分け、このページから引けるようにした | [Nygard, Documenting Architecture Decisions](https://www.cognitect.com/blog/2011/11/15/documenting-architecture-decisions) |
| 文書をコードと同じ道具（Git、レビュー、自動テスト）で扱い、文書のない変更を止められるようにする | 一覧の検査を`check`に入れた | [Write the Docs: Docs as Code](https://www.writethedocs.org/guide/docs-as-code/) |
| 契約は、相手とのやり取りの約束を確かめるテストで守る | [契約](contracts.md)ごとに確かめているテストを書いた | [Fowler, ContractTest](https://martinfowler.com/bliki/ContractTest.html)、[Robinson, Consumer-Driven Contracts](https://martinfowler.com/articles/consumerDrivenContracts.html) |

調べても分からなかったこと:

- 生成や契約テストで文書のずれがどれだけ減るかを測った研究は見つからなかった。上の判断は、原典の主張と、文書の問題を調べた研究に基づく。
- ユースケースの書式の原典（Cockburnのテンプレート）は取得できなかった。ユースケースは、きっかけ、主な流れ、うまくいかないとき、関係するもの、の簡単な形にした。
