# Realtime ASR to captions, 2026-12-14

[日本語版](#リアルタイム音声認識から字幕までの計測日本語版)

At `17a08fd91`, the core delivered all 410 expected final captions. After the first utterance in each process, the median delay from the simulated provider to the test UI was 407 µs. This measures delivery through the existing route. It excludes inference and drawing.

## What runs

1. After the UI is ready, `/set/enable/transcription_send` selects realtime recognition on Linux. In `native/core/src/controller/realtime_asr.rs`, `enable_realtime_toggle` checks the start generation. `prepare_realtime` uses the configured external speech.cpp server.
2. `start_realtime_session` resolves the default microphone, checks the settings again, advances the generation and drains the previous owner. It checks microphone ownership before installing the session and delivery together. It starts the session first, then delivery. Capture depends on the server accepting the session.
3. In `native/transcription/src/realtime/delivery.rs`, `Delivery::read` admits the update and publishes the caption before queuing an eligible final for message processing. `publish_caption` checks that the update is still valid and sends `/run/realtime_caption`. The optional VR drawing queue is off here.
4. Disabling transcription invalidates the generation, clears the request, cancels microphone speech and asks delivery to stop. The reply can precede capture release. An outcome can still settle a row already shown. The external server has its own lifetime.

## Measurements

CachyOS Linux x86-64, kernel 6.18.67-1-cachyos-lts, Rust 1.100.1, Cargo test profile. One simulated microphone streamed to one loopback speech.cpp stand-in (`haas-ja`, Japanese). No model, GPU, translation or speech output was needed. The chatbox destination was a local test socket.

Each fresh process ran one first utterance and 40 more in sequence. The clock starts at `realtime_announced`, before the server sends the speech start, partial and final events. It stops when the test UI returns the final row. We pooled the 400 later samples and used nearest ranks for percentiles. With ten samples, both upper percentiles are the maximum.

| Interval or process RSS | Samples | Median | p95 | p99 |
|---|---:|---:|---:|---:|
| Fixture creation through UI ready (µs) | 10 | 53933 | 58927 | 58927 |
| Enable to first observed audio append (µs) | 10 | 12967 | 23048 | 23048 |
| Ready (KiB) | 10 | 43968 | 44220 | 44220 |
| Streaming before first utterance (KiB) | 10 | 45452 | 45724 | 45724 |
| First caption (µs) | 10 | 468.5 | 559 | 559 |
| Later captions (µs) | 400 | 407 | 901 | 1776 |
| Disable to observed capture release (µs) | 10 | 14936 | 19267 | 19267 |

RSS includes the test harness and stand-ins. The stream and release checks poll at 1 ms intervals, so scheduling affects both. To repeat, run this command ten times separately with the measurement test added to the reference revision. Keep the first caption of each run separate.

```sh
cargo test --locked -p astarot-core --test realtime_asr realtime_caption_baseline -- --ignored --nocapture
```

---

# リアルタイム音声認識から字幕までの計測（日本語版）

`17a08fd91`の中核で、期待した確定字幕410件がすべて届きました。各プロセスの初回を除くと、模擬サーバーからテスト用の画面に届くまでの中央値は407マイクロ秒でした。従来の経路での配送時間を測りました。推論と描画は含みません。

## 起動から停止まで

1. 画面の準備後にLinuxで`/set/enable/transcription_send`を呼ぶと、リアルタイム認識を使います。`native/core/src/controller/realtime_asr.rs`の`enable_realtime_toggle`が開始要求の世代を確認します。`prepare_realtime`は設定にある外部のspeech.cppサーバーを使います。
2. `start_realtime_session`は既定のマイクを特定し、設定を再確認して世代を進め、前の所有者の終了を待ちます。マイクの所有権を確認してからセッションと配送処理を一緒に登録します。セッション、配送処理の順に開始します。収音にはサーバーがセッションを受け入れる必要があります。
3. `native/transcription/src/realtime/delivery.rs`の`Delivery::read`は更新を受理し、字幕を出してから処理対象の確定文をメッセージの待ち行列に入れます。`publish_caption`は更新がまだ有効かを確かめて`/run/realtime_caption`を送ります。計測ではVR描画を無効にしました。
4. 認識をオフにすると世代が変わり、開始要求を取り消してマイク由来の音声出力を中止し、配送処理に停止を求めます。応答後に収音が止まることもあります。表示済みの行には処理結果が後から届くことがあります。外部サーバーは独立して動きます。

## 計測結果

CachyOS Linux x86-64、カーネル6.18.67-1-cachyos-lts、Rust 1.100.1、Cargoのテスト用ビルドを使いました。疑似マイク1台からループバック上のspeech.cpp模擬サーバー1台に送ります。モデル名は`haas-ja`、言語は日本語です。実モデル、GPU、翻訳、読み上げは使いません。チャットボックスの送信先はローカルのテスト用ソケットです。

プロセスを毎回起動し、初回のあとに40件を順に流しました。模擬サーバーが発話開始、途中、確定の各イベントを送る直前の`realtime_announced`から、テスト用の画面が確定行を返すまでを測りました。初回以降の400件をまとめ、パーセンタイルは件数に割合を掛けて切り上げた順位の値を使いました。10件の場合は95、99パーセンタイルとも最大値です。

| 区間またはプロセスの常駐量 | 件数 | 中央値 | p95 | p99 |
|---|---:|---:|---:|---:|
| テスト環境の作成から画面の準備まで（µs） | 10 | 53933 | 58927 | 58927 |
| 開始要求から最初の音声受信の確認まで（µs） | 10 | 12967 | 23048 | 23048 |
| 画面の準備後（KiB） | 10 | 43968 | 44220 | 44220 |
| 音声送信中、初回発話前（KiB） | 10 | 45452 | 45724 | 45724 |
| 初回の字幕（µs） | 10 | 468.5 | 559 | 559 |
| 2件目以降の字幕（µs） | 400 | 407 | 901 | 1776 |
| 停止要求から収音の終了確認まで（µs） | 10 | 14936 | 19267 | 19267 |

常駐量にはテスト用の処理と模擬機器、模擬サーバーを含みます。音声の受信と収音の終了は1ミリ秒ごとに確認するため、スケジューリングの影響を受けます。再計測するには基準版に計測テストを加え、次のコマンドを別々に10回実行します。各回の最初の字幕は分けて集計します。

```sh
cargo test --locked -p astarot-core --test realtime_asr realtime_caption_baseline -- --ignored --nocapture
```
