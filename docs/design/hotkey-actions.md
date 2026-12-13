# Global hotkeys for languages, stopping and microphone input

[日本語版](#言語切り替えと一括停止と長押しのホットキー日本語版)

CPUI proposal, 2026-12-13. Start with the language controls already on the panel. Add group stop and hold to speak once the app can confirm that input has stopped.

## What appears in Settings → Hotkeys

| Proposed action and label | Effect of one press | Why leave it unassigned |
|---|---|---|
| `swap_translation_languages` · Swap my language with the first target | For a change of speaker, exchange the two complete slots of the current preset. Japanese → English and French becomes English → Japanese and French. Target 3 also stays in place. | A stray press changes saved languages even with translation off. |
| `next_language_preset` · Next language preset (including its translator) | For a change of group, select 1 → 2 → 3 → 1, including each preset's targets and translator. Visit identical presets by number. | A preset can change the service that receives text. |
| `stop_recognition_translation_tts` · Stop mic input, listening, translation and text to speech | Stop both directions of speech recognition, turn translation and TTS off and stop current and queued speech. Pressing again keeps them off. | An accidental press during a stream interrupts captions and speech. Let the user choose a key they can reach. |
| `hold_mic_input` · Recognize microphone audio while holding the keys | From idle, recognize microphone audio only while the chord is down. Keep Listening unchanged. | A key used in VRChat could capture speech at home. |

## How to implement and check each action

| Area | Proposed behavior and acceptance check |
|---|---|
| Registration | Keep existing assignments in `HOTKEYS`. Older builds reject the entire map if it contains even one unknown ID, including one set to `null`. A build with the same version number can then save defaults over the original assignments. Store the four new IDs in a separate top-level setting, `HOTKEYS_EXTRA`, with `null` defaults. Older builds ignore unknown top-level settings and preserve them on save (`native/core/src/config/persistence.rs`). |
| Compatibility | Combine both maps for display, conflict checks and registration. Send only the edited entry to its own map. When loading the extra map, skip unknown IDs and preserve their values on save. Keep validation strict for edits. If an older build has reused a chord, keep the existing `HOTKEYS` binding active and show the conflict without erasing either assignment. |
| Downgrade test | Existing assignments must remain usable after downgrade, save, restart and upgrade, including between builds with the same version number. Test with new actions both assigned and unassigned. Save an unrelated setting and edit one existing key in the older build. Verify that the edit survives, all untouched bindings remain intact, Quick Chat migration respects existing keys and the new assignments return on upgrade. |
| Settings | In `native/ui/src/hotkeys_page.rs`, put group stop beside Stop speech, the language rows beside translation and hold beside Mic input. Include search, assign, conflict check and clear. Keep keys paused on Hotkeys and Saved phrases. Verify Tab, Escape, visible focus and wrapping in both languages. Register only actions the session can deliver. |
| Languages | Route `AppCommand::Hotkey` through `press_hotkey` even with the panel hidden. Ignore repeat and further presses while pending. The panel's `swap` and `set_preset` paths can save a fallback translator or change additional targets in `update_translation_engine_and_list`. For hotkeys, validate the proposed change without writing, under the same core lock as the commit. Check the current tab, engine availability and support for every active language, including targets 2 and 3. |
| Translation | If any automatic substitution is needed or the selection changed during validation, refuse before writing. Keep the tab, all languages and translators intact. Explain the refusal without skipping a tab. Otherwise commit only the requested swap or tab selection. Show the confirmed number, languages and translator without taking focus. Test an unavailable engine on tab 2, its recovery and an unsupported third target. Compare saved values and the actual destination separately before and after each press. |
| Delivery | Keep `toggle_translation` independent. `cancel_mic_voice` cancels only speech from microphone input. On success also invalidate old recognition and translation results before sending or playback. Recheck the destination before sending. Block an unapproved or changed provider and show why. Never download a model on a key press. |
| Other presets | Keep `USAGE_PRESETS` as a multiple selection for visibility. Cycling individual uses would lose combinations. VR route presets can start inputs. Leave those out of the cycle. For a future cycle of complete setups, first define what a setup saves and how to confirm route changes. Reserve no key or ID for it. |
| Group stop | Give the core one stop request with explicit off states. Stop speech immediately, cancel pending starts and held input, discard late results before translation, delivery or playback, and report any switch still on or unconfirmed. Test during startup and after disconnect. Restart each feature separately. Already sent data cannot be recalled. |
| Limits of stop | `stop_voice` clears current and queued speech, stops auditions and ends the virtual microphone check. Group stop reuses these effects. Mute alone leaves recognition running. Group stop leaves mute, RVC, chat reading, manual sending and direct Talk AI unchanged. Identify any continued microphone use by RVC or direct Talk AI. The unconnected VR panel prototype in `native/ui-vr/src/routes.rs` changes only its own state. Its stop action clears the RVC and chat reading switches and leaves translation unchanged. Avoid the label "Stop all". |
| Proxy conversation | Stopping Listening can end a proxy conversation. Show "Listening stopped. Proxy conversation may end." Show any microphone level monitoring the proxy starts during the grace period. Report the end only after confirmation. |
| Listening checks | The first check that finds both regular and realtime Listening off starts the timer. The proxy checks at intervals of at least one second (`CHECK_EVERY`). Only a check that finds either input on clears the timer. If both are off at a check five seconds or more after the timer started, `ListeningFailed` ends the session. Test both an observed recovery and a restart followed by another stop between checks. The latter leaves the original timer running. |
| Hold | Require the normal Mic input checks and show when listening. Refuse while continuous input is on or starting. Keep `toggle_transcription_send` for continuous use. While held, a request to stop wins and cannot latch the mic on. Keep existing delivery settings. Finalize only audio inside the hold, with no earlier buffer or later samples. Discard unfinished input on cancellation. |
| Events | Extend `HotkeyHandler` in `native/platform/src/hotkey.rs`, the app command queue and UI dispatch with press, release and cancel for holds. Keep existing actions on press only. Match releases to a registration and press ID. End on the first chord member released. Test modifier first, repeat, two rapid holds and stale releases. |
| Backends | On Windows supplement `RegisterHotKey` with tracking for all chord members that detects release and repress between samples. On X11 distinguish real releases from repeat in `hotkey_x11.rs`, track modifiers and cancel on remapping. On Wayland test `Activated` and `Deactivated`, modifier release and continuity separately on KWin and Mutter (GNOME 48 or later). Paired events alone cannot prove continuity. Keep saved bindings but disable the row with a reason if verification fails. Never substitute a toggle. |
| Lost release | At the input worker, buffer audio after the last confirmed instant in memory only. Release a segment to recognition or external delivery only after verifying uninterrupted hold of the entire chord through that segment. On normal release cut at the first key up. A later sample showing the keys down cannot prove an unbroken hold. |
| Cancellation | On a gap in proof, discard the unverified tail and unfinished input, close capture and invalidate the press ID and pending starts. Enforce a finite confirmation deadline even on a live connection. Apply the same cancellation on lock, suspend, rebind, key capture, backend loss or shutdown. Require a fresh press. Drop only the release event with the connection alive and inject audio afterward. Assert that no such samples reach recognition, a remote service or playback. Also test release during startup and portal loss with VRChat focused. |

## Decisions made on 2026-12-13 (set 347)

1. Cycle through the three existing language presets with their translators.
2. Group stop targets Mic input, Listening, translation and text to speech. Voice changer and chat reading stay independent.
3. Offer hold on each desktop once release detection and safe cancellation on lost events have been verified.

---

# 言語切り替えと一括停止と長押しのホットキー（日本語版）

2026年12月13日付のCPUI向け提案です。まずコントロールパネルの言語操作をキーから使えるようにし、一括停止と長押しは停止を確かめられるようになってから加える案です。

## 設定の「ホットキー」に加える操作

| 操作名と表示案 | 1回押したときの動作 | 既定のキーを割り当てない理由 |
|---|---|---|
| `swap_translation_languages`・自分の言語と1つ目の翻訳先を入れ替える | 話し手が変わったときに、今のプリセットの2枠を丸ごと交換。「日本語 → 英語・フランス語」は「英語 → 日本語・フランス語」に変わる。3つ目の翻訳先もそのまま。 | 誤って押すと翻訳がオフでも保存した言語が変わる。 |
| `next_language_preset`・次の言語プリセットに切り替える（翻訳エンジンも含む） | 話す相手に合わせて1 → 2 → 3 → 1の順に翻訳先もエンジンも切り替える。同じ内容の枠も番号順に選ぶ。 | 文章の送信先が変わる場合がある。 |
| `stop_recognition_translation_tts`・マイク入力、聞き取り、翻訳、読み上げを停止 | 自分と相手の音声認識、翻訳、読み上げをオフにし、再生中と順番待ちの読み上げも止める。もう一度押しても再開しない。 | 配信中に誤って押すと字幕と読み上げが途切れる。とっさに押せるキーを本人が選ぶ。 |
| `hold_mic_input`・キーを押している間だけマイクの音声を認識 | マイク入力がオフのときに、組み合わせたキーをすべて押している間だけ認識する。相手の声の聞き取りは変えない。 | VRChatの操作中に家族の声を拾うおそれがある。 |

## 操作ごとの実装方法と確認項目

| 対象 | 動作案と確認項目 |
|---|---|
| 登録 | 既存の割り当ては`HOTKEYS`に残す。旧ビルドは未知のIDが1件でもあると値が`null`でも一覧全体を拒む。同じ版番号の旧ビルドで保存すると既存の割り当てを既定値で上書きするおそれがある。新しい4件は別の最上位設定`HOTKEYS_EXTRA`に保存し、初期値を`null`にする。旧ビルドは未知の最上位設定を読み飛ばし、保存時に元の値を残す（`native/core/src/config/persistence.rs`）。 |
| 互換性 | 表示、競合の確認、登録には両方の一覧を合わせて使う。変更した項目だけを所属する一覧に送る。追加分の一覧を読むときは未知のIDを読み飛ばし、保存時に値を残す。編集時は未知のIDを拒む。旧ビルドで同じキーを別の操作に割り当てた場合は`HOTKEYS`の割り当てを優先し、両方の値を残して競合を示す。 |
| 切り戻しの試験 | 旧版に戻して保存、再起動、再更新した後も既存の割り当てを使えることを必須とする。同じ版番号の別ビルドも含め、新しい操作にキーを割り当てた場合と未割り当ての場合を試す。旧版で無関係な設定を保存し、既存のキーを1件変更する。変更したキーと触れていない割り当てが残り、小窓のキーの移行が既存の割り当てを守ることを確かめる。再更新後に追加分も復元されることを確かめる。 |
| 設定 | `native/ui/src/hotkeys_page.rs`で一括停止は読み上げ停止の隣、言語の2項目は翻訳の隣、長押しはマイク入力の隣に置く。検索、割り当て、競合の確認、解除に対応する。ホットキーと定型文のページではキーを休止する。Tab、Esc、フォーカスの見え方、日英の折り返しを確かめる。実行できる操作だけを登録する。 |
| 言語 | パネルが非表示でも`AppCommand::Hotkey`を`press_hotkey`で受ける。自動反復と応答待ちの連打は無視する。パネルの`swap`と`set_preset`をそのまま使うと、`update_translation_engine_and_list`で代替エンジンを保存したり、ほかの翻訳先を変えたりする場合がある。ホットキーでは中核で書き込みまで同じロックを保ち、変更案を保存前に検査する。現在のタブとエンジンの利用可否を調べ、第2・第3翻訳先を含む有効な言語すべてに対応するか確かめる。 |
| 翻訳 | 自動で代替する必要がある場合や検査中に選択が変わった場合は、書き込む前に拒否する。タブ、全言語、各エンジンを保ち、次の枠に飛ばず理由を示す。成功時は指定した入れ替えかタブ選択だけを保存し、フォーカスを奪わずに確定した番号、言語、エンジンを示す。2枠目のエンジンが使えない場合と復旧後、第3翻訳先が未対応の場合を試す。操作の前後で保存値と実際の送信先を別々に確かめる。 |
| 送信 | `toggle_translation`は独立のままにする。`cancel_mic_voice`が取り消すのはマイク入力に由来する読み上げだけ。切り替え成功時には旧設定で始めた認識や翻訳の結果も送信や再生の前に無効にする。送信直前に宛先を再確認し、未承認の場合や宛先が変わった場合は送らず理由を示す。キーを押してもモデルを取得しない。 |
| ほかのプリセット | `USAGE_PRESETS`は表示する機能を用途別に複数選ぶ設定で、1つずつ巡ると組み合わせが失われる。VRの経路プリセットも入力を開始し得るため順送りから外す。設定一式を切り替える場合は保存対象と経路変更の確認方法を先に決める。専用のキーやIDは予約しない。 |
| 一括停止 | 中核に1回の要求で各機能をオフにするよう伝える。読み上げをすぐ止め、開始待ちと長押しを取り消す。遅れて届いた結果は翻訳、送信、再生の前に破棄する。停止できなかった機能と未確認の機能を示す。起動中と切断後にも試す。再開は機能ごとに行う。送信済みの内容は取り消せない。 |
| 停止の範囲 | `stop_voice`は再生中と順番待ちの読み上げに加え、試聴と仮想マイクの確認も止める。一括停止でもこの処理を使う。ミュートだけなら認識は続く。一括停止ではミュート、ボイスチェンジャー、チャット読み取り、手動送信、通常のAI対話は変えない。ボイスチェンジャーや通常の対話がマイクを使い続ける場合は機能名を示す。`native/ui-vr/src/routes.rs`のVR画面は未接続の試作で、停止操作が変えるのは画面内の状態だけである。ボイスチェンジャーとチャット読み取りのスイッチもオフにし、翻訳は変えない。「すべて停止」という名前は避ける。 |
| 代理会話 | 聞き取りを止めると代理会話も終了する場合がある。「聞き取りを停止しました。代理会話も終了する場合があります」と示す。猶予中に代理会話が独自にマイクの音量を監視し始めた場合も表示する。終了を確認してから表示を切り替える。 |
| 聞き取りの確認 | 通常とリアルタイムの聞き取りが両方ともオフだと最初に確認した時点から計る。確認の間隔は1秒以上（`CHECK_EVERY`）。確認時にどちらかがオンの場合だけ計時を解除する。計時開始から5秒以上経過した確認時に両方ともオフなら、`ListeningFailed`で代理会話が終了する。確認時に復帰を観測できる場合と、確認の合間に復帰して再停止する場合を試す。後者では最初に停止を確認した時点から計時を続ける。 |
| 長押し | 通常のマイク入力と同じ開始条件を確かめて認識中と示す。連続入力中と開始待ちは長押しを受け付けない。連続入力には`toggle_transcription_send`を使う。長押し中は停止を優先し、連続入力に移らない。送信設定は保ち、押す前の録音や解放後の音を除いて押していた間の音声だけを確定する。取り消したときは未確定の入力を捨てる。 |
| 通知 | `native/platform/src/hotkey.rs`の`HotkeyHandler`からアプリの命令キューを経て画面に届くまで、長押し用に押下、解放、取り消しを区別する。既存操作には押下だけを渡す。登録と押下ごとのIDで解放を照合し、どのキーでも1つ離せば終了する。修飾キーを先に離す操作、自動反復、連続した長押し、前の解放の遅着を試す。 |
| OS | Windowsでは`RegisterHotKey`に加え、全キーを追跡して確認の合間の解放と押し直しを検出する。X11では`hotkey_x11.rs`で実際の解放と自動反復を区別し、修飾キーも追う。キー配列が変わったら取り消す。WaylandではKWinとGNOME 48以降のMutterで`Activated`と`Deactivated`の対応、修飾キーの解放、押下の継続を別々に検証する。通知の対だけでは継続を証明できない。確認できない場合は割り当てを保ち、理由を示して項目を無効にする。トグルで代用しない。 |
| 解放通知の欠落 | 入力処理では最後に押下を確認した時点より後の音声をメモリ内だけに保留する。区間全体で全キーの押下が続いたと確認できてから、その区間を認識や外部送信に渡す。通常は最初の1キーを離した時点で区切る。後でキーが押されていても途中の継続の証明には使わない。 |
| 取り消し | 継続を確認できなくなったら未確認区間の音声と未確定の入力を破棄し、取り込みを止めて押下IDと開始待ちを無効にする。接続中も確認に期限を設ける。画面ロック、スリープ、再登録、キー設定、接続断、終了時も同じ手順で取り消す。復帰後は押し直すまで認識しない。接続を保ったまま解放通知だけを落とし、直後に加えた音が認識、外部サービス、再生のどこにも届かないことを確かめる。開始待ちの解放とVRChatの操作中のポータル切断も試す。 |

## 2026年12月13日に決まったこと（判断セット347）

1. 言語の順送りには翻訳エンジンを含む既存の言語プリセット3枠を使います。
2. 一括停止の対象はマイク入力、聞き取り、翻訳、読み上げの4機能です。ボイスチェンジャーとチャット読み取りは対象外です。
3. 長押しはキーの解放と通知が届かない場合の停止を確認できた環境から順に提供します。
