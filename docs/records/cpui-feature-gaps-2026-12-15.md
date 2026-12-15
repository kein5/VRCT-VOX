# Desktop and VR controls after the CPUI switch, 2026-12-15

[日本語版](#cpui移行後のデスクトップとvrの操作日本語版)

This source review compares `v0.9.0` (`e39b4d0b3`) with `main` at `3e7ce5642`. Paths refer to the latter under `native/`. The last column separates the 0.10.0 scope from what needs testing on a real PC. The review did not run the app.

| Control | What the code does | Scope and checks left |
|---|---|---|
| Typing in the main window | Both versions open Settings. The control panel and Quick Chat each send from a separate window (`ui/src/settings.rs`, `control_panel_ui` and `quick_chat_ui`). | Leave the main input out. Opening and closing Quick Chat on Windows beta.2 did not test sending from either window. |
| Global hotkeys on Wayland | Both versions register keys on Windows and X11 only. `platform/src/portal.rs` has GlobalShortcuts transport, but `app/src/hotkeys.rs` skips registration on Wayland. | Required for 0.10.0. Check desktop registration and action dispatch even when another app has focus. |
| Screen selection on Wayland | Both versions install `NoopScreenShare` in `platform/src/lib.rs`. Starting a share returns Unsupported. The ScreenCast transport and the frame reader in `ocr-runtime/src/capture/portal.rs` cannot start a share from the UI. | Required for 0.10.0. Check selection, consent, cancellation and ending a share on native Wayland. XWayland capture uses a separate path. |
| Switching routes in VR | 0.9.0 shows the latest caption and lets you recall the panel. On main you can also see the plan, activity, save progress and warnings, stop saving and stop all. In `app/src/vr_panel.rs`, Stop all calls `switch(controller, None)`. | Outside 0.10.0. The live page in `ui-vr/src/page.rs` offers no way to select another route. Choose a plan on the desktop. |
| Desktop conversation log | Neither version lists earlier messages on the desktop. If the core refuses a message, `ui/src/message_box.rs` restores it while the field is empty. | Outside 0.10.0. Captions, the VR display and saved files do not provide a scrollable conversation in the app. |
| Japanese input | `ui/src/quick_chat.rs` ignores Enter and Escape during composition. The panel uses the field's submit event. `ui/tests/ime_and_config.rs` simulates composition, clause selection, commit and saving in Settings. It checks that the IME input area moves to the right (`ime_area.x` increases) after commit. | Check unintended sends, reconversion and candidate window placement in both message fields with Windows IME, Fcitx/Mozc and IBus. The ordinary fields do not call `message_box/conversion.rs`. |
| Accessibility | `ui/src/panel.rs` sets the Tab order and names the input. `app/tests/control_panel.rs` checks a live AccessKit status. Windows beta.2 exposed elements to UI Automation and allowed scaling back from 200% to 100%. | Check a complete task and explanations for disabled controls with a screen reader. SteamVR receives images of captions and controls, beyond a screen reader's reach ([Accessibility](../../ACCESSIBILITY.md)). |

---

# CPUI移行後のデスクトップとVRの操作（日本語版）

2026年12月15日に`v0.9.0`（`e39b4d0b3`）と`main`（`3e7ce5642`）のソースを比較しました。表のパスは後者の`native/`からの相対パスです。右端の欄では0.10.0の対応予定と実機での確認事項を分けました。今回アプリは起動していません。

| 操作 | 実装で確認したこと | 対応予定と残る確認 |
|---|---|---|
| メイン画面の会話入力 | 両版ともメイン画面には設定が開きます。操作パネルとQuick Chatにはそれぞれ別の窓から送信する処理があります（`ui/src/settings.rs`の`control_panel_ui`と`quick_chat_ui`）。 | メイン画面に入力欄は戻しません。Windows版beta.2で確認したのはQuick Chatの開閉までで、どちらの窓からも送信は未確認です。 |
| Waylandのグローバルホットキー | 両版ともキーを登録するのはWindowsとX11だけです。`platform/src/portal.rs`にGlobalShortcutsの通信処理がありますが、`app/src/hotkeys.rs`はWaylandで登録を見送ります。 | 0.10.0で必須です。デスクトップに登録し、別のアプリにフォーカスがあるときも操作できるか確かめます。 |
| Waylandの画面選択 | 両版の`platform/src/lib.rs`は`NoopScreenShare`を使い、共有開始時にUnsupportedを返します。ScreenCastの通信処理と`ocr-runtime/src/capture/portal.rs`のフレーム読み取り処理だけでは画面から共有を開始できません。 | 0.10.0で必須です。ネイティブWaylandで選択、許可、取り消し、共有終了を確かめます。XWaylandでの取得は別経路です。 |
| VRの経路切り替え | 0.9.0では最新の字幕を表示し、パネルを呼び戻せます。mainでは計画名、稼働状況、保存の進み具合と警告も表示し、保存の停止と全停止ができます。`app/src/vr_panel.rs`の全停止は`switch(controller, None)`を呼びます。 | 0.10.0の対象外です。実際に使う`ui-vr/src/page.rs`の画面では別の経路を選べません。計画はデスクトップで選びます。 |
| デスクトップの会話ログ | 両版とも過去の発言の一覧はありません。送信を拒まれたときは、入力欄が空なら`ui/src/message_box.rs`が文を戻します。 | 0.10.0の対象外です。字幕、VR表示、ファイル保存のいずれでもアプリ内で会話をさかのぼれません。 |
| 日本語入力 | `ui/src/quick_chat.rs`は変換中のEnterとEscを無視します。操作パネルは入力欄の送信イベントを使います。`ui/tests/ime_and_config.rs`は設定欄で未確定文字、文節の選択、確定と保存を模擬入力で検査します。確定後にIMEの入力領域のX座標（`ime_area.x`）が増えることも確かめます。 | 両方の会話入力欄でWindows IME、FcitxとMozcの組み合わせ、IBusを使い、誤送信、再変換、候補ウィンドウの位置を確かめます。通常の入力欄は`message_box/conversion.rs`を呼びません。 |
| アクセシビリティ | `ui/src/panel.rs`にTabの移動順と入力欄の名前があり、`app/tests/control_panel.rs`でAccessKitの状態通知を検査します。Windows版beta.2ではUI Automationで要素を取得し、倍率を200%から100%に戻せました。 | 読み上げソフトで一連の操作ができるか、操作できない理由が伝わるかは未確認です。SteamVRに渡す字幕と操作画面は画像のため読み上げられません（[アクセシビリティ](../../ACCESSIBILITY.md)）。 |
