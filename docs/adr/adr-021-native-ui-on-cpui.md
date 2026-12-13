---
date: 2026-12-09
status: accepted
era: rust-core
validity: current
implementation_status: partial
implementation_checked: 2026-12-11
implementation_note: "CPUI のクレート（native/platform、native/ui、native/ui-vr、native/overlay、native/i18n、native/app）は main にあり、cpui は 0.2.0 に固定している。segal-cpui は Cargo.toml で kein5/segal のコミットを指定する。PR #2155 で候補とリリースのビルドが CPUI のアプリ（astarot-app）に切り替わり、0.9.0 のベータの配布物は CPUI のアプリだけを入れる（本文の冒頭の決定の注記）。Tauri のアプリ（src-tauri）はリポジトリに残り、正式版は Tauri のアプリの 0.8.x のままである。2026-12-11 に確かめた範囲では、CPUI のアプリはヘッドセットの中に VR の UI を描かない。astarot-app は native/ui-vr を使わず、中核に VR パネルの描画先を渡していない（native/core/src/controller/services.rs の既定は描画先なし）。Wayland のセッションでは、グローバルのホットキーがない（native/app/src/hotkeys.rs）。ほかの画面がどこまで移ったかは確かめていない。"
evidence:
  - docs/adr/adr-021-native-ui-on-cpui.md
  - docs/adr/adr-010-frontend-stack.md
  - docs/adr/adr-020-trunk-based-development.md
  - docs/records/ui-base-prototypes-2026-12-05.md
  - Cargo.toml
  - Cargo.lock
  - native/platform
  - native/ui
  - native/ui-vr
  - native/overlay
  - native/i18n
  - native/app
  - native/core/src/controller/services.rs
  - src-tauri/src/vr_panel_surface.rs
  - tools/build_linux.py
  - tools/rust_licenses.py
  - docs/internals/release-candidates.md
  - AGENTS.md
  - DESIGN.md
  - PRODUCT.md
---
# ADR-021: Move the desktop and VR UI from React in a WebView to native Rust on CPUI

[日本語版](#adr-021-デスクトップと-vr-の-ui-を-webview-の-react-から-cpui-による-rust-ネイティブへ移す日本語版)

Decision owners: the repository maintainers
Related: [ADR-010](adr-010-frontend-stack.md) (the frontend stack, which this ADR replaces), [ADR-020](adr-020-trunk-based-development.md) (unfinished work stays off the user-facing UI), [ADR-016](adr-016-user-guide-site-on-rspress.md) (the user guide site, built on React), [ADR-017](adr-017-integration-tests-through-the-core.md) (the test layers), PR #1859 (the first CPUI crates and their measurements on Windows), PR #1861 (the UI policy in `AGENTS.md`), Issue #1892 (how the caption overlay and the VR panel are drawn), Issue #1944 (logic that both apps hold until the Tauri app retires), [DESIGN.md](../../DESIGN.md), [PRODUCT.md](../../PRODUCT.md), `AGENTS.md`
Status: Accepted. The maintainers decided the migration on 2026-12-05, and its first step entered `main` that day (PR #1859). On 2026-12-09 they decided to record it as this ADR and to replace ADR-010 with it.

This ADR applies to the app in this repository, ASTAROT. The premises at the time of writing are ASTAROT 0.8.0 on the Rust core layout (`rust-core`), with 0.9.0 in development on `main`.

> **Decision note** (2026-12-11, PR #2155, which switches the candidate and release builds to the CPUI app): The maintainers decided that the betas of 0.9.0, from 0.9.0-beta.1, ship the CPUI app only. No beta of 0.9.0 ships the Tauri app. The betas are for checking the CPUI app on real PCs before a stable release ships it. This answers part of the first item of section 7 (Open questions), and it takes precedence over the parts of section 2 (Decision) that it touches. The body below is kept as the record of the time it was written.
>
> - **Scope**: the decision covers the betas of 0.9.0 only. The maintainers decide whether the stable 0.9.0 ships the CPUI app from the results of checking the betas on real PCs. The release that retires the Tauri app is still open.
> - **Decision 2**: until then, the stable release stays 0.8.x, the Tauri app. The update channels do not offer the CPUI beta to users of the Tauri app. It is downloaded by hand from its release page.
> - **Decision 3**: on 2026-12-11 the CPUI app does not yet keep everything that decision 3 keeps. For example, it does not draw the VR UI in the headset, and it has no hotkeys on a Wayland session, where the Tauri app has them. The betas ship it without these, as an exception for the betas of 0.9.0 only. Decision 3 itself does not change.
> - **ADR-020, section 2 (Decision), item 4 (keep unfinished work off the user-facing UI on `main`)**: shipping the CPUI app before its migration ends connects unfinished work to the screens that beta users see. The maintainers accepted this as an exception for the betas of 0.9.0 only. ADR-020 carries a note on it.

## 1. Context

Up to 0.8.0, ASTAROT draws its screens with React in Tauri's WebView: WebView2 on Windows and WebKitGTK on Linux. ADR-010, section 2 (Decision), kept React as the framework and added TypeScript, vanilla-extract and Radix UI. Since 0.5.0 the backend is the Rust core, which runs inside the app's process, so the WebView is the one part of the app that is not Rust.

Users run ASTAROT beside VRChat (`PRODUCT.md`), and beside SteamVR when they use VR. ASTAROT's own speech recognition, text to speech and voice conversion run on the same PC too. All of these need memory and GPU memory at the same time as the UI does. A WebView takes both even while the app is idle, because it brings a browser engine with it.

The VR UI depends on the WebView in a second way. Its page is a WebView that is never shown on the desktop: on Windows the app photographs a window parked off screen, and on Linux it moves the page into an offscreen GTK window (`src-tauri/src/vr_panel_surface.rs`). The pixels then go to the SteamVR overlay.

On 2026-12-05 a prototype drew the same small settings screen on three bases, to compare them: CPUI, GPUI with gpui-kit, and a minimal Tauri app without React. The screen had a text field for Japanese input, a switch, a slider, a button with a state label and a scrolling list of 200 rows, in a window of 860 by 640. The table gives what was measured on Linux (Wayland, WebKitGTK 2.54.4, an NVIDIA GPU), with each app idle 8 seconds after it started. These are results on one PC under one load, not a guarantee. The record of the prototype, with the PC, the load and how each figure was measured, is [Prototypes of three UI bases (2026-12-05)](../records/ui-base-prototypes-2026-12-05.md). It was edited from the working report of that day and added to the repository on 2026-12-09 (decision of 2026-12-09).

| Base | Start to the first frame (median of 5 runs) | Idle memory, PSS of all processes (median of 3 runs) | Idle GPU memory |
|---|---|---|---|
| CPUI 0.1.3 | 18.1 ms | 23.0 MiB | 0 MiB |
| GPUI with gpui-kit 0.12.0 | 184.5 ms | 200.3 MiB | 54 MiB |
| Minimal Tauri 2.12.5 | 285.3 ms | 349.7 MiB | 59 MiB |

The first CPUI crates were then measured on Windows 11 (x64, a release build, PR #1859). That app loads the real settings through the core. Once warm, it started in a median of 166.74 ms over 5 runs. Idle, it held an estimated 12.78 MiB (PSS, median of 3 runs) and no GPU memory, against 135.0 MiB for the minimal Tauri prototype on the same PC.

CPUI (`cpui` on crates.io, Apache-2.0) is a UI library for Rust that draws on the CPU. It was first published on 2026-11-28 and is in its 0.1 series at the time of writing. It takes text input through the input method of the OS, and it can draw a screen into memory without opening a window.

## 2. Decision

1. **Move the desktop UI and the VR UI to native Rust, drawn with CPUI.** The screens are written in Rust and run in the same process as the core. The migration covers the whole UI: when it ends, the app has one UI base, not two.
2. **The Tauri app stays the shipping app until the CPUI app replaces it.** During the transition, the Tauri frontend keeps the stack that ADR-010, section 2 (Decision), set: React, Vite, TypeScript, vanilla-extract and Radix UI. Unfinished CPUI screens stay disconnected from the shipping app, as ADR-020, section 2 (Decision), item 4 (keep unfinished work off the user-facing UI on `main`), requires. This ADR does not set when the CPUI app ships (section 7).
3. **A CPUI screen keeps the policy, the colors, the roles, the names and the way settings save.**
   - The policy: the principles of `DESIGN.md` (the layout explains, not the text) and the constraints of `PRODUCT.md`. A change to the screens does not turn on a microphone, download a model, send a message or change an audio route on its own. Consent before a download, stop and mute, the separate switches for TTS and RVC, Quick Chat, the VR UI and hotkeys keep their behavior.
   - The colors: the ASTAROT palette and its contrast rules.
   - The roles: the roles on a settings page, each recognizable without reading it.
   - The names: a feature, stop and mute each have one name, the same on every screen, in the hotkeys and in the user guide. The text comes from the same locale files, in English and in Japanese.
   - The way settings save: every setting saves by itself, without a save button.
4. **A CPUI screen is not held to how the Tauri UI builds these.** The React components, properties and file names that `DESIGN.md` and other documents name describe the Tauri UI. A CPUI screen reaches the same result with its own parts.
5. **What the change of UI base does not change.** The settings file and its format, the endpoints and notifications of the core, the OSC contracts, the storage locations and the identifiers stay as they are. The CPUI app reads the settings the Tauri app wrote. Fonts are bundled or come from the OS, and no remote font is added.

## 3. Alternatives considered

| Option | What it is | Why it was not taken |
|---|---|---|
| Keep React in Tauri's WebView (ADR-010) | No migration. Japanese input, the VR UI, the overlays, the tray and the tests stay as they are | The WebView's memory and GPU memory stay, beside VRChat and local inference. The VR UI keeps depending on an offscreen WebView, built differently on each OS |
| GPUI with gpui-kit | A Rust UI base that draws on the GPU, with more ready-made components, among them parts for a settings page | In the prototype it used GPU memory while idle (54 MiB) and about 9 times the memory of CPUI. It draws through the GPU, which VRChat and local inference are already using |
| Use CPUI for some windows only | Move the VR UI or the small windows, and keep React for the rest | The app would carry two UI bases, with their components, tests and text checks, for good |

## 4. Consequences

Gains

- The UI needs no browser engine. In the measurements of section 1, the CPUI app used less memory than the WebView and no GPU memory while idle.
- The UI and the core are one language in one process. A screen reaches the core without the WebView's message bridge. The build checks the text keys a screen uses, so a key that does not exist does not build.
- The VR UI can be drawn into memory by the UI library itself, without a hidden WebView.
- The same drawing code runs on Windows and on Linux, in place of two browser engines.

Costs and risks

- The React UI, its component kit and its tests are rewritten. Until the CPUI app ships, a feature that changes a screen may have to be built twice, and logic that both apps hold stays duplicated. Which components the CPUI kit, Segal for CPUI, has so far is kept in the [Segal component inventory](../design/components/segal-inventory.md).
- CPUI is young. Its API can change between versions, and what it lacks has to be built in the app or proposed upstream. The Wayland caption overlay draws through the app's own layer-shell backend, and on 2026-12-06 the request for layer-shell support in CPUI was closed as not planned (Issue #1892).
- Japanese input through the input methods of Windows and Linux has been checked by tests that feed input events (PR #1859). Whether it has been checked by hand on real PCs was not confirmed when this ADR was written. It needs those checks before the CPUI app ships.
- The accessibility of the CPUI screens (keyboard operation, visible focus, screen readers, reduced motion, long Japanese text, narrow windows) is not inherited from the browser. It has to be built and checked screen by screen.
- The Vitest tests and the integration tests through Playwright drive the React UI, so they do not cover CPUI screens. The CPUI screens have their own tests in the Rust crates, and ADR-017 does not say which layer those belong to (section 7).

Migration approach

- The CPUI crates enter `main` disconnected from the shipping app. The Tauri app keeps working at every step, and it is retired only when the CPUI app has replaced it.

## 5. Verification / Acceptance criteria

| Aspect | What to check | How |
|---|---|---|
| Behavior to keep | The items of section 2, decision 3, hold on the CPUI screens | The contracts in `docs/spec/contracts.md` and their tests, and a review of each screen against `DESIGN.md` |
| Settings | The CPUI app reads and writes the settings file the Tauri app uses, and loses no value | Tests of the CPUI crates against the core's settings |
| Saving | On a CPUI screen a setting saves by itself, and leaving with a refused or unsaved value drops that value without asking (CT-43) | Tests of the CPUI screens. The tests that CT-43 lists drive the React UI and do not cover them. Which layer the new tests belong to is an open question (section 7) |
| Japanese input | Composition, conversion and commit work with the input methods of Windows and Linux | Tests that feed input events, and checks by hand on real PCs |
| Accessibility | Keyboard operation, visible focus, the names a screen reader gets, reduced motion, long Japanese text and narrow windows | Tests of the accessibility tree, and checks by hand on real PCs |
| Resources | Memory, GPU memory and startup time of the CPUI app on Windows and Linux | Measured on real PCs, with the conditions stated |
| The shipping app | The Tauri app builds and passes its checks until it is retired | The required checks of `main` |

## 6. Revisit triggers

- CPUI stops being developed, changes its license, or cannot meet a need of the app that cannot be built outside it either.
- Japanese input or accessibility on CPUI cannot reach what the WebView UI gives on Windows or on Linux.
- The measured memory or drawing cost of the CPUI app no longer shows an advantage over the WebView, for example with larger windows or screens that redraw all the time.
- The migration stalls, so that two UI bases stay in the repository without a date for the Tauri app's retirement.

## 7. Open questions

- When the CPUI app ships, and in which release the Tauri app is retired. Decided by the maintainers in the plan of the release that ships it.
- Whether the user guide site stays on Rspress and React once the app's UI is no longer React. ADR-016, section 6 (Revisit triggers), names this change as a trigger. Decided in a review of ADR-016.
- Which test layer the tests of the CPUI screens belong to, and what takes the place of the integration tests through Playwright once the shipping app is the CPUI app. Decided in a review of ADR-017.
- Whether the remaining stage of the Tauri UI's move to TypeScript is carried out. Decided in `docs/typescript-migration.md`.
- How the caption overlay and the VR panel are drawn. Decided in Issue #1892.

---

# ADR-021: デスクトップと VR の UI を WebView の React から CPUI による Rust ネイティブへ移す（日本語版）

Decision owners: リポジトリの保守担当者
Related: [ADR-010](adr-010-frontend-stack.md)（フロントエンドのスタック。この ADR が置き換える）、[ADR-020](adr-020-trunk-based-development.md)（未完成の作業を利用者向けの UI につながない）、[ADR-016](adr-016-user-guide-site-on-rspress.md)（React で作った利用者向けのサイト）、[ADR-017](adr-017-integration-tests-through-the-core.md)（試験の層）、PR #1859（最初の CPUI のクレートと Windows での計測）、PR #1861（`AGENTS.md` の UI の方針）、Issue #1892（字幕オーバーレイと VR パネルの描き方）、Issue #1944（Tauri のアプリをやめるまで両方のアプリが持つ処理）、[DESIGN.md](../../DESIGN.md)、[PRODUCT.md](../../PRODUCT.md)、`AGENTS.md`
Status: 採用。保守担当者は 2026-12-05 に移行を決め、最初の段は同じ日に `main` に入った（PR #1859）。2026-12-09 に、この決定をこの ADR に記録し、ADR-010 をこの ADR で置き換えると決めた。

この ADR は、このリポジトリのアプリ ASTAROT に当てはまる。書いた時点の前提は、Rust の中核の構成（`rust-core`）の ASTAROT 0.8.0 で、`main` では 0.9.0 を開発している。

> **決定の注記**（2026-12-11、PR #2155。候補とリリースのビルドを CPUI のアプリに切り替える）：保守担当者は、0.9.0 のベータを、0.9.0-beta.1 から CPUI のアプリだけで出すと決めた。Tauri のアプリを入れた 0.9.0 のベータは出さない。ベータは、正式版で出す前に CPUI のアプリを実機で確かめるためのものである。この注記は 7（未決のこと）の 1 つめの項目の一部に答え、2（決定）のうち触れる部分では本文より優先する。以下の本文は、書いた時点の記録として残す。
>
> - **範囲**：この決定は 0.9.0 のベータだけに当てはまる。0.9.0 の正式版で CPUI のアプリを出すかは、ベータを実機で確かめた結果から、保守担当者が決める。Tauri のアプリをやめるリリースは、まだ決めていない。
> - **決定 2**：それまでの正式版は、Tauri のアプリの 0.8.x のままである。更新のチャンネルは、CPUI のベータを Tauri のアプリの利用者に届けない。ベータは、そのリリースのページから手でダウンロードする。
> - **決定 3**：2026-12-11 の時点で、CPUI のアプリは、決定 3 が守るものをまだすべては守っていない。たとえば、ヘッドセットの中に VR の UI を描かない。Wayland のセッションでは、Tauri のアプリにはあるホットキーがない。ベータはこれらを欠いたまま出す。0.9.0 のベータだけの例外であり、決定 3 そのものは変えない。
> - **ADR-020 の 2（決定）の 4（`main` に入れる未完成の作業は利用者向けの UI につながない）**：移行が終わる前に CPUI のアプリを出すと、未完成の作業が、ベータの利用者の見る画面につながる。保守担当者は、これを 0.9.0 のベータだけの例外として認めた。ADR-020 にもこのことの注記がある。

## 1. Context（背景）

0.8.0 までの ASTAROT は、画面を Tauri の WebView の中の React で描いている。WebView は Windows では WebView2、Linux では WebKitGTK である。ADR-010 の 2（決定）は、枠組みとして React を保ち、TypeScript、vanilla-extract、Radix UI を足した。0.5.0 からはバックエンドが Rust の中核になり、アプリのプロセスの中で動いている。そのため、アプリの中で Rust でない部分は WebView だけになった。

利用者は ASTAROT を VRChat と一緒に動かし（`PRODUCT.md`）、VR を使うときは SteamVR も動かす。ASTAROT 自身の音声認識、読み上げ、声の変換も同じ PC で動く。これらはどれも、UI と同じときにメモリと GPU のメモリを使う。WebView はブラウザーのエンジンを連れてくるので、アプリが待機している間もその両方を使う。

VR の UI は、もう 1 つの形でも WebView に頼っている。VR のページは、デスクトップには出さない WebView である。Windows では画面の外に置いたウィンドウを撮影し、Linux ではページを画面に出ない GTK のウィンドウへ移す（`src-tauri/src/vr_panel_surface.rs`）。その画素を SteamVR のオーバーレイへ渡している。

2026-12-05 に、同じ小さな設定画面を 3 つの基盤で作って比べる試作をした。基盤は、CPUI、GPUI と gpui-kit、React を載せない最小の Tauri のアプリである。画面は 860×640 のウィンドウで、日本語を入力する欄、スイッチ、スライダー、状態のラベルが付いたボタン、200 行のスクロールする一覧を置いた。下の表は、Linux（Wayland、WebKitGTK 2.54.4、NVIDIA の GPU）で、起動から 8 秒たって待機しているアプリを測った値である。1 台の PC の、そのときの負荷での結果であり、保証ではない。試作の記録は [UI の基盤 3 つの試作（2026-12-05）](../records/ui-base-prototypes-2026-12-05.md#ui-の基盤-3-つの試作2026-12-05日本語版) で、計測した PC、負荷、それぞれの値の測り方を載せている。その日の作業の報告を直して、2026-12-09 にリポジトリに足した（2026-12-09 の決定）。

| 基盤 | 起動から最初のフレームまで（5 回の中央値） | 待機時のメモリ、全プロセスの PSS（3 回の中央値） | 待機時の GPU のメモリ |
|---|---|---|---|
| CPUI 0.1.3 | 18.1 ms | 23.0 MiB | 0 MiB |
| GPUI と gpui-kit 0.12.0 | 184.5 ms | 200.3 MiB | 54 MiB |
| 最小の Tauri 2.12.5 | 285.3 ms | 349.7 MiB | 59 MiB |

そのあと、最初の CPUI のクレートを Windows 11（x64、リリースのビルド）で測った（PR #1859）。このアプリは、中核を通して実際の設定を読み込む。起動は、2 回目以降の 5 回の中央値で 166.74 ms だった。待機時のメモリは推定で 12.78 MiB（PSS、3 回の中央値）で、GPU のメモリは使わなかった。同じ PC での最小の Tauri の試作は 135.0 MiB だった。

CPUI（crates.io の `cpui`、Apache-2.0）は、CPU で描く Rust の UI のライブラリである。2026-11-28 に公開され、この ADR を書いた時点では 0.1 系である。文字の入力は OS の入力方式を通して受け取り、ウィンドウを開かずに画面をメモリへ描ける。

## 2. Decision（決定）

1. **デスクトップの UI と VR の UI を、CPUI で描く Rust ネイティブへ移す。** 画面は Rust で書き、中核と同じプロセスで動かす。移すのは UI の全部である。移行が終わったとき、アプリが持つ UI の基盤は 2 つではなく 1 つにする。
2. **CPUI のアプリが置き換えるまで、配布するのは Tauri のアプリである。** 移行の間、Tauri のフロントエンドは、ADR-010 の 2（決定）が決めたスタック（React、Vite、TypeScript、vanilla-extract、Radix UI）を保つ。未完成の CPUI の画面は、ADR-020 の 2（決定）の 4（`main` に入れる未完成の作業は利用者向けの UI につながない）のとおり、配布するアプリから切り離して置く。CPUI のアプリを配布する時期は、この ADR では決めない（7）。
3. **CPUI の画面は、方針、色、役割、名前、保存の振る舞いを守る。**
   - 方針：`DESIGN.md` の原則（文ではなく配置が説明する）と、`PRODUCT.md` の制約。画面の変更によって、マイクの有効化、モデルの取得、メッセージの送信、音声経路の変更が勝手に起きない。取得の前の同意、停止とミュート、TTS と RVC の独立したスイッチ、Quick Chat、VR の UI、ホットキーは振る舞いを保つ。
   - 色：ASTAROT の配色と、そのコントラストの決まり。
   - 役割：設定のページの役割。読まなくても、それぞれを見分けられる。
   - 名前：機能、停止、ミュートには名前がそれぞれ 1 つあり、どの画面でも、ホットキーでも、利用者向けのガイドでも同じである。文言は同じ locales のファイルから、英語と日本語で取る。
   - 保存の振る舞い：どの設定も自動で保存し、保存のボタンを置かない。
4. **CPUI の画面は、Tauri の UI がこれらを作っている方法には縛られない。** `DESIGN.md` やほかの文書が挙げている React の部品、プロパティ、ファイルの名前は、Tauri の UI を説明したものである。CPUI の画面は、自分の部品で同じ結果を出す。
5. **UI の基盤を替えても変えないもの。** 設定のファイルとその形式、中核のエンドポイントと通知、OSC の契約、保存先、識別子はそのままにする。CPUI のアプリは、Tauri のアプリが書いた設定を読む。フォントは同梱するか OS のものを使い、リモートのフォントは足さない。

## 3. Alternatives considered（検討した案）

| 案 | 中身 | 採らなかった理由 |
|---|---|---|
| Tauri の WebView の React を保つ（ADR-010） | 移行しない。日本語の入力、VR の UI、オーバーレイ、トレイ、試験はそのまま使える | VRChat やローカルの推論と並ぶところに、WebView のメモリと GPU のメモリが残る。VR の UI は、OS ごとに作りの違う、画面に出さない WebView に頼り続ける |
| GPUI と gpui-kit | GPU で描く Rust の UI の基盤。出来合いの部品が多く、設定のページ用の部品もある | 試作では、待機中も GPU のメモリを使い（54 MiB）、メモリは CPUI の約 9 倍だった。描画に GPU を使うが、GPU は VRChat とローカルの推論がすでに使っている |
| 一部のウィンドウだけ CPUI にする | VR の UI や小さなウィンドウを移し、残りは React のままにする | アプリが 2 つの UI の基盤を、部品、試験、文言の検査ごと、ずっと持ち続けることになる |

## 4. Consequences（影響）

得るもの

- UI にブラウザーのエンジンが要らなくなる。1 の計測では、CPUI のアプリは待機中に WebView よりメモリが少なく、GPU のメモリを使わなかった。
- UI と中核が、1 つの言語、1 つのプロセスになる。画面は、WebView のメッセージの橋を通さずに中核へ届く。画面が使う文言のキーはビルドが確かめるので、存在しないキーはビルドできない。
- VR の UI を、隠した WebView を使わずに、UI のライブラリ自身がメモリへ描ける。
- 2 つのブラウザーのエンジンの代わりに、同じ描画のコードが Windows と Linux で動く。

負担とリスク

- React の UI、その部品のキット、その試験を書き直す。CPUI のアプリを配布するまでは、画面を変える機能を 2 回作ることがあり、両方のアプリが持つ処理は重複したままになる。CPUI のキットである CPUI 版 Segal がどの部品を持っているかは、[Segal の部品の棚卸し](../design/components/segal-inventory.md#segal-の部品の棚卸し日本語版)に記録している。
- CPUI は新しい。版の間で API が変わりうるし、足りないものはアプリの側で作るか、上流に提案することになる。Wayland の字幕オーバーレイは、アプリの自前の layer-shell のバックエンドで描いている。CPUI に layer-shell への対応を求めた要望は、2026-12-06 に「予定なし」で閉じられた（Issue #1892）。
- Windows と Linux の入力方式を通した日本語の入力は、入力のイベントを流す試験で確かめてある（PR #1859）。実機で手で確かめたかどうかは、この ADR を書くときには確かめていない。CPUI のアプリを配布する前に、その確認が要る。
- CPUI の画面のアクセシビリティ（キーボードでの操作、見えるフォーカス、スクリーンリーダー、動きを減らす設定、長い日本語、狭いウィンドウ）は、ブラウザーから引き継げない。画面ごとに作り、確かめる必要がある。
- Vitest の試験と Playwright の結合テストは React の UI を動かすので、CPUI の画面を確かめない。CPUI の画面には Rust のクレートの中に専用の試験があるが、それがどの層に入るかを ADR-017 は決めていない（7）。

移行の方針

- CPUI のクレートは、配布するアプリから切り離して `main` に入れる。Tauri のアプリはどの段でも動く状態を保ち、CPUI のアプリが置き換えたときにだけやめる。

## 5. Verification / Acceptance criteria（検証と受け入れの条件）

| 観点 | 確かめること | 方法 |
|---|---|---|
| 守る振る舞い | 2 の決定 3 の項目が、CPUI の画面で成り立つ | `docs/spec/contracts.md` の契約とその試験、画面ごとの `DESIGN.md` との照らし合わせ |
| 設定 | CPUI のアプリが、Tauri のアプリの使う設定のファイルを読み書きし、値を失わない | 中核の設定に対する CPUI のクレートの試験 |
| 保存 | CPUI の画面で、設定が自分で保存され、断られた値や保存していない値のまま離れると、何も聞かずにその値を捨てる（CT-43） | CPUI の画面の試験。CT-43 が挙げる試験は React の UI を動かすもので、CPUI の画面には届かない。新しい試験がどの層に入るかは未決である（7） |
| 日本語の入力 | Windows と Linux の入力方式で、未確定の文字、変換、確定が働く | 入力のイベントを流す試験と、実機での手の確認 |
| アクセシビリティ | キーボードでの操作、見えるフォーカス、スクリーンリーダーに渡る名前、動きを減らす設定、長い日本語、狭いウィンドウ | アクセシビリティの木の試験と、実機での手の確認 |
| 資源 | Windows と Linux での、CPUI のアプリのメモリ、GPU のメモリ、起動の時間 | 実機で測り、条件を添える |
| 配布するアプリ | Tauri のアプリが、やめるまでビルドでき、検査を通る | `main` の必須のチェック |

## 6. Revisit triggers（見直す条件）

- CPUI の開発が止まる、ライセンスが変わる、またはアプリに要るものを CPUI が満たせず、外側でも作れないとき。
- CPUI での日本語の入力やアクセシビリティが、Windows か Linux で、WebView の UI と同じ水準に届かないとき。
- 計測した CPUI のアプリのメモリや描画の負荷が、WebView より有利でなくなったとき。たとえば、ウィンドウが大きいときや、常に描き直す画面があるとき。
- 移行が止まり、Tauri のアプリをやめる時期が決まらないまま、2 つの UI の基盤がリポジトリに残るとき。

## 7. 未決のこと

- CPUI のアプリを配布する時期と、Tauri のアプリをやめるリリース。配布するリリースの計画で、保守担当者が決める。
- アプリの UI が React でなくなったあとも、利用者向けのサイトを Rspress と React のままにするか。ADR-016 の 6（見直す条件）は、この変化を条件に挙げている。ADR-016 の見直しで決める。
- CPUI の画面の試験がどの層に入るか、配布するアプリが CPUI のアプリになったあとに Playwright の結合テストの代わりを何にするか。ADR-017 の見直しで決める。
- Tauri の UI の TypeScript への移行で残っている段を進めるか。`docs/typescript-migration.md` で決める。
- 字幕オーバーレイと VR パネルの描き方。Issue #1892 で決める。
