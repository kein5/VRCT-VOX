# Read-decide-write atomicity

[日本語版](#読み判断書き込みの原子性日本語版)

This page sets the rules for a flow that reads a saved value or a running state, decides from it and then changes a setting or a state (a "read-decide-write" flow below). The inventory of the flows of this shape in the code, with whether each kept the rules, is a dated record apart from this page: [Read-decide-write inventory (2026-12-10)](../records/atomicity-inventory-2026-12-10.md). A code comment that names a row of an inventory (RW, RV, RX or D) with `docs/spec/atomicity.md` means that record.

The order of requests and the lock keys are in [Concurrency and locks](ipc-protocol.md#concurrency-and-locks), the order in which the core takes its own locks is in `native/core/src/controller/lock_order.rs`, the generations and the order of the realtime path are in [Realtime path: states and ordering](realtime-path.md), and the saving behavior promised to users is in [Saving settings](cross-cutting.md#saving-settings) and [Changing API keys](cross-cutting.md#changing-api-keys). This page does not repeat them. It says under which lock a new flow does what.

Code is named by file and function, not by line. Where this page and the code differ, the code is right.

## Flows this page covers

The rules cover a flow that does these three things in order:

1. Read: a saved setting, a running state (a connection, a session, a switch, a server) or an outside service's answer.
2. Decide: from what was read, whether to accept or refuse, what to write, or whether to start or stop something.
3. Write: change a setting or a running state. Actions toward the outside count too, such as starting to send, opening the microphone or starting a server.

If another writer changes what step 1 read before step 3, the flow breaks. It breaks in one of three ways.

| How it breaks | What happens | Example |
|---|---|---|
| Overwrite from an old decision | A value made from an old value is written back, and the other writes in between are lost | The engine status tables written back whole (RV-04 of the [inventory](../records/atomicity-inventory-2026-12-10.md)) |
| Applying an old result | A result checked for an old value is applied after the value changed | Issue #2020 (RV-01 of the inventory) |
| Answer and state disagree | The flow answers success after another writer removed the state it committed | CodeRabbit's finding on PR #2019 |

These flows are not covered:

- A flow that writes one value without reading anything. A write decided only by checking the value is checked and saved together by `Config` inside its own lock, and no other write comes in between (`Config::set`).
- A flow that only reads for display. When it reads values that are used together, though, it reads them inside the lock their writers take (`Snapshot::capture` reads the languages and the engines inside `language_lock`).

## Rules

### AR-01: Keep the basis of a decision and the write in one lock

Read the values a decision uses inside the same lock as the write, or read them again there. Use a lock that every writer of those values and of the written values takes.

"Every writer" includes threads that are not requests: the message pipeline (the recorder's transcription thread, `realtime-finals` and the dispatcher's workers), the overlay threads, start-up, background checks, failure handling and the end of the run. If one writer does not take the lock, the flow is not kept even when the others take it. The race of Issue #2020 came from saving the URL, which takes `credential_lock`, together with checking the connection, which did not (found by reading the code, not reproduced).

### AR-02: Check slowly outside the lock, commit inside it

Do not hold a core lock while you wait for a network query, for a model to load or for files to be scanned. Make a decision that waits in this order:

1. Take the lock, note the basis of the decision (the key, the URL, the selected model and so on) and let the lock go.
2. Check outside the lock, with a candidate (a new session or client) apart from the running state (AR-03).
3. Take the lock again and compare the noted basis with the present values. If they differ, do not apply the result: refuse, and answer the saved value.
4. Commit inside the same lock.

In the code that [the inventory of 2026-12-10](../records/atomicity-inventory-2026-12-10.md) read (commit `09c398052`), `set_registry_key`, `set_compatible_key`, `set_compatible_key_and_url` and `set_custom_whisper_key_and_url` take this form (`native/core/src/controller/translation.rs`, `transcription.rs`). `set_papago_key` takes the same steps. On that date its requests were not under the request lock of the key's delete, and a delete could run between the steps (RV-05). Since #2038 they are (RW-23).

### AR-03: A check does not change the running state

Check a new value with a separate candidate. Do not drop or replace the running connection, session, model list or selection while checking or when the check fails.

Before PR #2019, `set_server_url` checked a new URL in the slot of the running connection, so trying a URL that did not answer was enough to cut the running connection.

### AR-04: Read and write one setting inside `Config`

When the only value a decision uses is the setting it writes, use a function that reads and writes inside `Config`'s own lock:

- `Config::set_from`, `Config::update` and `write_json_from`: pass a function that makes the new value from the present one.
- `Config::set_many`: save several settings together, only when all of them pass their checks.
- Merging with the present value (`ctx`) inside the setting's check (`Check` in `schema.rs`): the settings whose requests send only some fields (`SAVED_PHRASES`, `ROUTE_SWITCHES`, `EXPERIMENTAL_FEATURES` and others) take this form.

Do not read a setting that other threads write with `read`, change it locally and write it back with `write` or `store_json`. A setting that keeps one entry per engine in one table (`SELECTABLE_TRANSLATION_ENGINE_STATUS` and the like) is the typical case.

### AR-05: In a commit, write the signal last

In a commit, write a value that other flows read as "changed" (a value that advances a generation or a number) after what that value assumes.

In PR #2019, saving the LM Studio or Ollama URL advances the generation of the translation history (`TRANSLATION_HISTORY_SETTINGS`), so the connection is replaced first and the URL saved after it. In the opposite order, a translation accepted in between is sent to the old server, and its answer stays in the history of the new generation.

Saving a translation API key took the opposite order until #2125: the key was saved first and the connection replaced after it. `AUTH_KEYS` advances the history's generation too, so a translation accepted in between was sent with the previous key, and its answer stayed in the history of the new generation. Option (b) of decision 2 in PR #2019 kept that order as AE-05. Item 3 of decision set 288 (2026-12-11) changed it, and a key's save now takes the same order as the URL's: the new key's connection is put in first, then the key is saved (with the URL, for the OpenAI-compatible pair). When the save itself fails, the previous connection and its model list come back, and a URL saved with the key is put back (`swap_then_save` in `native/core/src/controller/translation.rs`).

Deleting a translation key, saving the OpenAI-compatible URL with an empty key and choosing a model kept the old order until #2126: the setting was stored first, and the connection changed after it. They now change the connection first too. A delete drops the key's connection before it deletes the key, and the OpenAI-compatible URL saved with an empty key is saved in the same hold of `credential_lock`, after the connection is dropped. When the delete fails, the connection comes back (`drop_then_save` in `native/core/src/controller/translation.rs`). A model choice puts in the connection with the model before it stores the choice.

Putting the connection in first leaves one more case. A translation reads the conversation history, then the connection, both outside `credential_lock`, so a save that changes where the messages go can run between the two reads, or put its connection in between them (#2131). The history of the generation before, which went to the destination before, would then go to the new connection. A connection that a save puts in is therefore marked as pending until the save has stored its settings, and then with the history generation they left. A save of the destination the live connection has (the same address, key and Client ID) keeps that connection's mark instead: saving the same value again starts no new history, and a message that reads the connection while that save runs still sends the history it read. A check of the saved settings marks the connection it puts in with the generation of that moment. A translation sends the history it read only to a connection marked with the generation its message was admitted under or an older one (`Live::since` in `native/core/src/controller/translation.rs`). This takes the form of AE-02: the mark is read together with the connection and compared before the history goes out.

### AR-06: Build answers and notices from what was committed

Build a request's answer and the notices to the UI from the values the flow committed inside the lock. Do not answer success from a state read after the lock was let go.

CodeRabbit's finding on PR #2019 was this: after `set_server_url` put in the new connection and before it told the UI the models, a check of the old URL failed and removed the connection, so the save answered success with no connection. If the connection check takes the same lock (AR-01), this disagreement cannot happen.

### AR-07: Writes from the UI send a difference or an expected value

A request that the UI builds whole from what it read before is a read-decide-write across processes. For a value that changes from several places, send it in one of these ways:

- Send only the fields that changed, and the core merges them with the present value inside a lock (`/set/data/voice_settings`, `/set/data/direct_voice_settings`, `SAVED_PHRASES`, `ROUTE_SWITCHES`). For a value made of rows, send the changed fields of the changed rows, and the core merges them row by row (`/set/data/speech_server_settings`, `/set/data/realtime_asr_settings`). For a value made of tabs, send the changed tabs, and for the languages the changed slots in them (`/set/data/selected_translation_engines`, `/set/data/selected_your_languages`, `/set/data/selected_target_languages`). When the core takes every field of an object, send the others as null, and the core keeps their saved values (the VR caption logs and the desktop captions). Fields that make one choice together go together: when either the RVC model or its index changed, the form sends both as it holds them, and when any of a realtime source's device, its use of the OS default device and its following of the Device page changed, the form sends all three.
- Add the value the UI assumed (`expected`), and the core refuses when the present value differs (applying a model download refuses with `settings_changed`, and `/set/data/usage_presets` with `VALIDATION_CONFIG_VALUE_CHANGED`).
- When Listening switches to the mic model, the native app sends only an empty `profiles.asr.listening_model` and the original path as `expected_listening_model` to `/set/data/speech_server_settings`. Under the settings lock the core refuses a changed path (`settings_changed`), an empty or whitespace-only mic path (`realtime_asr_model_missing`), or a busy Listening source (`model_target_busy`). A running mic alone does not block this change.

The existing requests that send the whole value are to be changed (option (a) of decision 6 in PR #2044, 2026-12-10). Issue #2057 lists them. PR #2078 changed those that needed only the UI: the button that prepares the microphone, the VR caption logs and the desktop captions (the first wave of option (a) of item 1 in decision set 260, 2026-12-10). PR #2083 changed the speech servers' settings and the direct voice's settings, for which the core now merges a change (the second wave, 2026-12-10). PR #2091 changed the tabs' translation engines and languages and realtime recognition's settings, which the core now merges, and the usage presets, which now carry the list they were made against (the third wave, 2026-12-10).

## Choosing the lock

Decide in this order:

1. Write down the basis of the decision (the values read) and the results (the values written and the actions toward the outside).
2. List every writer of each, including request handlers, threads that are not requests, start-up and the end of the run.
3. Of the locks every writer takes, choose the narrowest. The present locks are in the table below.
4. When every writer is a request, one lock key for all of them is enough. Say so in a comment next to the writers (the comment on the desktop caption settings in `routes.rs` takes this form).
5. When a writer is not a request, use a core lock or a part's lock. A lock key orders only the requests.
6. When you add a lock to the core, add its place to `Level` in `lock_order.rs`. Prefer a lock that exists.

| Layer | Examples | What it keeps | What it does not cover |
|---|---|---|---|
| Request lock keys (`canonical_lock_key` in `dispatch.rs`) | `/lock/credential/<provider>`, `/lock/obs_websocket_lifecycle`, `/lock/set/<name>`, the endpoint itself | Requests with the same key run one at a time, in the order they came | Requests with other keys, threads that are not requests, work during start-up |
| The core's ordered locks (`OrderedMutex`) | `credential_lock`, `transcription_engine_lock`, `language_lock`, `vr_window_lock`, `talk_ai` | Writes from any thread are ordered | Cannot be held while waiting (AR-02) |
| A part's locks | `settings_lock` of reading aloud, of the speech servers and of realtime recognition, the realtime state, the mute lock, `log` of the conversation log, `control` of chat reading, `apply_lock` of model downloads | That part's state and settings | Writers outside the part |
| The settings' lock (inside `Config`) | `set_from`, `update`, `write_json_from`, `set_many`, merging inside a check | Reading and writing one setting (several with `set_many`) | State outside the settings (sessions, connections) |

A lock key makes requests with the same key wait behind a slow one. A request that waits more than about 20 seconds is answered 423 without running ([Concurrency and locks](ipc-protocol.md#concurrency-and-locks)). Take this wait into account when you put requests that wait under one key.

## Exceptions

A flow that meets one of these conditions need not keep AR-01 (AE-05 alone is an exception to the order of AR-05). Write the exception's ID and the reason in a comment at that place in the code, and in the pull request that makes the exception.

"The overlap is short" or "a user rarely does both at once" does not make an exception by itself. The overlap of the race of Issue #2020 was short too.

| ID | Condition | Example |
|---|---|---|
| AE-01 | There is one writer: one endpoint (whose requests run one at a time under its lock key) or one thread that owns the value writes it, and a comment next to the writer says so | The desktop caption settings (the calls of `store_object` in `routes.rs`) |
| AE-02 | On a path that cannot hold a lock throughout, the generation or number read at the start is compared before each effect, and the work is dropped when it is old. The gap left between the comparison and the effect is listed, with what happens, in the ordering assumptions (RO) of [Realtime path: states and ordering](realtime-path.md) and in the risky orderings (RR) of its [risk record](../records/realtime-path-risks-2026-12-11.md#risky-orderings) | The outputs of the realtime path (RR-09, RR-15), the conversation history a translation sends (#2131) |
| AE-03 | Start-up writes the value before any request or thread that writes the same value can run. If a request that writes the same value can run before start-up ends (`OPEN`), this exception does not apply | Moving the hand reach position in `make_overlay`, moving `managed` in `Voice::new` |
| AE-04 | A derived value used for display, which the next check puts right, and the code says what puts it right and when. This exception does not apply if any of these can happen while the old value stands: sending data outside, starting to send, bringing back a deleted key or secret, changing a choice the user saved, opening the microphone, downloading a model, changing an audio route, or answering success about a state that is not there | None (not used now). Allowed by option (a) of decision 4 in PR #2044 (2026-12-10) |
| AE-05 | Only the order of AR-05 is not kept. The destination does not change across the signal, and only the result of work accepted on the old side stays slightly off. A decision record says to keep it, after weighing the work of aligning it against the size of the gap | None (not used now). Saving a translation API key (RW-03, RW-04 and the OpenAI-compatible case of RW-05) was the example from option (b) of decision 2 in PR #2019 until #2125 put it in the order of AR-05 (item 3 of decision set 288, 2026-12-11) |

## Inventories

An inventory reads the code of `main` at one commit, lists the read-decide-write flows in it and says how each keeps the rules. It is kept as a dated record in `docs/records/`, with the date and the commit it read, and its rows are not moved as fixes are merged: a later inventory is a new record (option (a) of J1 in decision set 264, 2026-12-10). The inventories so far:

- [2026-12-10](../records/atomicity-inventory-2026-12-10.md): commit `09c398052`, with the fixes merged the same day up to commit `8a085b863`.

A flow found to break the rules, and a statement in another document or a comment found to disagree with the code, are filed as Issues, not listed on this page.

## Updating this page

- When you add a read-decide-write flow, choose its lock as above and keep the rules. If it is an exception, write the exception's ID and the reason in a comment at that place in the code and in the pull request.
- When you add a writer of a value, look again at the flows that decide from that value. With more writers, a flow that a lock key was enough for (such as AE-01) may no longer be kept. The latest inventory lists those flows as of the commit it read.
- When you find a flow that breaks the rules, or a statement that disagrees with the code, file an Issue. Do not add rows to this page or to an inventory.
- A new inventory is a new record in `docs/records/` with its date and the commit it read. Add it to the list under [Inventories](#inventories).

---

# 読み→判断→書き込みの原子性（日本語版）

このページは、保存された値や動いている状態を読み、それをもとに判断し、設定や状態を書き換える流れ（以下「読み→判断→書き込み」）が守る決まりを定める。この形をしている流れの棚卸しと、それぞれが決まりを満たしたかは、このページとは別に、日付つきの記録にしている（[読み→判断→書き込みの棚卸し（2026-12-10）](../records/atomicity-inventory-2026-12-10.md#読み判断書き込みの棚卸し2026-12-10日本語版)）。コードのコメントが`docs/spec/atomicity.md`と一緒に棚卸しの行（RW、RV、RX、D）を挙げるときは、その記録の行を指す。

要求の順序とロックキーは[並行性とロック](ipc-protocol.md#並行性とロック)、中核のロックを取る順番は`native/core/src/controller/lock_order.rs`、リアルタイム経路の世代と順序は[リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)、利用者に約束する保存の振る舞いは[設定の保存](cross-cutting.md#設定の保存)と[APIキーの変更](cross-cutting.md#apiキーの変更)にある。このページはそれらを繰り返さない。新しい流れを書くときにどのロックの中で何をするかを書く。

コードはファイル名と関数名で示し、行番号は書かない。このページとコードが食い違うときは、コードが正しい。

## 対象になる流れ

次の3つを順にする流れを対象にする。

1. 読む：保存された設定、動いている状態（接続、セッション、スイッチ、サーバー）、外のサービスの答えのどれかを読む。
2. 判断する：受け付けるか拒むか、何を書くか、何かを始めるか止めるかを、読んだ値から決める。
3. 書き込む：設定か動いている状態を書き換える。送信の開始、マイクを開く、サーバーの起動など、外に向けた動作も含める。

1で読んだ値を、3より前にほかの書き手が変えると、この流れは壊れる。壊れ方は3つある。

| 壊れ方 | 起きること | 例 |
|---|---|---|
| 古い判断での上書き | 古い値から作った値を書き戻し、その間のほかの書き込みを消す | 状態の表の書き戻し（[棚卸し](../records/atomicity-inventory-2026-12-10.md#読み判断書き込みの棚卸し2026-12-10日本語版)のRV-04） |
| 古い結果の反映 | 古い値について確かめた結果を、値が変わったあとで反映する | Issue #2020（棚卸しのRV-01） |
| 答えと状態の食い違い | 確定した状態がほかの書き手に消されたあとで、成功と答える | PR #2019へのCodeRabbitの所見 |

次の流れは対象にしない。

- 何も読まずに1つの値を書く流れ。値の検査だけで決まる書き込みは、`Config`が内部のロックの中で検査と保存をまとめてし、途中にほかの書き込みは入らない（`Config::set`）。
- 表示のために読むだけの流れ。ただし、組で使う値を読むときは、それらを書く側と同じロックの中で読む（`Snapshot::capture`は`language_lock`の中で言語とエンジンを読む）。

## 決まり

### AR-01：判断の根拠と書き込みを1つのロックの中に置く

判断に使う値を、書き込みと同じロックの中で読む（あるいは読み直す）。そのロックは、判断に使う値と書き込む値のすべての書き手が取るものにする。

「すべての書き手」には要求のハンドラーだけでなく、要求でないスレッドも入る。メッセージの処理（録音の文字起こしのスレッド、`realtime-finals`、ディスパッチャーのワーカー）、オーバーレイのスレッド、起動の処理、裏での確かめ、失敗の処理、終了の処理である。書き手の1つでもロックを取らなければ、ほかの書き手がロックを取っても流れは守られない。Issue #2020の競合は、URLの保存（`credential_lock`を取る）と接続の確認（取らなかった）の組み合わせから生じた（コードを読んで見つけたもので、再現はしていない）。

### AR-02：遅い確かめはロックの外で、確定はロックの中で

ネットワークの問い合わせ、モデルの読み込み、ファイルの走査のような待ちのある処理の間は、中核のロックを持たない。待ちのある判断は次の順にする。

1. ロックを取り、判断の根拠（キー、URL、選んだモデルなど）を控えて、ロックを放す。
2. ロックの外で、動いている状態とは別の候補（新しいセッションやクライアント）で確かめる（AR-03）。
3. もう一度ロックを取り、控えた根拠と今の値を比べる。違っていれば反映せずに拒み、保存されている値を答える。
4. 同じロックの中で確定する。

[2026-12-10の棚卸し](../records/atomicity-inventory-2026-12-10.md#読み判断書き込みの棚卸し2026-12-10日本語版)が読んだコード（コミット`09c398052`）では、`set_registry_key`、`set_compatible_key`、`set_compatible_key_and_url`、`set_custom_whisper_key_and_url`がこの形をとる（`native/core/src/controller/translation.rs`、`transcription.rs`）。`set_papago_key`も同じ手順をとる。その日付では要求がキーの削除と同じ要求のロックに入っておらず、手順の間に削除が動けた（RV-05）。#2038から入っている（RW-23）。

### AR-03：確かめは動いている状態を書き換えない

新しい値を確かめるときは、別の候補で確かめる。確かめの途中や失敗で、動いている接続、セッション、モデルの一覧、選択を消したり入れ替えたりしない。

PR #2019の前の`set_server_url`は、新しいURLを動いている接続の枠で確かめていた。そのため、答えのないURLを試すだけで、動いている接続を切っていた。

### AR-04：1つの設定の読み書きは、`Config`の中でまとめる

判断に使う値が書き込む設定そのものだけなら、`Config`の内部のロックの中で読み書きする関数を使う。

- `Config::set_from`、`Config::update`、`write_json_from`：今の値から新しい値を作る関数を渡す。
- `Config::set_many`：複数の設定を、すべて検査を通ったときだけまとめて保存する。
- 設定の検査（`schema.rs`の`Check`）の中で今の値（`ctx`）と合わせる：要求が一部の項目だけを送る設定（`SAVED_PHRASES`、`ROUTE_SWITCHES`、`EXPERIMENTAL_FEATURES`など）がこの形をとる。

ほかのスレッドも書く設定を、`read`で読んで手元で変え、`write`や`store_json`で書き戻さない。エンジンごとの項目を1つの表に持つ設定（`SELECTABLE_TRANSLATION_ENGINE_STATUS`など）が典型である。

### AR-05：確定の中では、合図になる値を最後に書く

確定の中で、ほかの流れが「変わった」と読む値（世代や番号を進める値）は、その値が前提にするものを入れたあとに書く。

PR #2019では、LM StudioとOllamaのURLの保存が翻訳の履歴の世代を進める（`TRANSLATION_HISTORY_SETTINGS`）。そのため、接続を先に入れ替え、URLをあとで保存する。逆の順番だと、その間に受け付けた翻訳が古いサーバーへ送られ、答えが新しい世代の履歴に残る。

翻訳のAPIキーの保存は、#2125まで逆の順番（キーを先に保存し、そのあとで接続を入れ替える）だった。`AUTH_KEYS`も履歴の世代を進めるので、その間に受け付けた翻訳は前のキーで送られ、答えが新しい世代の履歴に残った。PR #2019の判断2の（b）で、この順番をAE-05として残していた。判断セット288の判断3（2026-12-11）でこれを改め、キーの保存もURLと同じ順番にした。新しいキーの接続を先に入れ、そのあとでキーを保存する（OpenAI互換のURLとキーの組では、URLも）。保存そのものが失敗したときは、前の接続とそのモデルの一覧を戻し、キーと一緒に保存したURLも戻す（`native/core/src/controller/translation.rs`の`swap_then_save`）。

翻訳のキーの削除、OpenAI互換のURLを空のキーと一緒に保存すること、モデルの選択は、#2126まで前の順番（設定を先に書き、そのあとで接続を変える）のままだった。これらも、接続を先に変える。削除は、キーを消す前に、そのキーの接続を外す。空のキーと一緒に保存するOpenAI互換のURLは、同じ`credential_lock`の中で、接続を外したあとに保存する。削除が失敗したときは、外した接続を戻す（`native/core/src/controller/translation.rs`の`drop_then_save`）。モデルの選択は、そのモデルの接続を入れてから、選択を保存する。

接続を先に入れても、もう1つの場合が残る。翻訳は、会話の履歴を読み、そのあとで接続を読む。どちらも`credential_lock`の外で読むので、送り先を変える保存が2つの読み取りの間に入ることも、2つの読み取りの間に保存が接続を入れることもある（#2131）。そのときは、前の世代の履歴（前の送り先へ送った会話）が、新しい接続へ送られる。そこで、保存が入れる接続には、保存が設定を書き終えるまで「保留」の印を付け、書き終えたら、その設定が残した履歴の世代を印にする。ただし、今の接続と同じ送り先（同じアドレス、キー、Client ID）の保存では、今の接続の印をそのまま引き継ぐ。同じ値を保存し直しても新しい履歴は始まらず、その保存の間に接続を読んだメッセージも、読んだ履歴を送る。保存された設定を確かめて入れる接続には、そのときの世代を印にする。翻訳は、読んだ履歴を、メッセージを受け付けた世代か、それより前の世代の印を持つ接続にだけ送る（`native/core/src/controller/translation.rs`の`Live::since`）。これはAE-02の形で、印は接続と一緒に読み、履歴を送る前に比べる。

### AR-06：答えと知らせは、確定した中身から作る

要求の答えと画面への知らせは、その流れがロックの中で確定した値から作る。ロックを放したあとに読んだ状態をもとに、成功と答えない。

PR #2019へのCodeRabbitの所見は、`set_server_url`が新しい接続を入れたあと、モデルを知らせる前に、古いURLの確認が失敗して接続を消すと、保存を成功と答えるのに接続がない、というものだった。この食い違いは、接続の確認が同じロックを取るようにすれば（AR-01）なくなる。

### AR-07：画面からの書き込みは、差分か期待する値を送る

画面が前に読んだ値をもとに全体を作って送る要求は、プロセスをまたいだ読み→判断→書き込みである。いくつかの場所から変わる値は、次のどちらかで送る。

- 変えた項目だけを送り、中核がロックの中で今の値と合わせる（`/set/data/voice_settings`、`/set/data/direct_voice_settings`、`SAVED_PHRASES`、`ROUTE_SWITCHES`）。行でできた値は、変えた行の変えた項目を送り、中核が行ごとに合わせる（`/set/data/speech_server_settings`、`/set/data/realtime_asr_settings`）。タブでできた値は変えたタブを送り、言語ではその中の変えた枠を送る（`/set/data/selected_translation_engines`、`/set/data/selected_your_languages`、`/set/data/selected_target_languages`）。中核がオブジェクトの項目をすべて要るときは、ほかの項目をnullで送り、中核はそれらを保存した値のままにする（VRの字幕とデスクトップの字幕）。組で1つの選択になる項目は、一緒に送る。RVCのモデルとインデックスのどちらかを変えたら、フォームは両方を今の値で送る。リアルタイム認識の入力の機器、OSの既定の機器を使うか、「デバイス」のページに従うかのどれかを変えたときも、3つを今の値で送る。
- 画面が前提にした値（`expected`）を添え、中核が今の値と違えば拒む（モデルの取得の適用は`settings_changed`で、`/set/data/usage_presets`は`VALIDATION_CONFIG_VALUE_CHANGED`で拒む）。
- 聞き取りでマイクと同じモデルを使うとき、ネイティブ版は `/set/data/speech_server_settings` に空の `profiles.asr.listening_model` と、元のパスを示す `expected_listening_model` だけを送る。中核は設定のロックを取得し、パスが変わっていれば `settings_changed`、マイクのパスが空か空白だけなら `realtime_asr_model_missing`、聞き取りが使用中なら `model_target_busy` で拒む。マイクだけが稼働中なら変更できる。

既存の要求のうち、全体を送るものは変える（PR #2044の判断6の（a）、2026-12-10）。Issue #2057がそれらを洗い出した。画面だけで直せるもの（マイクを準備するボタン、VRの字幕、デスクトップの字幕）は、PR #2078で変えた（判断セット260の★1の（a）の第1波、2026-12-10）。音声サーバーの設定と直接音声の設定は、中核が変更を合わせるようにして、PR #2083で変えた（第2波、2026-12-10）。タブごとの翻訳エンジンと言語、リアルタイム認識の設定は中核が変更を合わせるようにし、用途はもとにした配列を添えるようにして、PR #2091で変えた（第3波、2026-12-10）。

## ロックの単位の決め方

次の順に決める。

1. 判断の根拠（読む値）と、結果（書く値、外に向けた動作）を書き出す。
2. それぞれの書き手をすべて挙げる。要求のハンドラー、要求でないスレッド、起動と終了の処理を含める。
3. 書き手のすべてが取るロックのうち、いちばん狭いものを選ぶ。今あるロックは下の表のとおりである。
4. 書き手がすべて要求なら、同じロックキーにまとめれば足りる。そのときは、書き手の横のコメントにそう書く（`routes.rs`のデスクトップ字幕の設定のコメントがこの形である）。
5. 書き手に要求でないものがあれば、中核のロックか部品のロックを使う。ロックキーは要求どうしの順番しか決めない。
6. 中核に新しいロックを足すときは、`lock_order.rs`の`Level`に位置を足す。なるべく今あるロックを使う。

| 層 | 例 | 守るもの | 足りないところ |
|---|---|---|---|
| 要求のロックキー（`dispatch.rs`の`canonical_lock_key`） | `/lock/credential/<provider>`、`/lock/obs_websocket_lifecycle`、`/lock/set/<name>`、エンドポイントそのもの | 同じキーの要求を、届いた順に1つずつ動かす | ほかのキーの要求、要求でないスレッド、起動中の処理 |
| 中核の順序付きロック（`OrderedMutex`） | `credential_lock`、`transcription_engine_lock`、`language_lock`、`vr_window_lock`、`talk_ai` | どのスレッドからの書き込みも並べる | 持ったまま待てない（AR-02） |
| 部品のロック | 読み上げの`settings_lock`、音声認識サーバーの`settings_lock`、リアルタイムの音声認識の`settings_lock`と状態、ミュートのロック、会話ログの`log`、チャット読み取りの`control`、モデルの取得の`apply_lock` | その部品の状態と設定 | 部品の外の書き手 |
| 設定のロック（`Config`の内部） | `set_from`、`update`、`write_json_from`、`set_many`、検査の中での合わせ | 1つの設定の読み書き（`set_many`は複数） | 設定の外の状態（セッション、接続） |

ロックキーにまとめると、遅い要求のうしろで同じキーの要求が待つ。待ちが約20秒を超えた要求は、動かずに423を返す（[並行性とロック](ipc-protocol.md#並行性とロック)）。待ちのある要求を同じキーにまとめるときは、この待ちも考える。

## 例外

次の条件のどれかを満たす流れは、AR-01を満たさなくてよい（AE-05だけはAR-05の順番の例外である）。例外にする流れは、コードのその場所と、例外にするPRに、例外のIDと理由を書く。

「重なる幅が短い」「利用者が2つを同時にすることはまずない」だけでは、例外にしない。Issue #2020の競合も、重なる幅は短い。

| ID | 条件 | 例 |
|---|---|---|
| AE-01 | 書き手が1つだけである。1つのエンドポイント（その要求はロックキーで1つずつ動く）か、その値を持つ1つのスレッドだけが書く。書き手の横のコメントにそう書いてある | デスクトップ字幕の設定（`routes.rs`の`store_object`の呼び出し） |
| AE-02 | ロックを持ち続けられない経路で、始めに読んだ世代や番号を、それぞれの効果の前に比べ、古ければ捨てる。比べてから効果までに残る幅を、[リアルタイム経路の状態と順序](realtime-path.md#リアルタイム経路の状態と順序日本語版)の順序の前提（RO）と、その[危うさの記録](../records/realtime-path-risks-2026-12-11.md#危うい順序)の危うい順序（RR）に、起きることと一緒に載せている | リアルタイム経路の出力（RR-09、RR-15）、翻訳が送る会話の履歴（#2131） |
| AE-03 | 起動の処理の中で、同じ値を書く要求もスレッドもまだ動けないうちに書く。同じ値を書く要求が開始前にも動ける（`OPEN`）なら、この例外にならない | `make_overlay`の手の届く位置への移し替え、`Voice::new`の`managed`の移し替え |
| AE-04 | 表示に使う導かれた値で、次の確かめで正しい値に戻る。何がいつ戻すかをコードに書いてある。ただし、古い値の間に次のどれかが起きるなら、この例外にならない：データを外へ送る、送信を始める、消したキーや秘密を戻す、利用者が保存した選択を変える、マイクを開く、モデルを取る、音声の経路を変える、ない状態について成功と答える | なし（今は使っていない）。PR #2044の判断4の（a）で認められた（2026-12-10） |
| AE-05 | AR-05の順番だけを満たさない。合図の値の前後で送り先が変わらず、古い側で受け付けた処理の結果がずれて残るだけである。そろえる手間とずれの大きさを比べて、そのままにすると判断の記録で決まっている | なし（今は使っていない）。翻訳のAPIキーの保存（RW-03、RW-04、RW-05のOpenAI互換）がPR #2019の判断2の（b）からの例だったが、#2125でAR-05の順番にそろえた（判断セット288の判断3、2026-12-11） |

## 棚卸し

棚卸しは、ある1つのコミットの`main`のコードを読み、読み→判断→書き込みの流れを挙げて、それぞれが決まりをどう満たすかを書く。棚卸しは`docs/records/`に、日付と読んだコミットをつけた記録として残し、直しがマージされても行を動かさない。あとの棚卸しは、新しい記録にする（判断セット264のJ1の（a）、2026-12-10）。これまでの棚卸しは次のとおりである。

- [2026-12-10](../records/atomicity-inventory-2026-12-10.md#読み判断書き込みの棚卸し2026-12-10日本語版)：コミット`09c398052`。同じ日にマージした直しを、コミット`8a085b863`まで反映した。

決まりを満たさない流れと、ほかの文書やコメントでコードと食い違う記述は、見つけたらIssueにする。このページには載せない。

## このページの更新

- 読み→判断→書き込みの新しい流れを足すときは、上のとおりにロックを選び、決まりを満たす。例外にするときは、コードのその場所とPRに、例外のIDと理由を書く。
- 値に新しい書き手を足すときは、その値を判断に使う流れを見直す。書き手が増えると、ロックキーだけで足りていた流れ（AE-01のような流れ）が足りなくなる。そうした流れは、いちばん新しい棚卸しが、読んだコミットの時点で挙げている。
- 決まりを満たさない流れや、コードと食い違う記述を見つけたら、Issueにする。このページにも棚卸しにも、行を足さない。
- 新しい棚卸しは、日付と読んだコミットをつけて`docs/records/`の新しい記録にし、[棚卸し](#棚卸し)の一覧に足す。
