# Error convention

[日本語版](#エラーの規約日本語版)

How the Rust crates (`native/`) represent a failure (#1350). A failure has two halves, kept apart: a stable code that the UI branches on and the usage events count, and a cause that says why it happened and goes to the diagnostic log only. How the UI shows a code is in [Cross-cutting behavior](cross-cutting.md#error-handling), and the codes answered with the full error body are listed in the [error code list](reference/error-codes.md).

## The two halves of a failure

| Half | Type | Who gets it | What it may hold |
|---|---|---|---|
| Code | `UiErrorCode` (`native/error-codes`), or a code of a crate's own table | The UI (answers, notifications, states), the usage events, the logs | A fixed wire string |
| Cause | `DiagnosticCause` (`native/error-codes`) | The diagnostic log (`error.log`, or `startup.log` for the app's own commands) only | Two fixed names and at most one number |

- The wire string of a code never changes once it has been released (decided on 2026-11-29, #1350). The UI, `locales/`, the usage events and the tests know a code by it. A code that should be told apart from another gets a new row, not a renamed one.
- A code says what the user is told or what the UI does. Reasons the UI does not tell apart (the server's error, a broken connection, an OS error number) are causes, not more codes.
- A code and a cause never carry text the user wrote, said or read, audio, a device, user or file name, a path, an address or a key.

## The code table

`native/error-codes/src/codes.rs` (the crate `astarot-error-codes`) holds one row for every code that crosses the core's boundary. A macro makes the enum `UiErrorCode`, `UiErrorCode::ALL`, the metadata and the lookup by wire string (`UiErrorCode::from_wire`) from the same rows. So a code cannot be added without its metadata, and two rows with the same wire string do not build (the crate denies `unreachable_patterns`). The crate has no dependencies, so every crate of the app may depend on it.

Each row has this metadata (`Metadata`):

| Field | Meaning |
|---|---|
| `wire` | The string on the wire |
| `status_class` | How the code reaches the UI: `BadRequest` (status 400), `Conflict` (status 409), `Forbidden` (status 403) or `Event` (not the answer to a request) |
| `reported_to_telemetry` | Whether the code is sent as a usage event. False for a code that answers an expected state rather than a failure |
| `family` | Which kind of code it is, below |

| Family | Status | Shape of the answer | Usage event | Wire string |
|---|---|---|---|---|
| `Reply(Body)` | 400 | The full error body `{"error_code", "message", "data", "details", "category", "severity"}` | As the row says | Upper case (`AUTH_DEEPL_FAILED`) |
| `Failure(Area)` | None: a notification or a state the UI reads | `{"error_code": …}` in the feature's state | Yes, under its area | Lower case (`realtime_session_failed`) |
| `Refusal` | 409, 400 or 403, as its row says | `{"error_code"}` only | No | Lower case (`download_busy`) |
| `State` | None: a state the UI reads, or a warning beside a successful answer | `{"error_code": …}` in the feature's state or in the successful answer | No | Lower case (`realtime_graph_unavailable`) |

- `Body` gives the full error body's `category` and `severity`, whether the user has to act (`user_action_required`) and the default English `message`. The UI usually shows the `locales/` string for the code instead of the message.
- `Area` is the voice feature a failure belongs to: `SpeechServer`, `VoiceConversion`, `Realtime` or `Tts`. The core reports a feature's failure by its own code when the table lists it under that area, and otherwise by the area's `…_failed_other` code (`errors::reported_failure` in `native/core/src/errors/mod.rs`). Text to speech has no such code: its other failures are not reported.
- A refusal's row gives the status it is answered with: 409 (`Conflict`) when the request may pass once the state changes, 400 (`BadRequest`) when it cannot be done as asked, 403 (`Forbidden`) when the window that sent it may not ask for it (a request relayed for the VR panel outside the panel's list). `errors::refusal_status` gives a refusal of the table its row's status, and any other code 400.
- A `State` code says how a feature is, not that a request or a feature failed: a list the core could not read, a check's result, or a warning beside a successful answer. No answer carries it alone, and it is not a usage event (decided on 2026-12-03, #1796).
- A 400 answer (`ErrorReply`) whose code has no `Body` is described with `GENERAL_UNKNOWN`'s fields, as the Python backend described a code it did not know.

## Each crate's own codes

A crate that fails with codes of its own names them by an enum. The crates with many codes keep them in one table of their own (`code.rs`) with the enum `Code`, `Code::ALL`, `Code::as_str` and `Code::from_wire`. A plain table, one wire string per row, is made with the macro `astarot_error_codes::code_table!` (`native/error-codes/src/table.rs`), which denies two rows with the same wire string. A table whose rows carry more, such as the audio route's `Kind` and `Group` or the voice changer's `Stage`, has a macro of its own made the same way, in a crate that denies `unreachable_patterns`. The tables are:

| Crate | Table | What a row adds |
|---|---|---|
| `astarot-audio-routing` | `native/audio-routing/src/code.rs` | `Kind` (speech, control, request) and `Group` (the voice changer, the source bridge, the speech outputs, a capture) |
| `astarot-voice-conversion` | `native/voice-conversion/src/code.rs` | `Stage` (a start, what a worker may say, the pipe, a session, a runtime setup, the audition) |
| `astarot-tts` | `native/tts/src/code.rs` | Nothing (`code_table!`) |
| `astarot-transcription` (realtime recognition) | `native/transcription/src/realtime/code.rs` | Nothing (`code_table!`) |
| `astarot-transcription` (the capture: its open and its endpoints) | `native/transcription/src/capture/code.rs` | Nothing (`code_table!`) |
| `astarot-speech-server` | `native/speech-server/src/code.rs` | Nothing (`code_table!`) |
| `astarot-llama-server` | `native/llama-server/src/code.rs` | Nothing (`code_table!`) |

Other crates write their few codes in a `match` on their error enum (`Failure::code` in `native/talk-ai/src/session.rs`), or answer with a `UiErrorCode` itself (`StartError::code` in `native/ocr-runtime/src/pipeline.rs`, and the server VAD's `Unusable` in `native/transcription/src/server_vad.rs`).

- A crate raises its own codes as variants of its table, never as string literals. A code that another crate raised is carried as it is: as that crate's error where the crate depends on it (`astarot_voice_conversion::Error` and the capture's `CaptureError` hold the audio route's errors), or as its wire string where it does not (`SpeechError` of `astarot-tts` holds an output device's or the voice changer's code that way, and the server VAD's `Unusable` a speech server's code that the core gave as the reason it has no server).
- A code may be a row of more than one table when more than one crate raises it, with the same wire string in each: `vc_block_expired` in the voice changer's and the audio route's, and seven codes of the capture's in the audio route's, which raises them too, in its own captures and when it reads the system's default. Two of the seven, `asr_capture_start_timeout` and `asr_capture_stream_create_failed`, are realtime recognition's too, which reports them as its own.
- A crate's code reaches the UI and the usage events by its wire string. The core's table decides how: a failure code reported under its area, a refusal answered with its row's status, or neither. A crate's code that the UI must tell apart needs a row in the core's table too.
- Do not classify codes at a boundary by a prefix of their string (`starts_with("vc_")`) or by a hand-written list. Use what the tables say: the family and area of the core's table, or the group or stage of the crate's.

## Causes

`DiagnosticCause` says why a failure happened. It holds two names and at most one number:

- `origin`: where it happened, as `crate.part` (`voice_conversion.worker`, `transcription.realtime`).
- `reason`: the lower layer's own code or a fixed word for what failed (`managed_setup_timeout`, `server_error`, `hash_mismatch`).
- A `Detail`: the OS's error number, the kind of an I/O error that has no number, a child process's exit status or the signal that ended it (Unix), or the HTTP status a server answered with.

Both names are `&'static str`, written in the code, never text made at run time. A name with anything but ASCII letters, digits and `_`, `.`, `-` or `:`, or longer than 64 bytes, is held as `unnamed`. `DiagnosticCause::io` keeps an I/O error's number or kind and drops its message, since the message may name a file. `DiagnosticCause::exit` keeps a child process's exit status, or on Unix the signal that ended it when it has none. So nothing private reaches the log through a cause, whatever failed.

A cause goes to `error.log`, except a cause of the app's own commands (the last item below). Who writes it depends on where the failure is seen:

- Where the core sees the failure, it writes the cause with the code as one line, `CODE: origin: reason (detail)` (`Log::diagnostic` in `native/core/src/log.rs`). A crate below hands the cause up with its error for this, as translation's providers do (`provider_cause` in `native/core/src/controller/translation.rs`).
- Where a crate below the core sees the failure on a thread of its own, it writes the same line through the process-wide sink for causes (`astarot_error_codes::report_cause`, `native/error-codes/src/sink.rs`). The sink is in `astarot-error-codes`, which has no dependencies, so any crate may write a cause this way (#1796). The core points the sink at its log when it starts (`Core::new` in `native/core/src/controller/mod.rs`). The audio route, the voice changer, realtime recognition, the speech.cpp servers and llama.cpp's server write their causes this way; the audio route's `report::shown_as` writes through the same sink. A server's cause says where its run failed (`speech_server.launch`, `speech_server.ready`, `llama_server.launch` and the other origins in `cause.rs` of `native/speech-server` and `native/llama-server`), with the I/O error's number, the exit status or the HTTP status. When no bundle folder passes its check, the start writes a line for each folder: the origin names the folder (`speech_server.bundle.speechcpp`, `speech_server.bundle.speechcpp-cpu`), and the reason is the first check it failed (`bundle_json_missing`, `version_mismatch`, `hash_mismatch`, `executable_is_link` and the others of `checked_bundle` in `native/speech-server/src/bundle.rs`), with the OS's error number when a file could not be read. When speech.cpp printed a failure line before it ended, the reason is speech.cpp's own code for it, read against a table (`EngineCode`: `out_of_memory`, `model_file`, `io` and the others), never the line. A server keeps the code of its table and the cause together (`astarot_error_codes::Failure`) and writes them as the last step of the run's thread, once the run's end has been told (its state, its owner's hooks and a `close`). A `close` joins that thread only when the causes are written within its time limit, and otherwise leaves the thread to end by itself, so a slow write neither holds a `close` up past its limit nor changes its answer. When the stop's waits leave a speech server's process to be looked for later (#1786), the thread that looks for it writes why if it gives up (`speech_server.cleanup: child_not_gone_by_limit`), once the failure is told.
- Chat reading keeps the cause in its `Failure` and writes it through the log the core hands it: the first failure of a streak in full, then at most one summary a minute (`FailureLog` in `native/ocr-runtime/src/failure.rs`).
- The CPUI host writes failures outside core operations to `logs/startup.log` (`native/app/src/startup_log.rs`).

The core's log writes each of its two files on a thread of its own (#1797). A writer hands its line to the file's queue and goes on, so a write that stalls holds up no writer and no line of the other file, only the lines behind it in its queue. A line that comes while 4 MiB of lines or more for its file wait or are being written is dropped, and so is every line after it until the file has caught up; the file then gets a line that says how many were dropped. The end of a run waits up to 2 seconds for the queues to be written before the UI hears that the run ended (`Log::flush` in `native/core/src/log.rs`, called from `Backend::finish`). Write a cause after the failure has been told and after anything others wait for all the same, as the process-wide reporter writes to standard error until the core points it at its log: realtime recognition keeps the cause with its failed state and writes it as the session thread's last step, after the session has said that it ended, and a failed capture only keeps its cause. A cause written that late can still be lost when the app exits before the session's thread has handed it to the log, or when the disk does not take the queues within those 2 seconds.

## Adding a failure

1. If the user is told about it or the UI acts on it, add a row to the core's table with its family. For a `Reply` row, also add the UI's route (`native/i18n/src/errors.rs`) and the `backend_errors.<code>` string in `locales/en.yml` and `locales/ja.yml` ([Cross-cutting behavior](cross-cutting.md#error-handling)).
2. After any change to the core's table, run `mise run spec` in the same change, whatever the row's family ([Update rules](README.md#update-rules)).
3. If a crate below the core raises it, add a row to that crate's table too, and raise it as a variant, not as a string.
4. Put why it happened in a cause, not in the code, a message or a log line made from the error's text.
5. Never change or reuse the wire string of a released code.

## What the checks catch

- `native/error-codes/tests/codes.rs`: every row comes back from its wire string, no two rows share one, the wire strings are upper case for `Reply` and lower case for the other families; `Reply` is answered with 400, `Refusal` with 409, 400 or 403, and `Failure` and `State` with no answer; and among the codes of `Reply` and `Failure`, only the expected states are kept out of the usage events.
- `native/error-codes/tests/cause.rs`: a name that is not a name is held as `unnamed`, and a cause's text holds only names and numbers.
- `native/error-codes/tests/sink.rs`: a cause goes to the sink the host set last.
- `native/core/tests/error_codes.rs`: the codes of the full error body are those of the [error code list](reference/error-codes.md), in its order and with its fields; the core's own code names each code of the table as a `UiErrorCode` variant, not as a string, except in the files of `STILL_STRINGS`, which lists exactly the files that still write a code other than the full error body's as a string; and each code the core reports under a voice area (the speech server's, the voice changer's, text to speech's and realtime recognition's) is in the table of a crate that raises it.
- Each crate's table has a test that every row comes back from its wire string. The examples of `code_table!` (`cargo test --doc` of `native/error-codes`) check that two rows with the same wire string do not build.
- `native/speech-server/tests/causes.rs` and `native/llama-server/tests/causes.rs`: each failure of a server's run writes its line, with speech.cpp's own code where it printed one and the exit status or the signal it ended with, a bundle that fails its check writes a line for each folder, a run that was stopped writes none, and no line holds what the server printed. `native/speech-server/tests/builds.rs` checks that each check of a bundle folder fails with its own reason, under the folder's name.

What the checks do not catch: where the core reads a code it got from another crate as a string, it looks the code up at run time (`UiErrorCode::from_wire`). A code without a row there does not fail the build. It is reported as its area's `…_failed_other` code, or answered with 400 as a refusal. Nor do the checks find a code of the core's own that is written as a string and is not a row of the table.

---

# エラーの規約（日本語版）

Rustのクレート（`native/`）が失敗をどう表すかを決める（#1350）。失敗は2つに分けて持つ。UIが分岐に使い利用状況の通知が数える安定したコードと、なぜ起きたかを言い診断のログにだけ行く原因である。UIがコードをどう見せるかは[横断的な振る舞い](cross-cutting.md#エラーの扱い)にあり、エラーの本体で答えるコードは[エラーコード一覧](reference/error-codes.md)にある。

## 失敗の2つの部分

| 部分 | 型 | 受け取るもの | 持ってよいもの |
|---|---|---|---|
| コード | `UiErrorCode`（`native/error-codes`）か、クレート自身の表のコード | UI（応答、通知、状態）、利用状況の通知、ログ | 決まった通信の文字列 |
| 原因 | `DiagnosticCause`（`native/error-codes`） | 診断のログ（`error.log`。アプリ自身のコマンドのものは`startup.log`）だけ | 決まった名前2つと、数1つまで |

- コードの通信の文字列は、一度公開したら変えない（2026-11-29の決定、#1350）。UI、`locales/`、利用状況の通知、試験はこの文字列でコードを知っている。ほかと見分けたいコードには、名前を変えるのではなく新しい行を足す。
- コードは、利用者に伝えることかUIがすることを言う。UIが見分けない理由（サーバーのエラー、切れた接続、OSのエラー番号）は、コードを増やさず原因にする。
- コードと原因には、利用者が書いた・話した・読んだ文字、音声、機器や利用者やファイルの名前、パス、アドレス、キーを入れない。

## コードの表

`native/error-codes/src/codes.rs`（クレート`astarot-error-codes`）は、中核の境界を越えるすべてのコードを1行ずつ持つ。マクロが同じ行から、列挙型`UiErrorCode`、`UiErrorCode::ALL`、メタデータ、通信の文字列からの引き当て（`UiErrorCode::from_wire`）を作る。そのため、メタデータのないコードは足せず、同じ通信の文字列を持つ2行はビルドが通らない（クレートが`unreachable_patterns`を禁じている）。このクレートは依存を持たないので、アプリのどのクレートも依存してよい。

各行は次のメタデータ（`Metadata`）を持つ。

| 項目 | 意味 |
|---|---|
| `wire` | 通信の文字列 |
| `status_class` | コードがUIに届く形。`BadRequest`（状態400）、`Conflict`（状態409）、`Forbidden`（状態403）、`Event`（要求への応答ではない）のどれか |
| `reported_to_telemetry` | 利用状況の通知として送るか。失敗ではなく想定した状態に答えるコードでは偽 |
| `family` | コードの種類。下の表のとおり |

| 種類 | 状態 | 応答の形 | 利用状況の通知 | 通信の文字列 |
|---|---|---|---|---|
| `Reply(Body)` | 400 | エラーの本体`{"error_code", "message", "data", "details", "category", "severity"}` | 行の指定のとおり | 大文字（`AUTH_DEEPL_FAILED`） |
| `Failure(Area)` | なし。UIが読む通知か状態 | 機能の状態の中の`{"error_code": …}` | 送る。領域ごと | 小文字（`realtime_session_failed`） |
| `Refusal` | 行が決める409、400、403のどれか | `{"error_code"}`だけ | 送らない | 小文字（`download_busy`） |
| `State` | なし。UIが読む状態か、成功の答えに添える警告 | 機能の状態か成功の答えの中の`{"error_code": …}` | 送らない | 小文字（`realtime_graph_unavailable`） |

- `Body`は、エラーの本体の`category`と`severity`、利用者の操作が要るか（`user_action_required`）、既定の英語の`message`を持つ。UIはふつう`message`の代わりに、コードに対応する`locales/`の文言を出す。
- `Area`は、失敗が属する音声の機能で、`SpeechServer`、`VoiceConversion`、`Realtime`、`Tts`のどれかである。中核は、機能の失敗を、表がその領域のコードとして載せていればそのコードで、そうでなければ領域の`…_failed_other`のコードで報告する（`native/core/src/errors/mod.rs`の`errors::reported_failure`）。読み上げにはこのコードがなく、ほかの失敗は報告しない。
- 断りの行は、それを答える状態を決める。状態が変われば通るかもしれない要求は409（`Conflict`）、頼まれたとおりにはできない要求は400（`BadRequest`）、送ったウィンドウには求められない要求は403（`Forbidden`）である。403は、VR UIのために中継した要求のうち、その一覧にないものに当たる。`errors::refusal_status`は、表の断りには行の状態を、ほかのコードには400を返す。
- `State`のコードは、要求や機能が失敗したことではなく、機能がどうなっているかを言う。中核が読めなかった一覧、確認の結果、成功の答えに添える警告がそうである。どの応答もこのコードだけでは答えず、利用状況の通知にも送らない（2026-12-03の決定、#1796）。
- `Body`のないコードを400の応答（`ErrorReply`）で答えるときは、`GENERAL_UNKNOWN`の項目で説明する。Pythonのバックエンドが知らないコードを説明したのと同じである。

## クレートごとのコード

自分のコードで失敗するクレートは、コードを列挙型で名付ける。コードの多いクレートは、自分の表（`code.rs`）を1つ持ち、列挙型`Code`、`Code::ALL`、`Code::as_str`、`Code::from_wire`を作る。1行に通信の文字列が1つだけの表は、マクロ`astarot_error_codes::code_table!`（`native/error-codes/src/table.rs`）で作る。このマクロは同じ通信の文字列の2行を禁じる。音声経路の`Kind`と`Group`、ボイスチェンジャーの`Stage`のように、行にほかのことも持たせる表は、同じやり方の自分のマクロで作り、そのクレートは`unreachable_patterns`を禁じる。表は次のとおり。

| クレート | 表 | 行が足すもの |
|---|---|---|
| `astarot-audio-routing` | `native/audio-routing/src/code.rs` | `Kind`（読み上げ、制御、要求）と`Group`（ボイスチェンジャー、ソースブリッジ、読み上げの出力、録音） |
| `astarot-voice-conversion` | `native/voice-conversion/src/code.rs` | `Stage`（開始、ワーカーが言えること、パイプ、セッション、ランタイムの準備、試聴） |
| `astarot-tts` | `native/tts/src/code.rs` | なし（`code_table!`） |
| `astarot-transcription`（リアルタイム認識） | `native/transcription/src/realtime/code.rs` | なし（`code_table!`） |
| `astarot-transcription`（録音を開くところと録音の端点） | `native/transcription/src/capture/code.rs` | なし（`code_table!`） |
| `astarot-speech-server` | `native/speech-server/src/code.rs` | なし（`code_table!`） |
| `astarot-llama-server` | `native/llama-server/src/code.rs` | なし（`code_table!`） |

ほかのクレートは、少ないコードをエラーの列挙型の`match`で書く（`native/talk-ai/src/session.rs`の`Failure::code`）か、`UiErrorCode`そのもので答える（`native/ocr-runtime/src/pipeline.rs`の`StartError::code`と、`native/transcription/src/server_vad.rs`のサーバーのVADの`Unusable`）。

- クレートは自分のコードを表の列挙子で出し、文字列のリテラルでは出さない。ほかのクレートが出したコードは、そのまま運ぶ。そのクレートに依存しているならそのクレートのエラーとして運び（`astarot_voice_conversion::Error`と録音の`CaptureError`は音声経路のエラーを持つ）、依存していないなら通信の文字列として運ぶ（`astarot-tts`の`SpeechError`は、出力の機器やボイスチェンジャーのコードをそうして持つ。サーバーのVADの`Unusable`は、サーバーがない理由として中核が返した音声サーバーのコードをそうして持つ）。
- 2つ以上のクレートが出すコードは、それぞれの表の行になってよい。通信の文字列は同じにする。ボイスチェンジャーと音声経路の`vc_block_expired`と、録音の表の7つのコードがそうである。この7つは、音声経路も自分の録音とシステムの既定の読み取りで出すので、音声経路の表にも行がある。そのうち`asr_capture_start_timeout`と`asr_capture_stream_create_failed`の2つは、リアルタイム認識が自分のコードとして報告するので、リアルタイム認識の表にも行がある。
- クレートのコードは、通信の文字列でUIと利用状況の通知に届く。どう扱うかは中核の表が決める。領域の失敗のコードとして報告するか、行の状態で答える断りか、どちらでもないかである。UIが見分ける必要のあるクレートのコードには、中核の表にも行が要る。
- 境界でコードを文字列の接頭辞（`starts_with("vc_")`）や手書きの一覧で分類しない。表が持つこと、つまり中核の表の種類と領域、クレートの表のグループや段階を使う。

## 原因

`DiagnosticCause`は失敗がなぜ起きたかを言う。名前2つと、数1つまでを持つ。

- `origin`：起きた場所。`クレート.部分`の形にする（`voice_conversion.worker`、`transcription.realtime`）。
- `reason`：下の層自身のコードか、失敗したことを表す決まった語（`managed_setup_timeout`、`server_error`、`hash_mismatch`）。
- `Detail`：OSのエラー番号、番号のないI/Oエラーの種類、子プロセスの終了状態かそれを終わらせたシグナル（Unix）、サーバーが答えたHTTPの状態のどれか。

2つの名前はどちらも`&'static str`で、コードに書いたものであり、実行中に作った文字列ではない。ASCIIの英字、数字、`_`、`.`、`-`、`:`以外を含む名前と、64バイトより長い名前は`unnamed`として持つ。`DiagnosticCause::io`はI/Oエラーの番号か種類を残し、メッセージを捨てる。メッセージにはファイルの名前が入ることがあるためである。`DiagnosticCause::exit`は子プロセスの終了状態を残し、Unixで終了状態がないときは、終わらせたシグナルを残す。そのため、何が失敗しても、原因を通して機微な情報がログに届くことはない。

原因は`error.log`に行く。ただし、アプリ自身のコマンドの原因は除く（下の最後の項目）。誰が書くかは、失敗をどこで見るかで決まる。

- 中核が失敗を見るところでは、中核が原因をコードと一緒に1行で書く。形は`CODE: origin: reason (detail)`である（`native/core/src/log.rs`の`Log::diagnostic`）。そのために、下のクレートは原因をエラーと一緒に上へ渡す。翻訳の提供元がそうしている（`native/core/src/controller/translation.rs`の`provider_cause`）。
- 中核より下のクレートが自分のスレッドで失敗を見るところでは、プロセス全体で1つの、原因の報告先（`astarot_error_codes::report_cause`、`native/error-codes/src/sink.rs`）を通して同じ形の行を書く。報告先は依存を持たない`astarot-error-codes`にあるので、どのクレートもこの方法で原因を書ける（#1796）。中核は起動するときにこの報告先を自分のログに向ける（`native/core/src/controller/mod.rs`の`Core::new`）。音声経路、ボイスチェンジャー、リアルタイム認識、speech.cppのサーバー、llama.cppのサーバーは、この方法で原因を書く。音声経路の`report::shown_as`も同じ報告先を通して書く。サーバーの原因は、実行がどこで失敗したか（`speech_server.launch`、`speech_server.ready`、`llama_server.launch`など、`native/speech-server`と`native/llama-server`の`cause.rs`にある起きた場所）を、I/Oエラーの番号、終了状態、HTTPの状態と一緒に言う。バンドルのフォルダーがどれも検査に通らないときは、起動がフォルダーごとに1行を書く。`origin`はフォルダーを名前で言い（`speech_server.bundle.speechcpp`、`speech_server.bundle.speechcpp-cpu`）、`reason`はそのフォルダーが最初に通らなかった検査を言う（`bundle_json_missing`、`version_mismatch`、`hash_mismatch`、`executable_is_link`など。`native/speech-server/src/bundle.rs`の`checked_bundle`にある）。ファイルを読めなかったときは、OSのエラー番号を添える。speech.cppが終わる前に失敗の行を出したときは、`reason`はその行が言うspeech.cpp自身のコードで、表（`EngineCode`。`out_of_memory`、`model_file`、`io`など）と照らして決める。行そのものは書かない。サーバーは、自分の表のコードと原因を組にして持ち（`astarot_error_codes::Failure`）、実行が終わったこと（状態、所有者のフック、`close`）を伝えたあと、実行のスレッドの最後の手順で原因を書く。`close`は、期限の中で原因を書き終えたときだけそのスレッドを待ち合わせ、間に合わなければスレッドが自分で終わるのに任せる。そのため、書き込みが遅くても、`close`が期限を超えて待つことも、`close`の答えが変わることもない。停止の待ちのあとで音声サーバーのプロセスを探すとき（#1786）は、探すスレッドが、あきらめたときに失敗を伝えたあとで原因を書く（`speech_server.cleanup: child_not_gone_by_limit`）。
- チャット読み取りは、原因を`Failure`に持ち、中核が渡すログを通して書く。続く失敗の最初の1件はそのまま書き、そのあとは1分に1回までまとめを書く（`native/ocr-runtime/src/failure.rs`の`FailureLog`）。
- 中核の処理以外で起きた失敗は CPUI が `logs/startup.log` に記録します（`native/app/src/startup_log.rs`）。

中核のログは、2つのファイルをそれぞれ専用のスレッドで書く（#1797）。書き手は行をそのファイルの待ち行列に渡して先へ進むので、詰まった書き込みが待たせるのは、その待ち行列で後ろにある行だけである。書き手も、もう一方のファイルの行も待たない。そのファイルで待っている行と書いている途中の行が4 MiB以上あるあいだに来た行は捨てる。一度捨てたら、ファイルが追いつくまで、あとの行も捨てる。追いついたら、捨てた行の数を1行でファイルに書く。実行の終わりには、UIが終わりを聞く前に、待ち行列の行が書かれるのを2秒まで待つ（`native/core/src/log.rs`の`Log::flush`を`Backend::finish`から呼ぶ）。それでも、原因は、失敗を伝えたあと、ほかが待つことを済ませたあとで書く。プロセス全体の報告先は、中核が自分のログに向けるまでは標準エラー出力に書くためである。リアルタイム認識は、原因を失敗の状態と一緒に持ち、セッションが終わったと知らせたあとのスレッドの最後の手順で書く。失敗した録音は原因を残すだけで書かない。これほど遅く書く原因は、セッションのスレッドがログに渡す前にアプリが終わったときと、ディスクがその2秒のうちに待ち行列を書き終えられなかったときには、失われることがある。

## 失敗を足すとき

1. 利用者に伝えるか、UIが何かをするなら、中核の表に種類を決めて行を足す。`Reply`の行なら、UIの経路（`native/i18n/src/errors.rs`）と、`locales/en.yml`と`locales/ja.yml`の`backend_errors.<コード>`の文言も足す（[横断的な振る舞い](cross-cutting.md#エラーの扱い)）。
2. 中核の表を変えたら、行の種類にかかわらず、同じ変更の中で`mise run spec`を実行する（[更新の決まり](README.md#更新の決まり)）。
3. 中核より下のクレートが出すなら、そのクレートの表にも行を足し、文字列ではなく列挙子で出す。
4. なぜ起きたかは原因に入れる。コード、メッセージ、エラーの文から作ったログの行には入れない。
5. 公開したコードの通信の文字列は、変えず、使い回さない。

## 検査が見つけること

- `native/error-codes/tests/codes.rs`：どの行も通信の文字列から引き当てられること、2行が同じ文字列を持たないこと、通信の文字列が`Reply`では大文字でほかの種類では小文字であること、`Reply`は400、`Refusal`は409、400、403のどれかで答え、`Failure`と`State`は応答にならないこと、`Reply`と`Failure`のコードのうち利用状況の通知から外すのは想定した状態だけであること。
- `native/error-codes/tests/cause.rs`：名前にならない名前は`unnamed`として持つこと、原因の文には名前と数しか入らないこと。
- `native/error-codes/tests/sink.rs`：原因は、ホストが最後に向けた報告先に行くこと。
- `native/core/tests/error_codes.rs`：エラーの本体のコードが[エラーコード一覧](reference/error-codes.md)のコードと同じ順で同じ項目を持つこと、中核自身のコードが表のコードを文字列ではなく`UiErrorCode`の列挙子で書いていること（例外は`STILL_STRINGS`のファイルで、エラーの本体のコード以外をまだ文字列で書くファイルをちょうど挙げる）、中核が音声の領域（音声サーバー、ボイスチェンジャー、読み上げ、リアルタイム認識）で報告するコードが、それを出すクレートの表にあること。
- 各クレートの表には、どの行も通信の文字列から引き当てられることを確かめる試験がある。`code_table!`の例（`native/error-codes`の`cargo test --doc`）は、同じ通信の文字列の2行がビルドできないことを確かめる。
- `native/speech-server/tests/causes.rs`と`native/llama-server/tests/causes.rs`：サーバーの実行の失敗ごとにその行を書くこと、speech.cppが失敗の行を出したときはspeech.cpp自身のコードを、終わったときは終了状態かシグナルを書くこと、検査に通らないバンドルはフォルダーごとに1行を書くこと、止めた実行は何も書かないこと、どの行にもサーバーが出した文が入らないこと。`native/speech-server/tests/builds.rs`は、バンドルのフォルダーの検査がそれぞれ自分の理由で、フォルダーの名前の下に通らないことを確かめる。

検査が見つけないこと：中核がほかのクレートから文字列で受け取ったコードは、実行中に引き当てる（`UiErrorCode::from_wire`）。そこで行のないコードがあっても、ビルドは失敗しない。領域の`…_failed_other`のコードとして報告されるか、断りとして400で答える。中核自身のコードで、文字列で書かれ表の行でないものも、検査は見つけない。
