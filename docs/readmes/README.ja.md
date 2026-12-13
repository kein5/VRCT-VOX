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

ASTAROT（旧名VRCT-VOX）はVRChat向けのデスクトップアプリです。音声認識（ASR）、読み上げ（TTS）、ボイスチェンジ（RVC）、チャット読み取り（OCR）、翻訳をまとめて使えます。

[VRCT](https://github.com/misyaguziya/VRCT)をもとに[kein5](https://github.com/kein5)が開発しています。**VRCTの公式版ではなく、VRCTの開発者やVRChatが承認したものでもありません。**

## できること

- **リアルタイム字幕**: 自分のマイク音声とほかのプレイヤーの声を、同梱のspeech.cpp音声認識サーバーで文字にします。
- **翻訳した発声**: [speech.cpp](https://github.com/nyosegawa/speech.cpp)のTTSでチャット入力や確定した訳文を読み上げます。日本語にはIrodori-TTS、ほかの言語にはQwen3-TTSを使います。読み上げた音声はVRChatが使う仮想マイクに流れます。読み上げ音声とOSCで送るチャットの文字は別々に設定できます。たとえば自分の声をそのまま届けながら、訳文を音声と文字の両方で送れます。
- **ボイスチェンジ**: RVCでマイクの声を変換します。WindowsとLinuxではライセンスとサイズを確認したうえで、実行環境をアプリから取得できます。

  CUDAでの変換にはGeForce GTX 16・RTX 20シリーズ以降のGPUとドライバー580以降が必要です。Windowsでは0.6.0からDirectX 12対応のGPUもDirectMLで使えます。CPUでも処理が間に合えば変換できますが、声は遅れて届きます。

  Seed-VCは0.5.0で廃止しました。保存してあったSeed-VCの設定はRVCに切り替わります。
- **TranslateGemmaでの翻訳**: llama.cppのサーバー（Vulkan版）を使い、お使いのPCで翻訳します。同意するとアプリがサーバーを取得します。TranslateGemmaのGGUFファイルは自分で用意します。ファイルを追加する前に、チェック欄でGemmaの利用規約を確認します。
- **おしゃべりAI**: 画面を見せながら、AIと声で話します（「設定」→「おしゃべりAI」）。対話にはASTAROTの外で動くサービスを使います。OpenAI Realtime、Gemini Live、自分で動かすvLLM-Omniのサーバーから選びます。声や画面を送るのは、「対話を始める」を押して同意したときだけです。

<details>
<summary>音声エンジン、モデルの取得、Linux対応</summary>

- **アプリ内のVOICEVOXと外部のエンジン**: VOICEVOX COREで日本語を読み上げるには「設定」→「テキスト読み上げ（TTS）」で「VOICEVOX（アプリ内）」を選びます。利用条件に同意すると、VOICEVOXのGitHub公式リリースから実行環境と声のパックを取得します。

  「外部のサーバーとエンジン」からは、お使いのPCで動かしているVOICEVOX、AivisSpeech、SHAREVOX、COEIROINKに接続できます。声のクレジットはそれぞれの規約に従って表記してください。
- **モニター出力**: 同じ読み上げ音声を自分のスピーカーやヘッドホンでも聞けます（任意）。
- **同梱サーバー**: メイン画面で対応する機能をオンにするか、設定で「試聴する」を押すと、同梱のspeech.cppサーバーが自動で起動します。
- **モデルの取得**: Hugging FaceからIrodori-TTS、Qwen3-TTS、RVCの既定モデルと翻訳モデル（M2M100、NLLB-200）を取得できます。音声認識ではQwen3-ASR、ReazonSpeech、Haas-jaなど、speech.cppが扱うすべてのモデルを取得できます。

  GPUとそのメモリ容量に応じて、標準モデルと軽量モデルのどちらが適しているかをアプリが示します。これは目安で、動作を保証するものではありません。取得のたびに、アプリがライセンスと容量を示して同意を求めます。

  取得が終わると、アプリがファイルのサイズとSHA-256を検証します。次の条件をすべて満たすと、モデルを自動で適用します。

  - アプリが待機中です。
  - パス欄に未保存の変更がありません。
  - 取得中に保存済みのパスが変わっていません。
  - 音声認識モデルの場合は、マイク入力のモデルが未設定です。

  モデルの適用を見送った場合、アプリは自動で再試行しません。モデルのカードで「モデルパスを適用」か「このモデルを使う」を押してください。マイク入力に音声認識モデルを設定済みの場合は「このモデルを使う」で入力を選びます。
- **Linux対応**: WaylandではXDG portalを通じてグローバルショートカットを使えます。PipeWireでは仮想マイクを使ったり、マイクを選んだりできます。AppImageは日本語入力（fcitx/Mozc、ibus）に対応しています。

  VR UIのほか、Waylandネイティブのウィンドウを共有してチャットを読み取る機能も使えます。音声タイピングモードではX11/XWaylandのウィンドウに貼り付けられます。

RVCには音声モデルのほかに実行環境、HuBERT、RMVPEが必要です。[モデル取得の仕様](/docs/internals/model-downloads.md)を参照してください。OS別の手順は[Windowsで音声機能を使う](/docs/internals/local-setup-windows.md)と[Linuxの手順](/docs/internals/local-setup-linux.md)にあります。

</details>

## 使い始めるには

1. [動作環境](https://kein5.github.io/astarot/ja/guide/requirements)を確認し、[GitHub Releases](https://github.com/kein5/astarot/releases/latest)からお使いのOSに合うファイルをダウンロードします。
2. [インストール](https://kein5.github.io/astarot/ja/guide/install)後にASTAROTを開き、初期設定で言語と使う場所、使いたい機能を選びます。
3. 訳文をチャットボックスに送るには、[VRChatでOSCを有効にし](https://kein5.github.io/astarot/ja/guide/first-setup)、ASTAROTで自分と相手の言語を選んで「翻訳」をオンにします。

## 配布状況

最新の版は **[GitHub Releases](https://github.com/kein5/astarot/releases/latest)** にあります。上のreleaseバッジでバージョン番号を確認できます。ASTAROTの版は本家VRCT（3.x）とは別に0.1.0から数えます。`main`から`release/X.Y`ブランチを作り、そこからベータ版、正式版、パッチ版を公開します。

- **Linux**: AppImage、tar.gz、deb、rpm（x64、Vulkan）。0.5より前の版はCachyOS（KDE Plasma Wayland）で実際のモデルを使ってテストしました。
- **Windows**: どのPC向けにも同じインストーラーとzipを配布しています。0.5系には同じ内容のCUDA版のzipもあります。0.5より前の版はWindows 11の実機で実際のモデルを使ってテストしました（[検証記録](/docs/records/windows-voice-report.md)）。電子署名がないため、初回起動時にSmartScreenの警告が出ます。

**[対応環境と検証の範囲](https://kein5.github.io/astarot/ja/guide/support)** には、現在の版で確認した内容を配布形式と機能ごとにまとめています。各項目をCIと実機のどちらで確かめたかも分かります。

`SHA256SUMS-*`には配布ファイルごとのチェックサムを記載しています。WindowsのZIPにはインストーラー用の`.sha256`ファイルも付いています。いずれも電子署名ではありません。

更新方法は配布形式によって異なります。

- インストーラー版とAppImage版では、アプリが更新ファイルの署名を確かめてから更新します。
- ZIP版とtar.gz版では、新しい版が出ると通知だけが届きます。
- debとrpmはパッケージマネージャーで更新します。

AURでの配布は予定していますが、まだ登録していません。

**[コード署名のポリシー（Code signing policy）](https://kein5.github.io/astarot/ja/guide/code-signing)** には、署名の対象となるリリースファイルと署名の承認者を記載しています。

次の制限があります。

- チャット読み取り（OCR）に必要なモデルは同梱していません。「設定」→「チャット読み取り（OCR）」→「認識モデル」で利用条件に同意して取得してください。

  LinuxではVRChatのウィンドウをXWayland経由で読み取ります。Waylandネイティブのウィンドウ（gamescope内のVRChatなど）は、共有すると読み取れます。「設定」→「チャット読み取り（OCR）」で「ウィンドウを共有…」を押すと、デスクトップのウィンドウ選択画面が開きます。
- Linux版の動作を確認したのはKDE Plasma（Wayland）だけです。VR UIとヘッドセットの画面からのチャット読み取りは、SteamVRを模した試験環境で確認しました。実際のヘッドセットでは確認していません。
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

2026年12月13日に測定しました。使ったのはCore i7-1255UとGeForce RTX 3060 Tiを搭載したWindows 11のPC1台です。上下のグラフで目盛りの幅が異なります。

![ウォームアップ後の1発話あたりの認識時間の中央値（ASTAROT 93.8 ms、TTS Voice Wizard 100.2 ms、VRCS 110.4 ms、VRCT 1,244.3 ms）と1文あたりの日英翻訳時間の中央値（ASTAROT 366.5 ms、VRCT 685.7 ms）。](images/speech-translation-ja.svg)

**音声認識**ではアプリによってモデルや実行方式が異なります。ASTAROT（speech.cpp 0.16.0）とVRCSはQwen3-ASR 0.6B Q8_0をVulkanで実行しました。TTS Voice WizardはWindows標準の音声認識を使い、VRCTはWhisper baseをCPUで実行しました。

**日英翻訳**ではASTAROTとVRCTのどちらも同じPC上でNLLB-200 distilled 600M int8をCPUの4スレッドで実行しました。

### Linuxでの画面の試作

ASTAROTの画面に使うライブラリを選ぶため、CPUIとTauriで[同じ設定画面を試作して比べました](../records/ui-base-prototypes-2026-12-05.md)。ASTAROTのネイティブ版はCPUIを使っています。

2026年12月13日に、同じLinux PC（Wayland）で8種類の試作を測定しました。CPUIとTauriはほかの6種類とは別の時間帯に測定し、PCの負荷も異なりました。そのため、CPUIとTauriの結果はほかの6種類の結果と直接比較できません。

![初回描画までの時間と待機時のPSS · CPUI 0.3.0 (16.5 ms, 20.8 MiB) · Slint 1.19.1 (93.7 ms, 113.3 MiB) · egui 0.37.0 (163.7 ms, 159.6 MiB) · iced 0.14.0 (169.2 ms, 156.1 MiB) · GPUI 0.2.2 (173.2 ms, 210.0 MiB) · zgui 0.1.0 (177.2 ms, 162.3 MiB) · Tauri 2.13.0 (301.1 ms, 336.6 MiB) · NativeShell 0.1.12 (770.6 ms, 192.7 MiB)](images/prototypes-ja.svg)

グラフは各測定の中央値を示しています。初回描画までの時間は5回測りました。待機時のメモリ使用量は、起動8秒後に各試作の全プロセスのPSSを合計して求めました。測定回数は3回です。

Tauriの試作にはReactを使わず、静的なHTMLを使いました。NativeShellの試作にはRust、Dart、Flutter 2.5.3を使いました。この版は、NativeShell 0.1.12の公開時点でのFlutterの安定版です。

Runeはプレリリース版しかなく、安定版がなかったため測定対象から外しました。

### VRChatに字幕が届くまでの時間

2026年11月に8つのアプリで、話し終わってからVRChatに字幕が届くまでの時間を測りました。測定にはSurface Laptop 5と外付けのRTX 3060 Tiを使いました。測定条件と結果は[Issue #558](https://github.com/kein5/astarot/issues/558)にあります。

## 名称と保存先

0.7.0から実行ファイル、パッケージ、リリースファイルにもASTAROTの名前を使っています。

- 実行ファイルは`astarot`（Windowsでは`astarot.exe`）です。
- debとrpmのパッケージ名は`astarot`です。
- リリースファイルは`ASTAROT.zip`、`ASTAROT_setup.exe`、`ASTAROT-<version>-linux-x64-release.*`です。
- アプリIDは`io.github.kein5.astarot`です。

0.6.xまでは`vrct-vox`、`VRCT-VOX`、`io.github.kein5.vrct-vox`でした。0.7.xでは旧名のファイルも一緒に配布していました。0.8.0で旧名での配布を終えました。

更新すると新しい名前に切り替わります。Windowsのインストーラーは`vrct-vox.exe`を置き換え、`%LOCALAPPDATA%\VRCT-VOX`のインストールを`%LOCALAPPDATA%\ASTAROT`へ移します。debとrpmでは、パッケージが`vrct-vox`から`astarot`に置き換わります。

Linuxでは0.6.0から設定とデータを`astarot`ディレクトリ（`~/.config/astarot`と`~/.local/share/astarot`）に保存します。0.6.0以降の最初の起動で、0.5.xの`vrct-vox`ディレクトリをこの保存先へ移し、古い名前のリンクを残します。詳しくは[名称と識別子](/docs/internals/project-rename.md)を参照してください。

## プライバシーとモデル

最初のお知らせに答えるまで、ASTAROTは利用状況を送りません。「設定」→「高度な設定」で「利用状況を送信する」をオフにしない限り、ASTAROTの受信サーバーに次の2種類の通知を送ります。

- アプリの起動を1日に1回知らせます。
- エラーの種類を表す固定のコードを送ります。同じコードを送るのは1日に1回です。

どちらの通知にもアプリのバージョン、OSの種類とバージョン、表示言語、PCの構成（CPU、メモリ、GPUとそのドライバーのバージョン）が含まれます。「送信される内容を見る」で実際に送る内容を確認できます。

利用状況には会話の文字や音声、マイクやスピーカーの名前、ユーザー名を含めません。本家VRCTの古いキーファイルが残っていても、Aptabaseのテレメトリーは使いません。

利用状況の送信を止めても、すべての機能がオフラインになるわけではありません。翻訳や音声処理のために送った文字や音声は、選んだサービスに届きます。詳しくは[プライバシー](/site/ja/guide/privacy.md)を参照してください。

モデルは同梱していません。TTS・音声認識・RVCのモデルは、ユーザーが希望したときだけアプリが取得します。自分で用意することもできます。配布物にはOCRの重みを一切入れていません。

本家のチャット欄検出モデルはforkの配布物に含められません。そのため、0.2.0でリポジトリからも消しました。0.1.0までのコミットには、その[利用条件](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.txt)のもとでモデルが残っているので、古いソース一式をそのまま配布しないでください。

音声Mia2026は手元での検証専用です。配布はしません。同梱のspeech.cpp本体にはそれぞれの表記があり、各モデルには個別のライセンスがあります。

## 開発への参加

不具合の報告や質問は **[Issues](https://github.com/kein5/astarot/issues)** にお寄せください。OS、ASTAROTのバージョン、再現手順と、個人情報を除いたログを添えてください。脆弱性は[SECURITY.md](/SECURITY.md)の手順で非公開に報告してください。ASTAROTについての問い合わせを本家VRCTの開発者へ送らないでください。

## 開発

開発に使うNode、Rust、Python、uv、Cocogittoの版は`mise.toml`で固定しています。[mise](https://mise.jdx.dev/)のコマンド`mise install`で指定の版をインストールします。`mise tasks`でよく使うタスクの一覧を確認できます。

1. `mise run doctor`で開発環境を確認します。
2. `mise run setup:headless`で検査に必要な依存関係をインストールします。
3. `mise run setup:ui`でUIの依存関係をインストールします。
4. `mise run setup:rust`で、文章と翻訳のオフライン検査に使うRustの依存関係を取得します。
5. `mise run check`で開発ツールとNodeのテスト、lintを実行します。

[開発ガイド](/docs/development.md)では音声・バックエンド・Rustの検査、ブラウザーでのテスト、Cocogittoを説明しています。ブランチ、コミットメッセージ、PRの決まりは[CONTRIBUTING.md](/CONTRIBUTING.md)を参照してください。

[CHANGELOG.md](/CHANGELOG.md)には0.2.0以降の正式版ごとの変更をまとめています。ベータ版やそれ以前のリリースについては[GitHub Releases](https://github.com/kein5/astarot/releases)を参照してください。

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

ASTAROTは[MIT License](/LICENSE)で、本家VRCTの著作権表示を残しています。外部エンジンとモデルの重みにはそれぞれのライセンスが適用されます。

[NOTICE](/NOTICE.md)にはSeed-VC連携など、0.4.xまで同梱していたLGPL・GPLの部品をまとめています。ソースの入手先と差し替え方法も記載しています。

GPLのx264/x265を含むPyAVは配布しません。`translator_engines`も公式VRCT専用のライセンスのため配布しません。このため、Google・Bing・PapagoのWeb翻訳は使えません。

本家VRCTの開発に携わったみしゃ（misyaguziya）さん（メイン開発）、しいな（Shiina_12siy）さん（UI/UXとローカライズ）、レラ（soumt-r）さん（技術的な助言）、どね（done_vrc）さん（ロゴ）、そして[すべての貢献者](https://github.com/misyaguziya/VRCT/graphs/contributors)に感謝します。ASTAROTは皆さんの成果の上に成り立っています。

現在は本家に追従しておらず、リポジトリの所有者が決めない限り本家へ何かを送ることはありません（[方針](/docs/internals/publication-and-upstream.md)）。

VRChatおよび関連する名称はVRChat Inc.の商標または登録商標です。ASTAROTはVRChat Inc.と関係ありません。
