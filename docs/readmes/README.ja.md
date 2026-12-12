<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../brand/astarot/logo-horizontal-dark.png">
    <img src="../brand/astarot/logo-horizontal-light.png" width="480" alt="ASTAROT: Speech, Translation, Accessibility, Revoicing &amp; OCR Toolkit">
  </picture>
</h1>

<p align="center">
  <strong>VRChatで会話に字幕を付けたり、翻訳したメッセージを音声で届けたりできます。</strong>
</p>

<p align="center">
  <a href="https://github.com/kein5/astarot/actions/workflows/voice-tests.yml?query=branch%3Amain"><img alt="LinuxとWindowsでの試験（main）" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/voice-tests.yml?branch=main&event=push&label=tests"></a>
  <a href="https://github.com/kein5/astarot/releases/latest"><img alt="最新の正式版" src="https://img.shields.io/github/v/release/kein5/astarot?label=release"></a>
  <a href="/LICENSE"><img alt="ライセンス: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <a href="https://kein5.github.io/astarot/ja/guide/requirements"><img alt="対応OS: WindowsとLinux" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-blue"></a>
  <br>
  <a href="https://discord.gg/2kd3MSTnbE"><img alt="Discordのサーバー" src="https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white"></a>
  <a href="https://github.com/kein5/astarot/releases"><img alt="GitHub Releasesからのダウンロード数" src="https://img.shields.io/github/downloads/kein5/astarot/total?label=downloads"></a>
  <a href="/src-tauri/Cargo.toml"><img alt="アプリのRustのedition" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fsrc-tauri%2FCargo.toml&query=%24.package.edition&label=rust%20edition&color=blue"></a>
  <a href="/mise.toml"><img alt="mise.tomlで固定したRustのツールチェーン" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fmise.toml&query=%24.tools.rust.version&label=rust%20toolchain&color=blue"></a>
</p>

<p align="center">
  <a href="https://github.com/kein5/astarot/releases/latest">ダウンロード</a> · <a href="#使い始めるには">使い始めるには</a> · <a href="https://kein5.github.io/astarot/ja/guide/tasks">使い方</a> · <a href="#パフォーマンス">パフォーマンス</a> · <a href="../../README.md">English</a>
</p>

<p align="center">
  <img src="images/translation-ja.webp" width="54%" alt="デスクトップの翻訳設定">
  <img src="images/vr-io-flow-ja.webp" width="43%" alt="VRの「入力と出力」">
  <br><sub>デスクトップの翻訳設定 · VRの「入力と出力」</sub>
</p>

ASTAROT（旧名VRCT-VOX）は音声認識（ASR）、読み上げ（TTS）、ボイスチェンジ（RVC）、チャット読み取り（OCR）、翻訳をまとめたVRChat向けのデスクトップアプリです。[VRCT](https://github.com/misyaguziya/VRCT)をもとに[kein5](https://github.com/kein5)が開発しています。**VRCTの公式版ではなく、VRCTの開発者やVRChatが承認したものでもありません。**

## できること

- **リアルタイム字幕**: 同梱のspeech.cppの音声認識サーバーで自分のマイクとほかのプレイヤーの声を文字にします。
- **翻訳した発声**: チャット入力や確定した翻訳を[speech.cpp](https://github.com/nyosegawa/speech.cpp)のTTS（日本語はIrodori-TTS、ほかの言語はQwen3-TTS）で読み上げ、VRChatが使う仮想マイクに流します。音声とOSCのチャット文字は別々に設定できるので、自分の声はそのままに、翻訳の音声と文字を足すといった使い方ができます。
- **ボイスチェンジ**: RVCでマイクの声を変換します。WindowsとLinuxではライセンスとサイズを確認したうえで、実行環境をアプリから取得できます。CUDAでの変換にはGeForce GTX 16・RTX 20シリーズ以降のGPUとドライバー580以降が必要です。Windowsでは0.6.0から、DirectX 12対応のGPUもDirectMLで使えます。CPUでも処理が間に合えば変換できますが、声は遅れて届きます。Seed-VCは0.5.0で廃止しました。保存してあったSeed-VCの設定はRVCに切り替わります。
- **TranslateGemmaでの翻訳**: TranslateGemmaのGGUFファイルを自分で追加し、llama.cppのサーバー（Vulkan版）でお使いのPCの中で翻訳します。サーバーは同意のあとにアプリが取得します。ファイルを追加する前に、Gemmaの利用規約を確かめるチェックがあります。
- **おしゃべりAI**: 画面を見せながら、AIと声で話します（「設定」→「おしゃべりAI」）。対話の相手は外部のサービスで、OpenAI Realtime、Gemini Live、自分で動かすvLLM-Omniのサーバーから選びます。声や画面を送るのは、「対話を始める」を押して同意したときだけです。

<details>
<summary>音声エンジン、モデルの取得、Linux対応</summary>

- **アプリ内のVOICEVOXと外部のエンジン**: VOICEVOX COREを使ってASTAROTの中で日本語を読み上げます（「設定」→「テキスト読み上げ（TTS）」の「VOICEVOX（アプリ内）」）。利用条件に同意すると、VOICEVOXのGitHub公式リリースから実行環境と声のパックを取得します。お使いのPCで動かしているVOICEVOX、AivisSpeech、SHAREVOX、COEIROINKにも「外部のサーバーとエンジン」から接続できます。声のクレジットはそれぞれの規約のとおりに表記してください。
- **モニター出力**: 同じ読み上げ音声を自分のスピーカーやヘッドホンでも聞けます（任意）。
- **同梱サーバー**: 同梱のspeech.cppのサーバーは、メイン画面のスイッチを入れたときや設定で「試聴」を押したときに自動で起動します。
- **モデルの取得**: Irodori-TTS、Qwen3-TTS、RVCの既定モデル、翻訳のモデル（M2M100、NLLB-200）と、speech.cppが扱う音声認識モデル（Qwen3-ASR、ReazonSpeech、Haas-jaなど）を、ライセンスと容量を確認して同意したうえでHugging Faceから取得できます。サイズとSHA-256を検証し、待機中でパス欄に未保存の編集がなく取得中に保存済みパスが変わっていなければ取得完了時に自動で反映します（保留された場合は自動で再試行しないためカードの「モデルパスを適用」や「このモデルを使う」で反映し、音声認識はマイク入力のモデルが未設定のときだけ自動反映して設定済みなら「このモデルを使う」で入力を選びます）。GPUとGPUのメモリに応じて標準・軽量モデルの目安を出しますが、動作を保証するものではありません。
- **Linux対応**: Waylandでのグローバルショートカット（XDG portal）、PipeWireの仮想マイクとマイク選択、AppImageでの日本語入力（fcitx/Mozc、ibus）に対応しています。VR UI、Waylandネイティブのウィンドウを共有するチャット読み取り、音声タイピングモードの貼り付け（X11/XWaylandのウィンドウ）も使えます。

RVCには音声モデルのほかに実行環境、HuBERT、RMVPEが必要です。[モデル取得の仕様](/docs/internals/model-downloads.md)と、Windowsでは[Windowsで音声機能を使う](/docs/internals/local-setup-windows.md)、Linuxでは[Linuxの手順](/docs/internals/local-setup-linux.md)を参照してください。

</details>

## 使い始めるには

1. [動作環境](https://kein5.github.io/astarot/ja/guide/requirements)を確認し、[GitHub Releases](https://github.com/kein5/astarot/releases/latest)からお使いのOSに合うファイルをダウンロードします。
2. [インストール](https://kein5.github.io/astarot/ja/guide/install)後にASTAROTを開き、初期設定で言語と使う場所、使いたい機能を選びます。
3. 訳文をチャットボックスに送るには、[VRChatでOSCを有効にし](https://kein5.github.io/astarot/ja/guide/first-setup)、ASTAROTで自分と相手の言語を選んで「翻訳」をオンにします。

## 配布状況

最新の版は **[GitHub Releases](https://github.com/kein5/astarot/releases/latest)** にあります（上のreleaseのバッジに番号が出ます）。バージョン番号は本家VRCT（3.x）とは別に0.1.0から数えます。ベータ版、正式版、パッチ版はいずれも`main`から切る`release/X.Y`ブランチから公開します。

- **Linux**: AppImage、tar.gz、deb、rpm（x64、Vulkan）。0.5より前の版は、CachyOS（KDE Plasma Wayland）で実際のモデルを使って試験しました。
- **Windows**: インストーラーとzip。どのPCも同じ配布物です（0.5系のリリースには、同じ中身のCUDA版のzipもあります）。0.5より前の版は、Windows 11の実機で実際のモデルを使って試験しました（[検証記録](/docs/records/windows-voice-report.md)）。電子署名がないため、初回起動時にSmartScreenの警告が出ます。

いまの版で配布形式と機能ごとにどこまで確かめたか、CIで確かめたことと実機で確かめたことの違いは、**[対応環境と検証の範囲](https://kein5.github.io/astarot/ja/guide/support)** にあります。

ダウンロードしたファイルは`SHA256SUMS-*`で確認できます（WindowsのZIPにはインストーラー用の個別`.sha256`も付きます。いずれも電子署名ではありません）。インストーラー版とAppImage版は、署名を確かめてからアプリ内で更新します。ZIP版とtar.gz版は新しい版を知らせるだけで、deb・rpmはパッケージマネージャーで更新します。AURでの配布は予定していますが、まだ登録していません。

どのリリースのファイルをコード署名に出し、誰が署名を承認するかは、**[コード署名のポリシー（Code signing policy）](https://kein5.github.io/astarot/ja/guide/code-signing)** にあります。

次の制限があります。

- チャット読み取り（OCR）にはモデルが必要ですが、同梱していません。利用条件に同意したうえで、設定の「チャット読み取り」で取得してください。LinuxではVRChatのウィンドウをXWayland経由で読み取ります。Waylandネイティブのウィンドウ（gamescopeの中のVRChatなど）は、ウィンドウを共有すると読み取れます。設定の「チャット読み取り」で「ウィンドウを共有…」を押すと、デスクトップのウィンドウ選択画面が開きます。
- LinuxのVR UIと、VRヘッドセットの画面のチャット読み取りは、SteamVRの代わりになる試験用の仕組みでだけ確認しました。実際のヘッドセットでは確認していません。Linux版の動作確認はKDE Plasma（Wayland）だけです。
- Google・Bing・PapagoのWeb翻訳は使えません（ライセンスの項を参照）。

## ドキュメント

- [English README](../../README.md)
- [TTSの手引き：日本語の文を読み上げる](/docs/internals/tts-quickstart-ja.md)
- [トラブルシューティング](/docs/internals/troubleshooting.md)
- [アクセシビリティ：聞く・話す・読むことの支援と既知の制限](/ACCESSIBILITY.md#アクセシビリティ日本語)
- [モデル取得とGPU・VRAMの目安](/docs/internals/model-downloads.md)
- [本家VRCTのドキュメント](https://misyaguziya.github.io/VRCT-Docs/)（本家アプリの説明で、ASTAROTの音声機能は含みません）

## パフォーマンス

### Windowsでの音声認識と翻訳

2026年12月13日にCore i7-1255UとGeForce RTX 3060 Tiを搭載したWindows 11のPC1台で測りました。上下のグラフで目盛りの幅が異なります。

![ウォームアップ後の1発話あたりの認識時間の中央値（ASTAROT 93.8 ms、TTS Voice Wizard 100.2 ms、VRCS 110.4 ms、VRCT 1,244.3 ms）と1文あたりの日英翻訳時間の中央値（ASTAROT 366.5 ms、VRCT 685.7 ms）。](images/speech-translation-ja.svg)

**音声認識**ではアプリによってモデルや実行方式が異なります。ASTAROT（speech.cpp 0.16.0）とVRCSはQwen3-ASR 0.6B Q8_0をVulkanで実行しました。TTS Voice WizardはWindows標準の音声認識を使い、VRCTはWhisper baseをCPUで実行しました。

**日英翻訳**ではASTAROTとVRCTのどちらも同じPC上でNLLB-200 distilled 600M int8をCPUの4スレッドで実行しました。

### Linuxでの画面の試作

ASTAROTの画面に使うライブラリを選ぶため、2026年12月5日にLinux（Wayland）のPC1台でCPUIとTauriを使い、[同じ設定画面を試作して比べました](../records/ui-base-prototypes-2026-12-05.md)。ASTAROTのネイティブ版にはCPUIを採用しました。グラフは試作時の測定結果です。測定中は同じPCでミューテーションテストも実行していました。残る6種類を測った12月13日はPCの負荷が違うため、測定日をまたいで単純には比較できません。

![初回描画までの時間と待機時のPSS · CPUI 0.1.3 (18.1 ms, 23.0 MiB) · Tauri 2.12.5 (285.3 ms, 349.7 MiB) · Slint 1.19.1 (93.7 ms, 113.3 MiB) · egui 0.37.0 (163.7 ms, 159.6 MiB) · iced 0.14.0 (169.2 ms, 156.1 MiB) · GPUI 0.2.2 (173.2 ms, 210.0 MiB) · zgui 0.1.0 (177.2 ms, 162.3 MiB) · NativeShell 0.1.12 (770.6 ms, 192.7 MiB)](images/prototypes-ja.svg)

初回描画までの時間は5回、起動8秒後の全プロセスのメモリ使用量（PSS）は3回測り、それぞれの中央値を示しました。Tauriの試作にはReactを使わず、静的なHTMLを使いました。

NativeShellの試作にはRustとDartに加え、NativeShell 0.1.12の公開当時の安定版だったFlutter 2.5.3を使いました。Runeにはプレリリース版しかなく、安定版がなかったため測定対象から外しました。

### VRChatに字幕が届くまでの時間

2026年11月にはSurface Laptop 5と外付けのRTX 3060 Tiを使い、8つのアプリで話し終わってからVRChatに字幕が届くまでの時間を測りました。測定条件と結果は[Issue #558](https://github.com/kein5/astarot/issues/558)にあります。

## 名称と保存先

0.7.0から、実行ファイル、パッケージ、リリースのファイルもASTAROTの名前になりました。実行ファイルは`astarot`（Windowsでは`astarot.exe`）、debとrpmのパッケージは`astarot`です。リリースのファイルは`ASTAROT.zip`、`ASTAROT_setup.exe`、`ASTAROT-<version>-linux-x64-release.*`で、アプリIDは`io.github.kein5.astarot`です。0.6.xまでは`vrct-vox`、`VRCT-VOX`、`io.github.kein5.vrct-vox`でした。0.7.xのリリースには、古い名前のリリースのファイルの写しも入っていました（0.8.0で廃止）。更新すると、インストールも新しい名前に移ります。Windowsのインストーラーは`vrct-vox.exe`を置き換え、`%LOCALAPPDATA%\VRCT-VOX`のインストールを`%LOCALAPPDATA%\ASTAROT`へ移します。debとrpmでは、`astarot`のパッケージが`vrct-vox`のパッケージを置き換えます。Linuxでは、0.6.0から設定とデータを`astarot`ディレクトリ（`~/.config/astarot`と`~/.local/share/astarot`）に保存します。0.6.0以降の最初の起動で、0.5.xの`vrct-vox`ディレクトリをそこへ移し、古い名前のリンクを残します。詳しくは[名称と識別子](/docs/internals/project-rename.md)を参照してください。

## プライバシーとモデル

ASTAROTはオフにしない限り、2種類の利用状況の通知をASTAROTの受信サーバーへ送ります（「設定」→「高度な設定」の「利用状況を送信する」）。起動したこと（1日に1回）と、エラーの種類を表す固定のコード（同じコードにつき1日に1回）です。どちらにもアプリのバージョン、OSの種類とバージョン、表示言語、PCの構成（CPU、メモリ、GPUとそのドライバのバージョン）が付きます。送られる内容はアプリの「送信される内容を見る」でそのまま確かめられます。会話の文字や音声、マイクやスピーカーの名前、ユーザー名は送りません。最初に出るお知らせに答えるまでは何も送りません。本家VRCTのAptabaseのテレメトリーは使いません（本家の古いキーファイルが残っていても送信しません）。ユーザーが選んだ翻訳サービスや音声サービスには、送った文字や音声が届きます。利用状況の送信を止めても、すべての機能がオフラインになるわけではありません。詳しくは[プライバシー](/site/ja/guide/privacy.md)を参照してください。

モデルは同梱していません。TTS・音声認識・RVCのモデルは、ユーザーが求めたときだけ取得するか、ユーザー自身が用意します。配布物にはOCRの重みを一切入れていません。本家のチャット欄検出モデルはforkの配布物に含めることが許されていないため、0.2.0でリポジトリからも消しました。0.1.0までのコミットには、その[利用条件](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.txt)のもとでモデルが残っているので、古いソース一式をそのまま配布しないでください。検証用の音声Mia2026は配布しません。同梱のspeech.cpp本体にはそれぞれの表記があり、モデルのライセンスはモデルごとに異なります。

## 開発への参加

不具合の報告や質問は **[Issues](https://github.com/kein5/astarot/issues)** へ、OS・バージョン・再現手順と、個人情報を除いたログを添えてお寄せください。脆弱性は[SECURITY.md](/SECURITY.md)の手順で非公開に報告してください。ASTAROTについての問い合わせを本家VRCTの開発者へ送らないでください。

## 開発

開発に使うNode、Rust、Python、uv、Cocogittoの版は`mise.toml`で固定していて、[mise](https://mise.jdx.dev/)で入れます（`mise install`）。よく使う手順もmiseのタスクにしてあり、`mise tasks`で一覧を見られます。`mise run doctor`で開発環境を確認し、検査用の依存を`mise run setup:headless`、UIの依存を`mise run setup:ui`で入れます。`mise run check`で開発ツールとNodeのテスト、lintを実行します。音声・バックエンド・Rustの検査、ブラウザでのテスト、Cocogittoは[開発ガイド](/docs/development.md)を、ブランチ、コミットメッセージ、PRの決まりは[CONTRIBUTING.md](/CONTRIBUTING.md)を参照してください。

正式版ごとの変更は[CHANGELOG.md](/CHANGELOG.md)にあります（0.2.0から）。ベータ版と、それより前のリリースは[GitHub Releases](https://github.com/kein5/astarot/releases)にあります。

- [ビルドとCIのガイド](/docs/readme_build.md)
- [Linuxのビルドパイプライン](/docs/internals/linux-build-pipeline.md)と[AppImage](/docs/internals/appimage.md)
- [配布候補と下書きの手順](/docs/internals/release-candidates.md)
- [音声機能のライセンスと配布の範囲](/docs/internals/licensing.md)

## Tech Stack

Backend<br>
[![rust](https://img.shields.io/badge/-rust-2b2b2b?style=flat-square)](https://github.com/rust-lang/rust) [![tauri](https://img.shields.io/badge/-tauri-2b2b2b?style=flat-square)](https://github.com/tauri-apps/tauri) [![speech.cpp](https://img.shields.io/badge/-speech.cpp-2b2b2b?style=flat-square)](https://github.com/nyosegawa/speech.cpp) [![llama.cpp](https://img.shields.io/badge/-llama.cpp-2b2b2b?style=flat-square)](https://github.com/ggml-org/llama.cpp) [![onnx runtime](https://img.shields.io/badge/-onnx%20runtime-2b2b2b?style=flat-square)](https://onnxruntime.ai/)

ネイティブUI · [CPUI](https://github.com/DEEIX-AI/cpui)

Tauriのフロントエンド<br>
[![typescript](https://img.shields.io/badge/-typescript-2b2b2b?style=flat-square)](https://github.com/microsoft/TypeScript) [![react](https://img.shields.io/badge/-react-2b2b2b?style=flat-square)](https://github.com/react/react) [![vite](https://img.shields.io/badge/-vite-2b2b2b?style=flat-square)](https://github.com/vitejs/vite) [![vanilla-extract](https://img.shields.io/badge/-vanilla--extract-2b2b2b?style=flat-square)](https://github.com/vanilla-extract-css/vanilla-extract) [![radix ui](https://img.shields.io/badge/-radix%20ui-2b2b2b?style=flat-square)](https://github.com/radix-ui/primitives) [![jotai](https://img.shields.io/badge/-jotai-2b2b2b?style=flat-square)](https://github.com/pmndrs/jotai) [![motion](https://img.shields.io/badge/-motion-2b2b2b?style=flat-square)](https://github.com/motiondivision/motion) [![i18next](https://img.shields.io/badge/-i18next-2b2b2b?style=flat-square)](https://github.com/i18next/i18next)

Development<br>
[![mise](https://img.shields.io/badge/-mise-2b2b2b?style=flat-square)](https://github.com/jdx/mise) [![uv](https://img.shields.io/badge/-uv-2b2b2b?style=flat-square)](https://github.com/astral-sh/uv) [![python](https://img.shields.io/badge/-python-2b2b2b?style=flat-square)](https://github.com/python/cpython) [![biome](https://img.shields.io/badge/-biome-2b2b2b?style=flat-square)](https://github.com/biomejs/biome) [![clippy](https://img.shields.io/badge/-clippy-2b2b2b?style=flat-square)](https://github.com/rust-lang/rust-clippy) [![cocogitto](https://img.shields.io/badge/-cocogitto-2b2b2b?style=flat-square)](https://github.com/cocogitto/cocogitto) [![hk](https://img.shields.io/badge/-hk-2b2b2b?style=flat-square)](https://github.com/jdx/hk) [![vitest](https://img.shields.io/badge/-vitest-2b2b2b?style=flat-square)](https://github.com/vitest-dev/vitest) [![playwright](https://img.shields.io/badge/-playwright-2b2b2b?style=flat-square)](https://github.com/microsoft/playwright) [![storybook](https://img.shields.io/badge/-storybook-2b2b2b?style=flat-square)](https://github.com/storybookjs/storybook) [![cargo-nextest](https://img.shields.io/badge/-cargo--nextest-2b2b2b?style=flat-square)](https://github.com/nextest-rs/nextest) [![cargo-llvm-cov](https://img.shields.io/badge/-cargo--llvm--cov-2b2b2b?style=flat-square)](https://github.com/taiki-e/cargo-llvm-cov) [![cargo-mutants](https://img.shields.io/badge/-cargo--mutants-2b2b2b?style=flat-square)](https://github.com/sourcefrog/cargo-mutants) [![github actions](https://img.shields.io/badge/-github%20actions-2b2b2b?style=flat-square)](https://github.com/features/actions) [![actionlint](https://img.shields.io/badge/-actionlint-2b2b2b?style=flat-square)](https://github.com/rhysd/actionlint) [![zizmor](https://img.shields.io/badge/-zizmor-2b2b2b?style=flat-square)](https://github.com/zizmorcore/zizmor) [![cargo-deny](https://img.shields.io/badge/-cargo--deny-2b2b2b?style=flat-square)](https://github.com/EmbarkStudios/cargo-deny) [![gitleaks](https://img.shields.io/badge/-gitleaks-2b2b2b?style=flat-square)](https://github.com/gitleaks/gitleaks) [![osv-scanner](https://img.shields.io/badge/-osv--scanner-2b2b2b?style=flat-square)](https://github.com/google/osv-scanner) [![lychee](https://img.shields.io/badge/-lychee-2b2b2b?style=flat-square)](https://github.com/lycheeverse/lychee)

<details>
<summary>ビルド、テストの網羅率、開発ツール</summary>

<!-- バッジは値をGitHub（Actions、Releases、リポジトリ、`publish-badges.yml`が更新する`badges`ブランチ、または節目計測の`docs/testing/badges/`）か、SonarCloud（コードの品質と保守性）とOpenSSF Scorecard（`scorecard.yml`が公開する）から読む。License、Platform、Discord、Conventional Commitsだけは固定で、
     LicenseとPlatformはLICENSEと配布物に、Discordは期限のない招待に、Conventional CommitsはCONTRIBUTING.mdのコミットメッセージの決まりに合わせる。README.mdと同じにする。
     E2Eテスト（docs/testing/badges/tests-e2e.json）は初回計測がそろうまで掲載しない（docs/testing/overview.md参照）。
     `badges`ブランチの単体テストと結合テストのJSON（tests-unit.json、tests-integration.json）は公開を続けるが、testsのバッジと内容が重なるので掲載しない。 -->
<p align="center">
  <a href="https://github.com/kein5/astarot/actions/workflows/build-linux.yml?query=event%3Aworkflow_dispatch"><img alt="最新の配布候補のLinuxビルド" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/build-linux.yml?event=workflow_dispatch&label=linux%20build"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/release.yml?query=event%3Aworkflow_dispatch"><img alt="最新の配布候補のWindowsビルド" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/release.yml?event=workflow_dispatch&label=windows%20build"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/github-code-scanning/codeql"><img alt="CodeQLの解析（main）" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/github-code-scanning%2Fcodeql?branch=main&label=codeql"></a>
</p>
<p align="center">
  <a href="/docs/testing/overview.md"><img alt="Rustのカバレッジ（main）" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fbadges%2Fcoverage-rust.json"></a>
  <a href="/docs/testing/overview.md"><img alt="Rust中核ファイル固定一覧のミューテーション率" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fdocs%2Ftesting%2Fbadges%2Fmutation-rust.json"></a>
</p>
<p align="center">
  <a href="https://sonarcloud.io/project/overview?id=kein5_astarot"><img alt="コードの品質（SonarCloud）" src="https://sonarcloud.io/api/project_badges/measure?project=kein5_astarot&metric=alert_status"></a>
  <a href="https://sonarcloud.io/project/overview?id=kein5_astarot"><img alt="保守性（SonarCloud）" src="https://sonarcloud.io/api/project_badges/measure?project=kein5_astarot&metric=sqale_rating"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/kein5/astarot"><img alt="OpenSSF Scorecard" src="https://api.scorecard.dev/projects/github.com/kein5/astarot/badge"></a>
</p>
<p align="center">
  <a href="https://www.conventionalcommits.org/en/v1.0.0/"><img alt="Conventional Commits 1.0.0" src="https://img.shields.io/badge/conventional%20commits-1.0.0-fe5196?logo=conventionalcommits"></a>
</p>

</details>

## ライセンスと謝辞

ASTAROTは[MIT License](/LICENSE)で、本家VRCTの著作権表示を残しています。外部エンジンとモデルの重みにはそれぞれのライセンスが適用されます。Seed-VC連携など0.4.xまで同梱していたLGPL・GPLの部品、ソースの入手先、差し替え方法は[NOTICE](/NOTICE.md)にあります。GPLのx264/x265を含むPyAVと、公式VRCT専用ライセンスの`translator_engines`は配布しません。`translator_engines`を配布しないため、Google・Bing・PapagoのWeb翻訳は使えません。

本家VRCTの、みしゃ（misyaguziya）さん（メイン開発）、しいな（Shiina_12siy）さん（UI/UXとローカライズ）、レラ（soumt-r）さん（技術的な助言）、どね（done_vrc）さん（ロゴ）、そして[すべての貢献者](https://github.com/misyaguziya/VRCT/graphs/contributors)に感謝します。ASTAROTは皆さんの成果の上に成り立っています。現在は本家に追従しておらず、リポジトリの所有者が決めない限り本家へ何かを送ることはありません（[方針](/docs/internals/publication-and-upstream.md)）。

VRChatおよび関連する名称はVRChat Inc.の商標または登録商標です。ASTAROTはVRChat Inc.と関係ありません。
