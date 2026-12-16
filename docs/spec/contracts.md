# Contracts

[日本語版](#契約日本語版)

Promises that must not change, and the tests that check them. New features and changes must not break the contracts here. To change a contract, first decide the reason and the migration steps, then update this table.

`AGENTS.md` and `PRODUCT.md` in the Basis column are policies agreed with the user. A contract whose Checked by column says "Manual" is kept by review or by a check on real hardware at every change.

A test that checks a contract names it in a comment just above the test, as in `// CT-21 (docs/spec/contracts.md): a stop cuts speech and its queue and keeps TTS on.` When you add a contract or change what checks it, add that comment to the test too. `tests/devtools/test_contract_tests.py` fails when a contract has no such test and its Checked by column does not say "Manual" alone, and `tests/devtools/test_spec_named_tests.py` checks that the files and test names in Checked by exist.

## Compatibility

| ID | Contract | Basis | Checked by |
|---|---|---|---|
| CT-01 | Do not change the form of IPC messages (requests with `endpoint` and `data`, responses with `status`, `endpoint` and `result`) or the meaning of the status codes | `AGENTS.md`, "Compatibility" | `native/core/tests/dispatch.rs` (receiving and retrying), `the_ui_receives_the_answer_of_every_voice_endpoint_the_core_serves` in `native/core/tests/endpoint_coverage.rs` (the voice endpoints exist on both sides) |
| CT-02 | Every notification name the core sends is defined in `run_mapping` | Prevents exceptions at send time | `RUN_MAPPING` in `native/core/src/controller/mod.rs` (notification names are in one table, and a name missing from the table stops at send time). `native/core/tests/run_mapping.rs` checks against the table the names written where notifications are sent, the names built from `format!` templates, and the model list and selection names built from settings keys |
| CT-03 | Existing endpoint names, settings keys, OSC addresses and the internal identifier `VRCT` are not replaced only for the sake of renaming. When the storage location or the app ID changes, provide a migration | `AGENTS.md`, "Compatibility", `docs/internals/project-rename.md` | `tests/voice/test_fork_distribution_identity.py` (the names ADR-014 keeps, 2.3), `native/core/tests/config_reference.rs` (settings keys), `native/core/tests/storage_linux.rs`, `native/core/tests/storage_installer.rs` (migrations of the storage location), `native/platform/src/portal/desktop.rs` (the Linux desktop file of the old app ID), `native/app-identity/tests/tauri_config.rs` (what the Windows installer and uninstaller are written to do with the old app ID and an install under the old name); manual on a real Windows PC for the installer's move of an install under the old name, and in review for whether a change to another endpoint name, OSC address or `VRCT` is made only for the renaming |
| CT-04 | The app starts even when `config.json` holds broken values or unknown keys. Invalid values are not saved. But values saved by a newer version than the running one are not used, and are written back to the file (#560) | `native/core/src/config/` | `native/core/tests/config_versions.rs`, `config_reference.rs`, `settings_endpoints.rs` |
| CT-05 | The spec's generated pages (`docs/spec/reference/`) match what is generated from the code and their data files | This specification | `native/core/tests/spec_catalog.rs` checks that the core's list (`tools/spec_core_catalog.json`) matches the core; `tests/devtools/test_spec_catalog.py` (`python tools/spec_catalog.py --check`) checks that the lists match what is built from it and from the UI code; `tests/devtools/test_component_map.py` checks the component map; `tests/devtools/test_spec_diagrams.py` (`python tools/spec_diagrams.py --check`) checks the crate dependencies, against `cargo metadata` where Cargo is installed, and the state machines; the tests listed in `tools/state_machines/README.md` check that each state machine's definition matches its code |

## User actions and consent

| ID | Contract | Basis | Checked by |
|---|---|---|---|
| CT-10 | A model is downloaded only after showing its license and size and getting consent. Nothing is downloaded automatically at startup (`AUTO_DOWNLOAD_MODELS` was retired in 0.5.0; the key stays for compatibility) | `AGENTS.md`, "User actions and consent" | `native/core/tests/downloads.rs`, `native/ops/src/downloads/manager_tests.rs`, `native/app/tests/first_run.rs`, `native/app/tests/model_downloads.rs`, review consent before each download |
| CT-11 | Models that can be downloaded are listed in the catalog with their version, size, SHA-256 and license pinned. A model under a restricted license, such as non-commercial use, is not made the default | `AGENTS.md`, "Packages and licenses" | `native/core/tests/downloads.rs`, `native/ops/src/downloads/manager_tests.rs`, `native/ocr-runtime/tests/models.rs`, `native/core/src/controller/translation.rs`, review license terms |
| CT-12 | A change to the screens does not turn on the microphone, download a model, send a message or change the audio route on its own | `AGENTS.md`, "User actions and consent" | Manual |
| CT-13 | On first use, CPUI assigns Ctrl+Shift+Q to Quick Chat if both are unassigned. It preserves existing bindings and never restores a shortcut cleared after migration. Hotkeys are suspended while the settings window shows the Hotkeys page (#1236) | `docs/design/quick-chat-design.md` | `native/app/tests/core_link.rs`, `native/app/tests/settings_pages.rs`, `native/core/tests/lifecycle.rs`, `native/core/tests/config_reference.rs`, `native/app/tests/hotkeys_win32.rs`, verify key release on the desktop |
| CT-14 | Data goes to a cloud service only when the user has registered a key and chosen that engine | `docs/spec/cross-cutting.md` | `native/app/tests/settings_pages.rs`, verify cloud use manually |
| CT-15 | ASTAROT never starts SteamVR, and SteamVR starts ASTAROT with itself only after the user turned "Start with SteamVR" on, here or in SteamVR's own settings. Registering the install with SteamVR leaves the auto-launch flag as SteamVR has it (#1384) | [Issue #1384](https://github.com/kein5/astarot/issues/1384), [SteamVR's list of applications](external-interfaces.md#steamvrs-list-of-applications) | `native/core/tests/steamvr_auto_launch.rs`, the tests of `native/vr-overlay/src/registration.rs`; manual on a real SteamVR |
| CT-16 | A proxy conversation (`talk_ai_proxy`, #1563) starts only from its section, after a consent to the destination and to the answers going into the virtual microphone at every start, and after the first-run notice before the first. Turning the experimental feature on starts nothing, and nothing starts a session at launch or from a hotkey | [IPC protocol](ipc-protocol.md#proxy-conversation), [ADR-018](../adr/adr-018-talk-ai-through-external-services.md), PR #1560 ★8 (a) | `native/core/tests/talk_ai_proxy.rs`, `native/app/tests/talk_ai_settings.rs` |
| CT-17 | Talk AI starts off. Turning it off ends direct and proxy conversations. Each start requires fresh consent to the service and address and a visible band for this conversation before connecting. The band must show the connected service before the microphone opens. Screen sharing requires separate consent to the source and destination. The band must show the source before capture starts. Stopping sharing ends the conversation. Revoking consent or stopping discards queued audio and images. Late replies cannot restart sending. In the Gemini window experiment, sending scene changes during silence and sending to OSC each require separate consent. Only the final draft the user approves may reach the chatbox, once. | [ADR-018](../adr/adr-018-talk-ai-through-external-services.md), #2197 | `native/app/tests/realtime_pipeline.rs`, `native/core/tests/talk_ai.rs`, `native/core/tests/reviewed_reply.rs`, `native/ui/src/core_link/talk_ai.rs`, `native/talk-ai/src/session/tests.rs` |

## Stop and independent controls

| ID | Contract | Basis | Checked by |
|---|---|---|---|
| CT-20 | Stop requests (`stop_voice`, `mute_voice` and others) are handled at once, without waiting for other work | `PRODUCT.md`, `DESIGN.md` | `native/core/tests/dispatch.rs` |
| CT-21 | "Stop speech" stops only TTS and does not change the TTS on/off state or mute. Audio queued before the stop does not play later | `DESIGN.md` | `native/core/tests/voice.rs`, `router/tests.rs` in `native/audio-routing` |
| CT-22 | TTS and RVC have independent switches, and operating one does not stop the other | `AGENTS.md`, "Stop and independent controls" | `native/core/tests/voice.rs` |
| CT-23 | Mute is not released until the resume has been confirmed. On the managed route and the Windows output device, mute stops TTS, the converted voice and their speaker monitor, and stays on after a restart. Audio waiting for the monitor is dropped, and old audio does not play after mute is released. Mute does not change the TTS and RVC switches or the conversion worker | `docs/adr/adr-005-managed-microphone-lifetime.md`, [Stop and mute](cross-cutting.md#stop-and-mute) | `native/core/tests/voice.rs`, the unit tests in `voice_route/tests.rs` and `mute_state.rs` of `native/audio-routing`, `native/audio-routing/tests/voice_gate_private.rs`, `native/audio-routing/tests/direct_suppression_private.rs` (private PipeWire), manual (on a real Windows output device) |
| CT-24 | Keep the behavior of Quick Chat, VR panels and hotkeys | `AGENTS.md`, `PRODUCT.md` | `native/ui/src/quick_chat.rs`, `native/ui-vr/src/routes.rs`, `native/app/tests/hotkeys_win32.rs`, verify on a headset and desktop |
| CT-25 | A proxy conversation yields at once to the user's speech, typed text and "Stop the answer", and drops the answer under way. While the voice is muted, it decides and speaks nothing, and nothing it decided plays after unmute. Ending it, a change of its settings, turning the feature off and a failure end it for good. While the avatar link and its `proxy` part are on, the link then sets that part's parameter (`ASTAROT/Proxy` unless the user renamed it) back to `false` once; while the link is off, nothing is sent | PR #1560 ★5 (a) and ★10 (a), [Stop and mute](cross-cutting.md#stop-and-mute) | `native/talk-ai/src/proxy/machine/tests.rs` (with proptest), `native/core/tests/talk_ai_proxy.rs` |

## Secrets and safety

| ID | Contract | Basis | Checked by |
|---|---|---|---|
| CT-30 | API key and token values are not written to logs. Conversation text is not written to the diagnostic log | `native/core/src/log.rs` | `saved_keys_and_choices_are_answered_and_in_the_start_up_snapshot` in `native/core/tests/settings_endpoints.rs` and `native/core/tests/translation.rs` (keys), `a_new_token_closes_old_connections_reaches_both_servers_and_stays_out_of_the_log` in `native/core/tests/adapters_servers.rs` (the WebSocket token), `native/core/tests/messages.rs` and `a_recognised_utterance_reaches_the_ui_the_chatbox_and_the_log_but_not_the_diagnostics` in `native/core/tests/transcription.rs` (conversation text). The unit tests in `native/core/src/log.rs` check the masking of the term dictionary and of the home folder, not of keys |
| CT-31 | The VR panel cannot request API keys, tokens, model downloads, actions that open files, quitting or updating | `native/ui-vr/src/routes.rs` | `native/ui-vr/src/routes.rs`, `native/core/tests/endpoint_coverage.rs` |
| CT-32 | WebSocket refuses connections without a token and does not listen on all addresses | `native/adapters/src/websocket.rs`, `native/core/src/config/schema.rs` | `a_missing_or_wrong_token_is_refused_before_the_handshake` in `native/adapters/tests/websocket.rs` (the token), `a_host_is_checked_and_a_change_moves_both_servers_or_rolls_both_back` in `native/core/tests/adapters_servers.rs` (the core refuses `0.0.0.0` as the host). `native/adapters/tests/tls.rs` checks only that an address beyond this PC needs a certificate |
| CT-33 | OCR weights including upstream VRCT's chat bubble detection model, models without permission, and Mia2026's voice are not put in distributions | `AGENTS.md`, "Packages and licenses" | `tests/voice/test_ocr_distribution.py`, `tests/voice/test_distribution_artifacts.py`, `tests/voice/test_model_distribution.py`; manual for whether the license an allowed model's entry states is that model's own (a code owner) |
| CT-34 | A proxy conversation drops, before it considers them, the transcripts its checks take for noise or for its own voice: one in which words from the recognition's vocabulary hint make up a set share or more, sound too short to be speech when the recognition tells its length, text with no words in it, text that is nothing but one character said over and over, a final that arrives while it speaks or just after (by when it arrives, not when it was said), and one that mostly repeats one of its own recent answers. A question that asks after the user's personal information in words from a fixed list gets only a fixed deferral on that turn, without asking the engine; the question joins the earlier lines, and a later turn sends it to the engine only while it is still among them (how long a line stays among them depends on its age and on whether a conversation is open, and their number is limited). The deferral passes the same checks as an answer: when they pass it, it joins those lines too; when they refuse it (a word of the word filter in it), it is not spoken and stays out of those lines, and the transcript shows it as `blocked`. An answer is refused before it is spoken when the checks find, anywhere in the whole answer, a link, an email address, a phone number or a postal code in one of the forms they know; one written in another form is not caught. The spoken notice before an answer is not checked and carries the user's first call name as written. ASTAROT does not write what it heard and answered to disk or to its logs; the service the turns go to keeps what it receives under its own terms. The thresholds of these checks (how many times the character repeats is one), the limits on the earlier lines and the forms the checks know are values to tune, and they are in the IPC protocol, not in this contract (decision of 2026-12-09) | PR #1560 ★9 (a), [IPC protocol](ipc-protocol.md#proxy-conversation) | The unit tests in `trust.rs` and `safety.rs` of `native/talk-ai/src/proxy/`, `native/talk-ai/src/proxy/machine/tests.rs`, `native/core/tests/talk_ai_proxy.rs` |

## Screens and text

| ID | Contract | Basis | Checked by |
|---|---|---|---|
| CT-40 | Text shown on screen lives in `locales/`, and `en.yml` and `ja.yml` are always kept in step | `AGENTS.md`, "UI" | `tools/text-gates/src/source.rs`, `tools/text-gates/src/tests.rs` |
| CT-41 | The CPUI app uses no remote fonts | `AGENTS.md`, "UI", [ADR-021](../adr/adr-021-native-ui-on-cpui.md) | Manual |
| CT-42 | Each language change is matched to its request, and the state is read again on failure | `native/ui/src/language_settings.rs` | `native/app/tests/settings_pages.rs` |
| CT-43 | Settings save by themselves; leaving with a refused or unsaved value drops it without asking (#1111) | `cross-cutting.md` | `native/app/tests/settings_pages.rs`, close the settings window manually |

---

# 契約（日本語版）

変えてはいけない約束と、それを確かめているテスト。新しい機能や変更は、ここにある契約を破らないようにする。契約を変えるときは、理由と移行の手順を決めてからこの表を直す。

根拠の欄の`AGENTS.md`と`PRODUCT.md`は、ユーザーと合意した方針である。確かめているものの欄が「手動」の契約は、変更のたびにレビューか実機の確認で守る。

契約を確かめる試験は、その試験のすぐ上のコメントで契約を名指す（例: `// CT-21 (docs/spec/contracts.md): a stop cuts speech and its queue and keeps TTS on.`）。契約を足したときや、確かめる試験を変えたときは、試験にもこのコメントを付ける。`tests/devtools/test_contract_tests.py` は、名指す試験がなく、確かめているものの欄が「手動」だけでもない契約があると失敗する。`tests/devtools/test_spec_named_tests.py` は、確かめているものの欄にあるファイルと試験の名前があることを確かめる。

## 互換性

| ID | 契約 | 根拠 | 確かめているもの |
|---|---|---|---|
| CT-01 | IPCのメッセージの形（`endpoint`と`data`の要求、`status`と`endpoint`と`result`の応答）と状態コードの意味を変えない | `AGENTS.md`「Compatibility」 | `native/core/tests/dispatch.rs`（受付と再試行）、`native/core/tests/endpoint_coverage.rs`の`the_ui_receives_the_answer_of_every_voice_endpoint_the_core_serves`（音声のエンドポイントが両側にある） |
| CT-02 | 中核が送る通知の名前はすべて`run_mapping`に定義する | 送る時点の例外を防ぐ | `native/core/src/controller/mod.rs`の`RUN_MAPPING`（通知の名前は1つの表にあり、表にない名前は送る時点で止まる）。`native/core/tests/run_mapping.rs`が、送る箇所に書いた名前、`format!`のひな形から作る名前、設定のキーから作るモデルの一覧と選択の名前を表と照らす |
| CT-03 | 既存のエンドポイント名、設定キー、OSCのアドレス、内部の識別子`VRCT`は、名前を変えるという理由だけで置き換えない。保存先やアプリIDを変えるときは移行の処理を用意する | `AGENTS.md`「Compatibility」、`docs/internals/project-rename.md` | `tests/voice/test_fork_distribution_identity.py`（ADR-014の2.3が残す名前）、`native/core/tests/config_reference.rs`（設定キー）、`native/core/tests/storage_linux.rs`、`native/core/tests/storage_installer.rs`（保存先の移行）、`native/platform/src/portal/desktop.rs`（Linuxの旧アプリIDのデスクトップファイル）、`native/app-identity/tests/tauri_config.rs`（Windowsのインストーラーとアンインストーラーが、旧アプリIDと旧名のインストールをどう扱うかの記述）。インストーラーによる旧名のインストールの移動はWindowsの実機で、ほかのエンドポイント名、OSCのアドレス、`VRCT`の変更が名前を変えるためだけのものでないかはレビューで、手動で確かめる |
| CT-04 | `config.json`は壊れた値や知らないキーがあっても起動できる。無効な値は保存しない。ただし、自分より新しい版が保存した値は、使わずにファイルへ書き戻す（#560） | `native/core/src/config/` | `native/core/tests/config_versions.rs`、`config_reference.rs`、`settings_endpoints.rs` |
| CT-05 | 仕様書の生成したページ（`docs/spec/reference/`）は、コードとデータファイルから生成したものと一致する | この仕様書 | 中核の一覧（`tools/spec_core_catalog.json`）が中核と一致することは`native/core/tests/spec_catalog.rs`、一覧がそれとUIのコードから作ったものと一致することは`tests/devtools/test_spec_catalog.py`（`python tools/spec_catalog.py --check`）、構成図は`tests/devtools/test_component_map.py`、クレートの依存（Cargoが入っていれば`cargo metadata`とも比べる）と状態機械は`tests/devtools/test_spec_diagrams.py`（`python tools/spec_diagrams.py --check`）、各状態機械の定義がコードと一致することは`tools/state_machines/README.md`に挙げた試験 |

## 利用者の操作と同意

| ID | 契約 | 根拠 | 確かめているもの |
|---|---|---|---|
| CT-10 | モデルの取得は、ライセンスとサイズを示して同意を得てから行う。起動時には自動で取得しない（`AUTO_DOWNLOAD_MODELS` は 0.5.0 で引退。キーは互換のために残す） | `AGENTS.md`「User actions and consent」 | `native/core/tests/downloads.rs`, `native/ops/src/downloads/manager_tests.rs`, `native/app/tests/first_run.rs`, `native/app/tests/model_downloads.rs`、各取得前の同意をレビューで確認 |
| CT-11 | 取得できるモデルは版、サイズ、SHA-256、ライセンスを固定してカタログに載せる。非商用など制限のあるライセンスのモデルは既定にしない | `AGENTS.md`「Packages and licenses」 | `native/core/tests/downloads.rs`, `native/ops/src/downloads/manager_tests.rs`, `native/ocr-runtime/tests/models.rs`, `native/core/src/controller/translation.rs`、ライセンス条件はレビューで確認 |
| CT-12 | 画面の変更によって、マイクの有効化、モデルの取得、メッセージの送信、音声経路の変更が勝手に起きない | `AGENTS.md`「User actions and consent」 | 手動 |
| CT-13 | CPUIでは初回に限り、小窓にキーがなくCtrl+Shift+Qが空いていれば、小窓に割り当てる。既存の割り当ては変えず、移行後に解除したキーも復活させない。設定でホットキーのページを開いている間は無効にする（#1236） | `docs/design/quick-chat-design.md` | `native/app/tests/core_link.rs`, `native/app/tests/settings_pages.rs`, `native/core/tests/lifecycle.rs`, `native/core/tests/config_reference.rs`, `native/app/tests/hotkeys_win32.rs`、キーの解放は実機で確認 |
| CT-14 | クラウドへ送るのは、利用者がキーを登録してエンジンを選んだときだけ | `docs/spec/cross-cutting.md` | `native/app/tests/settings_pages.rs`、クラウドへの送信は手動で確認 |
| CT-15 | ASTAROTはSteamVRを起動しない。SteamVRがASTAROTを一緒に起動するのは、利用者がここかSteamVR自身の設定で「SteamVRと一緒に起動する」をオンにしたあとだけ。SteamVRへの登録では、自動起動の印をSteamVRが持つ値のまま変えない（#1384） | [Issue #1384](https://github.com/kein5/astarot/issues/1384)、[SteamVRのアプリの一覧](external-interfaces.md#steamvrのアプリの一覧) | `native/core/tests/steamvr_auto_launch.rs`、`native/vr-overlay/src/registration.rs`の試験。実機のSteamVRで手動 |
| CT-16 | 代理会話（`talk_ai_proxy`、#1563）は、その節から、始めるたびに送り先と答えを仮想マイクへ流すことへの同意を得てから、最初の1回はさらに初回の説明のあとでだけ始まる。実験的機能をオンにしても何も始まらず、起動時にもホットキーでも始まらない | [IPCプロトコル](ipc-protocol.md#代理会話)、[ADR-018](../adr/adr-018-talk-ai-through-external-services.md)、PR #1560 の ★8 (a) | `native/core/tests/talk_ai_proxy.rs`, `native/app/tests/talk_ai_settings.rs` |
| CT-17 | おしゃべりAIは既定でオフ。オフに戻すと通常の対話も代理会話も終了する。接続のたびに送り先と音声の送信について同意を取り、その対話の帯を描いてから接続する。接続後は、帯に接続済みと表示してからマイクを開く。画面の共有には共有元と送り先について別に同意を取り、帯に共有元を表示してから取り込みを始める。共有をやめると対話も終了する。同意を取り消すか対話を終了すると、送信待ちの音声と画像を破棄する。以前の対話への応答が遅れて届いても送信を再開しない。Geminiにウィンドウを共有する試作では、無音時の場面変化とOSC送信にそれぞれ同意を取る。本人が承認した最終文だけを一度だけチャットボックスに送る。 | [ADR-018](../adr/adr-018-talk-ai-through-external-services.md), #2197 | `native/app/tests/realtime_pipeline.rs`, `native/core/tests/talk_ai.rs`, `native/core/tests/reviewed_reply.rs`, `native/ui/src/core_link/talk_ai.rs`, `native/talk-ai/src/session/tests.rs` |

## 停止と独立した制御

| ID | 契約 | 根拠 | 確かめているもの |
|---|---|---|---|
| CT-20 | 停止の要求（`stop_voice`、`mute_voice`など）は、ほかの処理を待たずにすぐ処理する | `PRODUCT.md`、`DESIGN.md` | `native/core/tests/dispatch.rs` |
| CT-21 | 「読み上げを停止」は読み上げだけを止め、読み上げのオンオフとミュートは変えない。停止の前に積まれた音声はあとで鳴らない | `DESIGN.md` | `native/core/tests/voice.rs`、`native/audio-routing`の`router/tests.rs` |
| CT-22 | 読み上げ（TTS）とRVCは独立したスイッチで、片方の操作がもう片方を止めない | `AGENTS.md`「Stop and independent controls」 | `native/core/tests/voice.rs` |
| CT-23 | ミュートは再開の確認が済むまで解除しない。管理対象の経路とWindowsの出力デバイスでは読み上げと変換音声、そのスピーカーモニターを止め、再起動後もミュートを保つ。モニターの待機音声は捨て、解除後に古い音声を鳴らさない。TTS・RVCのスイッチと変換ワーカーはミュートで変えない | `docs/adr/adr-005-managed-microphone-lifetime.md`、[停止とミュート](cross-cutting.md#停止とミュート) | `native/core/tests/voice.rs`、`native/audio-routing`の`voice_route/tests.rs`と`mute_state.rs`の単体の試験、`native/audio-routing/tests/voice_gate_private.rs`、`native/audio-routing/tests/direct_suppression_private.rs`（私用のPipeWire）、手動（Windowsの実機の出力デバイス） |
| CT-24 | Quick Chat、VRパネル、ホットキーの振る舞いを保つ | `AGENTS.md`、`PRODUCT.md` | `native/ui/src/quick_chat.rs`, `native/ui-vr/src/routes.rs`, `native/app/tests/hotkeys_win32.rs`、ヘッドセットとデスクトップで確認 |
| CT-25 | 代理会話は、利用者の発話、入力した文、「答えを止める」ですぐに譲り、進行中の答えを捨てる。声のミュート中は判断も読み上げもせず、決めた答えをミュートの解除のあとに流さない。終了、設定の変更、機能のオフ、失敗では二度と再開しない。アバターとの連携とその部分`proxy`がオンの間は、そのあと連携がその部分のパラメーター（利用者が名前を変えていなければ`ASTAROT/Proxy`）を1回だけ`false`に戻す。連携がオフの間は何も送らない | PR #1560 の ★5 (a) と ★10 (a)、[停止とミュート](cross-cutting.md#停止とミュート) | `native/talk-ai/src/proxy/machine/tests.rs`（proptestを含む）、`native/core/tests/talk_ai_proxy.rs` |

## 秘密情報と安全

| ID | 契約 | 根拠 | 確かめているもの |
|---|---|---|---|
| CT-30 | APIキーとトークンの値をログに書かない。会話の本文を診断ログに書かない | `native/core/src/log.rs` | `native/core/tests/settings_endpoints.rs`の`saved_keys_and_choices_are_answered_and_in_the_start_up_snapshot`と`native/core/tests/translation.rs`（キー）、`native/core/tests/adapters_servers.rs`の`a_new_token_closes_old_connections_reaches_both_servers_and_stays_out_of_the_log`（WebSocketのトークン）、`native/core/tests/messages.rs`と`native/core/tests/transcription.rs`の`a_recognised_utterance_reaches_the_ui_the_chatbox_and_the_log_but_not_the_diagnostics`（会話の本文）。`native/core/src/log.rs`の単体の試験は、用語辞書とホームフォルダーを伏せることを確かめ、キーは見ない |
| CT-31 | VRパネルからは、APIキー、トークン、モデル取得、ファイルを開く操作、終了、更新を要求できない | `native/ui-vr/src/routes.rs` | `native/ui-vr/src/routes.rs`, `native/core/tests/endpoint_coverage.rs` |
| CT-32 | WebSocketはトークンのない接続を拒み、すべてのアドレスでは待ち受けない | `native/adapters/src/websocket.rs`、`native/core/src/config/schema.rs` | `native/adapters/tests/websocket.rs`の`a_missing_or_wrong_token_is_refused_before_the_handshake`（トークン）、`native/core/tests/adapters_servers.rs`の`a_host_is_checked_and_a_change_moves_both_servers_or_rolls_both_back`（中核がホストの`0.0.0.0`を断る）。`native/adapters/tests/tls.rs`が確かめるのは、このPCの外のアドレスに証明書が要ることだけである |
| CT-33 | 上流VRCTのチャット吹き出し検出モデルを含むOCRの重み、許諾のないモデル、Mia2026の音声を配布物に入れない | `AGENTS.md`「Packages and licenses」 | `tests/voice/test_ocr_distribution.py`、`tests/voice/test_distribution_artifacts.py`、`tests/voice/test_model_distribution.py`。認めたモデルの項目が書くライセンスが本当にそのモデルのものかは、コードオーナーが手動で確かめる |
| CT-34 | 代理会話は、検査が雑音か自分の声と見た文字起こしを、考える前に捨てる。認識の語彙のヒントの言葉が決まった割合以上を占めるもの、認識が声の長さを伝えるときは声としては短すぎる音、言葉のない文字、同じ1文字を繰り返すだけのもの、答えが流れている間かその直後に届いた確定結果（言った時刻ではなく、届いた時刻で見る）、自分の直近の答えのどれかをほとんど繰り返すものである。決まった語の一覧で利用者の個人情報を尋ねる質問には、その発話ではエンジンに聞かずに、決まった保留の文でしか答えない。その質問は前の行に加わり、そこに残っている間だけ、あとの発話と一緒にエンジンへ送る（行が前の行に残る長さは、行の古さと、会話が開いているかどうかで決まる。前の行の数にも限りがある）。保留の文も答えと同じ検査を通り、断られなければ前の行に加わる。ワードフィルターの言葉を含んで断られたときは、話さず、前の行にも入れない。記録には `blocked` として残る。検査が知っている形のリンク、メールアドレス、電話番号、郵便番号を答えの全文のどこかに見つけたときは、話す前に断る。ほかの形で書かれたものは見つけない。答えの前の告知は検査せず、利用者の最初の呼び名を書いたとおりに含む。ASTAROTは、聞いたことと答えたことをディスクにも自分のログにも書かない。判断を送るサービスは、受け取ったものを自分の決まりで扱う。これらの検査のしきい値（1文字を繰り返す回数もその1つ）、前の行の限り、検査が知っている形は調整する値で、この契約ではなくIPCプロトコルに書く（2026-12-09の決定） | PR #1560 の ★9 (a)、[IPCプロトコル](ipc-protocol.md#代理会話) | `native/talk-ai/src/proxy/`の`trust.rs`と`safety.rs`の単体試験、`native/talk-ai/src/proxy/machine/tests.rs`、`native/core/tests/talk_ai_proxy.rs` |

## 画面と文言

| ID | 契約 | 根拠 | 確かめているもの |
|---|---|---|---|
| CT-40 | 表示する文言は`locales/`に置き、`en.yml`と`ja.yml`は必ずそろえる | `AGENTS.md`「UI」 | `tools/text-gates/src/source.rs`, `tools/text-gates/src/tests.rs` |
| CT-41 | CPUI の画面にはリモートフォントを使わない | `AGENTS.md`「UI」、[ADR-021](../adr/adr-021-native-ui-on-cpui.md) | 手動 |
| CT-42 | 言語の変更は要求ごとに対応づけ、失敗したら読み直す | `native/ui/src/language_settings.rs` | `native/app/tests/settings_pages.rs` |
| CT-43 | 設定は自分で保存し、断られた値や保存していない値のまま離れると何も聞かずに捨てる（#1111） | `cross-cutting.md` | `native/app/tests/settings_pages.rs`、設定画面を閉じる操作は手動で確認 |
