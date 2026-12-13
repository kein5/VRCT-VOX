# Global hotkeys for languages, stopping and microphone input

[日本語版](#言語切り替えと一括停止と長押しのホットキー日本語版)

CPUI proposal, 2026-12-13. Start with the language controls already on the panel. Add group stop and hold to speak once the app can confirm that input has stopped.

## What appears in Settings → Hotkeys

| Proposed action and label | Effect of one press | Why leave it unassigned |
|---|---|---|
| `swap_translation_languages` · Swap my language with the first target | For a change of speaker, exchange the two complete slots of the current preset. Japanese → English and French becomes English → Japanese and French. Target 3 also stays in place. | A stray press changes saved languages even with translation off. |
| `next_language_preset` · Next language preset and translator | For a change of group, select 1 → 2 → 3 → 1, including each preset's targets and translator. Visit identical presets by number. | A preset can change the service that receives text. |
| `stop_recognition_translation_tts` · Stop mic input, listening, translation and text to speech | Stop both directions of speech recognition, turn translation and TTS off and stop current and queued speech. Pressing again keeps them off. | An accidental press during a stream interrupts captions and speech. Let the user choose a key they can reach. |
| `hold_mic_input` · Recognize my voice only while I hold the keys | From idle, recognize microphone audio only while the chord is down. Keep Listening unchanged. | A key used in VRChat could capture speech at home. |

## How to implement and check each action

| Area | Proposed behavior and acceptance check |
|---|---|
| Registration | Add each supported ID to `HOTKEY_ACTIONS` in `native/core/src/config/schema.rs` with a `null` default. Save only the edited `HOTKEYS` entry as a key array or `null`. Older readers reject a map containing an unknown ID. Test upgrade and downgrade with existing assignments and the Quick Chat migration. Preserve the original file if a reader cannot load the map. |
| Settings | In `native/ui/src/hotkeys_page.rs`, put group stop beside Stop speech, the language rows beside translation and hold beside Mic input. Include search, assign, conflict check and clear. Keep keys paused on Hotkeys and Saved phrases. Verify Tab, Escape, visible focus and wrapping in both languages. Register only actions the session can deliver. |
| Languages | Route `AppCommand::Hotkey` through `press_hotkey` in `settings.rs`. Use `swap` and `set_preset` in `language_settings.rs` even with the panel hidden. Read the current tab first. Ignore repeat and further presses while pending. On refusal reread the saved state. Show the confirmed number, languages and translator without taking focus. |
| Translation | Keep `toggle_translation` independent. Both operations cancel current mic work and recheck the translator in `native/core/src/controller/languages.rs`. Check the resulting provider before sending more text. Block an unapproved destination and show why. Never download a missing model on a key press. |
| Other presets | Keep `USAGE_PRESETS` as a multiple selection for visibility. Cycling individual uses would lose combinations. VR route presets can start inputs. Leave those out of the cycle. For a future cycle of complete setups, first define what a setup saves and how to confirm route changes. Reserve no key or ID for it. |
| Group stop | Give the core one stop request with explicit off states. Stop speech immediately, cancel pending starts and held input, discard late results before translation, delivery or playback, and report any switch still on or unconfirmed. Test during startup and after disconnect. Restart each feature separately. Already sent data cannot be recalled. |
| Limits of stop | `stop_voice` clears speech and its queue. Mute silences output while recognition continues. The proposed stop leaves mute, RVC, chat reading, manual sending and independent sessions unchanged. Show what remains active. The VR route action in `routeSwitches.ts` also stops RVC and chat reading but leaves the translation switch alone. Avoid the label "Stop all". |
| Hold | Require the normal Mic input checks and show when listening. Refuse while continuous input is on or starting. Keep `toggle_transcription_send` for continuous use. While held, a request to stop wins and cannot latch the mic on. Keep existing delivery settings. Finalize only audio inside the hold, with no earlier buffer or later samples. Discard unfinished input on cancellation. |
| Events | Extend `HotkeyHandler` in `native/platform/src/hotkey.rs`, the app command queue and UI dispatch with press, release and cancel for holds. Keep existing actions on press only. Match releases to a registration and press ID. End on the first chord member released. Test modifier first, repeat, two rapid holds and stale releases. |
| Backends | Windows needs a separate way to observe release of the registered chord alongside `RegisterHotKey`. X11 already uses `KeyRelease` in `hotkey_x11.rs` to filter repeat. Distinguish real releases and track modifiers. On Wayland require paired activation and deactivation from the portal and verify what happens when a modifier is released. Disable the row with a reason wherever release cannot be verified. Never substitute a toggle. |
| Lost release | Gate capture at the input worker. Expire a hold unless the backend can still confirm it. On lock, suspend, rebind, settings capture, backend loss or shutdown, close the gate and invalidate pending starts. Test release before startup completes and portal loss with VRChat focused. Require a fresh press after recovery. |

## Decisions needed

1. Use the three language presets for cycling, including their translators, or define a separate list of language pairs that keeps the same translator. The existing tabs avoid a second list.
2. Stop the four named functions or extend the action to RVC and chat reading too. The narrower choice preserves independent audio controls. The broader choice needs a label naming the additional functions and tests for both.
3. Offer hold only on verified backends or wait for all supported desktops. The first option lets users on verified systems use it sooner.

---

# 言語切り替えと一括停止と長押しのホットキー（日本語版）

2026年12月13日付のCPUI向け提案です。まずコントロールパネルの言語操作をキーから使えるようにし、一括停止と長押しは停止を確かめられるようになってから加える案です。

## 設定の「ホットキー」に加える操作

| 操作名と表示案 | 1回押したときの動作 | 既定のキーを割り当てない理由 |
|---|---|---|
| `swap_translation_languages`・自分の言語と1つ目の翻訳先を入れ替える | 話し手が変わったときに、今のプリセットの2枠を丸ごと交換。「日本語 → 英語・フランス語」は「英語 → 日本語・フランス語」に変わる。3つ目の翻訳先もそのまま。 | 誤って押すと翻訳がオフでも保存した言語が変わる。 |
| `next_language_preset`・次の言語プリセットと翻訳エンジンに切り替える | 話す相手に合わせて1 → 2 → 3 → 1の順に翻訳先もエンジンも切り替える。同じ内容の枠も番号順に選ぶ。 | 文章の送信先が変わる場合がある。 |
| `stop_recognition_translation_tts`・マイク入力、聞き取り、翻訳、読み上げを停止 | 自分と相手の音声認識、翻訳、読み上げをオフにし、再生中と順番待ちの読み上げも止める。もう一度押しても再開しない。 | 配信中に誤って押すと字幕と読み上げが途切れる。とっさに押せるキーを本人が選ぶ。 |
| `hold_mic_input`・キーを押している間だけ自分の声を認識 | マイク入力がオフのときに、組み合わせたキーをすべて押している間だけ認識する。相手の声の聞き取りは変えない。 | VRChatの操作中に家族の声を拾うおそれがある。 |

## 操作ごとの実装方法と確認項目

| 対象 | 動作案と確認項目 |
|---|---|
| 登録 | `native/core/src/config/schema.rs`の`HOTKEY_ACTIONS`に対応するIDを加え、初期値を`null`にする。`HOTKEYS`では変更した項目だけをキーの配列か`null`で保存する。旧版は未知のIDを含む一覧全体を拒む。更新と旧版に戻す操作の両方で既存の割り当てと小窓のキーの移行を確かめる。読めない場合は元のファイルを保つ。 |
| 設定 | `native/ui/src/hotkeys_page.rs`で一括停止は読み上げ停止の隣、言語の2項目は翻訳の隣、長押しはマイク入力の隣に置く。検索、割り当て、競合の確認、解除に対応する。ホットキーと定型文のページではキーを休止する。Tab、Esc、フォーカスの見え方、日英の折り返しを確かめる。実行できる操作だけを登録する。 |
| 言語 | `AppCommand::Hotkey`を`settings.rs`の`press_hotkey`で受ける。パネルを隠していても現在のタブを読み、`language_settings.rs`の`swap`と`set_preset`を使う。キーの自動反復と応答待ちの連打は無視する。拒否されたら保存値を読み直す。確定した番号、言語、翻訳エンジンをフォーカスを奪わずに示す。 |
| 翻訳 | `toggle_translation`は独立のままにする。どちらの言語操作でも`native/core/src/controller/languages.rs`で処理中のマイク音声を取り消し、翻訳エンジンを再確認する。次の文章を送る前に実際の送信先を確かめる。未承認なら送らずに理由を示す。キーを押しても不足するモデルを取得しない。 |
| ほかのプリセット | `USAGE_PRESETS`は表示する機能を用途別に複数選ぶ設定で、1つずつ巡ると組み合わせが失われる。VRの経路プリセットも入力を開始し得るため順送りから外す。設定一式を切り替える場合は保存対象と経路変更の確認方法を先に決める。専用のキーやIDは予約しない。 |
| 一括停止 | 中核に1回の要求で各機能をオフにするよう伝える。読み上げをすぐ止め、開始待ちと長押しを取り消す。遅れて届いた結果は翻訳、送信、再生の前に破棄する。停止できなかった機能と未確認の機能を示す。起動中と切断後にも試す。再開は機能ごとに行う。送信済みの内容は取り消せない。 |
| 停止の範囲 | `stop_voice`は再生中と順番待ちの読み上げを止める。ミュート中も認識は続く。一括停止ではミュート、声質変換、チャット読み取り、手動送信、独立したセッションは変えず、動作中のものを示す。`routeSwitches.ts`のVRの停止操作は声質変換とチャット読み取りも止めるが、翻訳スイッチは変えない。「すべて停止」という名前は避ける。 |
| 長押し | 通常のマイク入力と同じ開始条件を確かめて認識中と示す。連続入力中と開始待ちは長押しを受け付けない。連続入力には`toggle_transcription_send`を使う。長押し中は停止を優先し、連続入力に移らない。送信設定は保ち、押す前の録音や解放後の音を除いて押していた間の音声だけを確定する。取り消したときは未確定の入力を捨てる。 |
| 通知 | `native/platform/src/hotkey.rs`の`HotkeyHandler`からアプリの命令キューを経て画面に届くまで、長押し用に押下、解放、取り消しを区別する。既存操作には押下だけを渡す。登録と押下ごとのIDで解放を照合し、どのキーでも1つ離せば終了する。修飾キーを先に離す操作、自動反復、連続した長押し、前の解放の遅着を試す。 |
| OS | Windowsでは`RegisterHotKey`に加えて登録したキーの解放を調べる仕組みが要る。X11では`hotkey_x11.rs`が自動反復を除くために使う`KeyRelease`から実際の解放を判別し、修飾キーも追う。Waylandではポータルの開始と終了の通知を対で受け、修飾キーを離した場合も確かめる。解放を確認できない環境では理由を示して項目を無効にする。トグルで代用しない。 |
| 解放通知の欠落 | 音声を取り込む処理で入力を制限し、押下の継続を確認できなければ期限を切って停止する。画面ロック、スリープ、再登録、キー設定、接続断、終了時には入力を閉じて開始待ちも無効にする。起動完了前の解放とVRChatの操作中のポータル切断を試す。復帰後は押し直すまで認識しない。 |

## 判断が要ること

| 判断 | 推奨案と理由 | 別案 |
|---|---|---|
| 1. 順送りの対象 | 翻訳エンジンを含む既存の3枠を使えば、一覧を二重に管理せずに済む。 | エンジンを固定し、言語の組み合わせを別に保存する。 |
| 2. 一括停止の範囲 | 名前に挙げた4機能に絞ると、声質変換を独立して使い続けられる。 | 声質変換とチャット読み取りも止める。表示名に両方を加え、停止を試験する。 |
| 3. 長押しの提供時期 | 解放を確認できた環境から提供すれば、その環境では先に使える。 | 対応する全環境で確認を終えるまで待つ。 |
