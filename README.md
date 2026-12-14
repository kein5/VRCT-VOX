<h1 align="center">
  <a name="astarot"></a>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/astarot/logo-horizontal-dark.png">
    <img src="docs/brand/astarot/logo-horizontal-light.png" width="600" alt="ASTAROT: Speech, Translation, Accessibility, Revoicing &amp; OCR Toolkit">
  </picture>
</h1>

<p align="center">
  <strong>Read captions in VRChat and let ASTAROT speak your translations aloud.</strong>
</p>

<p align="center">
  <strong><a href="https://github.com/kein5/astarot/releases/latest">Download</a></strong> &nbsp; · &nbsp; <a href="#getting-started">Get started</a> &nbsp; · &nbsp; <a href="https://kein5.github.io/astarot/en/guide/tasks">User guide</a> &nbsp; · &nbsp; <a href="docs/readmes/README.ja.md">日本語</a>
</p>

<p align="center">
  <a href="https://github.com/kein5/astarot/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/kein5/astarot?label=release"></a>
  <a href="https://kein5.github.io/astarot/en/guide/requirements"><img alt="Platforms: Windows and Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-764ABA"></a>
  <a href="/LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-261633"></a>
  <a href="https://github.com/kein5/astarot/actions/workflows/voice-tests.yml?query=branch%3Amain"><img alt="Tests on Linux and Windows (main)" src="https://img.shields.io/github/actions/workflow/status/kein5/astarot/voice-tests.yml?branch=main&event=push&label=tests"></a>
  <a href="https://discord.gg/2kd3MSTnbE"><img alt="Discord server" src="https://img.shields.io/badge/discord-join-5865F2?logo=discord&logoColor=white"></a>
</p>

<p align="center">
  <a href="docs/readmes/images/translation-en.webp"><img src="docs/readmes/images/translation-en.webp" width="54%" alt="Translation settings on the desktop"></a>
  <a href="docs/readmes/images/vr-io-flow-en.webp"><img src="docs/readmes/images/vr-io-flow-en.webp" width="43%" alt="Inputs and outputs in VR"></a>
  <br><sub><strong>Desktop</strong> · Translation settings &nbsp; &nbsp; <strong>VR</strong> · Inputs and outputs (0.8.0 only)</sub>
</p>

<p align="center">
  <a href="#features">Features</a> &nbsp; · &nbsp; <a href="#status-and-downloads">Status and downloads</a> &nbsp; · &nbsp; <a href="#performance">Performance</a> &nbsp; · &nbsp; <a href="#privacy-and-models">Privacy and models</a> &nbsp; · &nbsp; <a href="#development">Development</a>
</p>

ASTAROT (formerly VRCT-VOX) is a desktop app for VRChat. It combines speech recognition (ASR), text to speech (TTS), voice conversion (RVC), chat reading (OCR) and translation.

ASTAROT is based on [VRCT](https://github.com/misyaguziya/VRCT) and maintained by [kein5](https://github.com/kein5). **It is not an official VRCT release and is not endorsed by the VRCT authors or VRChat.**

## Getting started

1. Check the [system requirements](https://kein5.github.io/astarot/en/guide/requirements) and [download ASTAROT](https://github.com/kein5/astarot/releases/latest) for Windows or Linux.
2. Follow the [installation guide](https://kein5.github.io/astarot/en/guide/install). Open ASTAROT and choose your language, where you use the app and which features you want.
3. To send translations to the chatbox, [enable OSC in VRChat](https://kein5.github.io/astarot/en/guide/first-setup). In ASTAROT, choose your languages and turn on Translation.

## Features

### Live captions and translated speech

The bundled speech.cpp ASR servers transcribe what you say into your microphone and what other players say.

[speech.cpp](https://github.com/nyosegawa/speech.cpp) reads your chat input and confirmed translations aloud through a virtual microphone in VRChat. It uses Irodori-TTS for Japanese and Qwen3-TTS for other languages. You control voice output and OSC chat text separately. For example, you can keep speaking in your own voice while ASTAROT sends the translation as speech and text.

### Voice conversion with RVC

Use RVC to change how your voice sounds through the microphone. On Windows and Linux, ASTAROT shows the runtime's license and size before downloading it.

For CUDA, you need an NVIDIA GeForce GTX 16 series or RTX 20 series GPU or newer and driver 580 or later. Since 0.6.0, you can also use DirectML on Windows with a DirectX 12 GPU. CPU conversion adds more delay and needs a CPU fast enough to process live audio.

ASTAROT dropped Seed-VC in 0.5.0. If you saved Seed-VC as your setting, the app switches it to RVC.

### Local translation with TranslateGemma

Add your own TranslateGemma GGUF file to translate on your PC. Before adding the file, check the box to confirm the Gemma terms of use. ASTAROT uses the Vulkan build of the llama.cpp server for translation and downloads it only with your consent.

### Talk AI (0.8.0 only)

Talk to an AI by voice while sharing your screen. In Settings → Talk AI, choose a service outside ASTAROT (OpenAI Realtime, Gemini Live or your own vLLM-Omni server). ASTAROT sends your voice and screen only after you press "Start conversation" and agree.

<details><summary>Voice engines, model downloads and Linux support</summary>

- **VOICEVOX inside the app, and engines you install.** To read Japanese aloud with VOICEVOX CORE, choose Settings → Text to speech (TTS) → "VOICEVOX (in the app)". Once you accept the terms, ASTAROT downloads the runtime and voice packs from the official VOICEVOX releases on GitHub.

  Under "External servers and engines", you can also connect to VOICEVOX, AivisSpeech, SHAREVOX or COEIROINK running on your PC. Credit each voice as its terms require.
- **Hear yourself.** Optionally play the same speech on your own speakers or headphones.
- **Bundled servers.** The speech.cpp servers start automatically when you turn on the corresponding switches on the control panel in the system tray or press "Play sample" in the settings.
- **Model downloads.** You can download fixed versions of Irodori-TTS, Qwen3-TTS and RVC models from Hugging Face. Hugging Face also provides M2M100 and NLLB-200 for translation. For speech recognition, you can download any model that speech.cpp supports, including Qwen3-ASR, ReazonSpeech and Haas-ja.

  ASTAROT suggests standard or lighter models based on your GPU and VRAM. These suggestions do not guarantee that a model will run. Before each download, the app shows the license and size and asks for your consent.

  After downloading a file, ASTAROT checks its size and SHA-256. It applies the model automatically when all of the following conditions hold.

  - The app is idle.
  - You have no unsaved changes to the path.
  - The saved path stayed the same throughout the download.
  - For speech recognition models, Mic input has no model selected yet.

  If ASTAROT skips applying the model, it will not try again automatically. To apply it yourself, open the model card and choose "Apply model path" or "Use this model". If Mic input already has a speech recognition model, choose "Use this model" to select the input.
- **Linux desktop.** Global shortcuts require X11 in 0.9.0. Wayland portal shortcuts were available in 0.8.0. With PipeWire, ASTAROT manages a virtual microphone and lets you select a microphone. The AppImage supports Japanese input with fcitx/Mozc or ibus.

  You can also use the VR UI and paste into X11/XWayland windows in Voice Typing Mode.

RVC also needs its runtime, HuBERT and RMVPE. See [model downloads](/docs/internals/model-downloads.md), [voice features on Windows](/docs/internals/local-setup-windows.md) and [the Linux setup notes](/docs/internals/local-setup-linux.md).

</details>

## Status and downloads

<a href="https://github.com/kein5/astarot/releases"><img alt="Downloads from GitHub Releases" src="https://img.shields.io/github/downloads/kein5/astarot/total?label=downloads"></a>

Download the latest release from **[GitHub Releases](https://github.com/kein5/astarot/releases/latest)**. The release badge above shows the version number. ASTAROT has its own version history starting at 0.1.0, separate from upstream VRCT 3.x.

Betas, stable releases and patches come from `release/X.Y` branches cut from `main`.

| Platform | Package | Updates |
| --- | --- | --- |
| Windows | Installer | ASTAROT verifies the update signature before installing. |
| Windows | ZIP | ASTAROT notifies you when an update is available. |
| Linux | AppImage | ASTAROT verifies the update signature before installing. |
| Linux | tar.gz | ASTAROT can install updates. |
| Linux | deb, rpm | Use your package manager. |

Linux packages target x64 and support CPU and Vulkan. Versions before 0.5 were tested with real models on CachyOS (KDE Plasma Wayland).

On Windows, we offer the same installer and zip for all PCs. The 0.5 releases also offer a CUDA zip with identical files. Versions before 0.5 were tested with real models on Windows 11 ([record](/docs/records/windows-voice-report.md)). Windows packages lack a code signature, so SmartScreen warns you on first launch.

**[Platform support](https://kein5.github.io/astarot/en/guide/support)** lists the checks for each package and feature in the current version. It shows which checks ran in CI and which ran on a real PC.

`SHA256SUMS-*` lists the SHA-256 checksum for every download. Windows ZIP packages also include a separate `.sha256` file for the installer. These checksums are not signatures.

We plan to offer an AUR package but have not submitted it yet.

The **[Code signing policy](https://kein5.github.io/astarot/en/guide/code-signing)** lists the release files submitted for signing and explains who approves each signing.

### Known limitations

- Chat reading (OCR) requires models that are not bundled. Go to Settings → Chat reading (OCR) → Recognition models and accept the terms to download them.

  On Linux, ASTAROT reads the VRChat window through XWayland. Only in 0.8.0: To read a native Wayland window, such as VRChat running inside gamescope, share it first. Choose Settings → Chat reading (OCR) → "Share a window…" to open your desktop's window picker.
- We tested Linux builds only on KDE Plasma (Wayland). For the VR UI and chat reading from the headset view, we used a stand-in for SteamVR. We have not tested either feature on Linux with a real headset.
- The Google, Bing and Papago web translators are unavailable (see License).

## Code signing policy

Current Windows releases are unsigned. If SignPath Foundation approves our new application, we will submit only Windows releases that GitHub Actions builds automatically in this repository.

Free code signing provided by SignPath.io, certificate by SignPath Foundation

- Committers and reviewers: kein5 (maintainer)
- Approvers: kein5 (repository owner)

ASTAROT sends information to other networked systems only when you ask it to, with two exceptions. It can check for updates at startup, and on Windows, WebView2 in version 0.8.x connects to Microsoft for security checks and updates.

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

We [compared CPUI and Tauri versions of the same settings screen](docs/records/ui-base-prototypes-2026-12-05.md) when choosing a framework for ASTAROT. ASTAROT uses CPUI for its native interface.

On December 13, 2026, we tested all eight prototypes on the same Linux PC running Wayland. We tested CPUI and Tauri separately from the other six under a different system load. You cannot directly compare the CPUI and Tauri results with those of the other six prototypes.

![First frame and idle PSS · CPUI 0.3.0 (16.5 ms, 20.8 MiB) · Slint 1.19.1 (93.7 ms, 113.3 MiB) · egui 0.37.0 (163.7 ms, 159.6 MiB) · iced 0.14.0 (169.2 ms, 156.1 MiB) · GPUI 0.2.2 (173.2 ms, 210.0 MiB) · zgui 0.1.0 (177.2 ms, 162.3 MiB) · Tauri 2.13.0 (301.1 ms, 336.6 MiB) · NativeShell 0.1.12 (770.6 ms, 192.7 MiB)](docs/readmes/images/prototypes-en.svg)

We measured the time to the first frame over 5 runs. In 3 runs, we measured idle memory use across all processes of each prototype (PSS) 8 seconds after launch. The chart shows the median for each measurement.

The minimal Tauri prototype used static HTML without React. We built the NativeShell prototype with Rust, Dart and Flutter 2.5.3. That was the stable Flutter release when NativeShell 0.1.12 came out.

We excluded Rune because it had only prereleases and no stable version.

### Caption delivery in VRChat

For the November 2026 test of eight apps, see [issue #558](https://github.com/kein5/astarot/issues/558). It records the time from the end of speech to caption delivery in VRChat on a Surface Laptop 5 with an external RTX 3060 Ti.

## Names and storage

Since 0.7.0, the executable, packages and release files have used the ASTAROT name.

- Executable: `astarot` (`astarot.exe` on Windows)
- deb and rpm package: `astarot`
- Release files: `ASTAROT.zip`, `ASTAROT_setup.exe` and `ASTAROT-<version>-linux-x64-release.*`
- Application ID: `io.github.kein5.astarot`

Through 0.6.x, the names were `vrct-vox`, `VRCT-VOX` and `io.github.kein5.vrct-vox`. We included copies of the release files under the old names throughout 0.7.x and stopped in 0.8.0.

When you update on Windows, the installer replaces `vrct-vox.exe` and moves the installation from `%LOCALAPPDATA%\VRCT-VOX` to `%LOCALAPPDATA%\ASTAROT`. For deb and rpm, the `astarot` package replaces `vrct-vox`.

Since 0.6.0, ASTAROT has stored its settings and data on Linux in two `astarot` directories, `~/.config/astarot` and `~/.local/share/astarot`. The first time you run 0.6.0 or later, the app moves the `vrct-vox` directories from 0.5.x to these locations. It leaves links under the old names. See [names and identifiers](/docs/internals/project-rename.md).

## Privacy and models

ASTAROT sends no usage data until you respond to a one-time notice. After that, ASTAROT reports two kinds of events to its own server unless you turn off "Send usage data" in Settings → Advanced.

- App startup, once a day.
- The fixed code for each error, once a day per code.

Each event includes the app version, OS and OS version, display language and hardware details (CPU, memory, GPUs and their driver versions). Choose "See what gets sent" to see the exact contents.

Usage data never includes conversation text or audio, audio device names or user names. ASTAROT never uses upstream VRCT's Aptabase telemetry, even if an old key file is present.

Turning off usage data does not take every feature offline. The translation and speech services you choose still receive the text or audio you send them. See [privacy](/site/en/guide/privacy.md).

ASTAROT ships without models. You can supply your own TTS, ASR and RVC models or ask the app to download them. Packages contain no OCR weights.

Forks may not distribute the upstream chat-bubble detector in their releases. We removed it from the repository in 0.2.0. Commits through 0.1.0 still contain it under its own [terms](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.en.txt), so do not package an entire old checkout.

We use the Mia2026 voice only for local testing and never distribute it. The bundled speech.cpp binaries carry their own notices. Each model has its own license.

## Contributing

Use **[Issues](https://github.com/kein5/astarot/issues)** to report bugs or ask questions. Include your OS, ASTAROT version, steps to reproduce the issue and redacted logs. Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md). Do not send ASTAROT support requests to the VRCT maintainers.

## Development

Use [mise](https://mise.jdx.dev/) to set up your development environment. Run `mise install` to get the versions of Node, Rust, Python, uv and Cocogitto pinned in `mise.toml`. The command `mise tasks` lists the available tasks.

1. Check your environment with `mise run doctor`.
2. Install the headless check dependencies with `mise run setup:headless`.
3. Fetch the Rust dependencies for the offline text checks with `mise run setup:rust`.
4. Run the developer-tool, text and lint checks with `mise run check`.

The [developer guide](docs/development.md) covers voice, UI, Rust, and repository checks and Cocogitto. See [CONTRIBUTING.md](CONTRIBUTING.md) for branches, commit messages and pull requests.

[CHANGELOG.md](CHANGELOG.md) lists changes in each stable release since 0.2.0. See [GitHub Releases](https://github.com/kein5/astarot/releases) for betas and earlier releases.

- [Build and CI guide](/docs/readme_build.md)
- [Linux build pipeline](/docs/internals/linux-build-pipeline.md) and [AppImage](/docs/internals/appimage.md)
- [Release candidate and draft workflow](docs/internals/release-candidates.md)
- [Voice licenses and distribution boundaries](/docs/internals/licensing.md)

## Tech Stack

[![Rust](https://img.shields.io/badge/-Rust-261633?style=flat-square)](https://github.com/rust-lang/rust) [![CPUI](https://img.shields.io/badge/-CPUI-261633?style=flat-square)](https://github.com/DEEIX-AI/cpui) [![Segal](https://img.shields.io/badge/-Segal-261633?style=flat-square)](https://github.com/kein5/segal) [![speech.cpp](https://img.shields.io/badge/-speech.cpp-261633?style=flat-square)](https://github.com/nyosegawa/speech.cpp) [![llama.cpp](https://img.shields.io/badge/-llama.cpp-261633?style=flat-square)](https://github.com/ggml-org/llama.cpp) [![ONNX Runtime](https://img.shields.io/badge/-ONNX%20Runtime-261633?style=flat-square)](https://onnxruntime.ai/)

<details><summary>Development tools and Rust versions</summary>

<p align="center">
  <a href="/native/app/Cargo.toml"><img alt="rust edition of the app" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fnative%2Fapp%2FCargo.toml&query=%24.package.edition&label=rust%20edition&color=blue"></a>
  <a href="/mise.toml"><img alt="rust toolchain pinned in mise.toml" src="https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkein5%2Fastarot%2Fmain%2Fmise.toml&query=%24.tools.rust.version&label=rust%20toolchain&color=blue"></a>
</p>

[![mise](https://img.shields.io/badge/-mise-2b2b2b?style=flat-square)](https://github.com/jdx/mise) [![uv](https://img.shields.io/badge/-uv-2b2b2b?style=flat-square)](https://github.com/astral-sh/uv) [![python](https://img.shields.io/badge/-python-2b2b2b?style=flat-square)](https://github.com/python/cpython) [![biome](https://img.shields.io/badge/-biome-2b2b2b?style=flat-square)](https://github.com/biomejs/biome) [![clippy](https://img.shields.io/badge/-clippy-2b2b2b?style=flat-square)](https://github.com/rust-lang/rust-clippy) [![cocogitto](https://img.shields.io/badge/-cocogitto-2b2b2b?style=flat-square)](https://github.com/cocogitto/cocogitto) [![hk](https://img.shields.io/badge/-hk-2b2b2b?style=flat-square)](https://github.com/jdx/hk) [![cargo-nextest](https://img.shields.io/badge/-cargo--nextest-2b2b2b?style=flat-square)](https://github.com/nextest-rs/nextest) [![cargo-llvm-cov](https://img.shields.io/badge/-cargo--llvm--cov-2b2b2b?style=flat-square)](https://github.com/taiki-e/cargo-llvm-cov) [![cargo-mutants](https://img.shields.io/badge/-cargo--mutants-2b2b2b?style=flat-square)](https://github.com/sourcefrog/cargo-mutants) [![github actions](https://img.shields.io/badge/-github%20actions-2b2b2b?style=flat-square)](https://github.com/features/actions) [![actionlint](https://img.shields.io/badge/-actionlint-2b2b2b?style=flat-square)](https://github.com/rhysd/actionlint) [![zizmor](https://img.shields.io/badge/-zizmor-2b2b2b?style=flat-square)](https://github.com/zizmorcore/zizmor) [![cargo-deny](https://img.shields.io/badge/-cargo--deny-2b2b2b?style=flat-square)](https://github.com/EmbarkStudios/cargo-deny) [![gitleaks](https://img.shields.io/badge/-gitleaks-2b2b2b?style=flat-square)](https://github.com/gitleaks/gitleaks) [![osv-scanner](https://img.shields.io/badge/-osv--scanner-2b2b2b?style=flat-square)](https://github.com/google/osv-scanner) [![lychee](https://img.shields.io/badge/-lychee-2b2b2b?style=flat-square)](https://github.com/lycheeverse/lychee)

</details>

<details><summary>Builds, test coverage and code quality</summary>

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

[NOTICE](/NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds) lists the LGPL and GPL components bundled through 0.4.x, including the Seed-VC integration. It gives their sources and explains how to replace them.

We exclude PyAV because its wheels bundle the GPL x264/x265 encoders. We also exclude `translator_engines` because its license covers only official VRCT releases. Without it, the Google, Bing and Papago web translators are unavailable.

Our thanks go to the VRCT team, including **みしゃ / misyaguziya** (main development), **しいな / Shiina_12siy** (UI/UX and localization), **レラ / soumt-r** (technical advice), **どね / done_vrc** (logo), and [all VRCT contributors](https://github.com/misyaguziya/VRCT/graphs/contributors). ASTAROT builds on their work.

ASTAROT no longer tracks upstream VRCT. Nothing is sent upstream without the repository owner's explicit decision ([policy](/docs/internals/publication-and-upstream.md)).

VRChat and its associated properties are trademarks or registered trademarks of VRChat Inc. ASTAROT is not affiliated with VRChat Inc.

<p align="center">
  <a href="#astarot"><img src="docs/brand/astarot/icon-64.png" width="36" alt="Back to top"></a>
</p>
