# NOTICE

## Optional voice integration in this fork

VRCT-VOX is an independent fork of VRCT. Original VRCT copyright and MIT
license notices are retained in `LICENSE`. The upstream chat-bubble model was
removed in 0.2.0 (see below); **fork binary distributions exclude all OCR
weights** while retaining their attribution documents.

The fork supports external engines and a fixed speech.cpp binary bundle with
separate third-party notices. Windows builds carry its Vulkan build and the GGML DLLs
for the CPU and Vulkan. Linux builds
carry its CPU build and its Vulkan build of the same release side by side, each
with the same notices. RVC voice conversion is the fork's own
reimplementation (`native/rvc-runtime`, MIT), shipped as `astarot-rvc-worker`; its
Rust dependencies are listed with the app's (see "Rust crates in VRCT-VOX
builds" below). The ONNX Runtime the worker runs on (Microsoft's NuGet
packages), the NVIDIA CUDA and cuDNN libraries (NVIDIA's PyPI wheels) and the
HuBERT and RMVPE weights it uses are not bundled: the app fetches them from
their providers after the user's consent (see "RVC base models" below). Voice recordings and additional TTS/ASR/VC model weights are not
bundled. Mia2026 is validation-only. The Seed-VC integration
(`integrations/seed_vc/`, files marked GPL-3.0-only) was carried by builds up
to 0.4.x and left the repository with the Python backend in 0.6.0. Engine dependencies
and weights have their own licenses. See [voice licensing](docs/internals/licensing.md) for component
boundaries, original sources, and unresolved binary distribution obligations.
Do not infer the complete stack's license from the main MIT license alone.

Upstream VRCT's `translator_engines` extension (Google, Bing and Papago web
translation) is licensed for official VRCT distributions only. VRCT-VOX does
not include it, so those web translators are not offered; DeepL and the LLM
providers remain, and from 0.5.0 the official Google Cloud Translation and
NAVER Papago APIs, used with the user's own key. The distribution policy rejects it in any build. For local
translation see "Downloadable CTranslate2 translation weights" below.

## Removed: VRCT's chat-bubble detection model

Commits up to VRCT-VOX 0.1.0 contain `src-python/models/ocr/onnx/chatbox_yolox_tiny.onnx`,
the chat-bubble detection model of upstream VRCT. It is not covered by the MIT
License: it is licensed under the VRCT Chat-Bubble Detection Model License
Agreement (Copyright (c) 2026 misyaguziya), whose text sits next to it in those
commits and in [upstream VRCT](https://github.com/misyaguziya/VRCT). That
agreement allows a fork to run the model while working on VRCT itself, and not
to ship it in a fork's own release.

VRCT-VOX never shipped or ran the model, and is no longer a fork that works on
VRCT, so the file was removed in 0.2.0. VRCT-VOX's own detector, trained
separately and published under MIT, is downloaded only with the user's consent
(see the OCR section below and `docs/ocr_model_license.md` for the background).

## Third-party OCR model weights (upstream VRCT; not in VRCT-VOX builds)

Upstream VRCT bundles these weights in its own builds. VRCT-VOX builds exclude
them, as stated above; the table is kept for attribution.

| Component | Version | License |
|---|---|---|
| YOLOX `yolox_tiny.pth` (COCO-pretrained base of the model above; not shipped, used only at training time) | 0.1.1rc0 | Apache-2.0 |
| RapidOCR (code and YAML config only; its bundled PP-OCR weights are stripped from builds) | 3.9.2 | Apache-2.0 |
| PaddleOCR PP-OCRv6 small det/rec and PP-OCRv5 mobile script recognisers (official ONNX exports by PaddlePaddle on Hugging Face; not shipped, downloaded only after the user agrees in Settings → Chat reading (OCR)) | pinned revisions in the model download catalog (`native/model-catalog/src/entries.rs`; up to 0.4.x `src-python/models/model_downloads/catalog.py`) | Apache-2.0 |

VRCT-VOX's own chat-bubble detector, `vrct_vox_chatbox_yolox_tiny.onnx`, is a
separate model: a YOLOX-Tiny trained from VRCT-VOX's own frames with
`tools/chatbox_lab` from Megvii's COCO weights (Apache-2.0), published under
MIT at [kein5/vrct-vox-chatbox-detector](https://huggingface.co/kein5/vrct-vox-chatbox-detector).
It is not derived from the upstream model or its outputs. It is not shipped either; it is downloaded only after the
user agrees in Settings → Chat reading (OCR) (catalog entry `vrct-vox-chatbox-detector`).

## Bundled Silero VAD model

The microphone and speaker transcription finds speech with the Silero VAD v5
model (MIT, Silero Team), as split into two ONNX graphs by faster-whisper (MIT,
SYSTRAN). Builds up to 0.4.x ship those two files (about 1.2 MB in all) and
their license texts in `licenses/silero-vad/`, which also lists their sizes,
SHA-256 and sources. From 0.5.0 the speech recognition runs in Rust, which does
not use these files, so the builds carry neither the files nor their texts. The
repository kept both until 0.6.0 removed them with the Python backend; the
0.4.x tags hold them. Voice activity detection on speech.cpp uses the Silero
VAD GGUF of the model download catalog, downloaded after consent.

## Outfit typeface (ASTAROT brand)

The ASTAROT wordmark in `docs/brand/astarot/` is outlined from Outfit Bold, and
the logos set their subtitle in Outfit. Outfit is licensed under the SIL Open
Font License 1.1, Copyright 2021 The Outfit Project Authors. ASTAROT does
not bundle the Outfit font files. The license text and the
sources are in `licenses/outfit/`.

## Noto Sans JP typeface (CPUI Japanese UI font)

The CPUI desktop interface uses the variable font Noto Sans JP
(`fonts/NotoSansJP[wght].ttf`, weight axis 100–900) as an unmodified external
font file placed in `fonts/`. Noto Sans JP is licensed under the SIL Open Font
License 1.1, Copyright 2014-2021 Adobe (http://www.adobe.com/), with Reserved
Font Name 'Source'. The full license text and provenance are in
`licenses/noto-sans-jp/`. From 0.9.0-beta.1 the release packages carry the CPUI
app (`astarot-app`, installed as `astarot`) and bundle this font in
`_internal/fonts/`, with `_internal/licenses/noto-sans-jp/` (`OFL.txt` and
`NOTICE.md`) beside it: on Windows in the ZIP, which the NSIS installer
downloads and unpacks, and on Linux in the `tar.gz`, the AppImage, the deb and
the rpm. On Windows, `tools/build_windows.py` sets `ASTAROT_INCLUDE_CPUI_FONTS=1`.
The Linux candidate build uses `--include-cpui-fonts`. The Tauri packages
through 0.8.x did not bundle the font.

| Component | File | Version | Size | SHA-256 | License |
|---|---|---|---|---|---|
| Noto Sans JP (variable, `wght` 100–900) | `fonts/NotoSansJP[wght].ttf` | `2.004-H2` (`Sans2.004`, Google Fonts commit `66a36c8c94b1`) | 9,589,900 bytes (9.15 MiB) | `c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f` | SIL Open Font License 1.1 |

## Segal for CPUI

The native app uses [segal-cpui](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f)
under the MIT License. ASTAROT includes the source in `native/segal-cpui` and uses
the workspace CPUI dependency. The crate retains the original ASTAROT copyright
notices in its [license](https://github.com/kein5/segal/blob/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f/LICENSE).

## shadcn/ui (component design)

The Tauri app through 0.8.x followed the component designs of
[shadcn/ui](https://github.com/shadcn-ui/ui), using Radix and vanilla-extract.
The CPUI app uses segal-cpui. No shadcn/ui package is a dependency.
shadcn/ui is licensed under the MIT License:

```text
MIT License

Copyright (c) 2023 shadcn

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Whisper weights from earlier versions

VRCT-VOX no longer uses or downloads Whisper weights. Local speech
recognition runs on speech.cpp, with models that are downloaded only after
consent from the model download catalog. Earlier versions downloaded Whisper
weights into `weights/whisper/` after checkbox consent. Those models derive
from [OpenAI Whisper](https://github.com/openai/whisper/blob/main/LICENSE)
(MIT); the pinned CTranslate2 conversions came from Systran (tiny through
large-v3), Zoont (large-v3-turbo-int8), and deepdml (large-v3-turbo).
Version 0.6.0 removed the Old Whisper models page.

## Downloadable speech recognition models (speech.cpp)

The speech recognition models are not shipped. Each file is downloaded from a
pinned Hugging Face revision only after the user agrees in Settings → Speech
recognition (ASR). The catalog offers every file that the bundled speech.cpp
lists for Qwen3-ASR 0.6B and 1.7B (Qwen, Apache-2.0), ReazonSpeech v2 (Reazon
Research, Apache-2.0), Parakeet TDT-CTC 0.6B ja and Parakeet TDT 0.6B v3
(NVIDIA, CC BY 4.0), Haas-ja v1.0 (Third Intelligence, Apache-2.0),
Nemotron 3.5 Transcribe 30B-A4B (NVIDIA, OpenMDW-1.1), Parakeet
TDT-CTC 0.6B ja Dialogue (DeNA, CC BY 4.0), Cohere Transcribe 2.0 and
2.0 Nano (Cohere Labs, Apache-2.0), and Kanaria v1.0 (Parakeet Inc., Apache-2.0),
all converted to GGUF by sakasegawa.
Parakeet Inc. fine-tuned ReazonSpeech k2 v2 and exported it
to ONNX for Kanaria. Its encoder uses ModernBERT-Ja-70M (MIT, Copyright
(c) 2025 SB Intuitions). sakasegawa also quantized the model.
`licenses/speechcpp-models/NOTICE.md` lists the sources, revisions
and the license review.

## Downloadable CTranslate2 translation weights

None of these weights ship with VRCT-VOX. Up to 0.4 the app downloaded the
selected one from Hugging Face into `weights/ctranslate2/`. Since 0.5.0 the
builds contain no CTranslate2: the app neither downloads nor reads these
weights, and removes those earlier versions downloaded after start-up. Local
translation now runs on ONNX Runtime (`native/translate-onnx`, see "Rust crates
in VRCT-VOX builds" below); its ONNX conversions of M2M100 418M and 1.2B and
NLLB-200 distilled 600M and 1.3B are offered through the consented model catalog
(see that section). The setting keeps the values
in the table, which now select the ONNX conversion of the same model, and
Settings → Translation shows the license next to each model.

| Weight (setting value) | Downloaded from | Upstream model | License |
|---|---|---|---|
| `m2m100_418M-ct2-int8` (**default**) | `jncraton/m2m100_418M-ct2-int8` | `facebook/m2m100_418M` | MIT |
| `m2m100_1.2B-ct2-int8` | `jncraton/m2m100_1.2B-ct2-int8` | `facebook/m2m100_1.2B` | MIT |
| `nllb-200-distilled-600M-ct2-int8` | `JustFrederik/nllb-200-distilled-600M-ct2-int8` | `facebook/nllb-200-distilled-600M` | CC-BY-NC-4.0 (non-commercial) |
| `nllb-200-distilled-1.3B-ct2-int8` | `OpenNMT/nllb-200-distilled-1.3B-ct2-int8` | `facebook/nllb-200-distilled-1.3B` | CC-BY-NC-4.0 (non-commercial) |
| `nllb-200-3.3B-ct2-int8` | `OpenNMT/nllb-200-3.3B-ct2-int8` | `facebook/nllb-200-3.3B` | CC-BY-NC-4.0 (non-commercial) |

The next three paragraphs describe how 0.4.x and earlier downloaded these
weights; 0.5.0 and later do not download them.

Every built-in acquisition requires checkbox consent to the exact model and
manifest, including an already-selected NLLB model and its pinned
tokenizer files. The backend refuses download requests without that consent or with
an outdated manifest. NLLB-200 review always labels CC-BY-NC-4.0 as
non-commercial; selecting a different NLLB model also requires license
confirmation. Keeping an existing selection does not grant download consent.

CTranslate2 tokenizers derive from the upstream models in the table and carry
the same MIT or CC-BY-NC-4.0 terms. Acquisition now uses the tokenizer files
already included in the pinned CTranslate2 conversion repositories, with sizes
and SHA-256 in builtin_model_pins.py. The review total includes these files.
Inference reads only these verified local files; no separate upstream tokenizer
acquisition occurs. Existing Hub caches are retained but are not used for admission.
The changed acquisition manifest requires renewed consent before downloading.
No model files or new third-party dependencies are bundled by this change.

Consent is saved per model and manifest in `LEGACY_MODEL_DOWNLOAD_CONSENTS`.
Startup auto-acquisition requires a matching saved consent in addition to the
auto-download switch; legacy settings have no recorded consent. Existing
files and saved selections are preserved.

Earlier versions made `nllb-200-distilled-600M-ct2-int8` the default.
Configurations saved by those versions keep it, and the app shows a one-time
notice about its license.

This table and the OCR table above cover **model weights** only. Since 0.5.0
the builds contain no Python: the Python packages in `pyproject.toml` (resolved
in `uv.lock`) are used only by the development tools and the tests, and carry
their own licenses.
The Tauri app through 0.8.x bundled three.js (MIT, three.js authors) and
@pixiv/three-vrm with its packages (MIT, pixiv Inc.) for the AI avatar
window (#977). The CPUI app does not bundle these libraries.

## Talk AI desktop avatar

Bevy, bevy_vrm and bevy_shader_mtoon render the local VRM file that the
user selects. The packages include their Rust license texts and no avatar model.
The following notice covers the MikkTSpace code in bevy_mikktspace.

```text
Copyright (C) 2011 by Morten S. Mikkelsen

This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
```

## Rust crates in VRCT-VOX builds

The application, the RVC worker (`astarot-rvc-worker`) and the VOICEVOX worker
(`astarot-voicevox-worker`) are built from Rust crates. From 0.9.0-beta.1 the
application installed as `astarot` is the CPUI app (`native/app`, the Cargo
package `astarot-app`); up to 0.8.x it was the Tauri app (`src-tauri`). Every
build lists the crates used by the selected app and both workers for its
platform, with each crate's license, in
`_internal/licenses/rust/README.md` (`crates.json` holds the same list), and
carries the license texts each crate publishes in
`_internal/licenses/rust/<crate>-<version>/`. `tools/rust_licenses.py` makes
the list from the lock file of the repository's Cargo workspace (`Cargo.lock`)
when the package is built, with the crates that `cargo tree` lists for each
executable. The application
also contains the backend core and the crates it uses (`native/core`,
`native/adapters`, `native/app-identity`, `native/audio-routing`, `native/ops`, `native/speech-server`,
`native/translation`, `native/translate-onnx`, `native/tts`,
`native/voice-conversion`, `native/vr-overlay`, `native/openvr-client`,
`native/ocr-runtime`, `native/onnx-runtime`, `native/transcription`,
`native/ui`, `native/ui-vr`, `native/overlay`, `native/platform`, `native/i18n`,
`native/error-codes`, `native/llama-server`, `native/model-catalog`,
`native/net-transport`, `native/server-runner`, `native/talk-ai` and
`native/voicevox`); they are VRCT-VOX's own
code under `LICENSE`, and the list marks them so.

The CPUI app depends on TRIMASEL's conversion interface and platform support.
On Windows it also uses the Mozc client (MIT, [revision 30fe6db](https://github.com/kein5/trimasel/tree/30fe6dbd95ee07f95f4dd1d0ffc88baac6366774)).
The generated Mozc protocol bindings carry the BSD-3-Clause notice in
`_internal/licenses/rust/trimasel-mozc-0.1.0/LICENSE-Mozc`. These crates
include no conversion server, dictionary or Zenz model.

`native/ocr-runtime` (chat reading) reimplements, so that its results match
the earlier Python implementation, the image operations of OpenCV 4.10.0
(Apache-2.0, OpenCV team), the pre- and post-processing of RapidOCR 3.9.2
(Apache-2.0, RapidAI) and the polygon offset of Clipper 6.4.2 as bundled by
pyclipper 1.4.0 (Boost Software License 1.0, Angus Johnson); it follows GEOS's
order of operations for two area and length formulas. No source file of these
projects is included. ONNX Runtime is not built into the application: chat
reading loads the library at run time. The packages ship the official CPU build
of ONNX Runtime 1.31.0 (MIT, Microsoft Corporation), taken from Microsoft's
NuGet package `Microsoft.ML.OnnxRuntime` 1.31.0, for it in
`_internal/onnxruntime`, with its license and third-party notices from the same
package in `_internal/licenses/onnxruntime` (`LICENSE`, `ThirdPartyNotices.txt`).

The VR overlay and chat reading's headset view load the OpenVR client library
at run time. The packages ship `libopenvr_api_64` of OpenVR SDK 2.12.14
(BSD-3-Clause, Valve Corporation), taken from the pyopenvr 2.12.1401 wheel
(BSD-3-Clause, Christopher Bruns) as builds up to 0.4.x did, in
`_internal/openvr`, with both license texts in `_internal/licenses/openvr`
(`LICENSE`, `pyopenvr-LICENSE`).

`native/translate-onnx` (local translation) is the fork's own code (MIT). It
uses `tokenizers` (Apache-2.0, Hugging Face) for SentencePiece segmentation and
loads the same ONNX Runtime library as chat reading at run time (the CPU build
above); the builds of ONNX Runtime with other execution providers (DirectML,
CUDA, OpenVINO, MIGraphX, WebGPU) are not bundled. For running translation on a
GPU the app offers two of them, fetched from their providers only after the
user's consent and kept in the settings folder (`vc_runtimes/`): the CUDA 13
build of ONNX Runtime 1.31.0 (MIT, Microsoft's NuGet package) with NVIDIA's
CUDA and cuDNN libraries (NVIDIA's PyPI wheels, under the CUDA EULA and the
cuDNN license), the same files as the RVC GPU runtime, where an NVIDIA driver
is found; and, on Windows, the DirectML build of ONNX Runtime 1.24.4 (MIT,
NuGet package `Microsoft.ML.OnnxRuntime.DirectML`) with DirectML 1.15.4 (NuGet
package `Microsoft.AI.DirectML`, under the Microsoft Software License Terms for
DirectML, which allow its use on Windows only and say it may send usage data to
Microsoft). The app loads one of them instead of the shipped CPU build at start
when the user chose its device for translation; chat reading then uses it too.
The RVC worker (`astarot-rvc-worker`) also loads the DirectML build, in its own
process, when it converts through DirectML.
No translation model is bundled: the int8 ONNX conversions of M2M100 418M
and 1.2B (MIT; 418M is the default; `kein5/m2m100_418M-onnx-int8`,
`kein5/m2m100_1.2B-onnx-int8`, each with the MIT licence text in `LICENSE`)
and NLLB-200 distilled 600M and 1.3B (CC-BY-NC-4.0;
`kein5/nllb-200-distilled-600M-onnx-int8`,
`kein5/nllb-200-distilled-1.3B-onnx-int8`) are offered only through the
consented model catalog, pinned by revision, size and SHA-256 in
`native/ops/data/translation_models.json`, each with a model card that names
the source model, its authors (Meta AI) and the changes made. A model the user
adds to the translation catalog from a folder of their own is under its own
license, which the user is responsible for. A model under a non-commercial license, such as NLLB-200, is
never the default and downloads only after the user has also ticked a separate
acknowledgement that names its license and allows only non-commercial use; the
backend refuses the download without it. Selecting an NLLB-200 model keeps its
own license confirmation. The planned entries are recorded in
`docs/internals/licensing.md`.

A decoder-only translation LLM such as TranslateGemma runs on llama.cpp's
`llama-server` (ADR-015), which is not bundled either. The app offers its
release b12125 from llama.cpp's GitHub releases (`ggml-org/llama.cpp`), a
Vulkan build and a CPU build for Windows and Linux on x86-64, fetched only
after the user's consent and pinned by size and SHA-256, and keeps the server
and the libraries it loads in the settings folder (`vc_runtimes/llamacpp-*`).
llama.cpp and ggml are under the MIT license (Copyright (c) 2023-2026 The ggml
authors; the Linux archives carry it as `LICENSE`). The Windows archives also
carry LLVM's OpenMP runtime (`libomp.dll`, Apache-2.0 WITH LLVM-exception, with
its license as `LICENSE-LLVM-OpenMP`). The server's libraries also contain
cpp-httplib (MIT) and nlohmann/json (MIT), and on Windows BoringSSL (Apache-2.0
and the OpenSSL and ISC licenses); their license texts are not in the archives.
On Linux the server uses the distribution's OpenSSL 3, `libgomp` and Vulkan
loader, which the app does not fetch. No model comes with it: the user adds a
GGUF file of their own and answers for its source and license. TranslateGemma
is under the Gemma Terms of Use and the Gemma Prohibited Use Policy, which
also bind the person who uses it; a catalog model under those terms downloads
only after a separate acknowledgement of them.

`native/transcription` (speech recognition) reimplements, so that phrases are
cut as before, the energy-based listening of SpeechRecognition 3.10.4
(BSD-3-Clause, Anthony Zhang) as the fork used by the earlier Python
implementation ran it, and `audioop`'s `rms` and `ratecv` of CPython
(PSF-2.0). No source file of these projects is included. It does not send
Google's web speech requests or carry that library's default key.

The crates are under permissive licenses (MIT, Apache-2.0, BSD, ISC, Zlib,
Unicode-3.0, CC0-1.0 and similar). The Tauri app through 0.8.x also used
`cssparser`, `selectors` and `dwrote` under the Mozilla Public License 2.0.
Where a crate offers a choice that includes a copyleft license,
such as `self_cell` (Apache-2.0 OR GPL-2.0-only) in the CPUI app, ASTAROT uses
it under the permissive one. VRCT-VOX does not modify them. The source code of every listed crate, these included, is on
crates.io at the version listed (`https://crates.io/crates/<crate>/<version>`),
except for [Segal for CPUI](#segal-for-cpui), the TRIMASEL crates and `sudachi`. ASTAROT takes
`sudachi` (sudachi.rs, Apache-2.0, Works Applications)
from its GitHub repository at the commit of the tag v0.6.11
(`https://github.com/WorksApplications/sudachi.rs`). It embeds the
repository's settings and character definitions (`resources/`) under the same
license.

The application checks TLS certificates against Mozilla's root CA
certificates in the `webpki-roots` crate. That data is derived from the
[Common CA Database (CCADB)](https://www.ccadb.org/) and is used under the
[CCADB Data Usage Terms](https://www.ccadb.org/rootstores/usage#ccadb-data-usage-terms),
that is, the Community Data License Agreement – Permissive, Version 2.0
(CDLA-Permissive-2.0), whose text is in
`_internal/licenses/rust/webpki-roots-<version>/LICENSE`.

A few crates publish no license text in their package. For those, the texts
come from the crate's own repository or from the license's canonical text, as
recorded with their sources in
[`licenses/rust/supplements.json`](licenses/rust/supplements.json).

The CPUI app uses AccessKit (`accesskit` and its platform crates, MIT OR
Apache-2.0, `accesskit_winit` Apache-2.0) for screen readers. AccessKit's
authors state that significant portions of it are derived from Chromium's
accessibility code, under Chromium's BSD-style license; that text is in each
AccessKit folder as `LICENSE.chromium`, with the `AUTHORS` list.

## SudachiDict (hiragana and romaji readings)

The readings shown with messages come from Sudachi (sudachi.rs, above) and a
SudachiDict system dictionary by Works Applications / the WAP Tokushima
Laboratory of AI and NLP, licensed under the Apache License 2.0. Parts of the
dictionary come from UniDic (Copyright (c) 2011-2013, The UniDic Consortium,
BSD-3-Clause) and from mecab-unidic-NEologd (Toshinori Sato, Apache-2.0). The
dictionary ships in `_internal/build/sudachi/` with the distribution's `LEGAL`
and `LICENSE-2.0.txt`, which carry these notices. Builds include the full
edition, which `tools/sudachi_dictionary.py` fetches from the official release
at a pinned version, size and SHA-256 (`docs/internals/core-integration.md`,
item 3; issue #924).

## RVC base models

RVC voice conversion uses two base models that VRCT-VOX does not ship. After
the user agrees on the RVC runtime setup screen, the app fetches them from
[lj1995/VoiceConversionWebUI](https://huggingface.co/lj1995/VoiceConversionWebUI)
at a pinned revision and checks their sizes and SHA-256
([record](docs/records/rvc-base-artifacts.proposal.json)). That repository
marks them MIT.

| Model | Files | Upstream |
|---|---|---|
| HuBERT feature extractor (`hubert_base`) | `config.json`, `pytorch_model.bin` | [ContentVec](https://github.com/auspicious3000/contentvec) (MIT), built on [fairseq](https://github.com/facebookresearch/fairseq)'s HuBERT (MIT), as credited by [RVC](https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI) |
| RMVPE pitch extractor | `rmvpe.onnx` | [RMVPE](https://github.com/Dream-High/RMVPE) (Apache-2.0); weights trained by yxlllc and RVC-Boss |

## VOICEVOX CORE for in-app TTS

In-app VOICEVOX (ADR-019) runs VOICEVOX CORE in the fork's own worker,
`astarot-voicevox-worker` (`native/voicevox`, MIT), which the Windows and Linux
release packages ship; its Rust dependencies are listed with the app's (see
"Rust crates in VRCT-VOX builds" above). VOICEVOX's own files are not bundled.
After the user agrees in Settings, the app fetches them from their GitHub
releases at pinned versions and checks their sizes and SHA-256
([model downloads](docs/internals/model-downloads.md)):

| Component | Version | License or terms |
|---|---|---|
| C API of [voicevox_core](https://github.com/VOICEVOX/voicevox_core) | 0.17.1 | MIT; its `LICENSE` is kept beside it as `voicevox_core-LICENSE` |
| [voicevox_onnxruntime](https://github.com/VOICEVOX/onnxruntime-builder) (the DirectML build on Windows, the CPU build on Linux) | 1.17.3 | VOICEVOX ONNX Runtime 利用規約 (a credit is required; decompiling and reverse engineering are forbidden), kept beside it as `voicevox_onnxruntime-TERMS.txt` with its third-party notices |
| Open JTalk system dictionary ([r9y9/open_jtalk](https://github.com/r9y9/open_jtalk)) | 1.11 (release v1.11.1) | BSD-3-Clause; its `COPYING` is kept beside it as `open_jtalk_dic-COPYING` |
| Voice model `0.vvm` ([voicevox_vvm](https://github.com/VOICEVOX/voicevox_vvm)) | 0.17.1 | [VOICEVOX 音声モデル 利用規約](https://github.com/VOICEVOX/voicevox_vvm/blob/2c47eb0db00acf5a6dbcc3a6e887d726f9b04d5d/TERMS.txt) and each character's own terms: [四国めたん and ずんだもん](https://zunko.jp/con_ongen_kiyaku.html), [春日部つむぎ](https://tsumugi-official.studio.site/rule), [雨晴はう](https://amehau.com/?page_id=225) |
| Voice models `6.vvm`, `7.vvm`, `15.vvm`, `16.vvm`, `17.vvm`, `18.vvm` and `20.vvm` ([voicevox_vvm](https://github.com/VOICEVOX/voicevox_vvm)) | 0.17.1 | The same `TERMS.txt`, and each character's own terms: [No.7](https://voiceseven.com/#j0200) (`6.vvm`), [後鬼](https://ついなちゃん.com/voicevox_terms/) (`7.vvm`, `16.vvm`), [青山龍星](https://www.virvoxproject.com/voicevoxの利用規約), [もち子さん](https://vtubermochio.wixsite.com/mochizora/利用規約) and [小夜/SAYO](https://316soramegu.wixsite.com/sayo-official/guideline) with more styles of ずんだもん (`15.vvm`), [Voidoll](https://blog.nicovideo.jp/niconews/224589.html) (`17.vvm`), [ぞん子](https://zonko.zone-energy.jp/guideline) and 中部つるぎ (`18.vvm`, the latter under the terms of ずんだもん), [ユーレイちゃん](https://u-stella.co.jp/voicevox-ure-chan-tucumo-terms-of-use/) (`20.vvm`) |
| Voice models `1.vvm`, `2.vvm`, `3.vvm`, `4.vvm`, `5.vvm`, `8.vvm`, `9.vvm`, `10.vvm`, `11.vvm`, `12.vvm`, `13.vvm`, `14.vvm`, `19.vvm`, `21.vvm`, `22.vvm`, `23.vvm`, `24.vvm` and `25.vvm` ([voicevox_vvm](https://github.com/VOICEVOX/voicevox_vvm)) | 0.17.1 | The same `TERMS.txt`, and the own terms of the characters they add: [冥鳴ひまり](https://meimeihimari.wixsite.com/himari/terms-of-use), [九州そら, 中国うさぎ, 東北ずん子, 東北きりたん, 東北イタコ and あんこもん](https://zunko.jp/con_ongen_kiyaku.html), [波音リツ](https://www.canon-voice.com/terms/), [玄野武宏, 白上虎太郎, 雀松朱司, 麒ヶ島宗麟 and 黒沢冴白](https://www.virvoxproject.com/voicevoxの利用規約), [剣崎雌雄](https://frontier.creatia.cc/fanclubs/413/posts/4507), [WhiteCUL](https://web.archive.org/web/20250116120251/https://www.whitecul.com/guideline) (a copy of 2025-01-16 on the Internet Archive; its site no longer serves the page), [ちび式じい](https://docs.google.com/presentation/d/1AcD8zXkfzKFf2ertHwWRwJuQXjNnijMxhz7AJzEkaI4), [櫻歌ミコ](https://voicevox35miko.studio.site/rule), [ナースロボ＿タイプＴ](https://www.krnr.top/rules), [†聖騎士 紅桜†](https://commons.nicovideo.jp/material/nc296132), [春歌ナナ](https://nanahira.jp/haruka_nana/guideline.html), [猫使アル and 猫使ビィ](https://nekotukarb.wixsite.com/nekonohako/利用規約), [栗田まろん](https://aivoice.jp/character/maron/), [あいえるたん](https://www.infiniteloop.co.jp/special/iltan/terms/), [満別花丸](https://100hanamaru.wixsite.com/manbetsu-hanamaru/rule), [琴詠ニア](https://commons.nicovideo.jp/works/nc315435), [離途](https://litmus9.com/voicebank), [夜語トバリ and 暁記ミタマ](https://yogataritobari.studio.site/#rules), [里石ユカ](https://satoishiyuka.wixsite.com/satoishi/kiyaku), [ブイブイ・コバコ](https://vv-cobaco.com/terms). They also hold more styles of 四国めたん, ずんだもん, 九州そら and the characters above | <!-- writing-exempt: the character's name as its terms write it -->

<!-- writing-exempt-start: the credits exactly as the voices' terms write them -->
Credits: VOICEVOX:四国めたん, VOICEVOX:ずんだもん, VOICEVOX:春日部つむぎ, VOICEVOX:雨晴はう,
VOICEVOX:冥鳴ひまり, VOICEVOX:九州そら, VOICEVOX:波音リツ, VOICEVOX:中国うさぎ, VOICEVOX:玄野武宏,
VOICEVOX:剣崎雌雄, VOICEVOX:No.7, VOICEVOX:後鬼, VOICEVOX:WhiteCUL, VOICEVOX:白上虎太郎,
VOICEVOX:ちび式じい, VOICEVOX:櫻歌ミコ, VOICEVOX:ナースロボ＿タイプＴ, VOICEVOX:†聖騎士 紅桜†,
VOICEVOX:雀松朱司, VOICEVOX:麒ヶ島宗麟, VOICEVOX:春歌ナナ, VOICEVOX:猫使アル, VOICEVOX:猫使ビィ,
VOICEVOX:栗田まろん, VOICEVOX:あいえるたん, VOICEVOX:満別花丸, VOICEVOX:琴詠ニア, VOICEVOX:青山龍星,
VOICEVOX:もち子(cv 明日葉よもぎ), VOICEVOX:小夜/SAYO, VOICEVOX:Voidoll(CV:丹下桜),
VOICEVOX:ぞん子, VOICEVOX:中部つるぎ, VOICEVOX:離途, VOICEVOX:黒沢冴白,
VOICEVOX:ユーレイちゃん(CV:神崎零), VOICEVOX:東北ずん子, VOICEVOX:東北きりたん, VOICEVOX:東北イタコ,
VOICEVOX:あんこもん, VOICEVOX:夜語トバリ, VOICEVOX:暁記ミタマ, VOICEVOX:里石ユカ（つぼみ）,
VOICEVOX:ブイブイ・コバコ.
<!-- writing-exempt-end -->

The app shows the credit of the chosen character below the voice choice, on
the download consent screen and in "About ASTAROT". Speech in the voice of
雨晴はう is not passed through the voice conversion, as that character's terms
forbid audio that VOICEVOX did not generate directly. Nor is speech in the
voice of ナースロボ＿タイプＴ, whose terms forbid turning its audio into another <!-- writing-exempt: the character's name as its terms write it -->
voice with an AI voice changer.

`TERMS.txt` limits the use of seven characters. Individuals may use No.7 and
ユーレイちゃん only for non-commercial purposes. Use of 青山龍星, もち子さん, 後鬼
and Voidoll in which a company takes part, and commercial use of ぞん子, need
the rights holder's confirmation first. The use allowed for もち子さん leaves
out audio works, voice material and games. Before a voice model with such a
character downloads, the app asks the user to acknowledge each of these
limits, and the voice choice repeats them for the chosen character.
VOICEVOX ENGINE (LGPL-3.0) is not used, bundled or downloaded; connecting to a
VOICEVOX ENGINE that the user installs (ADR-008) conveys nothing.

## Windows installer (NSIS)

From 0.9.0-beta.1 `tools/nsis_installer.py` builds the Windows installer with
NSIS 3.13 (Nullsoft Scriptable Install System), the archive the Tauri project
redistributes (`tauri-apps/binary-releases`, the one the Tauri CLI downloads
for its own NSIS installers), and the `nsis_tauri_utils` 0.5.3 plugin (MIT OR
Apache-2.0, the Tauri project), each pinned by size and SHA-256 in
[`tools/nsis/nsis-tools.json`](tools/nsis/nsis-tools.json). The setup
executable and the uninstaller it writes contain NSIS's installer stub and
plug-ins (zlib/libpng license) and its LZMA decompressor (Common Public License
1.0, with the authors' exception for code linked to it). ASTAROT does not modify
NSIS; its source code, the LZMA module included, is published at
[nsis.sourceforge.io](https://nsis.sourceforge.io/Download) and
[github.com/kichik/nsis](https://github.com/kichik/nsis), and we will provide a
copy of the NSIS 3.13 source on request through this repository's Issues.

## Windows installer download component

The Windows installer uses NScurl. Its retained notices for NScurl, Brotli,
curl, nghttp2, OpenSSL, zlib and Zstandard are embedded in the setup executable
under `$PLUGINSDIR/licenses/nscurl/` and can be read by extracting the installer
with 7-Zip, even if the application download fails. The Windows application
ZIP also includes these texts in `_internal/licenses/nscurl/` (the `../nscurl/`
directory relative to the installed copy of this NOTICE).
The retained source copies are in
[`distribution/nsis/licenses/nscurl/`](distribution/nsis/licenses/nscurl/).

## LGPL and GPL components in VRCT-VOX builds

Since 0.5.0 the backend runs inside the application (`native/core`) and the
builds carry no frozen Python backend. The components below were in the frozen
backend of VRCT-VOX up to 0.4.x (`_internal` next to the `vrct-vox-sidecar`
executable) and are not in 0.5.0 and later builds. Each was a separate shared
library, Python extension module or Python source directory, so it could be
replaced with your own build of the same component and interface. Their license
texts were included under `_internal/licenses/python/` (Python packages) or
alongside the component.

| Component | Where in a 0.4.x build | License | Corresponding source |
|---|---|---|---|
| libsoxr, statically built into the `soxr` 1.1.0 extension module | `_internal/soxr/` | LGPL-2.1-or-later | [soxr 1.1.0 source distribution](https://pypi.org/project/soxr/1.1.0/#files) (contains libsoxr), [python-soxr](https://github.com/dofuuz/python-soxr) |
| FFmpeg libraries (libavcodec, libavformat, libavutil, libswresample, libswscale) shipped with `opencv-python-headless` 4.10.0.84 | Linux: `_internal/opencv_python_headless.libs/`; Windows: `_internal/cv2/opencv_videoio_ffmpeg*.dll` | LGPL-2.1-or-later | [FFmpeg](https://ffmpeg.org/download.html); build scripts and version in [opencv-python 84](https://github.com/opencv/opencv-python/tree/84) |
| libquadmath and libgfortran (GCC runtime) shipped with `opencv-python-headless` on Linux | `_internal/opencv_python_headless.libs/` | libquadmath: LGPL-2.1-or-later; libgfortran: GPL-3.0-or-later with the GCC Runtime Library Exception 3.1 | [GCC](https://gcc.gnu.org/) |
| `zeroconf` 0.152.0 (Python) | `_internal/zeroconf/` (source files, outside the PYZ archive) | LGPL-2.1-or-later | [zeroconf 0.152.0 source distribution](https://files.pythonhosted.org/packages/15/d2/7fa1e89251245a7135f13a653ccf0c8db46ab4ce1877007285b9da7e8865/zeroconf-0.152.0.tar.gz) |
| Seed-VC Realtime integration (Python source and its loader patch, run by an external worker) | Linux: `_internal/integrations/seed_vc/`; Windows: `_internal/voice_worker/integrations/seed_vc/` | GPL-3.0-only (license text included) | The files themselves; [seed-vc-realtime](https://github.com/jiaheguo521/seed-vc-realtime) |
| PyInstaller bootloader | `vrct-vox-sidecar` | GPL-2.0-or-later with the PyInstaller bootloader exception | [PyInstaller 6.10.0](https://pypi.org/project/pyinstaller/6.10.0/#files) |

On request through this repository's Issues, we will provide a copy of the
corresponding source code of the LGPL and GPL components above, as used in a
given release, for at least three years after that release.

PyAV was deliberately **not** included in any build: its binary wheels bundle
FFmpeg together with the GPL-licensed x264 and x265 encoders. The distribution
policy (`tools/distribution_policy.py`) still rejects PyAV libraries and
x264/x265 in any build.
