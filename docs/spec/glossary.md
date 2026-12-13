# Glossary

[日本語版](#用語集日本語版)

> **Archived sections.** The Python, React, Tauri and browser descriptions below, including their file paths, tests and pending issues, are historical. For 0.9.0 see `native/app` (startup and updates), `native/ui` (panel and settings) and `native/ui-vr` (VR log). Core contracts still apply.

> The CPUI implementation is in `native/app`, `native/ui` and `native/ui-vr`. References to React and Tauri describe 0.8.x and point to the [archived source](https://github.com/kein5/astarot/tree/24c0f2a1a577655115b1660f3467e58bf420b2f9).

Words used in the specification and the code. Names shown on screen follow `locales/en.yml`, under the same keys that the Japanese version takes from `locales/ja.yml`.

| Term | Meaning | Name in the code |
|---|---|---|
| Sidecar | The earlier name for the backend. The body of the specification calls the backend the core. From 0.5.0 it is the Rust core that runs inside the app and handles translation, speech recognition, OSC and other processing. Up to 0.4 it was a Python process that the UI started, and that process was called the sidecar | `native/core`, `src-tauri/src/backend_host.rs` (up to 0.4: `bin/vrct-vox-sidecar`, `src-python/`) |
| Endpoint | The destination of an IPC request or notification. A string such as `/get/data/…` | `mapping`, `run_mapping` |
| Request | A message from the UI to the core. A response always comes back | `sendCommand`, and `requestCommand` when the caller reads the response (`src-ui/logics/common/ipcClient.ts`) |
| Notification | A message the core sends on its own. The UI does not reply | `controller.run`, `/run/…` |
| Initialization complete | The core sending all settings together at startup | `/run/initialization_complete` |
| Saving by itself | How every setting is saved since #1111: a text field on Enter or when focus leaves it, a choice at once, a group when focus leaves it; no save button and no "saved" notice | `useSaveButtonLogic`, `useSettingsDraft` |
| Tab | The mechanism that switches between up to three pairs of language and translator (1 to 3) | `selected_tab_no` |
| Your language, Target language | The language you speak, and the languages to translate into (up to three) | `selected_your_languages`, `selected_target_languages` |
| Built-in model | The local translation model (M2M100) that runs inside the app on ONNX Runtime. The translation engine ID stays `CTranslate2` for compatibility (up to 0.4 it ran on CTranslate2). Local speech recognition uses the models of the bundled server (speech.cpp). The earlier transcription (Whisper) models went out of use in #288 | `weights/` |
| Bundled server | The speech.cpp server that the app starts and manages (TTS and ASR) | `speech_server` |
| External server | A speech.cpp server that the user started separately | `external` |
| Audio route | The path that brings TTS and RVC audio to VRChat | `voice_route` |
| Managed route | On screen: "Managed virtual microphone (Linux)". The route that uses a Linux virtual microphone the app creates. Mute works on both TTS and RVC | `managed`, `astarot.managed.source` |
| Existing external cable | The route that uses a virtual cable the user prepared | `external` |
| Input forwarding (RVC) | Converting the microphone voice with RVC and sending it to the virtual microphone (on Windows, to the output device) | `direct_voice` |
| Generation number | A number that advances at every stop. It keeps TTS from earlier generations from playing | `generation`, `epoch`, `_voice_generation` |
| Chat reading | The OCR feature that reads the VRChat chatbox from the screen | `ocr_capture` |
| Realtime speech recognition | Speech recognition that shows captions while you are still speaking. The main switch uses it on Linux, and on Windows when Local (speech.cpp) is chosen as the speech recognition engine | `realtime_asr`, `/run/realtime_caption` |
| Caption overlay | The display that shows the conversation in your VR view (single line, multiple lines) | `overlay_small_log`, `overlay_large_log` |
| First-run setup | The dialog that prepares the models of the features chosen, with one consent for their downloads (#557). It opens by itself once on a new install and from "Open First-run setup" on the first screen. The UI and the user guide call it by this name in English (#1606, decided on 2026-11-30) | `first_run_setup`, `FirstRunSetupController` |
| Mic input, Listening | What is captioned: your voice from the microphone, and the sound you hear. The main switches use these names, and so do the settings of each source (#1519) | `transcription_send`, `transcription_receive` |
| Microphone, Speaker | The devices: chosen on the Device page, and for the realtime captions on the speech recognition page (#1519) | `mic_*`, `speaker_*` |
| VR UI | The wrist launcher and windows you operate inside VR | `vr_panel` |
| Quick Chat | An input-only window that opens with a hotkey | `quick_chat` |
| Avatar parameters | An experimental feature: the values ASTAROT sends the user's own avatar over OSC and hears from its menu's toggles (#382) | `AVATAR_PARAMETERS`, `controller/avatar.rs` |
| Saved phrases | An experimental feature: eight slots, each sent from its hotkey or the hexagram overlay's control panel (#445). A slot's text is sent as typed text. A slot may have audio, a WAV file that plays instead of reading the text aloud, and a slot with audio and no text only plays it (#1746) | `SAVED_PHRASES`, `saved_phrase_1` to `saved_phrase_8`, `saved_phrases/` |
| Proxy conversation | An experimental feature of Talk AI: while a session is open, the talk AI answers people around the user who call the user by name, through the user's speech into the virtual microphone (#980, #1563) | `talk_ai_proxy`, `TALK_AI_PROXY_*`, `controller/talk_ai/proxy.rs`, `native/talk-ai/src/proxy/` |
| OSCQuery | The mechanism for finding VRChat's OSC receiver. VRC mic mute sync uses it | `native/adapters/src/osc/` (`tinyoscquery` up to 0.5) |
| VRC mic mute sync | The feature that excludes speech recorded during VRChat mute even when recognition finishes after unmute | `vrc_mic_mute_sync` |
| Mic input word filter | The feature that does not send recognition results containing words you listed | `mic_word_filter` |

---

# 用語集（日本語版）

> **旧版の記録を含みます。** 以下のPython、React、Tauri、ブラウザーの説明と関連するパス、試験、課題は当時の記録です。0.9.0の起動と更新は`native/app`、パネルと設定は`native/ui`、VRログは`native/ui-vr`にあります。中核の契約は引き続き有効です。

> CPUI の実装は `native/app`、`native/ui`、`native/ui-vr` にあります。React と Tauri の記述とパスは 0.8.x 当時のものです。[削除前のソース](https://github.com/kein5/astarot/tree/24c0f2a1a577655115b1660f3467e58bf420b2f9)を参照してください。

仕様書とコードで使う言葉。画面の名前は`locales/ja.yml`に合わせる。

| 用語 | 意味 | コードでの名前 |
|---|---|---|
| サイドカー | バックエンドの以前の呼び名。仕様の本文では中核（core）と呼ぶ。0.5.0からはアプリの中で動くRustの中核が、翻訳、音声認識、OSCなどの処理を受け持つ。0.4まではUIが起動するPythonのプロセスがバックエンドで、これをサイドカーと呼んだ | `native/core`、`src-tauri/src/backend_host.rs`（0.4まで`bin/vrct-vox-sidecar`、`src-python/`） |
| エンドポイント | IPCの要求と通知の宛先。`/get/data/…`のような文字列 | `mapping`、`run_mapping` |
| 要求 | UIから中核へのメッセージ。必ず応答が返る | `sendCommand`。呼び出し元が応答を読むときは`requestCommand`（`src-ui/logics/common/ipcClient.ts`） |
| 通知 | 中核が自分から送るメッセージ。UIは返事をしない | `controller.run`、`/run/…` |
| 初期化の完了 | 起動時に中核が全設定をまとめて送ること | `/run/initialization_complete` |
| 自動保存 | #1111からのすべての設定の保存のしかた。文字の欄はEnterか欄を離れたとき、選択はすぐ、組は組を離れたときに保存し、保存のボタンも「保存しました」の通知もない | `useSaveButtonLogic`、`useSettingsDraft` |
| タブ | 言語と翻訳エンジンの組を3つまで切り替える仕組み（1〜3） | `selected_tab_no` |
| あなたの言語、相手の言語 | 自分が話す言語と、訳す先の言語（最大3つ） | `selected_your_languages`、`selected_target_languages` |
| 内蔵モデル | アプリの中でONNX Runtimeで動くローカル翻訳（M2M100）のモデル。翻訳エンジンのIDは互換のため`CTranslate2`のまま（0.4まではCTranslate2で動かしていた）。ローカルの音声認識は同梱サーバー（speech.cpp）のモデルを使う。以前の文字起こし（Whisper）のモデルは #288 で使わなくなった | `weights/` |
| 同梱サーバー | アプリが起動して管理するspeech.cppのサーバー（TTSとASR） | `speech_server` |
| 外部サーバー | 利用者が別に起動したspeech.cppのサーバー | `external` |
| 音声経路 | 読み上げとRVCの音声をVRChatへ届ける道筋 | `voice_route` |
| 管理対象の経路 | 画面では「管理対象の仮想マイク（Linux）」。アプリが作るLinuxの仮想マイクを使う経路。ミュートは読み上げとRVCの両方に効く | `managed`、`astarot.managed.source` |
| 既存の外部ケーブル | 利用者が用意した仮想ケーブルを使う経路 | `external` |
| 入力の転送（RVC） | マイクの声をRVCで変換して仮想マイク（Windowsでは出力デバイス）へ流すこと | `direct_voice` |
| 世代番号 | 停止のたびに進む番号。古い世代の読み上げを鳴らさないために使う | `generation`、`epoch`、`_voice_generation` |
| チャット読み取り | VRChatのチャットボックスを画面から読み取るOCRの機能 | `ocr_capture` |
| リアルタイム音声認識 | 話している途中から字幕を出す音声認識。Linuxと、音声認識エンジンにローカル（speech.cpp）を選んだWindowsのメインスイッチが使う | `realtime_asr`、`/run/realtime_caption` |
| 字幕オーバーレイ | VRの視界に会話を出す表示（一行・複数行） | `overlay_small_log`、`overlay_large_log` |
| 初期設定 | 選んだ機能のモデルを、ダウンロードへの1回の同意で準備するダイアログ（#557）。新しく入れたときに1回だけ自分で開き、そのあとは最初の画面の「初期設定を開く」から開く。英語の画面とマニュアルでは「First-run setup」と呼ぶ（#1606、2026-11-30の決定） | `first_run_setup`、`FirstRunSetupController` |
| マイク入力、聞き取り | 字幕にするもの。マイクからの自分の声と、聞こえている音。メイン画面のスイッチの名前で、入力ごとの設定もこの名前で呼ぶ（#1519） | `transcription_send`、`transcription_receive` |
| マイク、スピーカー | 機器。「デバイス」のページと、音声認識のページのリアルタイム字幕で選ぶ（#1519） | `mic_*`、`speaker_*` |
| VR UI | VRの中で操作する手首のランチャーとウィンドウ | `vr_panel` |
| チャット入力の小窓 | ホットキーで開く入力専用のウィンドウ | `quick_chat` |
| アバターのパラメーター | 実験的機能。ASTAROTがOSCで自分のアバターに送り、そのメニューのトグルから受け取る値（#382） | `AVATAR_PARAMETERS`、`controller/avatar.rs` |
| 定型文 | 実験的機能。8つの枠で、それぞれを、ホットキーか六芒星のオーバーレイのコントロールパネルから送る（#445）。枠の文は入力と同じように送る。枠には音声を付けられ、読み上げの代わりにそのWAVファイルを流す。文がなく音声だけの枠は、音声だけを流す（#1746） | `SAVED_PHRASES`、`saved_phrase_1`〜`saved_phrase_8`、`saved_phrases/` |
| 代理会話 | おしゃべりAIの実験的機能。セッションが開いている間、利用者の名前を呼んだ周りの人に、おしゃべりAIが利用者の読み上げで仮想マイクへ答える（#980、#1563） | `talk_ai_proxy`、`TALK_AI_PROXY_*`、`controller/talk_ai/proxy.rs`、`native/talk-ai/src/proxy/` |
| OSCQuery | VRChatのOSCの受け口を探す仕組み。VRCマイクミュート同期に使う | `native/adapters/src/osc/`（0.5までは`tinyoscquery`） |
| VRCマイクミュート同期 | VRChatでミュート中に録ったマイク音声の認識結果を、解除後に届いても送らない機能 | `vrc_mic_mute_sync` |
| ワードフィルター | 指定した語を含む認識結果を送らない機能 | `mic_word_filter` |
