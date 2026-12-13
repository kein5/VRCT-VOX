# Accessibility

[日本語版](#アクセシビリティ日本語)

ASTAROT puts captions, text to speech and chat reading into one app, so that people who find hearing, speaking or reading hard can still hold a conversation in VRChat. This page lists the help the app gives, how the app itself tries to be easy to use, and what it cannot do yet.

In 0.9.0 (CPUI with AccessKit), type in the control panel or Quick Chat. The panel keeps all six switches when you filter Settings by use. Stop speech and mute are available on the panel. Its bottom buttons open Settings, close the panel or quit ASTAROT.

The focus ring follows the theme. Use arrow keys, Home and End on sliders. Page Up and Page Down do not change the value. On a closed selection field, Up and Down change the setting immediately. Press Enter or Space to inspect the choices and Escape to close them. Global shortcuts require Windows or X11. Talk AI, the desktop conversation log, Ctrl and drag controls for captions and VR text size buttons are unavailable.

SteamVR receives VR captions and the VR panel as images. Screen readers cannot read them.

> The remaining sections describe 0.8.0 only.

## Help the app gives

### Hearing

- **Real-time captions.** The app turns your microphone and the game's audio into text and shows it in the conversation log. With translation on, the translation is shown as well.
- **Desktop caption overlay.** Lines from the conversation log appear as captions on top of other windows, including VRChat played without a headset. Your own words are blue and other people's words are purple. Clicks pass through the captions to the window below.
- **VR caption overlay.** Captions appear inside SteamVR. You can change where they appear (the headset or either hand), their size, how long they stay and how see-through they are.
- **OBS browser source.** Captions can be added to a stream.
- **Not implemented: notes for sounds.** Notes such as [applause] for sounds that are not speech ([#386](https://github.com/kein5/astarot/issues/386)). No version of the app has this yet.

### Speaking

- **Text to speech (TTS).** The app reads aloud the text you type and the translation of what you said into the microphone. To let people in VRChat hear it, the voice goes through a virtual microphone (a virtual audio cable). On Windows the app cannot create one, so it has to be installed separately.
- **Quick Chat.** A hotkey opens a small input box, so you can send a message without switching to the main window.
- **Voice changer (RVC).** Your voice is changed into the voice of the model you choose. It has its own switch, separate from text to speech.
- **Stop and mute.** Speech can be stopped, and the voice muted, from the main window or with a hotkey.
- **Checking recognized lines before they are sent.** "Check recognized lines before sending" in Speech recognition puts what the microphone recognizes in the message box without translating, reading aloud or sending it to VRChat, so that a misheard line can be corrected or left out first ([#1516](https://github.com/kein5/astarot/issues/1516), from 0.8.0). Held lines still enter the conversation log, so if the desktop caption overlay is on and you share your screen, viewers can see the unedited line on your desktop. It is off by default, and the message box is in the main window.
- **Saved phrases (experimental).** Turn on "Saved phrases" under Settings → Experimental → Features to try, then save up to 8 phrases in advance and send and read aloud each one with its own hotkey ([#445](https://github.com/kein5/astarot/issues/445), from 0.8.0). A phrase can play a sound file you prepared (WAV) instead of being read aloud ([#1746](https://github.com/kein5/astarot/issues/1746)).

### Seeing

- **Chat reading (OCR).** The app reads the text in VRChat's chat bubbles, shows it in the conversation log and the captions, and translates it. Small bubble text can be read there at the size you choose. Version 0.8.0 does not read this text aloud.
- **Font and text size.**
  - Main window: UI size, the log's font size, and the font.
  - Desktop captions: the text size (also Ctrl and + or − while the pointer is over the captions), the background's opacity, and the captions' font.
  - VR: the caption overlay's size, and the text size in the VR UI (A− and A+).
  - OBS browser source: the text size, colour and outline.

### Choosing what the app shows

From version 0.8.0:

- **Captions and reading support.** At the top of Settings, "Used for" chooses where you use ASTAROT (VR, desktop, or both) and what for, and the app shows the switches, pages and settings those uses need. Nothing is turned on or off by the choice. "Captions and reading support" is the use for following other people in the same language: it shows Listening and chat reading, and offers the diarization model (the labels A, B, … for each voice in Listening captions) beside Listening's model. It also brings out of "More settings" the log's font size, the font, the reading aids (hiragana and romaji), and the size, opacity, display time and font of the caption overlays for where you use the app. Combine it with "Silent (text and TTS)" to speak, or with "Translation" for other languages.
- **First-run setup.** On a new install, setup first asks the UI language, where you use ASTAROT and what for. The language changes at once, so the rest of setup is in it. When your choices suggest display settings that are off, one checkbox offers them: captions on the desktop, the one-line captions in VR, and for captions and reading support larger text (desktop captions at 36 px and 80% opacity, the window at 120%). It is not ticked for you, and nothing is applied unless you tick it.
- **Nothing is lost.** What a use does not need is folded, not removed: the settings search opens the fold, and a setting you turned on or changed stays in sight.

## How the app itself tries to be easy to use

- **Keyboard.** The buttons, switches, input boxes and option lists in the main window and settings are made to work with the keyboard. Sliders move with the arrow keys, Page Up, Page Down, Home and End. Option lists open with Enter, Space or the arrow keys and close with Esc. In Settings → Hotkeys you can assign keys to show or hide the window, open Quick Chat, turn translation and voice recognition on or off, stop speech, mute, turn TTS or the voice changer on or off, and control an open Talk AI conversation. No hotkey is assigned at first, and hotkeys pause while the Hotkeys or Saved phrases page is open in Settings.
  - Moving the desktop captions by dragging needs a mouse. Choosing the top or the bottom of the screen in the settings works with the keyboard.
  - The VR UI is used with VR controllers.
- **Focus.** When you move with the keyboard, the selected control gets a blue outline.
- **Contrast.** Light text on a dark background. For some text and background pairs, tests check that the contrast is at least 4.5:1, the WCAG AA level for normal text. Not every screen has been checked.
- **Reduced motion.** When the operating system asks for less motion (on Windows, "Animation effects" turned off), the app stops its animations and transitions.
- **Languages.** The app's screens are in Japanese and English.

## Known limitations

- Screen readers cannot read the VR overlays (the VR captions and the VR UI). They are sent to SteamVR as images. The same lines can be read in the main window's conversation log.
- When a new line reaches the conversation log, screen readers are not told automatically. Move to the log to read it.
- How accurate the captions and chat reading are depends on the microphone, the noise around you, how you speak, the language, and the engine and model you choose. Mistakes happen. Check anything important with the other person.
- The app does not follow the operating system's high-contrast (forced colours) mode.
- "Captions and reading support" only arranges settings the app already has. There is no light or high-contrast theme, chat reading's text is not read aloud, and there is no switch in the app to reduce motion (the app follows the operating system's).
- Using every screen with the keyboard alone has not been checked from end to end.

## Getting help

- To learn how to use the app, see the user guide and [SUPPORT.md](SUPPORT.md).
- If a feature on this page does not work for you, or something is hard to use, open a [bug report](https://github.com/kein5/astarot/issues/new?template=bug_report.yml) or a [feature request](https://github.com/kein5/astarot/issues/new?template=feature_request.yml) and include "accessibility" in the title. Please say what you use (for example a screen reader or the keyboard alone) and where you got stuck.
- Remove personal data, such as voice recordings and chat text, from anything you attach. See [SUPPORT.md](SUPPORT.md).

---

## アクセシビリティ（日本語）

ASTAROT は字幕と読み上げとチャットの読み取りを1つにまとめたアプリです。聞くことや話すこと、文字を読むことに困りごとがある人も VRChat で会話できるようにします。この文書には、アプリが提供する支援と、アプリ自体の使いやすさへの配慮と、まだできないことを書きます。

0.9.0（CPUIとAccessKit）では、パネルかチャット入力の小窓で入力します。用途で設定項目を絞っても、パネルには6個のスイッチが残ります。読み上げの停止とミュートもパネルで操作できます。下部のボタンで設定を開く、パネルを閉じる、アプリを終了する操作ができます。

フォーカス枠の色はテーマに従います。スライダーは矢印キーとHome、Endで調整します。Page UpとPage Downでは値は変わりません。閉じた選択欄で上下の矢印キーを押すと、すぐに設定が変わります。候補を見るにはEnterかスペースで開き、Escで閉じます。グローバルショートカットはWindowsかX11で使えます。おしゃべりAI、デスクトップの会話ログ、字幕のCtrl操作とドラッグ、VRの文字サイズボタンは使えません。

VR字幕とVRパネルは画像としてSteamVRに送るため、スクリーンリーダーで読み取れません。

> 以下は0.8.0だけの説明です。

### アプリが提供する支援

#### 聞こえの支援

- リアルタイム字幕：マイクの声とゲームの音声を文字にして、会話ログに出します。翻訳を有効にすると訳文も出ます。
- デスクトップの字幕オーバーレイ：会話ログの文をほかのウィンドウの上に字幕として重ねます。ヘッドセットを使わない VRChat の画面にも出せます。自分の発言は青、相手の発言は紫の文字です。字幕はクリックを通すので、下のウィンドウをそのまま操作できます。
- VR の字幕オーバーレイ：SteamVR の中に字幕を出します。出す位置（ヘッドセットか左右の手）と大きさ、表示時間、透明度を変えられます。
- OBS ブラウザソース：配信の画面に字幕を出せます。
- 音の注記（未実施）：話し声でない音に、[拍手] のような注記を字幕で付ける機能です（[#386](https://github.com/kein5/astarot/issues/386)）。どの版にもまだありません。

#### 話すことの支援

- テキスト読み上げ（TTS）：入力した文と、マイクで話した内容の訳文を読み上げます。VRChat の相手に届けるには、声を仮想マイク（仮想ケーブル）に通します。Windows ではアプリが仮想マイクを作れないので、別に入れる必要があります。
- 入力の小窓（Quick Chat）：ホットキーで小さな入力欄を開きます。メイン画面に切り替えずに文を送れます。
- ボイスチェンジャー（RVC）：自分の声を選んだモデルの声に変えて届けます。読み上げとは別のスイッチで入り切りできます。
- 停止とミュート：読み上げの停止とミュートは、メイン画面からもホットキーからもできます。
- 認識した文を送る前に確かめる：音声認識の「認識した文を送る前に確かめる」で、マイクで認識した文を翻訳・読み上げ・VRChat 送信に回さずメッセージ入力欄に入れます。聞き違えた文は、送る前に直すか、送らずにおけます（[#1516](https://github.com/kein5/astarot/issues/1516)、0.8.0 から）。保留中の文も会話ログには出るため、デスクトップの字幕オーバーレイをオンにして画面を共有しているときは、直す前の文が共有先の画面に出ます。既定はオフで、入力欄はメイン画面にあります。
- 定型文（実験的機能）：設定の「実験的機能」→「試せる機能」で「定型文」をオンにし、登録しておいた 8 つまでの文をそれぞれのホットキーから読み上げて送ります（[#445](https://github.com/kein5/astarot/issues/445)、0.8.0 から）。読み上げの代わりに、用意した音声ファイル（WAV）を流すこともできます（[#1746](https://github.com/kein5/astarot/issues/1746)）。

#### 見えの支援

- チャット読み取り（OCR）：VRChat のチャットの吹き出しの文字を読み取って、会話ログと字幕に出し、翻訳します。吹き出しの小さな文字を好きな大きさで読めます。読み取った文の読み上げは、0.8.0 ではできません。
- 文字の大きさと書体
  - メイン画面：UI サイズ、ログのフォントサイズ、使用フォント
  - デスクトップの字幕：字幕の文字の大きさ（字幕の上にマウスを置いて Ctrl と「+」か「-」でも変えられます）、字幕の背景の濃さ、字幕の書体
  - VR：字幕オーバーレイのサイズ、VR UI の文字の大きさ（A− と A＋）
  - OBS ブラウザソース：文字の大きさ、色、縁取り

#### 表示するものを選ぶ

0.8.0 から入りました。

- 字幕・読み取り支援：設定の上の「用途」で、ASTAROT を使う場所（VR、デスクトップ、両方）と何に使うかを選ぶと、その用途に要るスイッチ、ページ、設定を出します。選んでも、機能のオンとオフは変わりません。「字幕・読み取り支援」は、同じ言語の相手の話を追うための用途です。聞き取りとチャット読み取りを出し、聞き取りのモデルの隣に話者分離のモデル（聞き取りの字幕で声ごとに付く A、B…の印）への案内を出します。また、ログのフォントサイズ、使用フォント、読みの補助（ひらがなとローマ字）、使う場所の字幕オーバーレイの大きさ、濃さ、表示時間、書体を「詳細設定」の外に出します。話すには「無言勢」を、ほかの言語には「翻訳」を一緒に選びます。
- 初期設定：新しく入れたときは、初期設定が最初に UI の言語、使う場所、何に使うかを尋ねます。言語はすぐに切り替わるので、そのあとの初期設定はその言語で読めます。選んだものに合う表示の設定でオフのものがあれば、1 つのチェックボックスで勧めます。デスクトップの字幕、VR の 1 行の字幕、字幕・読み取り支援では大きな文字（デスクトップの字幕を 36px・不透明度 80%、ウィンドウを 120%）です。チェックは自分で入れるまで入らず、入れなければ何も変わりません。
- 見失わない：用途で使わない部分は、消さずに折りたたみます。設定の検索はその折りたたみを開き、オンにしたり変えたりした設定は見えるところに残ります。

### アプリ自体の配慮

- キーボード：メイン画面と設定画面のボタン、スイッチ、入力欄、選択肢は、キーボードで操作できるように作っています。スライダーは矢印キーと Page Up、Page Down、Home、End で動きます。選択肢の一覧は Enter か Space か矢印キーで開き、Esc で閉じます。設定の「ホットキー」では、ウィンドウの表示と非表示、入力の小窓、翻訳と音声認識のオンとオフ、読み上げの停止、ミュート、TTS とボイスチェンジャーのオンとオフ、おしゃべりAIの対話中の操作にキーを割り当てられます。最初はどれも割り当てていません。設定の「ホットキー」または「定型文」のページを開いている間は、ホットキーは一時停止します。
  - デスクトップの字幕をドラッグで動かすには、マウスが要ります。設定で字幕を画面の上か下に出す選択は、キーボードでもできます。
  - VR UI は VR のコントローラーで操作します。
- フォーカスの表示：キーボードで移動すると、選んでいる部品に青い枠が付きます。
- コントラスト：暗い背景に明るい文字の配色です。一部の文字と背景の組み合わせは、コントラスト比が 4.5:1 以上（WCAG の AA の基準）あることをテストで確かめています。すべての画面を確かめたわけではありません。
- 動きを減らす：OS で動きを減らす設定にすると（Windows では「アニメーション効果」をオフ）、アプリのアニメーションと画面の移り変わりを止めます。
- 言語：画面の表示は英語と日本語です。

### 既知の制限

- VR のオーバーレイ（VR の字幕と VR UI）は、スクリーンリーダーでは読めません。SteamVR に画像として渡しているためです。同じ文はメイン画面の会話ログで読めます。
- 会話ログに新しい文が届いても、スクリーンリーダーには自動で知らせません。ログの欄に移動して読んでください。
- 字幕とチャット読み取りの精度は、マイク、周りの音、話し方、言語、選んだエンジンとモデルで変わります。誤りが出ることがあります。大事な内容は相手に確かめてください。
- OS のハイコントラスト（強制カラー）の表示には対応していません。
- 「字幕・読み取り支援」は、アプリにすでにある設定を並べ直すだけです。明るいテーマやハイコントラストのテーマはなく、チャット読み取りの文は読み上げず、動きを減らすアプリの中のスイッチもありません（OS の設定に従います）。
- すべての画面をキーボードだけで通して操作できるかは、まだ確かめ終えていません。

### 困ったときは

- 使い方はガイドと [SUPPORT.md](SUPPORT.md) を見てください。
- この文書にある配慮が使えないときや、使いにくいところがあるときは、[不具合の報告](https://github.com/kein5/astarot/issues/new?template=bug_report.yml)か[機能の要望](https://github.com/kein5/astarot/issues/new?template=feature_request.yml)を出してください。タイトルに「accessibility」と入れてください。使っているもの（スクリーンリーダー、キーボードだけ、など）と、どこで困ったかを書いてもらえると助かります。
- 添付するものからは音声やチャットの本文などの個人情報を取り除いてください。詳しくは [SUPPORT.md](SUPPORT.md) にあります。
