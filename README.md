<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/astarot/logo-horizontal-dark.png">
    <img src="docs/brand/astarot/logo-horizontal-light.png" width="480" alt="ASTAROT: Speech, Translation, Accessibility, Revoicing &amp; OCR Toolkit">
  </picture>
</h1>

<p align="center">
  <strong>Caption conversations in VRChat and speak translated messages aloud.</strong>
</p>

<p align="center">
  <a href="https://github.com/kein5/astarot/actions/workflows/voice-tests.yml?query=branch%3Amain"><img alt="Tests on Linux and Windows (main)" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/voice-tests.yml?branch=main&event=push&label=tests"></a>
  <a href="https://github.com/kein5/astarot/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/kein5/astarot?label=release"></a>
  <a href="/LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <a href="https://kein5.github.io/astarot/en/guide/requirements"><img alt="Platforms: Windows and Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-blue"></a>
  <br>
  <a href="https://discord.gg/2kd3MSTnbE"><img alt="Discord server" src="https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white"></a>
  <a href="https://github.com/kein5/astarot/releases"><img alt="Downloads from GitHub Releases" src="https://img.shields.io/github/downloads/kein5/astarot/total?label=downloads"></a>
  <a href="/src-tauri/Cargo.toml"><img alt="rust edition of the app" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fsrc-tauri%2FCargo.toml&query=%24.package.edition&label=rust%20edition&color=blue"></a>
  <a href="/mise.toml"><img alt="rust toolchain pinned in mise.toml" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fmise.toml&query=%24.tools.rust.version&label=rust%20toolchain&color=blue"></a>
</p>

<p align="center">
  <a href="https://github.com/kein5/astarot/releases/latest">Download</a> · <a href="#getting-started">Get started</a> · <a href="https://kein5.github.io/astarot/en/guide/tasks">User guide</a> · <a href="#performance">Performance</a> · <a href="docs/readmes/README.ja.md">日本語</a>
</p>

<p align="center">
  <img src="docs/readmes/images/translation-en.webp" width="54%" alt="Translation settings on the desktop">
  <img src="docs/readmes/images/vr-io-flow-en.webp" width="43%" alt="Inputs and outputs in VR">
  <br><sub>Translation settings on the desktop · Inputs and outputs in VR</sub>
</p>

ASTAROT (formerly VRCT-VOX) is a desktop app for VRChat that combines speech recognition (ASR), text to speech (TTS), voice conversion (RVC), chat reading (OCR) and translation. It is derived from [VRCT](https://github.com/misyaguziya/VRCT) and maintained by [kein5](https://github.com/kein5). **It is not an official VRCT release and is not endorsed by the VRCT authors or VRChat.**

## Features

- **Realtime captions.** Transcribe your microphone and other players with bundled speech.cpp ASR servers.
- **Translated speech.** Speak your chat input and confirmed translations with [speech.cpp](https://github.com/nyosegawa/speech.cpp) TTS (Irodori-TTS for Japanese, Qwen3-TTS for other languages) into a virtual microphone that VRChat uses. Voice output and OSC chat text are configured independently, so you can, for example, keep your own voice while translated speech and text are added.
- **Voice conversion.** Convert your microphone with RVC. On Windows and Linux the app fetches its runtime after showing its license and size. CUDA conversion needs an NVIDIA GeForce GTX 16 or RTX 20 series GPU or later with driver 580 or later. From 0.6.0, Windows can also use DirectML on a DirectX 12 GPU. CPU conversion has a longer delay and requires a CPU fast enough for live audio. Seed-VC is no longer offered from 0.5.0; a saved Seed-VC setting switches to RVC.
- **Translation with TranslateGemma.** Add a TranslateGemma GGUF file yourself and translate on your PC with llama.cpp's server (Vulkan build), which the app downloads after you agree. Before you add the file, a checkbox asks you to confirm the Gemma terms of use.
- **Talk AI.** Talk with an AI by voice while showing it your screen (Settings → Talk AI). The AI is an outside service: choose OpenAI Realtime, Gemini Live or a vLLM-Omni server you run yourself. Your voice and screen are sent only once you press "Start conversation" and agree.

<details>
<summary>Voice engines, model downloads and Linux support</summary>

- **VOICEVOX inside the app, and engines you install.** Read Japanese inside ASTAROT with VOICEVOX CORE (Settings → Text to speech (TTS) → "VOICEVOX (in the app)"), downloading its runtime and voice packs from VOICEVOX's official releases on GitHub after agreeing to their terms. You can also connect to VOICEVOX, AivisSpeech, SHAREVOX or COEIROINK running on your PC under "External servers and engines". Credit the voices as their terms say.
- **Hear yourself.** Optionally play the same speech on your own speakers or headphones.
- **Bundled servers.** Bundled speech.cpp servers start automatically when you turn on the main switches or press "Play sample" in the settings.
- **Model downloads.** Download fixed Irodori-TTS, Qwen3-TTS, RVC, translation (M2M100, NLLB-200) and speech recognition models (every recognizer speech.cpp offers, such as Qwen3-ASR, ReazonSpeech and Haas-ja) from Hugging Face. Each download asks for consent after showing its license and size. Files are checked by size and SHA-256 and applied automatically when idle with no unsaved path edits and no path change during the download (if skipped, it is not retried automatically — apply from the card with "Apply model path" or "Use this model"; for speech recognition, auto-apply runs only while Mic input has no model yet, and otherwise "Use this model" chooses the input). GPU/VRAM guidance suggests standard or lighter variants; it is a guide, not a guarantee.
- **Linux desktop.** Global shortcuts on Wayland (XDG portal), a managed PipeWire virtual microphone, PipeWire microphone selection, and Japanese input methods (fcitx/Mozc, ibus) in the AppImage. The VR UI, chat reading from a shared native Wayland window, and pasting in Voice Typing Mode (into X11/XWayland windows) work too.

RVC also needs its runtime, HuBERT and RMVPE. See [model downloads](/docs/internals/model-downloads.md), [voice features on Windows](/docs/internals/local-setup-windows.md) and [the Linux setup notes](/docs/internals/local-setup-linux.md).

</details>

## Getting started

1. Check the [system requirements](https://kein5.github.io/astarot/en/guide/requirements) and [download ASTAROT](https://github.com/kein5/astarot/releases/latest) for Windows or Linux.
2. Follow the [installation guide](https://kein5.github.io/astarot/en/guide/install). Open ASTAROT and choose your language, where you use the app and which features you want.
3. To send translations to the chatbox, [enable OSC in VRChat](https://kein5.github.io/astarot/en/guide/first-setup), choose your languages in ASTAROT and turn on Translation.

## Status and downloads

The latest release is on **[GitHub Releases](https://github.com/kein5/astarot/releases/latest)** (the release badge above shows its version). Versions count from 0.1.0, separately from upstream VRCT 3.x. Betas, stable releases and patches are published from `release/X.Y` branches cut from `main`.

- **Linux:** AppImage, tar.gz, deb and rpm (x64, Vulkan). Versions before 0.5 were tested with real models on CachyOS (KDE Plasma Wayland).
- **Windows:** installer and zip, one package for every PC (the 0.5 releases also have a CUDA zip with the same files). Versions before 0.5 were tested with real models on Windows 11 ([record](/docs/records/windows-voice-report.md)). They are not code-signed, so SmartScreen warns on first launch.

What has been checked for the current version, per package and feature, and what CI covers versus a real PC, is on **[Platform support](https://kein5.github.io/astarot/en/guide/support)**.

`SHA256SUMS-*` lists the SHA-256 of every download (Windows ZIP packages also carry an individual `.sha256` for the installer); these are not signatures. Installer and AppImage copies update themselves after checking the update's signature; ZIP and tar.gz copies are told about new versions; deb and rpm installs update through the package manager. An AUR package is planned but not submitted.

Which release files are submitted for code signing, and who approves each signing, is in the **[Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing)**.

Known limitations:
- Chat reading (OCR) needs its models, which are not shipped: download them in Settings → Chat reading (OCR) → Recognition models after agreeing to their terms. On Linux it reads the VRChat window through XWayland. A native Wayland window (VRChat inside gamescope, for example) is read after you share it: Settings → Chat reading (OCR) → "Share a window…" opens your desktop's own window dialog.
- On Linux, the VR UI and chat reading from the headset view have been checked only with a stand-in for SteamVR, not with a real headset. Linux builds have been checked on KDE Plasma (Wayland) only.
- The Google, Bing and Papago web translators are unavailable (see License).

## Documentation

- [日本語のREADME](docs/readmes/README.ja.md)
- [TTS quick start: reading Japanese text aloud](/docs/internals/tts-quickstart-ja.md)
- [Troubleshooting](/docs/internals/troubleshooting.md)
- [Accessibility: help with hearing, speaking and reading, and known limits](/ACCESSIBILITY.md)
- [Model downloads and GPU/VRAM guidance](/docs/internals/model-downloads.md)
- [Original VRCT documentation](https://misyaguziya.github.io/VRCT-Docs/). It covers the upstream app, not the ASTAROT voice features.

## Performance

### Speech recognition and translation on Windows

We measured these times on December 13, 2026, on one Windows 11 PC with a Core i7-1255U and a GeForce RTX 3060 Ti. Each chart has its own scale.

![Median time per utterance after warm-up (ASTAROT 93.8 ms, TTS Voice Wizard 100.2 ms, VRCS 110.4 ms, VRCT 1,244.3 ms) and per sentence from Japanese to English (ASTAROT 366.5 ms, VRCT 685.7 ms).](docs/readmes/images/speech-translation-en.svg)

**Speech recognition.** The apps used different models and processing methods. ASTAROT (speech.cpp 0.16.0) and VRCS ran Qwen3-ASR 0.6B Q8_0 with Vulkan. TTS Voice Wizard used Windows speech recognition. VRCT ran Whisper base on the CPU.

**Translation.** ASTAROT and VRCT both ran NLLB-200 distilled 600M int8 locally with four CPU threads.

### UI prototypes on Linux

We compared [CPUI and Tauri prototypes of the same settings screen](docs/records/ui-base-prototypes-2026-12-05.md) on one Linux PC running Wayland on December 5, 2026. ASTAROT uses CPUI for its native interface. These figures describe only the prototypes. Mutation tests ran on the same PC during the measurements. We tested the other six frameworks on December 13 under a different system load, so the two groups are not directly comparable.

![First frame and idle PSS · CPUI 0.1.3 (18.1 ms, 23.0 MiB) · Tauri 2.12.5 (285.3 ms, 349.7 MiB) · Slint 1.19.1 (93.7 ms, 113.3 MiB) · egui 0.37.0 (163.7 ms, 159.6 MiB) · iced 0.14.0 (169.2 ms, 156.1 MiB) · GPUI 0.2.2 (173.2 ms, 210.0 MiB) · zgui 0.1.0 (177.2 ms, 162.3 MiB) · NativeShell 0.1.12 (770.6 ms, 192.7 MiB)](docs/readmes/images/prototypes-en.svg)

The chart shows medians for time to the first frame (5 runs) and idle memory across all processes (PSS, 3 runs, 8 seconds after launch). The minimal Tauri prototype used static HTML without React.

The NativeShell prototype used Rust, Dart and Flutter 2.5.3, the stable Flutter release at the time of NativeShell 0.1.12. We excluded Rune because it had only prereleases and no stable version.

### Caption delivery in VRChat

For the November 2026 test of eight apps, see [issue #558](https://github.com/kein5/astarot/issues/558). It records the time from the end of speech to caption delivery in VRChat on a Surface Laptop 5 with an external RTX 3060 Ti.

## Names and storage

From 0.7.0, the executable, the packages and the release files use the ASTAROT name too. The executable is `astarot` (`astarot.exe` on Windows), the deb and rpm package is `astarot`, the release files are `ASTAROT.zip`, `ASTAROT_setup.exe` and `ASTAROT-<version>-linux-x64-release.*`, and the application ID is `io.github.kein5.astarot`. Up to 0.6.x they were `vrct-vox`, `VRCT-VOX` and `io.github.kein5.vrct-vox`, and the 0.7.x releases also carried copies of their release files under those old names (dropped in 0.8.0). An update moves an install to the new names: the Windows installer replaces `vrct-vox.exe` and moves an install in `%LOCALAPPDATA%\VRCT-VOX` to `%LOCALAPPDATA%\ASTAROT`, and the `astarot` package replaces the `vrct-vox` package. On Linux, settings and data live in `astarot` directories from 0.6.0 (`~/.config/astarot` and `~/.local/share/astarot`). The first start of 0.6.0 or later moves the `vrct-vox` directories of 0.5.x there and leaves links with the old names. See [names and identifiers](/docs/internals/project-rename.md).

## Privacy and models

ASTAROT sends two kinds of usage events to its own receiver unless you turn that off (Settings → Advanced → "Send usage data"): that the app started, once a day, and an error by its fixed code, once a day per code. Each carries the app version, the OS and its version, the display language, and the PC's hardware (CPU, memory, GPUs and their driver versions). The app shows you exactly what it sends ("See what gets sent"). The text and audio of conversations, audio device names and user names are never sent, and nothing is sent before you have answered a one-time notice. Upstream VRCT's Aptabase telemetry is not used, even when an old upstream key file exists. Translation and speech services you choose still receive the text or audio you send them; turning off usage data does not make every feature offline. See [privacy](/site/en/guide/privacy.md).

No model is bundled. TTS, ASR and RVC models are downloaded only on request, or provided by you. Built packages contain no OCR weights. The upstream chat-bubble detector, which may not be shipped in a fork's release, was removed from the repository in 0.2.0; commits up to 0.1.0 still hold it under its own [terms](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.en.txt), so do not package an old checkout wholesale. The Mia2026 test voice is for local testing only and is never distributed. The bundled speech.cpp binaries carry their own notices; each model has its own license.

## Contributing

Report bugs and ask questions on **[Issues](https://github.com/kein5/astarot/issues)**, with OS, version, steps and redacted logs. Report vulnerabilities privately (see [SECURITY.md](SECURITY.md)). Do not send ASTAROT support requests to the VRCT maintainers.

## Development

[mise](https://mise.jdx.dev/) installs the pinned Node, Rust, Python, uv and Cocogitto from `mise.toml` (`mise install`) and runs the routine tasks (`mise tasks` lists them). Start with `mise run doctor`, install the headless checks with `mise run setup:headless`, and install the UI dependencies with `mise run setup:ui`. `mise run check` runs the developer-tool, Node and lint checks. The [developer guide](docs/development.md) covers the voice, UI, Rust and integration checks, the repository checks, browser tests and Cocogitto. See [CONTRIBUTING.md](CONTRIBUTING.md) for branches, commit messages and pull requests. What each stable release changed is in [CHANGELOG.md](CHANGELOG.md), from 0.2.0 on; betas and earlier releases are described on [GitHub Releases](https://github.com/kein5/astarot/releases).

- [Build and CI guide](/docs/readme_build.md)
- [Linux build pipeline](/docs/internals/linux-build-pipeline.md) and [AppImage](/docs/internals/appimage.md)
- [Release candidate and draft workflow](docs/internals/release-candidates.md)
- [Voice licenses and distribution boundaries](/docs/internals/licensing.md)

## Tech Stack

Backend<br>
[![rust](https://img.shields.io/badge/-rust-2b2b2b?style=flat-square)](https://github.com/rust-lang/rust) [![tauri](https://img.shields.io/badge/-tauri-2b2b2b?style=flat-square)](https://github.com/tauri-apps/tauri) [![speech.cpp](https://img.shields.io/badge/-speech.cpp-2b2b2b?style=flat-square)](https://github.com/nyosegawa/speech.cpp) [![llama.cpp](https://img.shields.io/badge/-llama.cpp-2b2b2b?style=flat-square)](https://github.com/ggml-org/llama.cpp) [![onnx runtime](https://img.shields.io/badge/-onnx%20runtime-2b2b2b?style=flat-square)](https://onnxruntime.ai/)

Native UI · [CPUI](https://github.com/DEEIX-AI/cpui)

Tauri frontend<br>
[![typescript](https://img.shields.io/badge/-typescript-2b2b2b?style=flat-square)](https://github.com/microsoft/TypeScript) [![react](https://img.shields.io/badge/-react-2b2b2b?style=flat-square)](https://github.com/react/react) [![vite](https://img.shields.io/badge/-vite-2b2b2b?style=flat-square)](https://github.com/vitejs/vite) [![vanilla-extract](https://img.shields.io/badge/-vanilla--extract-2b2b2b?style=flat-square)](https://github.com/vanilla-extract-css/vanilla-extract) [![radix ui](https://img.shields.io/badge/-radix%20ui-2b2b2b?style=flat-square)](https://github.com/radix-ui/primitives) [![jotai](https://img.shields.io/badge/-jotai-2b2b2b?style=flat-square)](https://github.com/pmndrs/jotai) [![motion](https://img.shields.io/badge/-motion-2b2b2b?style=flat-square)](https://github.com/motiondivision/motion) [![i18next](https://img.shields.io/badge/-i18next-2b2b2b?style=flat-square)](https://github.com/i18next/i18next)

Development<br>
[![mise](https://img.shields.io/badge/-mise-2b2b2b?style=flat-square)](https://github.com/jdx/mise) [![uv](https://img.shields.io/badge/-uv-2b2b2b?style=flat-square)](https://github.com/astral-sh/uv) [![python](https://img.shields.io/badge/-python-2b2b2b?style=flat-square)](https://github.com/python/cpython) [![biome](https://img.shields.io/badge/-biome-2b2b2b?style=flat-square)](https://github.com/biomejs/biome) [![clippy](https://img.shields.io/badge/-clippy-2b2b2b?style=flat-square)](https://github.com/rust-lang/rust-clippy) [![cocogitto](https://img.shields.io/badge/-cocogitto-2b2b2b?style=flat-square)](https://github.com/cocogitto/cocogitto) [![hk](https://img.shields.io/badge/-hk-2b2b2b?style=flat-square)](https://github.com/jdx/hk) [![vitest](https://img.shields.io/badge/-vitest-2b2b2b?style=flat-square)](https://github.com/vitest-dev/vitest) [![playwright](https://img.shields.io/badge/-playwright-2b2b2b?style=flat-square)](https://github.com/microsoft/playwright) [![storybook](https://img.shields.io/badge/-storybook-2b2b2b?style=flat-square)](https://github.com/storybookjs/storybook) [![cargo-nextest](https://img.shields.io/badge/-cargo--nextest-2b2b2b?style=flat-square)](https://github.com/nextest-rs/nextest) [![cargo-llvm-cov](https://img.shields.io/badge/-cargo--llvm--cov-2b2b2b?style=flat-square)](https://github.com/taiki-e/cargo-llvm-cov) [![cargo-mutants](https://img.shields.io/badge/-cargo--mutants-2b2b2b?style=flat-square)](https://github.com/sourcefrog/cargo-mutants) [![github actions](https://img.shields.io/badge/-github%20actions-2b2b2b?style=flat-square)](https://github.com/features/actions) [![actionlint](https://img.shields.io/badge/-actionlint-2b2b2b?style=flat-square)](https://github.com/rhysd/actionlint) [![zizmor](https://img.shields.io/badge/-zizmor-2b2b2b?style=flat-square)](https://github.com/zizmorcore/zizmor) [![cargo-deny](https://img.shields.io/badge/-cargo--deny-2b2b2b?style=flat-square)](https://github.com/EmbarkStudios/cargo-deny) [![gitleaks](https://img.shields.io/badge/-gitleaks-2b2b2b?style=flat-square)](https://github.com/gitleaks/gitleaks) [![osv-scanner](https://img.shields.io/badge/-osv--scanner-2b2b2b?style=flat-square)](https://github.com/google/osv-scanner) [![lychee](https://img.shields.io/badge/-lychee-2b2b2b?style=flat-square)](https://github.com/lycheeverse/lychee)

<details>
<summary>Builds, test coverage and development tools</summary>

<!-- Badges read their values from GitHub (Actions, Releases, the repository, the `badges` branch
     published by publish-badges.yml, or docs/testing/badges/ for milestone measurements) or from
     SonarCloud (code quality and maintainability) and OpenSSF Scorecard (published by scorecard.yml),
     except License, Platform, Discord and Conventional Commits: License and Platform follow LICENSE and
     the release files, Discord links to the permanent invite, and Conventional Commits names the commit
     message rules in CONTRIBUTING.md. Keep docs/readmes/README.ja.md the same.
     E2E tests (docs/testing/badges/tests-e2e.json) are omitted until their initial measurement is
     recorded (see docs/testing/overview.md).
     The unit and integration test JSON on the `badges` branch (tests-unit.json, tests-integration.json)
     is still published but not shown, because it overlaps the tests shield. -->
<p align="center">
  <a href="https://github.com/kein5/astarot/actions/workflows/build-linux.yml?query=event%3Aworkflow_dispatch"><img alt="linux build of the latest release candidate" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/build-linux.yml?event=workflow_dispatch&label=linux%20build"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/release.yml?query=event%3Aworkflow_dispatch"><img alt="windows build of the latest release candidate" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/release.yml?event=workflow_dispatch&label=windows%20build"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/github-code-scanning/codeql"><img alt="codeql analysis (main)" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/github-code-scanning%2Fcodeql?branch=main&label=codeql"></a>
</p>
<p align="center">
  <a href="/docs/testing/overview.md"><img alt="rust coverage (main)" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fbadges%2Fcoverage-rust.json"></a>
  <a href="/docs/testing/overview.md"><img alt="rust mutation score for the fixed core files" src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fdocs%2Ftesting%2Fbadges%2Fmutation-rust.json"></a>
</p>
<p align="center">
  <a href="https://sonarcloud.io/project/overview?id=kein5_astarot"><img alt="Code quality (SonarCloud)" src="https://sonarcloud.io/api/project_badges/measure?project=kein5_astarot&metric=alert_status"></a>
  <a href="https://sonarcloud.io/project/overview?id=kein5_astarot"><img alt="Maintainability (SonarCloud)" src="https://sonarcloud.io/api/project_badges/measure?project=kein5_astarot&metric=sqale_rating"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/kein5/astarot"><img alt="OpenSSF Scorecard" src="https://api.scorecard.dev/projects/github.com/kein5/astarot/badge"></a>
</p>
<p align="center">
  <a href="https://www.conventionalcommits.org/en/v1.0.0/"><img alt="Conventional Commits 1.0.0" src="https://img.shields.io/badge/conventional%20commits-1.0.0-fe5196?logo=conventionalcommits"></a>
</p>

</details>

## License and acknowledgements

ASTAROT is under the [MIT License](/LICENSE), and the original VRCT copyright and attribution are retained. External engines and model weights have their own terms.

[NOTICE](/NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds) lists the LGPL and GPL components included through 0.4.x, including the Seed-VC integration, with their sources and replacement instructions. Two upstream components are deliberately left out:
- PyAV, because its wheels bundle the GPL x264/x265 encoders.
- Upstream's `translator_engines`, which is licensed for official VRCT only. This is why the Google, Bing and Papago web translators are unavailable.

Thank you to the VRCT team: **みしゃ / misyaguziya** (main development), **しいな / Shiina_12siy** (UI/UX and localization), **レラ / soumt-r** (technical advice), **どね / done_vrc** (logo), and [all VRCT contributors](https://github.com/misyaguziya/VRCT/graphs/contributors). ASTAROT builds on their work. It no longer tracks upstream VRCT; nothing is sent upstream without the repository owner's explicit decision ([policy](/docs/internals/publication-and-upstream.md)).

VRChat and its associated properties are trademarks or registered trademarks of VRChat Inc. ASTAROT is not affiliated with VRChat Inc.
