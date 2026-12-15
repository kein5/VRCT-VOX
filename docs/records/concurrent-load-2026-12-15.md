# Caption and speech latency under concurrent load, 2026-12-15

[日本語版](#翻訳と読み上げを併用したときの字幕と音声の遅延日本語版)

On this Linux host the median delay to a final caption after the first utterance was 560.9 ms with recognition alone and 560.0 ms with translation and speech enabled. The first audio reached the output monitor after 926.6 ms in the latter condition. The provisional limits below apply only to this test.

## Test conditions

- ASTAROT `3e7ce5642` on main, an instrumented release build of `native/core/examples/pipeline_latency.rs` with PipeWire. This used the core and the native X11 overlay, outside the packaged desktop shell. CachyOS, Linux 6.18.67-1-cachyos-lts, Ryzen 9 9950X3D, 60.4 GiB visible RAM, RTX 4080 SUPER, driver 620.85.02, Xvfb 1280 × 720, PipeWire 1.6.12.
- A used speech.cpp 0.18.1 (Vulkan, automatic device selection), Haas 616M Japanese v1.0 Q8_0 and Silero VAD 309K v6.2 F32. B added local Japanese to English translation (M2M100 418M ONNX int8, beam size 1) and Qwen3-TTS 12 Hz 0.6B CustomVoice Q8_0 (Ryan, seed 1). Both sent OSC only to a loopback receiver. No VRChat, OCR or voice conversion in the test path.
- Each process replayed the same 2.16 s Japanese excerpt (the part of the pipeline fixture `clip0.wav` after 1.00 s). PCM was mono, 48 kHz, signed 16-bit. SHA-256 of the WAVE file was `7dd21d619e7718764b03901933fc437d23361aae92c281b6fa08b8f7a09d626c`. The full clip split into two finals in a preliminary run. The capture adapter delivered 10 ms blocks in real time with 4.8 s of silence after each replay.
- A1, B1, A2 and B2 ran in order. In each process index 0 was the first utterance after model setup, 1–6 were repeats and 7 was a separate stop trial with a matching silent-output control in A. A3 and B3 repeated the control and stop trial on the first utterance of fresh processes. Model setup time is outside the latency interval.

## Observations

[Event times](concurrent-load-2026-12-15/events.csv) use a monotonic clock in milliseconds from the first replay in each process. Input ends at the last 10 ms frame within 30 dB of peak frame RMS. For each partial, final and revision, the probe passed the original text to the native overlay (1000 × 140). It timed the return from the checked X11 update. A revision can arrive even with translation off. It does not count as a second final. These times exclude physical display scanout and do not measure when translated words become visible.

The native output sent 24 kHz mono audio to a dedicated 48 kHz stereo null sink. The monitor read 5 ms mono blocks at 48 kHz. Audio times mark receipt of the first and last blocks with an absolute sample above 64 on the signed 16-bit scale. They include monitor buffering and scheduling. Blank audio fields in A mean no speech was requested.

| Condition | Phase | n | Final caption p50 / p95 / p99 (ms) | Audio onset p50 / p95 / p99 (ms) |
|---|---|---:|---:|---:|
| A | First | 2 | 567.3 / 579.4 / 579.4 | — |
| B | First | 2 | 575.8 / 583.4 / 583.4 | 883.5 / 937.2 / 937.2 |
| A | Repeats | 12 | 560.9 / 585.0 / 585.0 | — |
| B | Repeats | 12 | 560.0 / 589.2 / 589.2 | 926.6 / 1017.2 / 1017.2 |

Percentiles use the nearest rank on unrounded times from input end. For two values p50 is the lower one. Both upper percentiles select the maximum in every row. One repeated phrase and two launches per condition cannot establish a tail distribution or a speed advantage.

All 34 inputs produced one final each. All 17 B inputs produced one output stream and a monitor onset each. No missing or duplicate events occurred in the first, repeat or stop trials. No empty PipeWire fill cycle occurred between the first and last nonempty fills of any B stream (0/17 with a gap). This detects buffer starvation only. It cannot rule out audible glitches, wrong words or repeated content within a stream.

In B3, B1 and B2 the probe sent `/run/stop_voice` about 250 ms after onset. The last qualifying block arrived 27.3 ms after the request on the first utterance and 30.9 and 21.0 ms after the requests on repeats. Measured from the reply, the intervals were 27.1, 18.8 and 20.7 ms respectively. A produced no audio to stop.

[Resource samples](concurrent-load-2026-12-15/resources.csv) cover startup (negative times) through the last input and its silence, about every 0.47 s. CPU is host usage across all cores, RAM sums resident memory of the process and children (shared pages can count twice), and VRAM covers the whole GPU. During repeats the respective peaks were A1 53.6%, 243 MiB, 9897 MiB, B1 90.6%, 1338 MiB, 11204 MiB, A2 35.6%, 356 MiB, 8963 MiB and B2 32.1%, 1306 MiB, 11364 MiB. Other applications remained active. Host CPU reached 99.5% during A2's first utterance. The samples cannot isolate the app's GPU use or capture every short spike.

## Provisional pass criteria

Decision set 358 (2026-12-15) uses this baseline to set provisional limits before collecting more trials. Review the limits when the trial count increases. They apply only to the setup, input and trial counts above.

Use the largest observed delay in each group as its upper limit. With these sample sizes it equals both p95 and p99 for caption and audio onset. Compute each interval first, then round the maximum to the nearest 0.1 ms for comparison. A run passes if every applicable maximum is at or below its limit and all event counts meet the requirements below.

| Maximum delay (ms) | First | Repeats |
|---|---:|---:|
| A, input end to final caption | 579.4 | 585.0 |
| B, input end to final caption | 583.4 | 589.2 |
| B, input end to audio onset | 937.2 | 1017.2 |
| B, stop request to last detected audio block | 27.3 | 30.9 |

Use the latency table's groups for caption and audio onset. Use B3 for the first stop and B1 and B2 for repeat stops. Count all inputs, including stop trials, when checking for missing or duplicate events. Require exactly one final per input (0 missing and 0 duplicates across 34 inputs). In B require one stream and one monitor onset per input (0 missing and 0 duplicates across 17 inputs). For dropouts, allow 0 of 17 streams with an empty PipeWire fill cycle between nonempty fills.

---

# 翻訳と読み上げを併用したときの字幕と音声の遅延（日本語版）

2026年12月15日にLinuxで測りました。初回を除く確定字幕の遅延の中央値は、音声認識だけで560.9 ms、翻訳と読み上げを加えると560.0 msでした。併用時に出力のモニターへ音が届くまでの中央値は926.6 msでした。以下の暫定基準は今回の測定条件に限って使います。

## 測定条件

- mainの`3e7ce5642`で`native/core/examples/pipeline_latency.rs`に計測処理を加え、PipeWireを有効にしてreleaseビルドしました。配布版のデスクトップアプリを介さず、中核とX11の字幕描画を動かしました。環境はCachyOS、Linux 6.18.67-1-cachyos-lts、Ryzen 9 9950X3D、OSから見えるRAM 60.4 GiB、RTX 4080 SUPER、ドライバー620.85.02、Xvfb 1280 × 720、PipeWire 1.6.12です。
- Aではspeech.cpp 0.18.1（Vulkan、機器は自動選択）、Haas 616M日本語版v1.0 Q8_0、Silero VAD 309K v6.2 F32を使いました。Bでは日本語から英語へのローカル翻訳（M2M100 418M ONNX int8、ビーム幅1）とQwen3-TTS 12 Hz 0.6B CustomVoice Q8_0（Ryan、シード1）を加えました。どちらもOSCの送信先はループバックの受信器だけです。VRChat、OCR、声質変換は経路に含めていません。
- 全試行で日本語の同じ2.16秒間を使いました。予備試行で計測用の`clip0.wav`が二つの確定字幕に分かれたため、先頭の1.00秒を除きました。モノラル、48 kHz、符号付き16ビットのPCMで、WAVEファイルのSHA-256は`7dd21d619e7718764b03901933fc437d23361aae92c281b6fa08b8f7a09d626c`です。マイクの代わりに10 msずつ実時間で入力し、毎回4.8秒の無音を加えました。
- A1、B1、A2、B2の順にプロセスを起動しました。各回とも番号0がモデル準備後の初回、1～6が定常時です。番号7ではBで再生を止め、Aでは同じ入力で音声出力がないことを確かめました。A3とB3では新たに起動した直後の初回で同じ停止試験と対照試験を繰り返しました。遅延にモデルの準備時間は含みません。

## 測定結果

[発話別の時刻](concurrent-load-2026-12-15/events.csv)はプロセスごとに最初の再生開始を0とし、単調時計で測ったミリ秒です。10 msごとの実効値が最大値から30 dB以内に収まる最後の区間の末尾を入力終了としました。途中、確定、更新の各通知で原文を1000 × 140の字幕画面に描き、X11の描画要求への応答を確認して処理が戻った時刻を記録しました。翻訳を切っていても更新通知は届くため、確定の重複には数えません。物理画面の表示時刻と訳文が見える時刻は測っていません。

アプリの音声出力から24 kHzのモノラル音声を48 kHzのステレオの仮想出力に送りました。専用の出力を48 kHzのモノラルで5 msずつ読み、符号付き16ビットの振幅の絶対値が64を超えた最初と最後の区間の受信時刻を記録しました。モニターのバッファーや処理待ちの時間を含みます。Aは読み上げを要求しないため音声の欄は空です。

| 条件 | 区分 | 件数 | 確定字幕 p50 / p95 / p99（ms） | 音声開始 p50 / p95 / p99（ms） |
|---|---|---:|---:|---:|
| A | 初回 | 2 | 567.3 / 579.4 / 579.4 | — |
| B | 初回 | 2 | 575.8 / 583.4 / 583.4 | 883.5 / 937.2 / 937.2 |
| A | 定常時 | 12 | 560.9 / 585.0 / 585.0 | — |
| B | 定常時 | 12 | 560.0 / 589.2 / 589.2 | 926.6 / 1017.2 / 1017.2 |

入力終了からの時間を丸める前に小さい順に並べ、件数に各割合を掛けて切り上げた順位の値を採りました。2件のp50は小さい方です。どの行もp95とp99は最大値になります。発話は1種類で各条件の起動は2回なので、まれに起きる遅延の分布や処理速度の優劣は判断できません。

全34発話で確定字幕が1件ずつ届きました。Bの全17発話で音声出力が1回ずつ開き、モニターでも音を検出しました。初回、定常時、停止試験のどれも欠落と重複はありません。Bの各出力で最初と最後にデータを渡した間にPipeWireに渡すデータが空になった発話は0/17件でした。この音切れの検査で分かるのはバッファーの枯渇だけです。耳で聞いたときの乱れや発話内の誤り、繰り返しは判定できません。

B3、B1、B2で音声開始の約250 ms後に`/run/stop_voice`を送りました。最後に音を検出した区間が届いたのは、初回が要求から27.3 ms後、定常時が30.9 ms後と21.0 ms後でした。応答から測ると順に27.1 ms、18.8 ms、20.7 msでした。Aでは停止対象の音は出ませんでした。

[負荷の推移](concurrent-load-2026-12-15/resources.csv)は起動中（負の時刻）から最終発話後の無音区間まで約0.47秒ごとに記録しました。CPUは全コアの使用率、RAMは親子プロセスの常駐メモリの合計で共有分を重複して数える場合があります。VRAMはGPU全体の使用量です。定常時の各最大値は順にA1が53.6%、243 MiB、9897 MiB、B1が90.6%、1338 MiB、11204 MiB、A2が35.6%、356 MiB、8963 MiB、B2が32.1%、1306 MiB、11364 MiBでした。ほかのアプリも動いており、A2の初回はCPU使用率が99.5%に達しました。アプリ単独のGPU使用量や測定間隔より短い負荷の山は特定できません。

## 暫定の合否基準

判断セット358（2026年12月15日）で、試行を増やす前に今回の測定値から暫定基準を決め、試行を増やした時点で見直すことが決まりました。対象は今回と同じ機器、経路、モデル、入力、試行数に限ります。

各区分の実測最大値を上限とします。今回の件数では確定字幕と音声開始のp95とp99はどちらも最大値です。時刻の差を求めてから最大値を0.1 ms単位に四捨五入します。該当する最大値がすべて上限以下で、次の件数の条件もすべて満たせば合格です。

| 遅延の上限（ms） | 初回 | 定常時 |
|---|---:|---:|
| A（音声認識と字幕）の入力終了から確定字幕まで | 579.4 | 585.0 |
| B（翻訳と読み上げを併用）の入力終了から確定字幕まで | 583.4 | 589.2 |
| Bの入力終了から音声開始まで | 937.2 | 1017.2 |
| Bの停止要求から最後に音を検出した区間の受信まで | 27.3 | 30.9 |

確定字幕と音声開始の遅延は各条件で初回2件、定常時12件を対象とします。停止後の残音は初回がB3、定常時がB1とB2です。欠落と重複は停止試験を含めて数えます。全34発話で確定字幕が各1件、Bの全17発話で音声出力とモニターでの音声開始が各1件となり、欠落と重複はそれぞれ0件が条件です。音切れは、PipeWireにデータを渡した区間の途中でバッファーが空になった出力が17件中0件を条件とします。
