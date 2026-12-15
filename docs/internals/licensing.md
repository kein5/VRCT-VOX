# Distribution boundaries and original sources

[日本語版](#配布境界と原典日本語版)

This record draws on the evidence map provided on 2026-10-27 and on the primary sources below.
The table at the top records the state at the time of the initial survey. Later, models for development were downloaded with the user's approval, and the external Seed worker was implemented. Keep these apart from permission to distribute, and see each PoC report and the additions below.

On 2026-10-31, `v0.1.0-beta.1` (a prerelease) was published. The Linux release packages (tar.gz and AppImage) bundled the executable of the pinned speech.cpp 0.10.0 and its notices. The Windows build did not bundle them at that time (they were added on 2026-11-07; see below). The LGPL and GPL components in the release packages are listed in [NOTICE](../../NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds). Each section below is a dated record, and words such as "unpublished" and "next step" describe the state at the time it was written.

| Item | Evidence checked | Handling this time |
|---|---|---|
| VRCT code | [LICENSE](../../LICENSE), [NOTICE](../../NOTICE.md) | Keep the MIT attribution |
| Upstream OCR detection weights | [Model license](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.txt) | Excluded from the fork's artifacts. Also deleted from the repository in 0.2.0 (it remains in commits up to 0.1.0) |
| speech.cpp | [MIT of the verified v0.18.1](https://github.com/nyosegawa/speech.cpp/blob/v0.18.1/LICENSE) | After approval on 2026-10-29, the release component with the pinned CPU/Vulkan executables and the dependency notices was built and verified. It is bundled in the Linux release packages and was published in 0.1.0-beta.1. Updated to 0.11.0 on 2026-11-15, to 0.11.2 on 2026-11-22, to 0.11.4 on 2026-12-03, to 0.15.0 on 2026-12-09, to 0.16.0 on 2026-12-11, to 0.18.0 on 2026-12-14 and to 0.18.1 on 2026-12-15. See the additions below |
| Irodori-TTS v4.1 Small MF | [Model card](https://huggingface.co/Aratako/Irodori-TTS-v4.1-Small-MF) | Japanese only. Besides the MIT notice, checked the statements that the person whose voice is used must give explicit consent and that impersonation and misinformation are prohibited. Only voices that the user manages are used |
| Irodori-TTS Large | [Model description](https://github.com/nyosegawa/speech.cpp/blob/main/docs/models/irodori-tts.md) | Do not confuse its conditions with those of Small. Not bundled or verified this time |
| Qwen3-TTS | [Model description](https://github.com/nyosegawa/speech.cpp/tree/main/docs/models) | Record the conditions and hash of the weights the user chooses when they are installed on a real machine. No models downloaded |
| Seed-VC Realtime | [GPL-3.0](https://github.com/jiaheguo521/seed-vc-realtime/blob/main/LICENSE) | Integrated as an external worker for development. The derived code in `integrations/seed_vc` carries GPL-3.0-only notices. A PoC was run with approved models. The final distribution conditions and the arrangement of the corresponding source are not finished |
| Beatrice | [Terms of the v1.1 JVS version](https://github.com/w-okada/voice-changer/blob/master/server/voice_changer/Beatrice/README.md) | States that commercial use is prohibited and that redistribution needs permission. Do not generalize this to all v2 models. The conditions per version and per model are a P2 gate |

From 0.9.0 the packages ship the Rust CPUI app. After #2220 the desktop build no longer includes the Tauri WebView or React bundle. The dated entries below describe the dependencies at each review.
The package checks exclude `chatbox_yolox_tiny.onnx` and other OCR weights.
Without the model, the existing OCR chat-bubble detection is unavailable (the other voice and translation features are independent).
`tools/check_voice_distribution.py` takes the path of a release package and fails if it finds a prohibited model.
From 2026-11-23, it rejects not only OCR weights but any file in a model format (`.onnx`, `.pth`, `.gguf`, `.safetensors`, `.bin`, `.index` and others, including compressed `.onnx.zst`), whatever its name or location (`MODEL_EXTENSIONS` in `tools/distribution_policy.py`). Every model is downloaded to the data folder after consent, so none goes into the release packages. If a model is ever allowed in the release packages, its full path inside the package goes into `ALLOWED_MODELS` in the same file, with its license and the reason as the value (`MIT; shipped for #000`), and a code owner checks the entry. `tests/voice/test_model_distribution.py` checks that the license is one that lets the model ship. There are none now.

The fork's product name, publisher and update distribution point are an open P5 gate. This record does not claim that the current workflow for official releases
is ready to publish the fork. This work does not create tags, push or publish anything.
The license register does not grant permission to bundle anything. Each additional model is checked on its own.

## Further checks of the fork's distribution boundary (2026-10-29)

Of the open P5 items stated at the top, the fork's identity and the separation of its publishing destination were implemented this time.
The CPU and CUDA specs no longer collect the whole of OCR/rapidocr,
and the OCR weights are excluded from the extracted datas/binaries on both the source and the destination side.
The original LICENSE/NOTICE and the OCR model notices are collected explicitly. The ZIP and NSIS checks stop the release process when they fail.
The final check of the real Windows build, the Linux product package and the final license audit of all bundled dependencies are not finished.
Approval to download a model is not to be read as approval to redistribute it. speech.cpp management in the GUI is implemented in P5-B and is unpublished.

## Notices in the Windows installer and the zeroconf version (2026-11-06)

The seven notices of NScurl and its dependencies keep their original text in `distribution/nsis/licenses/nscurl/`,
and they are bundled into `$PLUGINSDIR/licenses/nscurl/` inside the NSIS installer.
Even if downloading the app itself fails, they can be read by extracting setup.exe with 7-Zip.
They are also collected into the Windows ZIP (`VRCT-VOX.zip`, and up to 0.5 the CUDA ZIP too) as `_internal/licenses/nscurl/`,
and [NOTICE](../../NOTICE.md#windows-installer-download-component) gives their location.
The check of the final NSIS artifact fails if any of the seven is missing.
Checking the extracted contents of a real Windows build, and whether the notices match the versions of the bundled DLLs, is needed separately.

The zeroconf entry in NOTICE was corrected to 0.152.0, which `uv.lock` pins, and to the URL of its source distribution.
The `.py` collection settings in each spec stay. This does not mean that the file layout after freezing has been checked
or that the audit of the distribution conditions as a whole is complete.

The release-package check identifies ZIP files, and ZIP files inside tar archives, by the information at the end of the file as well as by extension and leading signature.
Each nested ZIP may be up to 128 MiB, the whole check of a ZIP or of a tar may extract up to 16 GiB and 100,000 entries,
and ZIPs may be nested up to 4 levels deep. Exceeding a limit fails the check.
The OCR directory information is carried into nested archives, and the name of the working directory on the host is not used in the decision.

## Managed route additions (2026-10-27)

The control helper `native/voice-gate/main.c` is new MIT code. It links dynamically to the system `libpipewire-0.3`,
and it bundles no speech inference code, no models and no voice daemon of its own.
The MIT notices in PipeWire's [COPYING](https://github.com/PipeWire/pipewire/blob/master/COPYING) and its
[public header](https://github.com/PipeWire/pipewire/blob/master/src/pipewire/pipewire.h) were checked.
This time it was verified with a source checkout and the system library; binary distribution of the helper is not set up.
When the binary is distributed, bundle the copyright and license notices of the version used, including those for code from PipeWire/SPA headers.
This addition does not change the conditions for adopting VC models.

## Resampler for realtime ASR (2026-10-28)

`soxr==1.1.0` was added as an explicit dependency. The Python wrapper is pinned at commit
`91479780e687fa994daabcff074e5960dc0bd4e2`, and the bundled modified libsoxr at commit
`a66f3eeeeb62a32403ff143b756eed92b1ec6b62`. Both are LGPL-2.1-or-later.
PFFFT keeps its accompanying BSD-style notice. PyAV/FFmpeg is not additionally used for this conversion.

sha256 of the actual Python 3.11 wheels:

- Linux x64 manylinux2.27/2.28: `3da87e3ffa3e41823d873b051c7ecb2acebd8d1b6b46b752f5facf10a0d84ab9`.
- Windows x64: `ae30c48ac795378cf23ba3c7c640b8ff794af714ac388b9fd6b31a40b39e6e86`.

The pinned Linux wheel is installed with uv, which checks its hash. The survey confirmed that both wheels contain `COPYING.LGPL`, `LICENSE.txt`,
`LICENSE-libsoxr.txt` and `LICENSE-PFFFT.txt`.
For Windows, only the artifact was inspected; it was not run in a test. Running with numpy 1.26.4 was confirmed on Linux.

[Pinned LICENSE](https://github.com/dofuuz/python-soxr/blob/91479780e687fa994daabcff074e5960dc0bd4e2/LICENSE.txt),
[pinned build](https://github.com/dofuuz/python-soxr/blob/91479780e687fa994daabcff074e5960dc0bd4e2/CMakeLists.txt),
[pinned PyPI release](https://pypi.org/project/soxr/1.1.0/). The native libsoxr is statically built into the extension.
2026-10-31 (before 0.1.0): the LGPL and GPL components of the release packages were listed in [NOTICE](../../NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds),
together with where to get the corresponding source, how to replace the components, and an offer to provide the source for three years. libsoxr can be replaced as an extension module (a separate file).
The pure-Python LGPL package `zeroconf` is not put into the PYZ; it is bundled as `.py` files. The official PyAV wheels of the 12 to 18 series, for both Linux and Windows,
bundled the GPL x264/x265, so they are not distributed, and the stand-in module in `packaging/pyinstaller-stubs/av` is used instead (it was removed together with the PyInstaller steps in 0.5.0; the rejection by the distribution policy stays).
(faster-whisper does not decode when its input is a numpy array.) The distribution policy rejects the PyAV native libraries and x264/x265.
The version of nanobind (BSD-3-Clause) in the actual build has not been identified.

## Bundled RVC worker (2026-11-15, #275 Phase 3)

RVC conversion is done by `native/rvc-runtime` (MIT, a reimplementation of the original project's inference with no code copied or adapted from it),
shipped as `astarot-rvc-worker` in the Windows and Linux release packages. As a result, the external Python runtime described in "RVC additions" and the sections after it below
(PyTorch, the original engine and dependencies such as `praat-parselmouth`) and the MIT code taken from the original project
(`integrations/rvc/blocks.py`, `loader.py`, `LICENSE.upstream`) are no longer used, and they were deleted from the repository and the release packages.

The worker does not carry ONNX Runtime itself; it loads it at run time. ONNX Runtime, the CUDA and cuDNN libraries
and the base models are not in the release packages; they are downloaded straight from their providers after the user's consent (the version, size and SHA-256
are pinned in `native/voice-conversion/src/runtime.rs`, which the Rust core uses; `src-python/models/voice_conversion/runtime_setup.py` from up to 0.4
keeps the values from when ONNX Runtime was downloaded from GitHub).

| Download | Source | License |
|---|---|---|
| ONNX Runtime 1.31.0 (the CUDA 13 build on PCs with an NVIDIA driver, the CPU build on PCs without one) | Microsoft's official NuGet packages (`Microsoft.ML.OnnxRuntime` for the CPU build; `Microsoft.ML.OnnxRuntime.Gpu.Windows` and `Microsoft.ML.OnnxRuntime.Gpu.Linux` for the CUDA 13 build). Until 2026-11-18, Microsoft's official releases on GitHub | MIT |
| CUDA runtime, cuBLAS, cuRAND, NVRTC (CUDA 13.4 Update 1), cuDNN 9.26 (GPU only) | Only the needed files from NVIDIA's official wheels on PyPI (`nvidia-cuda-runtime`, `nvidia-cublas`, `nvidia-curand`, `nvidia-cuda-nvrtc`, `nvidia-cudnn-cu13`) | NVIDIA's CUDA EULA, cuDNN SLA |
| HuBERT (`config.json` and `pytorch_model.bin` of `hubert_base`), `rmvpe.onnx` | `lj1995/VoiceConversionWebUI` on Hugging Face (the same pinned revision as before) | The model card shows MIT (its body is empty). The upstream conditions of HuBERT/ContentVec remain unconfirmed (they are not bundled, so the download arrangement stays). Checked on 2026-11-15 (the "#322" section below) |

`rmvpe.onnx` is a file newly added by this download and replaces `rmvpe.pt` from the same revision. By a further decision on 2026-11-15,
the runtime moved from CUDA 12 (the 12.8 series, the same as the PyTorch runtime) to CUDA 13 (driver 580 or later required), and a CPU runtime
was added for PCs without an NVIDIA driver. The CPU runtime contains no NVIDIA files. When the new runtime has finished downloading, the app deletes
the files of the earlier PyTorch runtime in the same folder (the venv, python, engine, the pinned `rmvpe.pt` and others) (`remove_earlier_rvc`). HuBERT is not
distributed as a converted ONNX file; the worker builds the graph from the downloaded `pytorch_model.bin` when it loads the model.

GitHub's `microsoft/onnxruntime` began returning 404 for both the repository and its release assets, so on 2026-11-18 the download source of ONNX Runtime
moved from GitHub releases to NuGet packages. The version stays 1.31.0, and the license (MIT) does not change.
The libraries in the CPU package are identical, byte for byte, to those in the GitHub archive. The CUDA provider in the CUDA 13 package
links to cuBLAS 13 and cudart 13, like the `gpu_cuda13` build on GitHub, and matches the pinned NVIDIA wheels.
The license link on the consent screen now points to the License page of the NuGet package. A runtime prepared from GitHub keeps working as installed, because the files in `lib/`
have the same names (`OrtSource` in `runtime.rs`). NuGet has no 1.31.0 of the DirectML build
(the latest is 1.24.4), but the RVC download does not use the DirectML build. When the RVC worker converts with DirectML, it loads the DirectML build
shared with local translation (the section below) into its own process. Nothing new is downloaded.

The worker's Rust dependencies (`ort`, `ort-sys`, `libloading`, `prost`, `rustfft`, `serde_json`, `thiserror`, `hound` and others) are under
permissive licenses such as MIT, Apache-2.0 and ISC. How to bundle their license documents in the release packages is not worked out yet,
as with the Rust dependencies of the Tauri app (an open item). → This was set up in the "#322" section below.

### ONNX Runtime for local translation on the GPU (2026-11-19, decision 2 (c) of core-integration)

The release packages contain only the CPU build of ONNX Runtime. The ONNX Runtime that runs local translation on the GPU is not in the release packages;
it is downloaded from its provider after the user's consent, by the same mechanism as the runtime above (`onnx_cuda_runtime` and
`onnx_directml_runtime` in `runtime.rs`, stored in `vc_runtimes/onnxruntime-cuda` and `vc_runtimes/onnxruntime-directml` in the settings folder).
Only when that build is selected as the processing device for translation does the app load it at startup in place of the bundled CPU build. Chat reading
uses the same library. The RVC worker also uses the DirectML build when it converts with DirectML (`native/rvc-runtime/README.md`).

| Download | Source | License |
|---|---|---|
| CUDA build (when an NVIDIA driver is present): ONNX Runtime 1.31.0 (CUDA 13 build) and the same CUDA and cuDNN libraries as in the table above | The same NuGet packages and PyPI wheels as the GPU runtime for RVC (same versions and SHA-256). No base models | MIT, NVIDIA's CUDA EULA, cuDNN SLA |
| DirectML build (Windows only): `onnxruntime.dll` and `onnxruntime_providers_shared.dll` of ONNX Runtime 1.24.4 (DirectML build), and `DirectML.dll` of DirectML 1.15.4 | Microsoft's official NuGet packages `Microsoft.ML.OnnxRuntime.DirectML` 1.24.4 and `Microsoft.AI.DirectML` 1.15.4 | ONNX Runtime is MIT. DirectML is under the Microsoft Software License Terms (DirectML) |

The DirectML license (checked on its NuGet License page on 2026-11-19) allows distributing it inside apps and services,
and allows use only on Windows and Xbox. Section 2a states that the software may collect information about users and their use and send it to Microsoft.
It says that only part of this can be opted out of. The confirmation screen for the download says so. The DirectML build is not bundled,
so it creates no obligations for the release packages. 1.24.4 is the last DirectML build of ONNX Runtime (DirectML is in maintenance only), and it is older than 1.31.0 of the CPU and CUDA builds.

The CUDA build is not bundled, in line with the acceptance criteria of #288 (no CUDA libraries in the release packages). If the GPU runtime for RVC
is already prepared, it is used without downloading again, since the files are the same (`cuda_libraries`).

## In-app updates (2026-11-15, #330)

`tauri-plugin-updater` 2.14.1 was added to the Tauri app. The Rust crates it newly brings into the Windows (x86_64-pc-windows-msvc) and Linux (x86_64-unknown-linux-gnu) builds,
with the licenses in their `Cargo.toml`, are as follows (checked with `cargo tree -e normal --target …`).

| License | Crates |
|---|---|
| Apache-2.0 OR MIT (either) | `tauri-plugin-updater`, `rustls`, `rustls-pki-types`, `rustls-platform-verifier`, `rustls-native-certs`, `hyper-rustls`, `tokio-rustls`, `getrandom`, `zeroize`, `zeroize_derive`, `openssl-probe`, `filetime`, `tar`, `xattr`, `typed-path`, `windows-registry`, `constant_time_eq` (CC0-1.0/MIT-0/Apache-2.0) |
| MIT | `minisign-verify`, `zip` |
| ISC | `rustls-webpki`, `untrusted` |
| Apache-2.0 AND ISC | `ring` |
| BSD-3-Clause | `subtle` |

`webpki-root-certs` (CDLA-Permissive-2.0) is in the lock file but does not go into the Windows and Linux builds.
Only program code is bundled; no certificate data or models were added. How to bundle license documents in the release packages
is not worked out yet, as with the Tauri app's other Rust dependencies (an open item). → This was set up in the "#322" section below.
As of 2026-11-16, #344 brought the certificate data of `webpki-roots` into the Tauri app (the "#344" section below).

## License texts of Rust dependencies and the record of base models (2026-11-15, #322)

### License texts of Rust dependencies

Two Rust executables go into the release packages: `vrct-vox` of the Tauri app and `astarot-rvc-worker` of the RVC worker.
On develop as of 2026-11-15, the other crates in `native/` were not yet built into any executable
(those with only a `main.c`, such as `asr-capture`, are C). → #344 brought `native/core` and others into `vrct-vox` (the "#344" section below).

When packages are built, `tools/rust_licenses.py` works out the dependencies of the two executables from the lock file.
For the target environments (`x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`) it uses `cargo metadata --filter-platform`
and follows the normal dependencies. Procedural macros are included; dependencies used only by build scripts and development dependencies are not.
It copies documents such as LICENSE, COPYING and NOTICE from the top of each crate's published package
to `_internal/licenses/rust/<crate>-<version>/`, and writes the list to `README.md` and `crates.json`.
The copied documents and the list go into PyInstaller's `_internal` on both systems: on Windows as PyInstaller data (`bat/build.bat`, `bat/build_cuda.bat`, `tools/windows_voice_resources.py`),
and on Linux as resources (`tools/build_linux.py`).
→ From 0.5.0 PyInstaller is not used, and `tools/app_resources.py` copies them to the same `_internal/licenses/rust/` (the "Python no longer bundled" section below).
Both checks fail if `crates.json` is missing. Crates inside the repository (path dependencies) are ASTAROT's own code
and follow `LICENSE`, so their documents are not copied.

With the lock file of 2026-11-15, Windows had 313 crates and Linux 385 (including the crates in the repository).
The licenses are permissive ones such as MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, CC0-1.0 and Unlicense,
plus a few MPL-2.0 crates (`cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`, `selectors`, and `dwrote` on Windows only).
There are no GPL or LGPL crates. The MPL-2.0 crates are not modified. Their source is the same version on crates.io,
and the list and NOTICE say so.

There were 11 crates with no license text in their published package. They were filled in from the documents at the matching upstream commit or from the official text of the license,
and the sources were recorded in `licenses/rust/supplements.json` (the documents are in the same folder).
For `pathfinder_geometry` 0.5.1, the commit the package points to does not exist upstream, so the documents of the same project were used.
`dwrote` and `selectors` have no license file upstream, and each of their source files carries an MPL-2.0 notice,
so the MPL-2.0 text published by Mozilla was used. If a crate without a license text and without a supplement is added, the tool fails and the build stops.
The list shows license notices; it does not replace an audit that each condition has been met.

### The list from one Cargo workspace (2026-11-29, #1353)

From #1353 the Tauri app and the native crates are one Cargo workspace with one `Cargo.lock` at the root, and the tool reads that lock file.
In a workspace, `cargo metadata` turns on the features of every member together. It also counts the features that development dependencies turn on, as it did before the workspace, so its graph reached crates that neither executable compiles.
The tool now keeps only the crates that `cargo tree --edges normal` lists for each executable. `cargo tree` resolves the features of the executable's package alone, as its build does.
Compared with the list the tool made from the same versions before the workspace (2026-11-29): `astarot` for Windows went from 399 crates to 380, `astarot` for Linux from 478 to 460, and `astarot-rvc-worker` from 40 to 33 on both.
No crate was added. Each crate that left the list, such as `chrono`, `ndarray` and `zlib-rs`, was also missing from `cargo tree` of the executable before the workspace.

### RVC base models

The approval record [rvc-base-artifacts.proposal.json](../records/rvc-base-artifacts.proposal.json) was brought in line with the current download.
`files` holds the three files the app downloads now (`hubert_base/config.json`, `hubert_base/pytorch_model.bin`, `rmvpe.onnx`),
and `earlier_files` the two that the earlier PyTorch runtime downloaded and that are now recognized only so they can be deleted (`rmvpe.pt`,
`hubert_base/preprocessor_config.json`). On 2026-11-15, the size and SHA-256 of `rmvpe.onnx` were confirmed through the Hugging Face API
to match the values at the pinned revision. A test (`tests/voice/test_vc_runtime_setup.py`) checks that the pinned download values and
the record match exactly, with nothing missing or extra.

The upstream conditions are as follows (checked on 2026-11-15).

| Model | What was checked | What remains |
|---|---|---|
| HuBERT (`hubert_base`) | The original RVC README lists [ContentVec](https://github.com/auspicious3000/contentvec) as a reference. The ContentVec repository is MIT (Copyright (c) 2019, no holder named) and is based on fairseq's HuBERT ([MIT](https://github.com/facebookresearch/fairseq/blob/main/LICENSE)) | Neither lj1995 nor the original RVC project states which ContentVec weights `hubert_base` came from or how they were converted. The ContentVec README only points to where the weights are distributed and sets no separate conditions for the weights. The conditions of the training data were not looked at |
| RMVPE (`rmvpe.onnx`) | The [RMVPE](https://github.com/Dream-High/RMVPE) code is Apache-2.0. According to the original RVC README, the trained weights were trained by yxlllc and RVC-Boss | No separate conditions for the weights were found. `yxlllc/RMVPE` no longer exists |

Neither is in the release packages; both are downloaded straight from their providers after the user's consent, so the download arrangement does not change.
A "RVC base models" section was added to NOTICE to show where they come from.

## Rust dependencies checked after the core integration (#344) (2026-11-16)

Following the owner's decision on the open items of #322, the ledger was checked against the dependencies that #344 added. `tools/rust_licenses.py` was run on develop after #344 was merged (`6fe7bd36`) and compared with the list from develop just before the merge (`131bbc3a`).

The Rust executables in the release packages are still the two, `vrct-vox` and `astarot-rvc-worker`. With #344, `vrct-vox` took in the backend core (`native/core`), and with it `native/adapters`, `native/ops`, `native/speech-server` and `native/tts`, which the core uses. All of these are crates in the repository, and the list treats them as VRCT-VOX code. The app's dependencies are decided by `src-tauri/Cargo.lock`; `native/core/Cargo.lock`, which exists to test the core on its own, is not used (since #1353 and #1414, the workspace shares a single root `Cargo.lock`, and from 0.8.0 `astarot-voicevox-worker` is shipped as a third Rust executable; see below). No crate had different versions in the two lock files. The core crates have no feature flags, and no new executable goes into the release packages (`[[bin]]` targets such as `fake-speech` are for tests).

| Item | Windows | Linux |
|---|---|---|
| Number of crates (before → after the merge) | 313 → 335 | 385 → 407 |
| Newly added crates | 17 (12 external, 5 in the repository) | The same 17 |
| Removed crates | 0 | 0 |
| Crates missing a license text | 0 | 0 |

The newly added external crates are `chacha20`, `const-oid`, `data-encoding`, `hybrid-array`, `if-addrs`, `rand`, `rand_core`, `sha1`, `tokio-macros`, `tokio-tungstenite`, `tungstenite` and `webpki-roots`. `if-addrs` is MIT OR BSD-3-Clause, `webpki-roots` is CDLA-Permissive-2.0, and the rest are MIT, or either MIT or Apache-2.0. All of them have license texts in their published packages, and no supplements (`licenses/rust/supplements.json`) were needed. All 11 entries in `supplements.json` are still used by one of the builds.

The existing crates `base64`, `block-buffer`, `cpufeatures`, `crypto-common` and `digest` gained another version. `tokio-rustls` went down from 0.26.6 to 0.26.4, and `uuid` from 1.29.2 to 1.29.0. `native/adapters` requires exactly `tokio-rustls = "=0.26.4"` and `native/ops` exactly `uuid = "=1.29.0"`, and Cargo aligned the whole app on these versions. The licenses do not change. Whether to change these version requirements is undecided.

The dependencies listed among the open items of #300 (tokio, rustls, ring, tokio-tungstenite, x11rb, windows-sys, if-addrs, socket2, serde_json, subtle, futures-util) all appear in the list for their target environments (`x11rb` on Linux only, `windows-sys` on Windows only).

`webpki-roots` is Mozilla's root certificate data, and `native/ops` uses it to verify TLS certificates. So the statement in the #330 section above that no certificate data was added no longer holds (`webpki-root-certs` is still not in the builds). This data is derived from the data of the CCADB (Common CA Database) and follows the [CCADB data usage terms](https://www.ccadb.org/rootstores/usage#ccadb-data-usage-terms). The terms are CDLA-Permissive-2.0, which requires that the text of the agreement accompany the data when it is distributed. The usage terms also require attribution to CCADB when the data is redistributed or used in derived works. The text was bundled as `_internal/licenses/rust/webpki-roots-1.0.11/LICENSE`, but the attribution appeared nowhere. So an attribution was added to "Rust crates in VRCT-VOX builds" in NOTICE, and the list that `tools/rust_licenses.py` writes (`README.md`) now carries the attribution in builds that include this crate. A test (`tests/devtools/test_rust_licenses.py`) checks that NOTICE carries the attribution as long as `webpki-roots` is in the lock file.

### Additions when the audio devices were connected to the core (2026-11-16)

The core now uses `native/audio-routing` (MIT, in the repository), so more crates go into `vrct-vox`. The list from `tools/rust_licenses.py` went from 335 to 336 crates on Windows and from 407 to 414 on Linux. On Windows, only `vrct-audio-routing` was added; crates such as `windows` were already included. On Linux, `pipewire`, `pipewire-sys`, `libspa`, `libspa-sys` (all MIT), `nom` 8.0.0 (MIT) and `cookie-factory` (MIT) were added. `bindgen` (BSD-3-Clause) and similar crates are used only at build time and do not go into the release packages. `cookie-factory` 0.3.3 has no license text in its published package, so `LICENSES/MIT.txt` from the commit of the published version was added to the supplements (`licenses/rust/supplements.json`). The `pipewire` crate links dynamically to `libpipewire-0.3` (MIT) at run time. Only the app enables the core's `pipewire` feature; it is not in the core's test builds.

The only files that the core crates take in with `include_str!` are the page of the OBS browser source (`native/adapters/src/obs/page.html`) and the language tables (`native/core/data/*.json`). Both are made from the repository's own code and data, not third-party data. The core crates have no `build.rs` either.

### Translation providers and readings (#277)

The core now uses `native/translation` (translation providers, prompts and reading rules). It is a crate in the repository and is treated as VRCT-VOX code. The external crates it uses (`httparse`, `rustls`, `serde_json`, `webpki-roots`) and `chrono`, which was added to the core, were all versions already in `src-tauri/Cargo.lock`, so no new external crate was added to the app's lock file. The prompt texts were moved from Python's `translation_settings/prompt/*.yml` (VRCT-VOX code).

The core's feature flag `onnx-translation` has been on by default since 2026-11-16 and is enabled in the app as well (the local translation engine was decided to be `native/translate-onnx`; see the decisions already made in [core-integration.md](core-integration.md)). `ort` uses `load-dynamic`, as chat reading does, so the build neither downloads nor links ONNX Runtime. The external crates newly added to the app's lock file are `tokenizers` 0.23.2 (Apache-2.0) and its dependencies (`esaxx-rs`, `spm_precompiled`, `fancy-regex`, `rayon`, `derive_builder`, `monostate`, `daachorse`, `compact_str` and others; all are MIT or Apache-2.0, or dual-licensed under both; `zerocopy` is BSD-2-Clause OR Apache-2.0 OR MIT, and `macro_rules_attribute` is Apache-2.0 OR MIT OR Zlib). `tools/rust_licenses.py` was run for both the Windows and the Linux targets and confirmed that all of them have license texts in their published packages. `tokenizers` is used with `default-features = false` and `fancy-regex`, so the C++ code (`esaxx_fast`, `onig`) is not built in. Where to distribute the ONNX Runtime library itself from is undecided (item 2 of the decisions needed in the same document). For the reading dictionary (item 3 there), its license will be added here once it is decided.

## Dependencies added when chat reading moved into the core (2026-11-16, #285)

The core (`native/core`) now uses `native/ocr-runtime`, and the following external crates were added to `vrct-vox`: `caseless` (MIT), `libloading` 0.9.1 (ISC), `ort` and `ort-sys` (MIT OR Apache-2.0), and `ndarray`, `matrixmultiply`, `num-complex`, `num-integer`, `rawpointer`, `unicode-bidi` and `unicode-normalization` (either MIT or Apache-2.0). `tools/rust_licenses.py` was run on both Windows and Linux and confirmed that all of them have license texts in their published packages. `ndarray` and some of the others were already used by `astarot-rvc-worker`.

`native/ocr-runtime` is VRCT-VOX code that rewrites the processing of OpenCV 4.10.0 (Apache-2.0), RapidOCR 3.9.2 (Apache-2.0) and Clipper 6.4.2, which pyclipper bundles (Boost Software License 1.0), so that the results match. No source files were copied. The notices are in [NOTICE](../../NOTICE.md#rust-crates-in-vrct-vox-builds). ONNX Runtime is not statically linked into the app; it is loaded at run time (item 13 of the decisions needed in [core-integration.md](core-integration.md)). Which ONNX Runtime to distribute, and from where, is undecided. The OpenVR client library is undecided as well (item 16 of the same section).

## Dependencies added when speech recognition moved into the core (2026-11-16, #278)

The core now uses `native/transcription` (speech recognition). It is a crate in the repository and is treated as VRCT-VOX code. The external crates it uses (`tungstenite`, `serde_json`, `libc`) and the HTTP client of `native/translation` were all versions already in `src-tauri/Cargo.lock`, so no new external crate was added to the app's lock file. Cutting out utterances by volume rewrites the processing of SpeechRecognition 3.10.4 (BSD-3-Clause), and `rms` and `ratecv` rewrite CPython's `audioop` (PSF-2.0), so that the results are the same. No source files were copied. The notices are in [NOTICE](../../NOTICE.md#rust-crates-in-vrct-vox-builds). Google speech recognition (sent with SpeechRecognition's default key) was not moved (the entry on Google web speech recognition among the decisions already made in [core-integration.md](core-integration.md)). The core does not use the Silero VAD model (item 20 of the same section).

The cloud traffic of speech recognition now goes through a proxy (2026-11-19, item 15 (4) in core-integration.md). To read the Windows Internet settings, `native/translation` uses `Win32_System_Registry` of `windows-sys` 0.61.2 (MIT OR Apache-2.0) on Windows only. This version was already in `src-tauri/Cargo.lock`, so no new external crate was added to the app's lock file. The Base64 for proxy authentication was written in-house.

## Approval of rmvpe.onnx (2026-11-16, #322)

By the owner's decision on the open items of #322, `rmvpe.onnx` stays in use. In the approval record [rvc-base-artifacts.proposal.json](../records/rvc-base-artifacts.proposal.json), `status` was changed to `approved_for_app_fetch_after_user_consent`, and this decision was added to `consent`. The download arrangement does not change: the file is downloaded from the pinned revision after the user's consent and is not in the release packages. This is not an approval to redistribute.

On 2026-11-16, the Hugging Face API confirmed that the sizes and blob IDs of the five files in the record (the three downloaded now and the two earlier ones) match the record. For the LFS files, the SHA-256 matched as well.

The files are downloaded by the Python sidecar on the default path (`src-python/models/voice_conversion/runtime_setup.py`) and by the Rust core (`native/voice-conversion/src/runtime.rs`; item 6 of the decisions needed in [core-integration.md](core-integration.md)). The core downloads with the same pinned values as Python and writes the same version string to `receipt.json` (a unit test of `native/voice-conversion` checks that it matches the four versions computed in Python). A test (`tests/voice/test_vc_runtime_setup.py`) checks that the pinned values in Python match the record.

## RVC additions (2026-10-29, no models downloaded)

> From 2026-11-15, the external Python runtime in this section and in the Mia2026 section is not used (the section above). These sections are kept as a record.

The inference API of RVC-Project/Retrieval-based-Voice-Conversion-WebUI at the pinned commit
`81eed5e8f68b6bed1789f682fe78cdd324495afc` is used from an external worker.
The resampling/SOLA in `integrations/rvc/blocks.py` and the synthesizer construction in loader are MIT code from that commit.
The notices of the [original MIT text](https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI/blob/81eed5e8f68b6bed1789f682fe78cdd324495afc/LICENSE)
and of [DDSP-SVC's MIT](https://github.com/yxlllc/DDSP-SVC/blob/master/LICENSE), which RVC cites as the source of SOLA, are kept in
[LICENSE.upstream](https://github.com/kein5/astarot/blob/a0ba2300c196016b046de5c59ad4c7cdabf145e2/integrations/rvc/LICENSE.upstream) (the commit before it was deleted). The excerpts of the original source for reproducing the review also state the attribution.

The candidate base models are the HuBERT/RMVPE of `lj1995/VoiceConversionWebUI` that the official README points to.
The [model card](https://huggingface.co/lj1995/VoiceConversionWebUI) shows MIT, but its body is empty.
The pinned version, size and hash are recorded in [rvc-base-artifacts.proposal.json](../records/rvc-base-artifacts.proposal.json).
At first they were unapproved candidates that had not been downloaded. For the later approval and download, see the Mia2026 addition below.
The base model information alone does not prove permission to use a third party's voice.
The terms of use of speaker models and indexes are checked separately, and they are downloaded after consent. They are not bundled without permission.

The dependency lock of the separate uv runtime was created during the Mia2026 validation. The final redistribution conditions of each wheel have not been audited. This record does not claim that the RVC models or engine binaries
are bundled in the release packages. The GPL-3.0-only boundary of the Seed worker does not change with the RVC addition.

## Local validation with Mia2026 (2026-10-29)

Following the terms bundled in the user-provided Mia2026 ZIP (RVC girls common terms of use v1.0, 2026-09-04) and
the user's explicit instruction, **the model, the index and the bundled data are not bundled into the product**.
The model and the related files are used only in a private validation area outside Git. Exclusion and rejection of Mia2026.pth/.index/.zip/.png
were added to both the CPU and CUDA specs and to the distribution guard. The tests use fake data.

This time the four pinned HuBERT/RMVPE files were explicitly approved, and 370,392,700 bytes were downloaded and checked against their hashes.
No new recordings, models or voices were published.

The wheel metadata of the `praat-parselmouth==0.4.6` actually installed says GPLv3. The MIT of the RVC source alone
is not to be generalized to the whole runtime. An audit of the final distribution conditions of the runtime, including Torch/torchaudio, FAISS, Transformers, NumPy/SciPy,
librosa, libsndfile and others, is still needed in P5.

## speech.cpp release component (Windows, 2026-11-07)

The Windows build also bundles the official Vulkan `speech.exe` of the pinned speech.cpp 0.10.0 and its notices. The size and SHA-256 of the original ZIP are in the [pinned ledger](../../tools/speechcpp-bundle-artifacts.json). `speech.dll`, `speech.h` and `speech.lib` in the ZIP are not used, so they are left out. `speech.exe` carries MSVC build information and does not load a dynamic C runtime library, so no GCC runtime is included. The GCC documents are notices for the Linux build and stay in the same set of notices. `vulkan-1.dll` and the GPU driver are not in the release packages.

The RVC and Seed-VC runtimes, the base models and the voice models are not in the release packages on either Windows or Linux. The app's setup feature only downloads them straight from their providers to the PC after the user's consent; it does not redistribute them. The sources are GitHub (uv, Python, the engine itself, ONNX Runtime), PyPI, PyTorch and Hugging Face, and the consent screen shows license links and sizes. From 2026-11-15, the RVC runtime is only ONNX Runtime (plus the NVIDIA libraries for the GPU), and the conversion is done by the bundled `astarot-rvc-worker` ("Bundled RVC worker" above). Up to 0.4.x, the Windows release packages contained the GPL-3.0-only adapter in `_internal/voice_worker/integrations/seed_vc/`, and the license documents of the frozen Python packages in `_internal/licenses/python/`. The core in 0.5.0 does not prepare the Seed-VC runtime; it downloads only the RVC runtime, from NuGet (ONNX Runtime; GitHub until 2026-11-18), PyPI (the NVIDIA libraries) and Hugging Face (the base models) (`native/voice-conversion/src/runtime.rs`). The contents of the 0.5.0 release packages are in the "Python no longer bundled" section below.

The Linux release packages have had the same setup feature since 2026-11-11 (the statements about uv and Seed-VC below apply up to 0.4.x). The uv it downloads is the official Linux release (x86-64, glibc build), with its version, size and SHA-256 pinned. For this, hash-pinned dependency lists (`requirements-cuda.lock`, `requirements.lock`) and the Seed-VC patch (`offline-loader.patch`, GPL-3.0-only) were added to `_internal/integrations/seed_vc/` (and, until 2026-11-15, to RVC's `_internal/integrations/rvc/` as well). PyTorch for Linux (the CUDA build) downloads the NVIDIA libraries as separate packages (`nvidia-*-cu12` and others). These also follow NVIDIA's licenses and are not in the release packages.

## speech.cpp release component (2026-10-29)

The official Linux CPU/Vulkan ZIPs of the pinned 0.9.0 are checked against their size and SHA256, and only the executables and the notices are extracted.
See the [pinned artifact ledger](../../tools/speechcpp-bundle-artifacts.json) and the [results of checking the actual files](../records/speechcpp-bundle-report.md).
The [set of notices](../../licenses/speech.cpp/NOTICE.md) keeps the MIT of speech.cpp/GGML/cpp-httplib,
the dual license of miniaudio, and the GPLv3 + Runtime Library Exception 3.1 of the static GCC runtime.
The executable as a whole is not to be described by speech.cpp's MIT alone. The OS libc, Vulkan loader and driver are outside the component.
Models, reference voices, Mia2026 and VC runtimes are not included. Missing or altered license texts are checked automatically.
The check of this component is not treated as completing the distribution audit of the whole app or of other VC runtimes. It is unpublished.

On 2026-10-31 the pinned version was updated to 0.10.0 (commit 06590811a90041f935a470ba0e2b85346d2fc041). The license texts of speech.cpp/cpp-httplib/miniaudio/GGML are identical to those of 0.9.0, vendor is unchanged, and GGML was updated to submodule 700c9d743ed7cc583c0f1b6507afebb6c0e88bc0. The GCC of the official Vulkan executable is the same Ubuntu 11.4.0-1ubuntu1~22.04.3. No new third-party code is bundled.

On 2026-11-15 the pinned version was updated to 0.11.0 (commit 8d18924cd238b87c0297df112f7ff40783a6414f). The three official ZIPs (Linux CPU, Linux Vulkan, Windows Vulkan) matched both the release's `SHA256SUMS` and the digests that GitHub shows. The license texts of speech.cpp/cpp-httplib/miniaudio are identical to those of 0.10.0, and vendor is unchanged. GGML was updated to submodule 79b50d239d0b88852814c873db0d85d43ed66d9b of speech.cpp's fork ([nyosegawa/ggml](https://github.com/nyosegawa/ggml)), and its license text is identical. The fork had been in use since 0.10.0, so the URLs of the original sources in the notices and the ledger were also changed to the fork. The GCC of the Linux executables is the same Ubuntu 11.4.0-1ubuntu1~22.04.3, the required glibc is still 2.34, and the only libraries loaded dynamically are libc, libm and (for the Vulkan build) libvulkan. The Windows `speech.exe` carries MSVC build information, loads only standard Windows DLLs and `vulkan-1.dll`, and does not load a dynamic C runtime library. No new third-party code is bundled. The speech enhancement (RE-USE) and dialogue (Haru-4B) models added in 0.11.0 are not used by the app and are not among the download candidates.

On 2026-11-22 the pinned version was updated to 0.11.2 (commit cc16a71e46ee3324ca07f9df4d90ce43622ae598). 0.11.2 was published on 2026-11-21, and it was taken in by the decision of 2026-11-22 as an exception to the rule of waiting 14 days after publication (`docs/development.md`) (#556; the aim was to get an upstream change that finalizes utterances sooner into the 0.6.0 stable release). The three official ZIPs (Linux CPU, Linux Vulkan, Windows Vulkan) matched both the release's `SHA256SUMS` and the digests that GitHub shows. The license texts of speech.cpp/cpp-httplib/miniaudio and vendor are unchanged from 0.11.0, and the GGML submodule is still 79b50d239d0b88852814c873db0d85d43ed66d9b. The GCC of the Linux executables is the same Ubuntu 11.4.0-1ubuntu1~22.04.3, the required glibc is still 2.34, and the only libraries loaded dynamically are libc, libm and (for the Vulkan build) libvulkan. The Windows `speech.exe` loads only standard Windows DLLs and `vulkan-1.dll`. No new third-party code is bundled. The model catalog (`speech models --json`) is the same as in 0.11.0 apart from the version number. The WebAssembly build added in 0.11.2 is not bundled.

On 2026-12-03 the pinned version was updated to 0.11.4 (commit 768c51a4787c5b398366973df6190906fdf5d079). 0.11.4 was published on 2026-12-02, and it was taken in as an exception to the rule of waiting 14 days after publication (`docs/development.md`), by the decision of 2026-12-03 that made it the target of #556's update (0.11.4 is the first release that reads DeNA's Japanese dialogue recognizers, which #556 measures against the current setup). The three official ZIPs (Linux CPU, Linux Vulkan, Windows Vulkan) matched both the release's `SHA256SUMS` and the digests that GitHub shows. The license texts of speech.cpp/cpp-httplib/miniaudio and vendor are unchanged from 0.11.2. GGML was updated to submodule 2e0321200c448d94b3528ff69e432125967a8430 of the fork, one commit after 79b50d239d0b88852814c873db0d85d43ed66d9b that keeps activations in float32's range on Metal, Vulkan and the CPU; its license text is identical and it adds no third-party code. The GCC of the Linux executables is the same Ubuntu 11.4.0-1ubuntu1~22.04.3, the required glibc is still 2.34, and the only libraries loaded dynamically are libc, libm and (for the Vulkan build) libvulkan. The Windows `speech.exe` loads only standard Windows DLLs and `vulkan-1.dll`. No new third-party code is bundled. The model catalog (`speech models --json`) adds four recognizers that the app does not offer (DeNA's `parakeet-tdt_ctc-0.6b-ja-dialogue`, `haas-ja-v1.0-dialogue` and `nemotron-3.5-asr-streaming-0.6b-ja-dialogue`, and NVIDIA's `nemotron-3.5-asr-streaming-0.6b`). It also moves six offered recognizers to revisions that change only their model cards. Their files, sizes and SHA-256 are unchanged, and the app keeps the revisions reviewed on 2026-11-16 (`tools/speechcpp_models.py`, [licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md)).

On 2026-12-09 the pinned version was updated to 0.15.0 (commit 13bb86b506776965308efc64808303d2fdc37cb7). 0.15.0 was published on 2026-12-09 (16:29 UTC on 2026-12-08), and it was taken in as an exception to the rule of waiting 14 days after publication (`docs/development.md`), by the decision of 2026-12-09, made once the release was confirmed as the upstream author's own: the commit that raises the version is nyosegawa's (speech.cpp's pull request #268), and the project's release workflow published it. 0.12.0, 0.13.0 and 0.14.0 were not bundled. The three official ZIPs (Linux CPU, Linux Vulkan, Windows Vulkan) matched both the release's `SHA256SUMS` and the digests that GitHub shows. The license texts of speech.cpp/cpp-httplib/miniaudio and vendor are unchanged from 0.11.4, and GGML stays at submodule 2e0321200c448d94b3528ff69e432125967a8430. The GCC of the Linux executables is the same Ubuntu 11.4.0-1ubuntu1~22.04.3, the required glibc is still 2.34, and the only libraries loaded dynamically are libc, libm and (for the Vulkan build) libvulkan. The Windows `speech.exe` loads only standard Windows DLLs and `vulkan-1.dll`. No new third-party code is bundled. The model catalog (`speech models --json`) adds `haru-122b-preview` (0.12.0, a dialogue model the app does not offer; ADR-018), `cohere-transcribe-2.0` and `cohere-transcribe-2.0-nano` (0.13.0) and `irodori-tts-v5` (0.15.0). The last three were reviewed and added to the downloads ("Cohere Transcribe 2.0 and Irodori-TTS v5" below). The six offered recognizers whose revisions 0.11.4 moved to card-only changes keep the revisions reviewed on 2026-11-16, as their files are unchanged.

On 2026-12-11 the pinned version was updated to 0.16.0 (commit 3df264cca15af28d5e3b43556ceb96f75ab10f51). 0.16.0 was published on 2026-12-11 (17:46 UTC on 2026-12-10), and it was taken in as an exception to the rule of waiting 14 days after publication (`docs/development.md`), by the decision of 2026-12-11, as 0.15.0 was: the commit that raises the version is nyosegawa's (speech.cpp's pull request #271), and the project's release workflow published it. The three official ZIPs (Linux CPU, Linux Vulkan, Windows Vulkan) matched both the release's `SHA256SUMS` and the digests that GitHub shows. The license texts of speech.cpp/cpp-httplib/miniaudio and vendor are unchanged from 0.15.0, and GGML stays at submodule 2e0321200c448d94b3528ff69e432125967a8430. The GCC of the Linux executables is the same Ubuntu 11.4.0-1ubuntu1~22.04.3, the required glibc is still 2.34, and the only libraries loaded dynamically are libc, libm and (for the Vulkan build) libvulkan. The Windows `speech.exe` loads only standard Windows DLLs and `vulkan-1.dll`. No new third-party code is bundled. The model catalog (`speech models --json`) adds `irodori-tts-v5-mf`, which was reviewed and added to the downloads ("Irodori-TTS v5 Small MF" below); every other name keeps its revision.

## The two speech.cpp builds on Linux (0.5.0, 2026-11-16)

From 0.5.0, there is one Linux release package (tar.gz, AppImage, deb, rpm) per architecture, and it contains both the CPU and the Vulkan build of speech.cpp. The Vulkan build is in `_internal/build/speechcpp/` and the CPU build in `_internal/build/speechcpp-cpu/`, each with its own `bundle.json` and set of notices made from the ZIP in the pinned ledger. Which one is used depends on the inference device in the settings (item 5 of the decisions needed in [core integration](core-integration.md)). The two executables come from the official ZIPs of the same release (0.11.0, commit 8d18924cd238b87c0297df112f7ff40783a6414f), and the notice texts are the same. No new third-party code is bundled. The CPU build loads only libc and libm dynamically, not the Vulkan loader. The Vulkan build loads libvulkan, but the loader and the driver are still not in the release packages. In deb and rpm, the Vulkan loader moved from required to recommended (item 48 of the decisions needed). On Windows, the official Windows build is Vulkan only, so only the Vulkan build is included, as before.

## Download conditions for the built-in CTranslate2 models

> The first three paragraphs of this section are a record from before 0.5.0. The 0.5.0 core retired the download of the built-in CTranslate2 models and the download at startup, so the consent, the pinned list and the tokenizer files they describe are not conditions of the current app. The last paragraph says what changed in 0.5.0, and the dated subsections below are about the core's local translation (its engine and models). Local translation models are now downloaded from the model catalog, with the same confirmation and consent as other models ([model downloads](model-downloads.md)).

Local Whisper (faster-whisper) was removed in #288, and downloading the Whisper weights (the CTranslate2 conversions by Systran, Zoont and deepdml based on OpenAI's MIT models) stopped with it. Weights downloaded by earlier versions are not read, and users can delete them under Settings → Speech recognition (ASR). The providers stay listed in [NOTICE](../../NOTICE.md#whisper-weights-from-earlier-versions). faster-whisper was removed from the dependencies (`pyproject.toml`, `uv.lock`; PyAV went with it), and `onnxruntime`, which voice activity detection (the bundled Silero VAD) and OCR use, became a direct dependency. No dependency needs PyAV any more, but the stand-in module in `packaging/pyinstaller-stubs/av` and the rejection of PyAV and x264/x265 by the distribution policy stay as a defense (the stand-in module was removed together with the PyInstaller steps in 0.5.0). CTranslate2 and its extra CUDA dependencies stay, because local translation uses them.

For CTranslate2 translation, M2M100 and its tokenizer files are MIT, and NLLB and its tokenizer files are CC-BY-NC-4.0 (non-commercial). The [list in NOTICE](../../NOTICE.md#downloadable-ctranslate2-translation-weights) is the reference. Non-commercial models are not made the default.

Downloading a built-in model, including a selected NLLB and the tokenizer in the same set, requires explicit consent to the model and to the pinned list. Downloads at startup are limited to versions with a record of that consent. The tokenizer uses the pinned files in the CTranslate2 conversion repository, and their size and SHA-256 are verified. They are counted in the total size on the confirmation screen, and a change of download source requires consent to the manifest again. The license conditions do not change. This addition does not claim permission to distribute or that integrity verification is complete. For details of the download screen and the migration, see [model downloads](model-downloads.md#built-in-ctranslate2-and-tokenizer-files).

Python is no longer bundled from 0.5.0, so the `ctranslate2` wheel (which contains Intel MKL and oneDNN) is gone from the release packages too. The core does not read weights downloaded by earlier versions and deletes them after startup (the decisions already made in [core-integration.md](core-integration.md)).

### Candidate engines for local translation (2026-11-16)

Open-source software that the core could use for local translation was compared (item 1 of the decisions needed in [core-integration.md](core-integration.md)). None of it is in the app yet. The dependency and license register, NOTICE and the list from `tools/rust_licenses.py` do not change.

| Candidate | Engine license | Model license | Handling |
|---|---|---|---|
| `native/translate-onnx` (`ort`, ONNX Runtime, `tokenizers`) | ASTAROT's code (MIT). `ort` is MIT OR Apache-2.0, ONNX Runtime is MIT, `tokenizers` is Apache-2.0 | M2M100 is MIT, NLLB-200 is CC-BY-NC-4.0 (not made the default) | **Adopted** (2026-11-16). Added to the app. Models were published on 2026-11-19, 2026-11-21 and 2026-12-03 ("Published models (2026-11-19, #687)", "Publication of NLLB-200 distilled 1.3B (2026-11-21)" and "Publication of M2M100 1.2B (2026-12-02)" below). Users check the licenses of models they place themselves |
| `ct2rs` 0.11.2 (bundles CTranslate2 4.8.5 and builds it statically) | `ct2rs`, `ct2rs-sys` and CTranslate2 are MIT. The bundled cpu_features and ruy are Apache-2.0, and spdlog is MIT. oneDNN (`onednn-src`) is Apache-2.0, and SentencePiece (`sentencepiece-sys`) is Apache-2.0 | The existing CTranslate2 weights (same as the list above) | Candidate. If it is added, the license texts of the libraries built from C++ source would have to be collected outside the list from `tools/rust_licenses.py` |
| The `mkl` feature of `ct2rs` (Intel oneMKL) | Intel's EULA (redistributable, but not open source) | Same as above | Not measured. If it is added, write the EULA conditions into the ledger |
| `candle-transformers` 0.11.1 | MIT OR Apache-2.0 | No implementation of M2M100 or NLLB. Opus-MT is CC-BY-4.0, MADLAD-400 is Apache-2.0 | Dropped from the candidates because it needs the models to be obtained again and a quality check |
| `fxtranslate` 0.5.0 | MPL-2.0 | Firefox's translation models (the author asks that they be redistributed by whoever uses them) | Dropped from the candidates because it only covers pairs with English and needs the models redistributed |
| Bergamot (translateLocally, `marek_translate_locally` 1.0.1) | AGPL-3.0-or-later | ― | **Excluded**, because the AGPL would extend to the distribution conditions of the whole app |

### Candidate models for local translation and how NLLB is handled (2026-11-18, #277)

To consider whether to replace NLLB (an undecided item of #288), the licenses of the candidate models for local translation were checked. The license is the `license` field of the model card that the Hugging Face API (`/api/models/<repository>`) returned on 2026-11-18, and the version is the `sha` at that time. For cards without that field, the license file in the repository was read. How the check was done and the technical considerations are in [Local translation on the GPU and preparing publication](../records/local-translation-gpu-2026-11-18.md).

This work added neither models nor dependencies to the release packages. `NOTICE.md` and the list of Rust dependencies do not change.

| Model | Repository and version | License | Commercial use | Runs on the current `native/translate-onnx` | Handling |
|---|---|---|---|---|---|
| M2M100 418M, 1.2B | `facebook/m2m100_418M`@`55c2e61b`, `facebook/m2m100_1.2B`@`7b361841` | MIT | Allowed | Yes | Adopted. The default is 418M. The int8 of 418M was published on 2026-11-19, and the int8 of 1.2B on 2026-12-03 |
| NLLB-200 distilled 600M, 1.3B, 3.3B | `facebook/nllb-200-distilled-600M`@`f8d333a0`, `-1.3B`@`7be3e246`, `facebook/nllb-200-3.3B`@`1a07f7d1` | CC-BY-NC-4.0 | Not allowed | Yes | Adopted. Not made the default; when a user chooses it, the non-commercial license is shown and consent is obtained. The int8 of distilled 600M was published on 2026-11-19 (decision 78), and the int8 of 1.3B on 2026-11-21. 3.3B is not published (decided on 2026-11-20) |
| MADLAD-400 3B MT, 7B MT | `google/madlad400-3b-mt`@`fa184c67`, `google/madlad400-7b-mt`@`1ff63ce7` | Apache-2.0 | Allowed | No (T5 architecture) | Candidate. Support for the T5 architecture and SentencePiece unigram would have to be added. 3B has about 2.9 billion parameters |
| SMaLL-100 | `alirezamsh/small100`@`8ab680e2` | MIT | Allowed | Partly (the target-language token is attached on the source side) | Candidate. About 330 million parameters |
| mBART-50 many-to-many | `facebook/mbart-large-50-many-to-many-mmt`@`e30b6cb8` | The model card does not state a license | Cannot be confirmed | No (MBart architecture) | Out of scope, because the license cannot be confirmed |
| Opus-MT (`ja-en` and others) | `Helsinki-NLP/opus-mt-ja-en`@`0770961a` | Apache-2.0 (this card; some newer Tatoeba models are CC-BY-4.0) | Allowed | No (Marian architecture) | Out of scope. Each language pair needs its own model |
| SeamlessM4T v2 | `facebook/seamless-m4t-v2-large`@`5f8cc790` | CC-BY-NC-4.0 | Not allowed | No | Out of scope |
| TranslateGemma 4B | `google/translategemma-4b-it`@`10042cb0` | Gemma Terms of Use (downloading requires agreeing to the terms) | Allowed within the terms (the text of the terms was not read this time) | No (decoder-only LLM) | Usable with the current providers (Ollama, LM Studio, OpenAI-compatible). Building it in would need a separate review as a runtime of the translation catalog in #413. The terms and how to take it in are in "TranslateGemma (2026-11-18, #412)" below |
| Hunyuan-MT 7B | `tencent/Hunyuan-MT-7B`@`9305c783` | Tencent Hunyuan Community License. Not effective in the European Union, the United Kingdom and South Korea (the top of `License.txt`) | Regional restrictions | No | Same as above. Not suited to the catalog because of the regional restrictions |
| PLaMo 2 translate | `pfnet/plamo-2-translate`@`7546b474` | PLaMo Community License | Conditional (the text was not read this time) | No | Same as above |
| Aya Expanse 8B | `CohereLabs/aya-expanse-8b`@`5062468b` | CC-BY-NC-4.0 | Not allowed | No | Out of scope |

What was checked about NLLB's CC-BY-NC-4.0:

- Copies and modified versions may be distributed if the author, the license and the changes are shown. It cannot be used in ways primarily intended for commercial advantage (NonCommercial).
- ASTAROT does not make NLLB the default, and it shows the non-commercial license and obtains consent when a user chooses it (the policy since 2026-11-14). If it is published, the model card states the original model and its version, CC-BY-NC-4.0 and what was changed (export to ONNX and quantization). `tools/translation_onnx/publish.py stage` writes this.
- The app cannot tell whether a user's use is within non-commercial bounds.

#### Rules for listing NLLB-200 in the catalog (2026-11-18, #411)

When a model is published and added to `native/ops/data/translation_models.json` with `publish.py catalog --write`, its id becomes as follows (`<model>-onnx-<variant>` in lower case, with `_` and `.` turned into `-`). The sizes are the int8 values in the section on model sizes in `tools/translation_onnx/README.md`, not the sizes of published files.

| Planned id | Original model | Size (int8) |
|---|---|---|
| `nllb-200-distilled-600m-onnx-int8` | `facebook/nllb-200-distilled-600M` | 643 MB |
| `nllb-200-distilled-1-3b-onnx-int8` | `facebook/nllb-200-distilled-1.3B` | 1,402 MB |
| `nllb-200-3-3b-onnx-int8` | `facebook/nllb-200-3.3B` | 3,380 MB |

It was decided not to publish 3.3B (2026-11-20, #803), and it was also removed from the app's list of built-in models (2026-11-21, #565). Its planned id above is not used.

- The license is non-commercial, so it is not made the default model.
- Downloading needs, separately from the usual consent, a confirmation that use is limited to non-commercial purposes. The `restrictions` of a catalog row are determined from the license string; for CC-BY-NC-4.0 it is `non_commercial`. The confirmation screen shows the license name and asks for a second checkbox, and if the start request lacks that confirmation (`acknowledged`), the download is refused without writing anything (`model_download_restriction_unacknowledged`). The mechanism is in [model downloads](model-downloads.md#confirming-non-commercial-licenses).
- The confirmation when a user chooses the model (the NLLB confirmation in the translation settings and the core's `WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED`) stays. It is asked for again, separately from the confirmation at download.

The original weights (`model.safetensors`) of MADLAD-400 3B MT in the table above are 11,761,587,872 bytes. The license is Apache-2.0, so no extra confirmation is needed when it is listed.

Records of published models are added to this section when the published version and the SHA-256 of the files are pinned in `native/ops/data/translation_models.json`.

#### Published models (2026-11-19, #687)

By decision 78 (2026-11-19), the int8 of NLLB-200 distilled 600M and of the default M2M100 418M were published and added to the catalog. Both were exported with `tools/translation_onnx/export.py` and published with the model card from `publish.py stage` (the original model and its version, the author, the license, the changes and the SHA-256 of each file). The size and SHA-256 of each file are pinned in `native/ops/data/translation_models.json`.

| Catalog id | Published at, with version | Original model | License | Size (all files) | Handling |
|---|---|---|---|---|---|
| `m2m100-418m-onnx-int8` | `kein5/m2m100_418M-onnx-int8`@`edfdb3e670e257cee60858861031fe40e2e17934` | `facebook/m2m100_418M`@`55c2e61b` | MIT (`LICENSE` includes fairseq's MIT text) | 505,722,914 bytes | The default model |
| `nllb-200-distilled-600m-onnx-int8` | `kein5/nllb-200-distilled-600M-onnx-int8`@`3c6d40d6ebd424d17d69f0e3236a8a7f8be9a170` | `facebook/nllb-200-distilled-600M`@`f8d333a0` | CC-BY-NC-4.0 (non-commercial) | 642,621,286 bytes | Not the default. A non-commercial confirmation is required before download. A note on the download screen (`translation_nllb_600m`) shows the size and the memory used during translation (about 1.4 GiB) |

3.3B is not published (decided on 2026-11-20; decision 78 stands).

#### Publication of NLLB-200 distilled 1.3B (2026-11-21)

On 2026-11-21, it was decided to publish the int8 of NLLB-200 distilled 1.3B. The material for the decision is in the section on the English and Japanese check (2026-11-20) in `tools/translation_onnx/README.md`. Before publishing, the license was checked from the same three angles as the other models: whether it can be used free of charge, whether it has restrictions such as non-commercial use, and whether it fits the way the catalog distributes models, downloaded from the catalog with consent.

- The `license` field of the model card of the original model `facebook/nllb-200-distilled-1.3B`@`7be3e24664b38ce1cac29b8aeed6911aa0cf0576` was `cc-by-nc-4.0`. This is the value the Hugging Face API returned on 2026-11-21, and the body of the card also says "License: CC-BY-NC". There is no access restriction (gated), and downloading needs no login and no agreement to terms of use.
- Free of charge: CC-BY-NC-4.0 is a royalty-free license, so the model can be used free of charge.
- Restrictions: use is limited to non-commercial purposes (NonCommercial). The license is the same as that of 600M, so "Rules for listing NLLB-200 in the catalog" above applies as it is. The model is not made the default, a non-commercial confirmation is required before download, and the confirmation when a user chooses it stays.
- Distribution: the converted model (export to ONNX and int8 quantization) is distributed under the same license, with the author, the license and the changes shown. The model card from `publish.py stage` writes these. The card came out with the same text as the 600M card except for the line breaks. This fits the current catalog, which downloads files one at a time from a pinned version on Hugging Face.
- The "Intended Use" of the original model's card says it is a research model and was not released for production deployment. This is not a license condition. The 600M card has the same sentence, and the only differences between the two cards were the version tag and the links to metrics. How to treat this sentence was left to the decision in the publishing pull request.
- From the above, it was judged that nothing stands in the way of publication.

After the check, the model was exported with `export.py`, published with the model card from `publish.py stage`, and added to the catalog. The files of the published version were downloaded again without a token, and their sizes and SHA-256 were confirmed to match the catalog.

| Catalog id | Published at, with version | Original model | License | Size (all files) | Handling |
|---|---|---|---|---|---|
| `nllb-200-distilled-1-3b-onnx-int8` | `kein5/nllb-200-distilled-1.3B-onnx-int8`@`12e90eb5cf137f1312d3b57037f6d904c43102f7` | `facebook/nllb-200-distilled-1.3B`@`7be3e246` | CC-BY-NC-4.0 (non-commercial) | 1,401,617,741 bytes | Not the default. A non-commercial confirmation is required before download. A note on the download screen (`translation_nllb_1_3b`) shows the size and the memory used during translation (about 2.6 GiB) |

#### Publication of M2M100 1.2B (2026-12-02)

On 2026-12-02, it was decided to publish the int8 of M2M100 1.2B (decision 4 of #565). The material for the decision is the measurement of 2026-11-21 recorded in #565 (the full WMT20 sets from English to Japanese and from Japanese to English, speed and memory). Before publishing, the license was checked from the same three angles as the other models.

- The `license` field of the model card of the original model `facebook/m2m100_1.2B`@`7b36184180524c1a1bbfa37f120a608046250b98` was `mit`. This is the value the Hugging Face API returned on 2026-12-02. There is no access restriction (`gated: false`), and downloading needs no login and no agreement to terms of use. The card has no section on intended use and sets no other conditions.
- Free of charge: MIT is a royalty-free license, so the model can be used free of charge.
- Restrictions: none. Commercial use is allowed, so, as for 418M, no non-commercial confirmation is asked for. The model is not made the default; the default stays 418M.
- Distribution: MIT asks that the copyright notice and the permission notice go with every copy. The repository of the original model has no license file. The model was first released in fairseq, whose `LICENSE` is the MIT text with "Copyright (c) Facebook, Inc. and its affiliates." (last changed in commit `e75cff5f`, 2019-07-30). As for 418M, this text is put in the published repository as `LICENSE`; it is the same file, byte for byte, as the `LICENSE` of `kein5/m2m100_418M-onnx-int8`. The model card from `publish.py stage` names the original model and its version, the authors (Meta AI (FAIR)), the license and the changes. Apart from the values of each model (the versions, the largest difference and the files), it came out with the same text as the 418M card.
- From the above, it was judged that nothing stands in the way of publication.

The measurement of 2026-11-21 used an export of 2026-11-15, in which `Reshape` had `allowzero=1`. The published files were exported again with the current `export.py`. How they were checked is in the section on exporting M2M100 1.2B again (2026-12-02) in `tools/translation_onnx/README.md`. After the check, the model was published on 2026-12-03 with the model card from `publish.py stage` and added to the catalog. The files of the published version were downloaded again without a token, and their sizes and SHA-256 were confirmed to match the catalog.

| Catalog id | Published at, with version | Original model | License | Size (all files) | Handling |
|---|---|---|---|---|---|
| `m2m100-1-2b-onnx-int8` | `kein5/m2m100_1.2B-onnx-int8`@`2206a31b009dbda3572ec85e44b49ebd6f5b50e1` | `facebook/m2m100_1.2B`@`7b361841` | MIT (`LICENSE` includes fairseq's MIT text) | 1,264,390,816 bytes | Not the default. A note on the download screen (`translation_m2m100_1_2b`) shows the memory used during translation (about 2.2 GiB) |

### TranslateGemma (2026-11-18, #412)

As a candidate for the translation catalog, it was examined in more detail than its row in the table above. **It is not listed.** The catalog (`native/ops/data/translation_models.json`), NOTICE and the list from `tools/rust_licenses.py` do not change. No weights were downloaded, and the sizes are the values that the Hugging Face and Ollama registry APIs returned on 2026-11-18. A comparison of the routes and of how to get the weights is in [How to use TranslateGemma for translation](../records/translategemma.md).

| Item | Details |
|---|---|
| Model | Google's LLM for translation. Decoder-only and based on Gemma 3, in 4B, 12B and 27B sizes. The model card covers 55 languages |
| License | The Gemma Terms of Use (version of 2026-04-01, with TranslateGemma in an appendix) and the Gemma Prohibited Use Policy (version of 2024-02-21), which section 3.2 incorporates into the terms. Not an OSI license. The restrictions on prohibited uses also apply to the people who use the model |
| Official weights | [google/translategemma-4b-it](https://huggingface.co/google/translategemma-4b-it/tree/10042cb0e6e7fdce748996a71dc3dc432a4e0c89) @ `10042cb0e6e7fdce748996a71dc3dc432a4e0c89`, 12b @ `d1b225e1caa17f1ddc7e62065d8637d0923f34e2`, 27b @ `7d10f0b72f89a2d0f268cea30727d8b77c0d25c2`. All three are gated (`gated: manual`), and downloading needs a Hugging Face account and agreement to the terms. They contain only 16-bit safetensors; the weights are 8,600,277,880 bytes for 4B, 24,374,793,024 bytes for 12B and 54,864,980,440 bytes for 27B. The SHA-256 cannot be read without logging in |
| Third-party conversions | [onnx-community/translategemma-text-4b-it-ONNX](https://huggingface.co/onnx-community/translategemma-text-4b-it-ONNX/tree/f7874a1ac60758872a4f78aac0df95b17b776994) @ `f7874a1ac60758872a4f78aac0df95b17b776994` is not gated, and its q4 is 3,091,548,551 bytes. It shows no license and has no copy of the terms. There are many ungated GGUF conversions as well, but few include a copy of the terms. Ollama's `translategemma:4b` is 3,298,866,368 bytes and has the Gemma Terms of Use as its license layer |
| Redistribution conditions | Section 3.1: impose the use restrictions as enforceable provisions, give a copy of the terms, mark modified files as modified, and include a `Notice` file containing a set sentence |
| Handling | Candidate. Not listed in the catalog. If it is listed, it is not made the default. Running it inside the app would need decoder-only generation added to `native/translate-onnx`, and the recommendation was that the project convert the weights and publish them with the terms attached (the maintainer decides on publishing). Do not download from third-party conversions that lack a copy of the terms |

Addition on 2026-11-19: the maintainer decided to run it on the runtime for LLMs (ADR-015). In stage 3, users can add their own GGUF files to the translation catalog and run them with the llama.cpp server (the section below). No built-in entry is listed yet. For translation models downloaded through the catalog that fall under the Gemma terms of use, a confirmation of the terms (`gemma_terms`) is required separately from consent. Irodori-TTS v4 Large does not get this confirmation (on 2026-11-19 it was decided to limit it to translation models). The license and terms links on the consent screen are shown as before.

### The llama.cpp server (2026-11-19, stage 3 of ADR-015)

This is `llama-server`, which runs the translation LLMs. It is not bundled. Only when the user consents does the app download the archive of a pinned release and extract just the needed files into `lib/` of `vc_runtimes/llamacpp-vulkan/`. Only the Vulkan build is offered. The version, size and SHA-256 are in the table in [model downloads](model-downloads.md#downloading-the-llamacpp-server).

| Item | Details |
|---|---|
| Source | Release b12125 (2026-11-04) of `ggml-org/llama.cpp` on GitHub. Redirected from `github.com` to `release-assets.githubusercontent.com` |
| llama.cpp and ggml | MIT (Copyright (c) 2023-2026 The ggml authors). The Linux archive carries it as `LICENSE`. The Windows archive does not contain this text, so the confirmation screen links to the `LICENSE` at the tag |
| `libomp.dll` (Windows only) | LLVM's OpenMP runtime. Apache-2.0 WITH LLVM-exception (older code is dual-licensed under NCSA and MIT). `LICENSE-LLVM-OpenMP` from the archive is extracted into `lib/` |
| Contents of the server library | Checked from the strings in the binary on 2026-11-19: cpp-httplib (MIT), nlohmann/json (MIT), and on Windows BoringSSL (Apache-2.0 plus the OpenSSL and ISC licenses). The archives do not contain the license texts of these |
| System libraries used on Linux | `libssl.so.3` and `libcrypto.so.3` (OpenSSL 3, Apache-2.0), `libgomp.so.1` (GPL-3.0 with the GCC Runtime Library Exception), and `libvulkan.so.1` for the Vulkan build. The app neither downloads nor bundles them |
| Not extracted | The CLI, the quantization and benchmark tools, the RPC server (`ggml-rpc`) and the multimodal tools |
| Handling | Not in the app's release packages. The user downloads it straight from the provider. The confirmation screen states the license and that it is "not part of the ASTAROT distribution" |

## Bundling Silero VAD (2026-11-15)

The Silero VAD model, which finds speech segments when the microphone and the speaker audio are transcribed, used to be loaded from the copy inside the faster-whisper 1.1.1 package. As groundwork for dropping faster-whisper (#288), the same two files are bundled as part of the app. The probability calculation does not change.

| Item | Details |
|---|---|
| Model | [Silero VAD](https://github.com/snakers4/silero-vad) v5. MIT, Copyright (c) 2020-present Silero Team. The license text is the one at tag v5.1.2 |
| Split into two graphs | [faster-whisper](https://github.com/SYSTRAN/faster-whisper). MIT, Copyright (c) 2023 SYSTRAN. The files of v1.1.1 (commit `9e657b47cb71ed7aa32ce115ef0dca953ca39ae5`) are used unmodified. Checked against the PyPI wheel (SHA-256 `5808dc33…`) |
| Files | `silero_encoder_v5.onnx` 713,415 bytes, `silero_decoder_v5.onnx` 532,505 bytes. The SHA-256 values are in the [notice](https://github.com/kein5/astarot/blob/v0.5.2/licenses/silero-vad/NOTICE.md) and are checked on every load |
| Location | `src-python/models/transcription/silero_vad/` in the repository and `_internal/models/transcription/silero_vad/` in the release packages. The license text and the notice are in `licenses/silero-vad/` |

## Outfit (the ASTAROT brand typeface, 2026-11-16)

The ASTAROT brand typeface changed from Space Grotesk to Outfit. The wordmark is made of the outlines of the Outfit Bold glyphs, and the logo subtitle is also set in Outfit. To display the subtitle and similar text, the Outfit font files are bundled with the app (section 3.2 of ADR-011). The bundling is implemented in the P1 UI work, and at this point there are no font files in either the release packages or the repository.

| Item | Details |
|---|---|
| Typeface | [Outfit](https://github.com/Outfitio/Outfit-Fonts). SIL Open Font License 1.1, Copyright 2021 The Outfit Project Authors. No Reserved Font Name |
| License text | `OFL.txt` from upstream commit `902773808eb372f70fb34e8946dd1ffe604efc79` is placed unmodified at `licenses/outfit/OFL.txt`. Google Fonts also takes in this commit |
| Font used for the wordmark | The static Outfit Bold distributed by Google Fonts (Version 1.100). SHA-256 `cc3235ab6d698be85a2735d1fd59ba8f73b144cb763c00aaf173b68f0471a9c7`. Its outlines differ slightly from those of the upstream static `Outfit-Bold.ttf` |
| When bundling | Put `OFL.txt` with the font files, and add the file names, version, sizes and SHA-256 to `licenses/outfit/NOTICE.md`. The OFL does not allow selling the fonts on their own, but it allows redistributing them bundled with software. When bundling, include the copyright notice and the license text |

## Candidate models for sound event detection (2026-11-17, #386)

To add annotations such as `[拍手]` (applause) to captions, candidate audio classification models were compared (#386). None of them is in the app yet. No weights were downloaded, and the licenses were checked in the providers' repositories and model cards. The dependency and license register, NOTICE and the catalog do not change.

| Candidate | Weight source | Weight license | What was checked | Handling |
|---|---|---|---|---|
| CED-Tiny, CED-Mini | [mispeech/ced-tiny](https://huggingface.co/mispeech/ced-tiny/tree/ace276d29dd0bb3f3517b0fa8cf300738c409019) @ `ace276d29dd0bb3f3517b0fa8cf300738c409019`, [mispeech/ced-mini](https://huggingface.co/mispeech/ced-mini/tree/26c3ebcae85d4330f4fc26763f029539a3afcda0) @ `26c3ebcae85d4330f4fc26763f029539a3afcda0` | Apache-2.0 (as shown on the model card) | `model.onnx` is 6,681,767 bytes for Tiny (SHA-256 `3890f227660be71886ff48633d11a731993e0206db8a486781412c28a0873435`) and 10,890,069 bytes for Mini (SHA-256 `2a86374dbe1fa03e96b0acf6a02618ac71852d12aa3d72a030b062ff1e5c5434`). The repositories have no LICENSE file, and `modeling_ced.py` in the same repository is Apache-2.0 under "Copyright 2023 Xiaomi Corporation and The HuggingFace Inc. team". No login is needed (`gated: false`). The training code ([RicherMans/CED](https://github.com/RicherMans/CED)) is GPL-3.0, so no code is copied from it | **Recommended**. Tiny is the first candidate for bundling. When it is bundled, put the full Apache-2.0 text and the copyright notice above in `licenses/`, and add the file name, revision, size and SHA-256 to NOTICE |
| EfficientAT (`mn10_as` and others) | GitHub Release `v0.0.1` of [fschmid56/EfficientAT](https://github.com/fschmid56/EfficientAT) | MIT (repository) | No separate conditions are stated for the weights. No ONNX is published, so it would have to be converted in-house | Backup candidate |
| PANNs (CNN14, MobileNetV1) | [Zenodo 3987831](https://zenodo.org/records/3987831) | CC-BY-4.0 (weights). The code is MIT | Can be bundled with attribution. ONNX would have to be converted in-house | Not taken, because it is worse in accuracy and size |
| YAMNet | `storage.googleapis.com/audioset/yamnet.h5` ([tensorflow/models](https://github.com/tensorflow/models/tree/master/research/audioset/yamnet)) | Apache-2.0 (repository) | The source does not pin a version, and the file can only be read with Keras 2. ONNX would have to be converted in-house | Not taken, because its accuracy is low |
| BEATs | The OneDrive link in the README of [microsoft/unilm](https://github.com/microsoft/unilm/tree/master/beats) | MIT (repository). No separate conditions are stated for the weights | A OneDrive link cannot pin a version and a hash, so it does not meet the catalog's conditions | Not taken |
| AST | [MIT/ast-finetuned-audioset-10-10-0.4593](https://huggingface.co/MIT/ast-finetuned-audioset-10-10-0.4593) | BSD-3-Clause | 330 MB. Too heavy to run all the time | Not taken |
| d1-omni-600M, d1-Omni-2B | [LiquidAI/d1-omni-600M](https://huggingface.co/LiquidAI/d1-omni-600M/tree/02b55d7076f15129e59ab3f94783f32c4b088674) @ `02b55d7076f15129e59ab3f94783f32c4b088674`, [LiquidAI/d1-Omni-2B](https://huggingface.co/LiquidAI/d1-Omni-2B/tree/51918b53052eacfd24062f99f13556c3c56fcf63) @ `51918b53052eacfd24062f99f13556c3c56fcf63`. Official GGUF and ONNX (2B only) versions also exist | LFM Open License v1.0 | See "Conditions of d1" below | Neither the default nor bundled. The maintainer decides whether to list it in the catalog |

**Conditions of d1**: on 2026-11-17, the `LICENSE` of both repositories was read. The texts for 600M and 2B were the same apart from whitespace (600M 10,572 bytes, 2B 10,574 bytes). It is a license based on Apache-2.0, and its redistribution conditions are to give a copy of the license, to mark modified files as modified, and to keep the notices of a `NOTICE` file if there is one (section 4). Under section 5, commercial use by a legal entity with annual revenue of 10 million US dollars or more falls outside the license. This condition applies not only to whoever distributes the model but to each person who uses it. If VRCT-VOX bundled it, users at such entities would be using it without a license. drama-3, which has a revenue condition of the same kind, was also left to the maintainer to decide whether to list it (the "Additional speech.cpp TTS models" section above). It is not an OSI license, so it is not made the default.

**AudioSet labels**: CED, EfficientAT, PANNs, YAMNet, BEATs and AST all return a classification into the 527 classes (521 for YAMNet) of AudioSet, which they were trained on. The AudioSet data is distributed under CC BY 4.0 and its label system (ontology) under CC BY-SA 4.0 ([the AudioSet download page](https://research.google.com/audioset/download.html)). CED's `config.json` contains the label names. When the label list is bundled as a file, write the attribution of the ontology and CC BY-SA 4.0 into NOTICE. None of the model providers deals with the rights to the YouTube audio itself that was used for training.

**Measurements (2026-11-17)**: with approval to download, CED-Tiny, CED-Mini and d1-omni-600M (the official GGUF Q8_0, llama.cpp b12445) were compared on ESC-50. The results are in a comment on #386. The two CED `model.onnx` files matched the sizes and SHA-256 in the table above. ESC-50 ([karolpiczak/ESC-50](https://github.com/karolpiczak/ESC-50) @ `33c8ce9eb2cf0b1c2f8bcf322eb349b6be34dbb6`) is CC BY-NC 3.0 as a whole, and some clips have conditions of their own. It is used only for evaluation and goes into neither the repository nor the release packages. After the measurement, the ESC-50 and d1 files were deleted.

## Additional speech.cpp TTS models (2026-11-16)

More models can now be chosen for speech.cpp text to speech. None of them is in the release packages. After the user checks the license and size on the consent screen, they are downloaded from a pinned revision on Hugging Face to the PC. The files downloaded are the same as those that speech.cpp downloads under that model name (the default variant in `speech models --json`), and their sizes and SHA-256 were made to match. The revisions, sizes and SHA-256 do not change between 0.10.0 and the bundled 0.11.0.

| speech.cpp name | Catalog ID | Source and revision | Files | License | Handling |
|---|---|---|---|---|---|
| `irodori-tts-mf` | `irodori-v41-f16`, `irodori-v41-q8` | Existing | Existing | MIT + Apache-2.0 | No change |
| `qwen3-tts-0.6b` | `qwen3-06b-q8`, `qwen3-06b-q5` | Existing | Existing | Apache-2.0 | No change |
| `irodori-tts` | `irodori-v41-small-f16` | [sakasegawa/Irodori-TTS-v4.1-Small-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-GGUF/tree/66fe2cde1973fd44e7202fbe36df722103958188) @ `66fe2cde1973fd44e7202fbe36df722103958188` | `Irodori-TTS-859M-v4.1-F16.gguf`, 1,905,903,936 bytes, SHA-256 `f334932bdf166579bada0a3c8bdabb7199af85682fdcefb6f1cb7e444f5c75b3` | MIT (model, codec) + Apache-2.0 (the base of the codec) | Added |
| `irodori-tts-large` | `irodori-v4-large-q8` | [sakasegawa/Irodori-TTS-v4-Large-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/tree/79cae5947a97e941c62912749e1387c8b35ec16b) @ `79cae5947a97e941c62912749e1387c8b35ec16b` | `Irodori-TTS-3.4B-v4-Q8_0.gguf`, 3,875,154,272 bytes, SHA-256 `836a2deda5115e4400d25674612ff30d704a358d0b16cf96a3eb510dc416bc4e` | Gemma Terms of Use (including the prohibited use policy) + MIT + Apache-2.0 | Added. Not made the default |
| `qwen3-tts-1.7b` | `qwen3-17b-q8` | [sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF](https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF/tree/a72e6c6575d67652488cdffc1c863215a9899978) @ `a72e6c6575d67652488cdffc1c863215a9899978` | `Qwen3-TTS-12Hz-1.7B-CustomVoice-Q8_0.gguf`, 2,287,780,352 bytes, SHA-256 `1bc0ef69547c003507b6536639a6080c8856382f4d0963b15d4475528330592d` | Apache-2.0 | Added |
| `drama-3` | None | [sakasegawa/drama-3-GGUF](https://huggingface.co/sakasegawa/drama-3-GGUF/tree/9a01354d04ab6eb521bc9cdfc56ab6824c474af2) @ `9a01354d04ab6eb521bc9cdfc56ab6824c474af2` | The default `Drama-35B-A3B-v3-Q4_K.gguf` is 20,787,264,352 bytes | Fish Audio Community License 1.0 | Out of scope |

None of the repositories needs a login to download (`gated: false` was confirmed through the Hugging Face API on 2026-11-16).

**Irodori-TTS v4 Large**: the encoder that reads the text and the description comes from Google's `google/t5gemma-2-1b-1b`, so the model and the GGUF are distributed under the Gemma Terms of Use. On 2026-11-16, `GEMMA_TERMS_OF_USE.md` and `NOTICE` in the repository were checked. These terms do not separate commercial from non-commercial use, and they allow redistribution. Redistribution has conditions: give a copy of the terms, impose the restrictions on prohibited uses on recipients as binding terms, mark modified files as modified, and include the `NOTICE` text (section 3.1). Google can restrict use that it believes violates the terms (section 3.2). ASTAROT does not redistribute the files; users download them straight from the provider, so the redistribution conditions do not apply. The prohibited use policy does, however, extend to how users use the model. So the consent screen states that use follows the Gemma terms and the prohibited use policy, and it shows separate links to `GEMMA_TERMS_OF_USE.md`, `GEMMA_PROHIBITED_USE_POLICY.md`, `LICENSE-MIT` and `LICENSE-APACHE-2.0`. It is not an OSI license, so the model is not made the default and was put at the end of the list. The model card also prohibits imitating voices without permission, impersonation and generating misinformation. According to the model card, the official runtime adds an inaudible watermark (SilentCipher), but speech.cpp does not.

**Why drama-3 was left out**: the Fish Audio Community License 1.0 (version of 2026-10-13) was read on 2026-11-16. Research and non-commercial use are free, but commercial use is allowed only while annual revenue is below 500,000 US dollars. In addition, anyone who lets third parties use the speech synthesis must impose restrictions at least as strict as the license on them as binding terms, and must display "Built with Fish Audio" prominently in the product or its description. If ASTAROT guided users to download the model, someone would have to judge who bears these obligations. That judgment is not made unilaterally. Even the default variant is 20.79 GB, and upstream measurements show about 21 GiB of GPU memory in use, which does not fit the premise of running alongside VRChat. The maintainer decides whether to list it after checking the conditions.

The consent screen now shows the links to the license files on Hugging Face by file name. Even when one model has several conditions, it is clear which document is which.

## Candidate RVC voice models (2026-11-17, #383)

Candidate RVC voice models to add to the catalog were surveyed. This was only a survey; the catalog (`catalog.py`, `native/ops/src/downloads/catalog.rs`) was not changed. These are the three points that were checked:

- License: whether the model can be used free of charge, and whether it has restrictions such as non-commercial use.
- Distribution: whether it fits downloading from the provider with the user's consent. The current catalog downloads files one at a time from a pinned revision on Hugging Face and does not extract ZIPs (`HOSTS` in `native/ops/src/downloads/transport.rs`).
- Voice rights: whose voice was used for training, and whether that person gave permission. Models trained on the voices of people or characters without permission are out of scope.

The sizes and SHA-256 of Hugging Face files are the LFS values that the API showed, read on 2026-11-17. The sizes of ZIPs on authors' servers are the `Content-Length` of HEAD responses. No files were downloaded in either case.

### Models that fit the catalog and wait for a decision

| Model | Source and revision | Files | License | Origin of the voice | Handling |
|---|---|---|---|---|---|
| Saisho Utane · RVC v2 (the existing `rvc-saisho`) | [Saisho-Utane/Saisho-Model-RVC](https://huggingface.co/Saisho-Utane/Saisho-Model-RVC/tree/7a61b17e4f014fc5013a489f2b5cd3a7ee9e2b1a) @ `7a61b17e4f014fc5013a489f2b5cd3a7ee9e2b1a` | Unchanged ([model downloads](model-downloads.md#pinned-catalog)) | CC BY 4.0 | The author's own voice and the author's own dataset (the author's card) | Stays listed. On 2026-11-17 the latest revision of the repository was still this value |
| 愛想良い系少女の声 5種風味パック (a pack of five flavors of a friendly girl's voice; ちはや神社, made by 鶴乃) | [aa444rt/RVC_V2_models_5_japanese_womens](https://huggingface.co/aa444rt/RVC_V2_models_5_japanese_womens/tree/944f947d44a77b7f67509cd4f8f30333a1009548) @ `944f947d44a77b7f67509cd4f8f30333a1009548`. A re-upload by a third party | `V2-AISO-HOWATTO.pth` 55,074,309 bytes `8fc32652b8ec472615af3f6661a50a195dd54990e0f517bd0dbd66db59813146`, `V2-AISO-KAKKOII.pth` 55,074,309 bytes `ae33b60655a59ecb37135892ed4a95ba326b412d6589dea251fced95e18aef31`, `V2-AISO-SARASARA.pth` 55,074,757 bytes `ff8c3058dc6ef17f46bd178190cd38fdf46fc06f1d47c12fae55a0cc54398a4e`, `V2-AISO-SITTORI.pth` 55,074,309 bytes `7696d020ced92d9d5502ca40943ee7d35120988a92b70909fa099fc4e24a8477`, `V2-AISO-SYAKITTO.pth` 55,074,757 bytes `569257d45848dada4ba604dfb9a60496d3043eb112e82c81d71eb37be942be50`. The shared `.index` is a dummy (2,556,043 bytes, on the assumption that the search ratio is set to 0) | MIT (models, index, icon, sample audio) | The bundled `説明書.txt` says it is the voice of a person who does not exist, made by merging recordings of the conversation of 10 women, all of whom made a "AI化、NSFW、R18Gを含めた著作権関係の放棄" (waiver of copyright-related rights, including AI use, NSFW and R18G) | Waiting for a decision (1 below) |
| Nepali RVC Voices v1 (4 voices) | [ampixa/nepali-rvc-voices-v1](https://huggingface.co/ampixa/nepali-rvc-voices-v1/tree/f9b58227fcb9e85b2435b514947d8c672e40dee1) @ `f9b58227fcb9e85b2435b514947d8c672e40dee1` | `voices/ne_rvc_{f01,f02,m01,m02}/*_v1.pth` at 57,584,861 bytes each, and `.index` files of 200,923,939 to 274,905,539 bytes. The SHA-256 values match `voices.json` in the repository | CC BY 4.0 (models). The training data, [IndicVoices-R](https://huggingface.co/datasets/ai4bharat/indicvoices_r), is also CC BY 4.0 | Anonymous speakers of IndicVoices-R. The [paper](https://proceedings.neurips.cc/paper_files/paper/2024/file/7dfcaf4512bbf2a807a783b90afb6c09-Paper-Datasets_and_Benchmarks_Track.pdf) says explicit consent was obtained from the speakers for the original IndicVoices. The card prohibits presenting the voices as real people and deceiving listeners | Waiting for a decision (2 below) |

### Models whose distribution does not fit the current catalog

| Model | Source | License and distribution conditions | Origin of the voice | Handling |
|---|---|---|---|---|
| [つくよみちゃん公式RVCモデル](https://tyc.rei-yumesaki.net/work/software/rvc/) (Tsukuyomi-chan official RVC model) 1.0.0 | A ZIP on the author's server (`tyc-rvc.zip`, 255,700,053 bytes, checked with HEAD) | [Its own terms](https://tyc.rei-yumesaki.net/work/software/rvc/terms/). Free of charge for individuals and companies, commercial or not. Credit is required. Redistributing it on its own and unmodified is prohibited in principle. Bundling it with one's own software is allowed on condition of a link to the distribution page, inclusion of the terms, treating it as a free extra, and showing an explanation and the credit before use. It cannot be used for political or religious activities, attacks on real people and similar purposes | The author, 夢前黎 (Rei Yumesaki), trained it only on their own voice (the terms page) | The source is not Hugging Face and the file is a ZIP, so the current mechanism cannot download it (3 below). It has usage restrictions, so it is not made the default |
| [あみたろの声素材工房のRVCモデル](https://amitaro.net/synth/rvc/) (the RVC models of Amitaro's voice material workshop; はきはき, るんるん, よふかし, ささやき) | A ZIP on the author's server (はきはき is 421,620,163 bytes, checked with HEAD) | Free of charge including commercial use; credit is required. Prohibits resale, redistribution and registering the models with third-party services. Asks to be consulted in advance about building them into one's own software. They cannot be used for sexual expression and similar purposes | Amitaro trained them on their own readings of their own corpus | Not added, because the rights holder has not been consulted (4 below) |
| [RVC_v2_Rio](https://huggingface.co/Alpha-Humana/RVC_v2_Rio/tree/ffcb30eb5994e5d8162abb59887d94ff08dc8b60) 1.1 | A ZIP on Hugging Face (`RVC_v2_Rio_1.1.zip`, 85,711,967 bytes, `57a904d565ee3520a81f872f4d7e59d6916fb9f6b4fdedc907e65dad370f577f`) | CC BY 4.0 | The card only says "my own voice" (male, mid-20s) | It is a ZIP, so the current mechanism cannot download it (3 below). The card is short, and the only statement on the origin of the voice is one sentence by the author |
| [黄琴まひろ RVC学習済モデル](https://booth.pm/ja/items/5014978) (Kikoto Mahiro trained RVC model) 4.0.0 | A ZIP on BOOTH (downloading needs a login) | [The individual terms of use of れぷりかどーる](https://replicadoll.studio.site/terms-of-service/rvc). The page is rendered by script, and its text could not be read. According to search excerpts, the terms allow commercial use and redistribution built into software | The author voices the character. The breakdown of the training data and the permission of its contributors could not be confirmed | On hold. Not added until the text of the terms and the training data are checked |
| [Models of VCTK speakers](https://huggingface.co/Nekochu/RVC-VCTK_Voice-sample) (Nekochu) | A standalone `.pth` and `.index` on Hugging Face. The format fits | The card says Apache-2.0. The training data, [VCTK 0.92](https://datashare.ed.ac.uk/handle/10283/3443), is CC BY 4.0, but the card has no attribution to VCTK | VCTK speakers. The corpus was made for research on voice cloning, but no primary source showing the scope of the speakers' consent was found | On hold (5 below) |

### Models ruled out

| Model | Reason |
|---|---|
| The VCClient samples (つくよみちゃん, あみたろ, 黄琴まひろ, 黄琴海月 and 刻鳴時雨 in [wok000/vcclient_model](https://huggingface.co/wok000/vcclient_model)) | Every `terms_of_use.txt` says "本モデルは、VCClient上でのみ使用可能です。" (this model can be used only on VCClient) |
| [RinneVoiceSet](https://huggingface.co/RinneAi/RinneVoiceSet) | Prohibits secondary distribution of the voice models. Says nothing about whose voice it is or about consent. ZIP only |
| [The RVC model of 刻鳴時雨 (Shigure Tokina)](https://huggingface.co/yasyune/Shigure_Tokina_RVC) (yasyune) | The model has no license. It was made by a third party who is not the rights holder. The addendum to the corpus allows distribution only of models trained with the voice pitch changed and of merged models |
| [RVCgirls/RVC-japanese](https://huggingface.co/RVCgirls/RVC-japanese) | The contents are runtime packages (ZIPs of 4 to 18 GB), not voice models |
| [kuwacom/RVC-Models](https://huggingface.co/kuwacom/RVC-Models) | The card limits them to private use |
| The rest of the Hugging Face search results whose license is shown as CC0, CC BY, MIT or Apache-2.0 (460 on 2026-11-17) | Most carry the names of anime or game characters, singers, streamers and the like, and show no permission from the person or the rights holder. A license label does not show the rights to the voice used for training |

### Decisions needed

1. Whether to list the five AISO voices. The license and the voice contributors' waiver of rights are in the bundled `説明書.txt`. However, the original [BOOTH page](https://chihaya369.booth.pm/items/4701666) was private on 2026-11-17, so it cannot be confirmed that the Hugging Face re-upload is the same as the original distribution. The waiver of rights rests only on the distributor's statement. They are 40 kHz v2 models that do not use F0, an architecture that `native/rvc-runtime` has only tested with random weights, so if they are listed, check them by listening to the real models.
2. Whether to list Nepali RVC Voices v1. The license and the record of consent are in place. However, the consent was obtained for the original IndicVoices (speech recognition data), and the paper does not show whether it was explicit consent to voice cloning. The author describes the models as an 80-epoch prototype, and their quality with Japanese input is unconfirmed. If they are listed, write the attribution to ampixa and IndicVoices-R on the consent screen and in [NOTICE](../../NOTICE.md).
3. Whether to add downloads of ZIPs and downloads from authors' servers. Tsukuyomi-chan and Rio cannot be listed without them. If they are added, design the added download hosts, the pinned size and SHA-256 of each ZIP, and the list and checks of the files to extract, in both `transport.rs` and the catalog. For Tsukuyomi-chan, the explanation and the credit that the terms require must also be shown before use.
4. Whether to consult the rights holders (Amitaro and others). Rights holders are not contacted until there is an instruction to do so.
5. How to handle the VCTK speaker models. On hold until material showing the scope of the speakers' consent is found.

## Speaker diarization model (2026-11-13)

To tell speakers apart in captions of game audio, Nemotron 3 Diarization (Q8_0) was added to the downloadable models. It is not in the release packages. After the user checks the consent screen, it is downloaded from a pinned revision on Hugging Face to the PC.

| Item | Details |
|---|---|
| Provider | NVIDIA ([nvidia/Nemotron-3-Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)). The GGUF conversion is by sakasegawa |
| Source | [sakasegawa/Nemotron-3-Diarization-GGUF](https://huggingface.co/sakasegawa/Nemotron-3-Diarization-GGUF/tree/9096d41cb78bba7ac882b96d453e25239eac692b) @ `9096d41cb78bba7ac882b96d453e25239eac692b` |
| File | `Nemotron-3-Diarization-99M-Q8_0.gguf`, 106,179,488 bytes, SHA-256 `336df6350dce2ea5ff06aa6e2b249d331a859ced13305fbb45c44bdb3c0abe20` |
| License | [OpenMDW-1.1](https://openmdw.ai/license/1-1/). The repository has `LICENSE.OpenMDW-1.1`. Downloading needs no login |

On 2026-11-13, the text of OpenMDW-1.1 was read. It permits handling the model and related materials without restriction, on condition that copies of the agreement and the copyright and origin notices are kept when distributing them. The license ends for anyone who brings a lawsuit claiming patent or copyright infringement. It places no restrictions or obligations on the use of outputs. ASTAROT does not redistribute this model, so the distribution conditions do not apply. The consent screen shows links to the model card and to the license text in the repository.

The original model card does not list Japanese in the training data. Neither the provider nor the converter has published its accuracy for Japanese. These conditions and the results of local tests are recorded in [Choosing and testing speaker diarization](../records/speaker-diarization-2026-11-13.md).

Among the candidates, Streaming Sortformer v2.1 (NVIDIA Open Model License) and Multitalker Parakeet (same license) were not adopted. Sortformer v1 (CC-BY-NC-4.0) is non-commercial, so it was dropped from the candidates. The pyannote models need a login and agreement to terms of use to download, so they cannot be listed in the catalog.

## speech.cpp speech recognition models (2026-11-16)

Seven recognition models that the bundled speech.cpp 0.11.0 supports were added to the downloadable models (31 entries, one per quantization type). They are not in the release packages. After the user checks the consent screen, they are downloaded from a pinned revision on Hugging Face to the PC. The revisions, sizes and SHA-256 are the values in speech.cpp's catalog, and the table per model is in [licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md).

| Model | License | What was checked |
|---|---|---|
| Qwen3-ASR 0.6B / 1.7B | Apache-2.0 | The GGUF version's card matches the card of the original model (Qwen) |
| ReazonSpeech v2 | Apache-2.0 | Matches the original model (reazon-research). The corpus used for training has separate conditions, but it is neither downloaded nor provided |
| Parakeet TDT-CTC 0.6B ja | CC BY 4.0 | Matches the original model (NVIDIA). Sharing the model requires credit and a link to the license. The note on the consent screen says so |
| Parakeet TDT 0.6B v3 | CC BY 4.0 | Same as above |
| Haas-ja v1.0 | Apache-2.0 | The same revision as the Q8_0 that could already be downloaded. The other types are in the same repository |
| Nemotron 3.5 Transcribe 30B-A4B | OpenMDW-1.1 | The same agreement as the speaker diarization model (the section above). The repository's `LICENSE` includes NVIDIA's copyright notice |

On 2026-11-16, these were checked against the model cards at the pinned revisions and the cards of the original models. None of them has a Hugging Face access restriction (gated), and none needs a login or agreement to terms of use. None has a non-commercial restriction. No model was left out for license reasons. Nemotron 3.5 Transcribe is about 19 GB even in its smallest file. The note on the consent screen shows its size and memory needs, and it is not selected by default.

## Parakeet TDT-CTC 0.6B ja dialogue (2026-12-04)

By the decision of 2026-12-04 (PR #1800, decisions 4 and 5), `parakeet-tdt_ctc-0.6b-ja-dialogue`, which speech.cpp 0.11.4 added to its catalog, was added to the downloadable recognition models (5 entries, one per quantization type). Like the models above, it is not in the release packages, and it is downloaded from the pinned revision on Hugging Face after the user checks the consent screen. Its row is in [licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md).

| Model | License | What was checked |
|---|---|---|
| Parakeet TDT-CTC 0.6B ja dialogue | CC BY 4.0 | The GGUF version (`sakasegawa/parakeet-tdt_ctc-0.6b-ja-dialogue-GGUF` at `e61a8410`), DeNA's model it was converted from (`dena-ai/parakeet-tdt_ctc-0.6b-ja-dialogue` at `839ce250`) and NVIDIA's original (`nvidia/parakeet-tdt_ctc-0.6b-ja`) agree. Sharing the model requires credit to DeNA and NVIDIA and a link to the license. The note on the consent screen says so |

On 2026-12-04, the model cards at the pinned revisions and the Hugging Face API were checked: both repositories are not gated and carry `license:cc-by-4.0`, and neither needs a login or agreement to terms of use. There is no non-commercial restriction. DeNA's card lists the training data (Common Voice v27 under CC0 1.0; FLEURS, DEMAND and MUSAN under CC BY 4.0; speech made with Irodori-TTS v4.1 Small, MIT) and asks that the model not be used in ways that break the law or the rights of others. The app neither offers nor downloads the training data. The Q8_0 file that the name fetches is 661,012,608 bytes with SHA-256 `d0239343…`, as speech.cpp 0.11.4's catalog and the model card say. `haas-ja-v1.0-dialogue` and the two Nemotron 3.5 ASR Streaming models in the same catalog were not added. The decision chose by accuracy, not by license, and they were not reviewed here.

## Cohere Transcribe 2.0 and Irodori-TTS v5 (2026-12-09)

With the update to speech.cpp 0.15.0, three models that its catalog added were reviewed and added to the downloads. Like the models above, none is in the release packages, and each is downloaded from the pinned revision on Hugging Face after the user checks the consent screen. Their rows are in [licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md).

| Model | Catalog IDs | License | What was checked |
|---|---|---|---|
| Cohere Transcribe 2.0 (`cohere-transcribe-2.0`) | `cohere-transcribe-20-q8` and the four other types | Apache-2.0 | The GGUF version (`sakasegawa/cohere-transcribe-2.0-GGUF` at `2216e3e0`) carries the Apache License 2.0 as `LICENSE`, and Cohere Labs' model it was converted from (`CohereLabs/cohere-transcribe-2.0` at `48365bd7`) states Apache-2.0 in its metadata and in its "Terms of Use" |
| Cohere Transcribe 2.0 Nano (`cohere-transcribe-2.0-nano`) | `cohere-transcribe-20-nano-q8` and the four other types | Apache-2.0 | The same for `sakasegawa/cohere-transcribe-2.0-nano-GGUF` at `4155e4a6` and `CohereLabs/cohere-transcribe-2.0-nano` at `5c711e69` |
| Irodori-TTS v5 Small (`irodori-tts-v5`) | `irodori-v5-q8` | MIT (model, codec) + Apache-2.0 (codec base) | The GGUF version (`sakasegawa/Irodori-TTS-v5-Small-GGUF` at `2ee8d8a2`) carries `LICENSE-MIT` and `LICENSE-APACHE-2.0`. It was converted from Aratako's `Aratako/Irodori-TTS-v5-Small` (MIT) and Semantic-DACVAE-Japanese-32dim (MIT), whose base `facebook/dacvae-watermarked` is Apache-2.0 |

On 2026-12-09, the model cards at the pinned revisions and the Hugging Face API were checked. None of the repositories is gated, none needs a login or agreement to terms of use, and none limits commercial use. Cohere's cards add no use policy to the Apache-2.0. Irodori-TTS v5 Small's cards carry the same ethical restrictions as v4.1's: no imitation of a person's voice without their consent, no misleading synthetic speech, a note that a voice made from text alone can resemble a real person by chance, and no liability for misuse. The consent screen's notice says so, as for v4.1. Its text and caption encoders start from `sbintuitions/modernbert-ja-310m` (MIT). The captions of its training data were rewritten with `Qwen/Qwen3.6-35B-A3B` and `google/gemma-4-26B-A4B-it`, and that Gemma 4 model is under Apache-2.0 in its Hugging Face metadata, so no Gemma Terms of Use apply, unlike Irodori-TTS v4 Large. Aratako's card says the official runtime adds an inaudible watermark (SilentCipher); speech.cpp does not.

Each Cohere model has five entries, one per type of speech.cpp's catalog, with the sizes and SHA-256 that speech.cpp 0.15.0 lists. Irodori-TTS v5 has only the Q8_0 file that the name fetches (1,658,369,632 bytes, SHA-256 `b7e32a22…`), as the other Irodori entries offer one or two types, and the v4.1 entries stay. Aratako publishes v5 only as v5-Small: `Aratako/Irodori-TTS-v5` does not exist on Hugging Face, so there was no larger v5 to review. None of the three is chosen by default or recommended in place of another model; that is left to a decision (the pull request of this update). `haru-122b-preview` was not reviewed, as ADR-018 records.

## speech.cpp 0.18.1 (2026-12-15)

The decision to update on 2026-12-15 waived the 14-day wait for this release (commit `ba2ccb8b096f244771fa3777b868911f595cb5ee`). All three ZIPs matched the release checksums. Windows now ships the twelve GGML DLLs beside `speech.exe`. The [DLL hashes](../../native/speech-server/windows-dlls.json) cover the loader, the base library, nine CPU variants and the Vulkan backend. The GGML revision and MIT license are unchanged. The package omits `speech.dll`, the Vulkan loader and drivers.

## speech.cpp 0.18.0 and Kanaria v1.0 (2026-12-14)

The decision on 2026-12-14 made an exception to the 14-day wait for speech.cpp 0.18.0 (commit `88790e3c3e4b7879bbc090d9d524b5a499ddf9a3`). The three ZIPs matched the release checksums. The license, vendored dependencies and ggml revision are unchanged from 0.16.0.

The [review record](../../licenses/speechcpp-models/NOTICE.md) lists Kanaria's sources and attribution. All five files matched the sizes and SHA-256 values at the pinned revision. Users can download them after consent. The [KLab-ASR model card](https://huggingface.co/TUT-SLP-lab/KLab-ASR-v1.0/blob/6091f0c81019a09062e80c9940a5fc718e31b4df/README.md) limits use to non-commercial research. The app omits it from downloads until it is clear whether ordinary conversation is allowed.

## Irodori-TTS v5 Small MF (2026-12-11)

With the update to speech.cpp 0.16.0, the model its catalog added was reviewed and added to the downloads. Like the models above, it is not in the release packages, and it is downloaded from the pinned revision on Hugging Face after the user checks the consent screen. Its row is in [licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md).

| Model | Catalog ID | License | What was checked |
|---|---|---|---|
| Irodori-TTS v5 Small MF (`irodori-tts-v5-mf`) | `irodori-v5-mf-q8` | MIT (model, codec) + Apache-2.0 (codec base) | The GGUF version (`sakasegawa/Irodori-TTS-v5-Small-MF-GGUF` at `6b7f6db8`) carries `LICENSE-MIT` and `LICENSE-APACHE-2.0`, the same texts as v5 Small's GGUF version. It was converted from Aratako's `Aratako/Irodori-TTS-v5-Small-MF` (MIT, at `add78d86`) and Semantic-DACVAE-Japanese-32dim (MIT), whose base `facebook/dacvae-watermarked` is Apache-2.0 |

On 2026-12-11, the model cards at the pinned revisions and the Hugging Face API were checked. Neither repository is gated, neither needs a login or agreement to terms of use, and neither limits commercial use. The model is v5 Small distilled with MeanFlow to read in 4 steps: its training took v5 Small, reviewed on 2026-12-09, as the teacher, with its condition encoders unchanged, and the card names no new training data. Its cards carry the same ethical restrictions as v5 Small's (no imitation of a person's voice without their consent, no misleading synthetic speech, a note that a voice made from text alone can resemble a real person by chance, and no liability for misuse), and the consent screen's notice says so. The card thanks dots.tts as the reference of its MeanFlow code and SilentCipher for the official runtime's watermark; neither is part of the file, and speech.cpp adds no watermark. The model takes no voice description (`voice_caption`): speech.cpp 0.16.0 refuses one with every voice, and the notice says so.

Only the Q8_0 file that the name fetches is offered (1,647,491,296 bytes, SHA-256 `4f490910…`), as for v5 Small. Its file is in layout 5, which speech.cpp 0.15.0 does not read. It is neither chosen by default nor recommended in place of v4.1 MF; that is left to a decision (the pull request of this update).

## Python no longer bundled (0.5.0, 2026-11-16)

From 0.5.0, the backend is the Rust core running inside the app (`vrct-vox`) ([core integration](core-integration.md)), and the release packages contain no Python. The PyInstaller steps (`spec/*.spec`) were dropped as well. `tools/app_resources.py` builds `_internal` in the release packages, and it contains only the following.

| Path | Contents | License |
|---|---|---|
| `_internal/build/speechcpp/` | The pinned speech.cpp (Vulkan build) and the dependency notices | MIT and the licenses in each notice (the sections above) |
| `_internal/build/speechcpp-cpu/` on Linux | The pinned speech.cpp (CPU build) and the dependency notices | Same as above ("The two speech.cpp builds on Linux" below) |
| `_internal/build/sudachi/` | The reading dictionary SudachiDict full, with `LEGAL` and `LICENSE-2.0.txt` | Apache-2.0 ("The reading analyzer and dictionary" below) |
| `_internal/build/astarot-rvc-worker(.exe)` | The bundled RVC worker | MIT (ASTAROT's own code). Its Rust dependencies are in `licenses/rust` |
| `_internal/build/astarot-*` on Linux | Audio helper programs (`astarot-voice-gate` and others) | ASTAROT's own code |
| `_internal/licenses/VRCT/` | `LICENSE` and `NOTICE.md` | |
| `_internal/licenses/rust/` | License texts of the Rust crates of the app and the worker | As listed |
| `_internal/licenses/nscurl/` (Windows) | The notices of NScurl in the installer | As in the section above |
| `_internal/config/pipewire/` on Linux | Example PipeWire configuration | ASTAROT's own files |

What leaves the release packages:

- The Python runtime and the Python packages (including the license texts in `_internal/licenses/python/`). The components in the "LGPL and GPL components" table in NOTICE (libsoxr, OpenCV's FFmpeg and GCC runtime, zeroconf, the Seed-VC adapter, the PyInstaller bootloader) are only in the release packages up to 0.4.x. The promise to provide their source continues for three years from the release of each of those versions.
- The bundled Silero VAD (`_internal/models/transcription/silero_vad/` in the section above). If Rust speech recognition comes to use Silero VAD, add it to `tools/app_resources.py` and bundle the notice in `licenses/silero-vad/` as well.
- The RapidOCR configuration files (`rapidocr/*.yaml`). The Rust `ocr-runtime` does not read them.
- Fonts (`*.ttf`). Up to 0.4.x, Noto Sans JP, KR, SC and TC (SIL Open Font License 1.1) were in `_internal` for VR captions. The Rust core bundles no typefaces and uses those on the user's PC (the entry on the caption typeface among the decisions already made in [core integration](core-integration.md)). So typeface licenses do not concern the release packages. The Outfit section is about the brand lettering and is separate from this.
- The Sudachi dictionaries (SudachiPy's `sudachidict_core` and `sudachidict_full`). The Rust core reads the same dictionary with sudachi.rs. The version included is in the "The reading analyzer and dictionary" section below.

- ONNX Runtime (decided on 2026-11-17, #509). Translation (`translate-onnx`) and OCR (`ocr-runtime`) load ONNX Runtime at run time through `ort`'s `load-dynamic` and share one environment per process. The release packages include the official CPU build 1.31.0 (MIT, Microsoft) in `_internal/onnxruntime`, with its license and `ThirdPartyNotices.txt` in `_internal/licenses/onnxruntime` (`tools/runtime_libraries.py`). The source is NuGet's `Microsoft.ML.OnnxRuntime`, the same package that the setup of the voice conversion runtime downloads for the CPU. Until 2026-11-18, it was taken from the GitHub release archive. The extracted libraries are the same as then, byte for byte. Only the license documents in the Linux release packages now have CRLF line endings (the text is the same). Builds that contain execution providers such as DirectML, CUDA or OpenVINO are not included. Up to 0.5.0-beta.4 nothing was included, and on Windows an old ONNX Runtime (1.17) in System32 was loaded and could not read the OCR models (IR 10).
- The OpenVR client library (decided on 2026-11-17, #509). The VR overlay and the VR view of OCR load it at run time. From the same pyopenvr 2.12.1401 wheel as in 0.4.x (BSD-3-Clause, Christopher Bruns), `libopenvr_api_64` of OpenVR SDK 2.12.14 (BSD-3-Clause, Valve Corporation) is put in `_internal/openvr`. The licenses, Valve's for the same version (`LICENSE`) and pyopenvr's (`pyopenvr-LICENSE`), are put in `_internal/licenses/openvr`.

Not decided yet (the decisions needed in [core integration](core-integration.md)):

- The CUDA build (20). Its contents are now the same as those of the standard build. No NVIDIA libraries are included.

`tauri-plugin-shell` and its dependencies (`os_pipe`, `shared_child`, `encoding_rs` and others) left the list of Rust crates, because the UI no longer starts programs.

## Python 3.14 for development (2026-11-18)

The Python used for development tools and tests is now 3.14 (`mise.toml`). The release packages contain no Python (the section above), so the release packages and the NOTICE entries do not change. The following packages were added to `uv.lock`.

| Package | Version | License | Why it was added |
|---|---|---|---|
| `audioop-lts` | 0.2.2 | PSF-2.0 | Replaces `audioop`, which left the standard library in 3.13. Used by the VAD (`src-python/models/transcription/audio_vad.py`), the SpeechRecognition fork and the realtime tests of speech.cpp |
| `standard-aifc` | 3.13.0 | PSF-2.0 | Replaces `aifc`, which left in 3.13. Used by the SpeechRecognition fork |
| `standard-chunk` | 3.13.0 | PSF-2.0 | A dependency of `standard-aifc` (replaces `chunk`, which left in 3.13) |

To get versions that have 3.14 wheels, the following three were upgraded. The licenses are the same as those of the previous versions.

- PyAudioWPatch: from 0.2.12.6 to 0.2.12.8 (Apache-2.0)
- PyYAML: from 6.0.2 to 6.0.3 (MIT)
- SudachiPy: from 0.6.10 to 0.6.11 (Apache-2.0)

### Environments with their own lock files (2026-11-19)

The environments that have their own lock files were also aligned on 3.14. None of them is in the release packages.

- The Seed-VC runtime (`integrations/seed_vc/`): the environment that the Python backend (`src-python/`) downloads from the providers after the user's consent. The core from 0.5.0 does not offer it. To get versions that have 3.14 wheels, numpy (1.26.4 to 2.4.6), scipy (1.13.1 to 1.16.3, BSD-3-Clause), librosa (0.10.2 to 0.10.2.post1, ISC) and PyYAML (6.0.2 to 6.0.3, MIT) were upgraded. The CUDA build of PyTorch stays at 2.10.0, now with the cp314 wheels. `audioop-lts`, `standard-aifc`, `standard-chunk` and `standard-sunau` (all PSF-2.0), which audioread needs from 3.13, were added. `editdistance` (MIT), which funasr 1.2.7 lists, has no 3.14 wheel, and funasr uses it only to compute accuracy, so it was removed from the lock.
- The RVC reference environment (`native/rvc-runtime/reference/`): the same dependencies as in the earlier `integrations/rvc/requirements.in` were moved to `native/rvc-runtime/reference/requirements.in`. numpy, scipy and praat-parselmouth (0.4.6 to 0.4.7, GPL-3.0-or-later) were upgraded. This environment exists only to produce the references for the conformance tests and is used neither in the release packages nor to run the app.
- The environment for exporting translation models (`tools/translation_onnx/`): the pinned versions stay, and every dependency has a 3.14 wheel.
- The chatbox training environment (`tools/chatbox_lab/`): moved to PyTorch 2.9 (CUDA 12.6) and torchvision 0.24 (both BSD-3-Clause), the first versions of each that have 3.14 wheels.

## Python backend removed (2026-11-20, #285)

The Python backend (`src-python/`) and what only it used were deleted. The release packages have contained no Python since 0.5.0, so the release packages and the component table in NOTICE do not change.

- 102 packages, the app's dependencies and their indirect dependencies, left `uv.lock` (ctranslate2, transformers, rapidocr, the SpeechRecognition fork, PyAudioWPatch, pyinstaller and others). What remains are the dependencies of the development tools and tests, and their versions did not change. The `cuda` extra and the `linux-build` group in `pyproject.toml` were removed as well.
- Two packages were added to the `voice-test` group: `python-osc` 1.10.2 (Unlicense; used by the tests of the chatbox helper for the real-device tests) and pyopenvr (`openvr` 2.12.1401, BSD-3-Clause; used by the test that checks the core's copy of the OpenVR function table; `libopenvr_api_64` in the release packages is extracted from this wheel). Both used to be in `uv.lock` as dependencies of the app.
- The Silero VAD ONNX models (`src-python/models/transcription/silero_vad/`) and their license texts (`licenses/silero-vad/`) were deleted. The copies for the 0.4.x release packages remain in those tags.
- The Seed-VC integration (`integrations/seed_vc/`, including the files with GPL-3.0-only notices) was deleted. The promise to provide the source of what was in the release packages up to 0.4.x continues, as stated in the section above.
- The pinned values of the CTranslate2 models that the translation comparison tool (`tools/translation_onnx/compare.py`) checks against were moved to `tools/translation_onnx/ctranslate2_pins.py`.

## Unused test dependencies removed (2026-11-20, #810)

Four packages that were not imported anywhere in `tests/`, `tools/` or `utils/` were removed from the `voice-test` group in `pyproject.toml`. They are test dependencies for development and are not in the release packages, so the release packages and NOTICE do not change.

- `audioop-lts` 0.2.2 (PSF-2.0), added in the "Python 3.14 for development" section above. The VAD and the SpeechRecognition fork that used it went away with the Python backend.
- `soxr` 1.1.0 (LGPL-2.1-or-later), `websockets` 17.4 (BSD-3-Clause) and `requests` 2.34.2 (Apache-2.0).
- `certifi`, `charset-normalizer`, `idna` and `urllib3`, the indirect dependencies of `requests`, also left `uv.lock`.
- They were also removed from the list of packages that `doctor` in `tools/dev.py` checks.

## Tools for integration tests (2026-11-20, #821)

Development dependencies were added for the integration tests that run from the UI through the core (ADR-017). None of them is in the release packages, so the release packages and NOTICE do not change.

- npm development dependencies: `@playwright/test` 1.65.0 and its dependencies `playwright` and `playwright-core` (all Apache-2.0).
- `python tools/dev.py setup --scope integration` downloads the Playwright browsers (Chromium and WebKit) to development PCs and to the CI cache. They go into neither the repository nor the release packages.
- The core host `native/browser-core-bridge` is a test tool crate and is not part of the app build. The external crates it uses (`tungstenite`, `serde_json`) are the same versions that the core already uses.

## Component catalog (2026-11-25)

Development dependencies were added for the component catalog of the UI kit (Storybook, `src-ui/views/kit_catalog/`). The catalog is a development tool, and none of these packages is in the release packages, so the release packages and NOTICE do not change.

- npm development dependencies: `storybook` 10.6.7 and `@storybook/react-vite` 10.6.7 (both MIT). 10.6.7 was the latest release public for 14 days on 2026-11-25 ([development guide](../development.md)); 10.6.8 came out on 2026-11-20.
- They add 147 indirect dependencies to `package-lock.json`. 137 of them are MIT. The others are Apache-2.0 (`aria-query`, `doctrine`), BSD-2-Clause (`esprima`, `esutils`), BSD-3-Clause (`source-map` 0.6.1) and BlueOak-1.0.0 (`glob`, `minimatch`, `minipass`, `path-scurry`, `lru-cache`).
- osv-scanner reports two moderate advisories on the indirect `glob` 13.0.7 and `minimatch` 10.2.6. They are listed in `osv-scanner.toml` with the reason and the day to look at them again.

## glob 14 for the component catalog (2026-12-01)

On 2026-12-01, osv.dev published GHSA-qxr8-q827-836c for `glob` from 13.0.5 up to 14.0.6, which has the fix. The component catalog's indirect `glob` 13.0.7 then failed the check of known vulnerabilities. The packages below are development dependencies of the catalog only, so the release packages and NOTICE do not change.

- `package.json` overrides `glob` to 14.0.6 for `@joshwooding/vite-plugin-react-docgen-typescript` 0.7.0. `@storybook/react-vite` 10.6.7 asks for that plugin, and the plugin asks for `glob` ^13, which has no release with the fix. glob 14.0.6 came out on 2026-11-12, so it was public for 19 days on 2026-12-01 ([development guide](../development.md)); 14.0.7 came out on 2026-11-29.
- With it, `minimatch` 10.2.6 becomes 11.0.9 (2026-11-16), `path-scurry` 2.0.2 becomes 3.0.0 (2026-10-27), and minimatch 11 adds `@isaacs/nonrecursive-glob-match` 1.1.0 (2026-11-05). All four are BlueOak-1.0.0, the same as the glob, minimatch and path-scurry they replace.
- The two exceptions of the section above are removed from `osv-scanner.toml`: glob 14.0.6 and minimatch 11.0.9 have both fixes. osv.dev has also narrowed GHSA-3g3m-2fjr-6pw4 since 2026-11-25 (its record was last changed on 2026-11-30), and it no longer covers glob 13.0.7.

## cross-spawn 7.1.2 (2026-12-01)

On 2026-12-01, osv.dev published GHSA-ghv9-86vm-4v8m (Critical) for `cross-spawn` before 7.1.0: on Windows, an argument passed to a batch file could run other commands. The indirect `cross-spawn` 7.0.6 in two lock files then failed the check of known vulnerabilities: in `package-lock.json` through `npm-run-all2` 9.0.4, and in `site/motion/package-lock.json` through `execa` 5.1.1, which `@remotion/renderer` asks for. Both are development dependencies, so the release packages and NOTICE do not change.

- `package.json` overrides `cross-spawn` to 7.1.2 for `npm-run-all2`, and `site/motion/package.json` does the same for `execa`. 7.1.2 is MIT, the same as 7.0.6, and asks for the same `which`, `path-key` and `shebang-command`, so no other package changes.
- 7.1.2 came out on 2026-11-29, so it was public for 2 days on 2026-12-01. No release with the fix had been public for 14 days ([development guide](../development.md)): the first, 7.1.0, came out on 2026-11-28. Taking it is an exception to that rule.
- 7.1.2 is the newest 7.x release. It also has the fix for GHSA-w3gc-668g-rf8f (fixed in 7.1.1), which osv.dev did not list yet on 2026-12-01, and a fix for 7.1.1's regression with batch files found on `PATH`. The package on npm has the same files as the `v7.1.2` tag of the source, apart from the tests.

## terser 5.51.3 for the guide's animations (2026-12-02)

On 2026-12-01, osv.dev published GHSA-6jpm-p5cq-9q44 (Medium) for `terser` before 5.51.3: with an input source map, terser copied the map's original sources into its output even with `includeSources: false`. The indirect `terser` 5.51.2 in `site/motion/package-lock.json`, the project that renders the guide's animations with Remotion, then failed the check of known vulnerabilities. It is a development dependency, so the release packages and NOTICE do not change.

- `terser` comes through `terser-webpack-plugin` 5.6.1 (from `webpack`, which `@remotion/bundler` asks for). The plugin asks for ^5.31.1, so the lock file alone moves terser to 5.51.3, and no other package changes.
- 5.51.3 came out on 2026-11-20, so it was public for 12 days on 2026-12-02. Taking it is an exception to the 14-day rule ([development guide](../development.md)), decided on 2026-12-02. 5.51.4, from the same day, only removes source maps that 5.51.3 shipped by mistake. The license (BSD-2-Clause) and the dependencies do not change.

## Remotion 4.0.544 for the guide's animations (2026-12-02)

On 2026-12-01, osv.dev also published GHSA-37g9-w4hg-h9qr (High) for `ws` 8.x before 8.23.0: a peer that keeps sending pings and stops reading can make the other end hold pongs until it runs out of memory. `site/motion/package-lock.json` has `ws` 8.21.0 through `@remotion/renderer`, which asks for exactly that version. On 2026-12-02, it was decided to update the Remotion packages and not to override `ws`. That changed on 2026-12-07 (the next section).

- `remotion`, `@remotion/bundler`, `@remotion/cli` and `@remotion/renderer` go from 4.0.543 to 4.0.544 together, and the other 26 `@remotion/` packages in the lock file follow. 4.0.544 came out on 2026-11-16, so it was public for 16 days on 2026-12-02 ([development guide](../development.md)). 4.0.545 and later had been public for less than 14 days.
- Remotion 4.0.544 asks for exactly `mediabunny` 1.66.0, so `mediabunny` and its three encoders (`@mediabunny/aac-encoder`, `@mediabunny/flac-encoder`, `@mediabunny/mp3-encoder`) go from 1.64.0 to 1.66.0, which came out on 2026-11-13. They are MPL-2.0, as before. npm would also have moved 16 `@babel/` entries within their ranges. Remotion does not ask for that, so they keep their versions.
- The Remotion License does not change. The lock file now names it (`SEE LICENSE IN LICENSE.md`) for ten `@remotion/` packages that had no license or `Remotion License` there before, and `@remotion/effects` stays `UNLICENSED`. All of them are development dependencies, so the release packages and NOTICE do not change.
- This update does not fix GHSA-37g9-w4hg-h9qr. Every `@remotion/renderer` release up to 4.0.548, and its main branch on 2026-12-02, ask for exactly `ws` 8.21.0. The check of known vulnerabilities kept failing on `ws` until the override of 2026-12-07 (the next section).

## ws 8.23.0 for the guide's animations (2026-12-07)

On 2026-12-07, the decision of 2026-12-02 not to override `ws` changed. Remotion still asked for exactly `ws` 8.21.0 in its latest release, 4.0.548, so waiting for Remotion did not bring the fix for GHSA-37g9-w4hg-h9qr in. Until then, the check of known vulnerabilities failed on main, and on every pull request that changed a lock file or a dependency manifest. `ws` is a development dependency of the project that renders the guide's animations, so the release packages and NOTICE do not change.

- `site/motion/package.json` overrides `ws` to 8.23.0 for `@remotion/renderer`, the one package in `site/motion/package-lock.json` that asks for it. The Remotion packages stay at 4.0.544, and no other package changes.
- 8.23.0 is the first release with the fix. It came out on 2026-11-12, so it was public for 25 days on 2026-12-07 ([development guide](../development.md)). 8.23.1 came out on 2026-11-27 and had been public for less than 14 days.
- 8.23.0 is MIT, the same as 8.21.0. It has no dependencies, and asks for the same optional `bufferutil` and `utf-8-validate` and the same Node.js.
- The override goes once a Remotion release asks for `ws` 8.23.0 or later; `ws` then follows Remotion's updates again. A test fails when that happens (`tests/devtools/test_lockfile_exceptions.py`).

## libpipewire in the AppImage (2026-11-25, #1205)

The AppImage now carries `libpipewire-0.3.so.0`, the PipeWire client library, so that it starts on a system without PipeWire. The launcher uses this copy only when the host has no libpipewire of its own ([AppImage notes](appimage.md#run)). No other package format changes.

- Which file: the one the GUI links on the build host, in `usr/lib/fallback/libpipewire-0.3.so.0/`. In the Linux CI that is the PipeWire 1.6.10 it builds in an isolated prefix (`tools/ci/setup_pipewire.sh`). The build checks that it needs nothing beyond the C library.
- License: MIT. PipeWire's `LICENSE` names two exceptions, the `libspa-alsa` plugin (LGPL) and `libjackserver` (GPL-2). Neither is in the image. The license text is `licenses/appimage/PipeWire-pipewire-COPYING`, listed in `licenses/appimage/NOTICE.md` and shipped in `usr/share/licenses/astarot-appimage/`.
- NOTICE does not list the libraries linuxdeploy copies into the image (GTK, WebKit, GLib and their dependencies), and does not list this one either. Their record is `licenses/appimage/NOTICE.md`.

## The reading analyzer and dictionary (2026-11-16)

Message readings (hiragana and romaji) are analyzed with Sudachi, as in Python. The core uses sudachi.rs as the analyzer and reads the dictionary from `_internal/build/sudachi/system.dic`. The comparison of candidates is in item 3 of the decisions needed in [core integration](core-integration.md).

| Component | How it is included | License | What was checked |
|---|---|---|---|
| sudachi.rs 0.6.11 (crate `sudachi`) | Built into the app. It is not on crates.io, so it is pinned as a git dependency to the commit of tag v0.6.11 on GitHub (`90fd6068`) | Apache-2.0 (Works Applications) | The package folder has no license text, so the repository's `LICENSE` was put in `licenses/rust/sudachi-0.6.11/` (`supplements.json`). There is no NOTICE file. The built-in configuration and character definitions (`resources/`) are under the same license |
| Dependencies of sudachi.rs (`fancy-regex`, `nom`, `yada`, `csv`, `memmap2` and others) | Built into the app | MIT, Apache-2.0, Unlicense/MIT and others | `tools/rust_licenses.py` collected them on both Windows and Linux with no license texts missing |
| SudachiDict 20250825 (full, core, small) | `tools/sudachi_dictionary.py` downloads it from the official distribution (`d2ej7fkh96fzlu.cloudfront.net/sudachidict/`) with a pinned size and SHA-256 and puts it in `_internal/build/sudachi/`. The release packages include full (decided on 2026-11-21, #924) | Apache-2.0. Part of the vocabulary comes from UniDic (BSD-3-Clause, UniDic Consortium) and mecab-unidic-NEologd (Apache-2.0), and the distributed `LEGAL` carries those notices | The distributed `LEGAL` and `LICENSE-2.0.txt` are placed with the dictionary. The dictionary is identical, byte for byte, to SudachiPy's `sudachidict_*` 20250825 |

Licenses of the candidates compared:

- lindera (MIT) and vibrato (MIT or Apache-2.0) have no license issues. They were dropped for reading quality.
- IPADIC (mecab-ipadic 2.7.0) has its own license, which allows redistribution but requires a copyright notice. NAIST-JDIC is BSD-3-Clause. Both were dropped for reading quality.
- UniDic (unidic-mecab 2.1.2, UniDic-cwj 3.1.1) is triple-licensed under BSD, GPL and LGPL, and it can be distributed if BSD is chosen. It was dropped for reading quality.
- lindera's embedded SudachiDict (`lindera-sudachidict`) downloads the dictionary at every build from lindera.dev, which is not the official distributor. Its license is the same as SudachiDict's. It was dropped for reading quality and for the size of the executable (+593 MB).

No candidate was dropped for license reasons.

## shadcn/ui (component design, 2026-11-19)

The policy is now to bring the design, appearance and structure of components closer to the shadcn/ui components (DESIGN.md "Components"). The first to be aligned was the kit, an experiment with settings-screen components (`src-ui/views/kit/`, moved to `packages/segal/` in #1431): the `data-slot` names of the parts, the size and position of the chevron in select fields, the font weight of buttons and the opacity of the disabled state were matched to shadcn/ui. The code was not copied as it is: Tailwind classes were translated into vanilla-extract, and the colors are ASTAROT's tokens. The translated components are also treated as covered by the MIT copyright notice, and `NOTICE.md` carries the notice and the license text. No dependencies were added.

| Item | Details |
|---|---|
| Reference | `apps/v4/registry/new-york-v4/ui/` of [shadcn-ui/ui](https://github.com/shadcn-ui/ui) (commit `968d8cb9dc` on `main`). MIT, Copyright (c) 2023 shadcn |
| Not referenced | shadcn.io. A separate site built on top of shadcn/ui, whose free components have no license name |
| Release packages | The kit is not yet used on any screen, and its sample page (`kit-lab.html`) is not in the build. `NOTICE.md` goes into the release packages as `licenses/VRCT/NOTICE.md` (`tools/app_resources.py`), so even when the screen components are aligned, the notice in this section of `NOTICE.md` is enough |

## JPEG conversion of the Talk AI screen (#388)

The core uses the JPEG feature of `image` 0.25.10 (MIT or Apache-2.0) to convert the screen to JPEG. `tools/rust_licenses.py` collects the license texts of `image` and the crates it depends on for the Windows and Linux packages.

## In-app VOICEVOX (2026-11-30, ADR-019)

VOICEVOX CORE runs in the app's own worker, `astarot-voicevox-worker` (`native/voicevox`, MIT), which goes into the Windows and Linux release packages. `tools/rust_licenses.py` collects the license texts of its Rust dependencies with the app's (8 crates on Linux; all of them are in the app's list too). The rest is downloaded only after consent: the runtime through the runtime setup into `vc_runtimes/voicevox/lib/`, and the voice models through the model catalog. The versions, sizes and SHA-256 are in the table in [model downloads](model-downloads.md#downloading-in-app-voicevox-adr-019).

| Item | Details |
|---|---|
| Source | GitHub releases: `VOICEVOX/voicevox_core` 0.17.1 (2026-10-22), `VOICEVOX/onnxruntime-builder` `voicevox_onnxruntime-1.17.3` (2025-03-29, the latest stable release), `r9y9/open_jtalk` v1.11.1, `VOICEVOX/voicevox_vvm` 0.17.1 (2026-10-31). Each is more than 14 days old. Redirected from `github.com` to `release-assets.githubusercontent.com` |
| C API of `voicevox_core` | MIT (from 0.16; the prebuilt libraries before 0.16 had other terms). Its `LICENSE` is extracted as `voicevox_core-LICENSE`. The 295 crates built into it are all under permissive licenses, none GPL, LGPL or MPL (`cargo metadata --locked` of `crates/voicevox_core_c_api`, Linux x64, read on 2026-11-29) |
| `voicevox_onnxruntime` | "VOICEVOX ONNX Runtime 利用規約" (`TERMS.txt` in the archive, extracted as `voicevox_onnxruntime-TERMS.txt`, with `third-party-notices.html`). Use and redistribution inside an app are allowed. A credit that shows VOICEVOX was used is required. The audio follows each voice library's terms, and anyone the user licenses the audio to is held to items 3 and 4. Decompiling and reverse engineering are forbidden. The build scripts in the repository are MIT |
| Open JTalk dictionary | BSD-3-Clause (NAIST-jdic and the MeCab copy of Open JTalk). Its `COPYING` is extracted as `open_jtalk_dic-COPYING` |
| Voice models (VVM) | "VOICEVOX 音声モデル 利用規約" (`TERMS.txt` of the release) and each character's own terms. `TERMS.txt` of 0.16.1 to 0.17.1 has no entry for 雨晴はう; the character's own terms forbid R18 use and audio that VOICEVOX did not generate directly. The app keeps that character's speech out of the voice conversion (the catalog restriction `no_voice_conversion`). `TERMS.txt` limits the use of seven characters, whose voice models the catalog offers since 2026-12-03 (Issue #1747): individuals may use No.7 (`6.vvm`) and ユーレイちゃん (`20.vvm`) only for non-commercial purposes (`personal_non_commercial`); use of 青山龍星 and もち子さん (`15.vvm`), 後鬼 (`7.vvm`, `16.vvm`) and Voidoll (`17.vvm`) in which a company takes part needs the rights holder's confirmation first (`company_use_needs_permission`); commercial use of ぞん子 (`18.vvm`) needs an inquiry first (`commercial_use_needs_permission`); the use allowed for もち子さん leaves out audio works, voice material and games (`no_audio_works`). The download asks for each kind with a checkbox of its own. None of these characters' own terms forbids voice conversion; those of 後鬼, 青山龍星, もち子さん and Voidoll forbid making new voice models or voice changers from the audio, or training on it. The voice choice also shows the clauses that only the own terms of 後鬼 (no voicing another character) and もち子さん (no use as another character's voice without the credit) have (decision ★4 (b) of PR #1778). The other eighteen talk models hold only characters under the standard terms of `TERMS.txt`, and the catalog offers them too (decision ★1 (a) of PR #1778). Among their characters' own terms, those of ナースロボ＿タイプＴ forbid turning its audio into another voice with an AI voice changer, so the app keeps its speech out of the voice conversion (`no_voice_conversion`); those of 里石ユカ forbid using the voice as another character's voice and ask individuals selling works for well above their cost, and companies, to ask first; an individual earning from videos needs no asking. The voice choice shows both. WhiteCUL's terms were read in a copy of 2025-01-16 on the Internet Archive, as its site shows another page now, and the app links that copy, saying its date; the page of 琴詠ニア could not be read on 2026-12-03 | <!-- writing-exempt: the character's name as its terms write it -->
| Credit | The exact credit of the chosen character below the voice choice, the terms and credits on the consent screens, the attribution in "About ASTAROT" (`AboutVrct.tsx`), and `NOTICE.md`. Near the voice choice, a hint to put the credit in the VRChat profile or a similar place (decision ★4 (a) of 2026-11-29) |
| Not used | VOICEVOX ENGINE and the VOICEVOX editor (LGPL v3 or a separate license): no LGPL obligation arises. The CUDA build of `voicevox_onnxruntime` and NVIDIA's libraries. `DirectML.dll` is the operating system's and is not downloaded |
| Handling | Not in the app's release packages: `voicevox_onnxruntime` and the VVMs are proprietary, and the SignPath Foundation's conditions do not allow proprietary components in a signed package. The distribution check refuses `.vvm` files and VOICEVOX CORE's libraries (`tools/distribution_policy.py`). The Microsoft Store version leaves out in-app VOICEVOX until its handling is decided |
| Updates | When a version changes, check the size, the SHA-256 and the diff of `TERMS.txt` and of the characters' terms, then update the catalog, `NOTICE.md` and this register together (ADR-019, Decision, item 8). The terms pages of the four characters of `0.vvm` were read on 2026-11-29, the others on 2026-12-03 (the page of 青山龍星 was under maintenance that day and was read in its copy of 2026-10-08 on the Internet Archive) |

## Reference data for chat reading's tests (2026-12-02)

The tests of `native/ocr-runtime` now keep part of their reference data in the repository, so that CI runs them as well. Test data is not in the release packages, so the release packages and NOTICE do not change.

- `native/ocr-runtime/tests/data/cv/` holds 180 of the 2,962 cases that `reference/dump_cv_cases.py` of the `v0.5.2` tag recorded. Each case is a random picture, mask, point set or box made from a fixed seed, with what OpenCV 4.10.0.84 (Apache-2.0), pyclipper 1.4.0 (MIT, with Clipper 6.4.2 under the Boost Software License 1.0) and Shapely 2.1.2 (BSD-3-Clause) returned for it. The files hold inputs and results only: no screen capture, no text drawn with a font, no model output and no file of those projects.
- The new tests of the detection and recognition steps (`tests/det.rs`, `tests/rec.rs`, `tests/cv.rs`, `tests/chatbox.rs`) write their small inputs in the code. They compare with what RapidOCR 3.9.2 (Apache-2.0), NumPy 1.26.4 (BSD-3-Clause), python-bidi 0.6.11 (LGPL-3.0-or-later), OpenCV, pyclipper and the chatbox detector of 0.5.2 returned for those inputs. Only the resulting numbers are in the tests.
- The rest of the reference data stays out of the repository, as before: the pictures and reading results of the engine's conformance test, and the chatbox lab's captures, which may not be published (`native/ocr-runtime/README.md`).

## Display order of right-to-left lines in chat reading (2026-12-02)

`native/ocr-runtime/src/rec.rs` now puts right-to-left lines in the display order that RapidOCR 3.9.2 gave them through python-bidi 0.6.11's `bidi.algorithm`, with brackets mirrored. No dependency changes, so the release packages and the component list do not change.

- The reordering applies the rules of the Unicode Bidirectional Algorithm (UAX #9) as they stood before Unicode 6.3, written from the specification. python-bidi (LGPL-3.0-or-later) served only to check the results on random lines; none of its code or files is in the repository.
- The mirror images are the 362 mappings of `BidiMirroring.txt` of Unicode 6.0.0 (© Unicode, Inc., under the Unicode terms of use), which is the version python-bidi's table matches. The source file names that data file and its copyright holder. The bidirectional classes still come from `unicode-bidi` 0.3.18, which carries Unicode data tables of its own under MIT or Apache-2.0. `NOTICE.md` does not change.

## Talk AI's local model and server (2026-12-03, #388)

Talk AI's local family connects to a vLLM-Omni server that the user sets up, and its card recommends Qwen3-Omni with at least 24 GB of GPU memory, or 32 GB to run smoothly (ADR-018). The app neither bundles nor downloads the server or the model, so the release packages, `NOTICE.md` and the component list do not change. The licenses were read on Hugging Face and GitHub on 2026-12-03. No weights were downloaded; the sizes are the totals that the Hugging Face API returned.

| Item | Details |
|---|---|
| Qwen3-Omni | [Qwen/Qwen3-Omni-30B-A3B-Instruct](https://huggingface.co/Qwen/Qwen3-Omni-30B-A3B-Instruct/tree/26291f793822fb6be9555850f06dfe95f2d7e695) @ `26291f793822fb6be9555850f06dfe95f2d7e695`, 16-bit safetensors in 15 parts, 70,530,595,574 bytes in all. It takes text, images, audio and video. Of the three published variants, only Instruct has the talker that answers by voice; Thinking (`2f443cfc4c54b14a815c0e2bb9a9d6cbcd9a748b`) and Captioner (`a2bd106cbf527db5676e79662674da22b0545ec0`) answer in text only |
| License of Qwen3-Omni | Apache-2.0. The model cards of all three variants say `license: other` with `license_name: apache-2.0` in their metadata, and none of the three repositories holds a license text or a license section. The publisher's GitHub repository [QwenLM/Qwen3-Omni](https://github.com/QwenLM/Qwen3-Omni/blob/e4235853125589c789f06a2dd83e9f4126df5e9d/LICENSE) holds the full Apache-2.0 text with "Copyright 2025 Alibaba Cloud" (SHA-256 `8d5eb5f806d01e8f5ea2c5a52f7d68ebc54b196b1cfbe1cd5dfa4b94e482a9c6`). Hugging Face's license filter lists the models under "other", not under Apache-2.0 |
| Conditions for redistributing Qwen3-Omni | Apache-2.0 allows redistribution and commercial use, and it puts no use restrictions on the people who use the model. A redistributor gives a copy of the license (from the GitHub repository, because the model repositories have none), marks modified files as modified (a quantized conversion counts as modified), keeps the notices of a `NOTICE` file (there is none) and does not use the Qwen name as a trademark |
| MiniCPM-o 4.5 | [openbmb/MiniCPM-o-4_5](https://huggingface.co/openbmb/MiniCPM-o-4_5/tree/fb09628e98b1f55d8d5b863e0eccfcdd11bff499) @ `fb09628e98b1f55d8d5b863e0eccfcdd11bff499`, 20,048,635,820 bytes in all. Its card says that the weights and the code are under Apache-2.0 (section "Model License"), and its metadata says `apache-2.0`. The repository has no license file. Earlier MiniCPM models had a model license of their own, so a later version needs its license read again. #388 keeps it only as a record of a full-duplex candidate: it is not in the catalog, because its voice conversation is in English and Chinese only |
| vLLM-Omni | [vllm-project/vllm-omni](https://github.com/vllm-project/vllm-omni) v0.34.0 (commit `06a28821a7f72bdb436c3df656b10f67fded0846`, 2026-11-21), Apache-2.0. A Python server that the user installs with its own dependencies (vLLM, PyTorch and the GPU's libraries). The app only speaks to its `/v1/realtime` over a WebSocket |
| Handling | Neither the model nor the server is bundled or downloaded: the model is about 70 GB in 16 bits, and the server needs a Python runtime (ADR-018). The card names the recommended model and the GPU memory, and the user gets both from their providers. Apache-2.0 puts no condition on recommending the model. If the project ever publishes a conversion of Qwen3-Omni, the conditions above apply. Moshi and Shizuku-Duplex, the voice-only candidates of #388, are not in the catalog (decision 7 of PR #969), and their licenses were not read again |

## The AI's avatar on the screen (2026-12-04, #977)

The avatar's window draws a VRM file the user chooses with three.js and pixiv's three-vrm. Both are bundled into the window's own page (`avatar-overlay.html`), so they are in the release packages; NOTICE says so.

- npm dependencies: `three` 0.187.0 (MIT) and `@pixiv/three-vrm` 3.5.5 with its packages `@pixiv/three-vrm-core`, `-springbone`, `-materials-mtoon`, `-materials-v0compat`, `-materials-hdr-emissive-multiplier`, `-node-constraint` and the `@pixiv/types-*` type packages (all MIT). 0.187.0 came out on 2026-10-30 and 3.5.5 on 2026-07-09, so both were public for more than 14 days on 2026-12-04 ([development guide](../development.md)); three-vrm 3.6.0 (2026-11-24) and 3.6.1 (2026-12-01) were not.
- npm development dependency: `@types/three` 0.187.0 (MIT), with its type-only dependencies `@tweenjs/tween.js`, `@types/stats.js`, `@types/webxr`, `fflate`, `meshoptimizer` (MIT) and `@dimforge/rapier3d-compat` (Apache-2.0). None of them is bundled.
- No VRM model is bundled or downloaded. The user's file is read on the PC by the window only. A default model is left until one with clear rights is ready (#977).
- Live2D (Cubism SDK) is not used. Its conditions are listed in the PR of #977 for the decision on whether to support it.

## Bundled Noto Sans JP font (2026-12-06, ADR-020)

To give the CPUI desktop interface and caption overlay a consistent Japanese typeface on Windows and Linux without embedding a font inside executables, the variable font Noto Sans JP (`fonts/NotoSansJP[wght].ttf`) is kept unmodified in `fonts/` alongside its license texts in `licenses/noto-sans-jp/`. Until the CPUI switch, default Tauri release packages (`ASTAROT.zip`, the NSIS installer, Linux `tar.gz` and AppImage) do **not** include this 9.15 MiB font or its notices; staging is opt-in behind `--include-cpui-fonts` (or `ASTAROT_INCLUDE_CPUI_FONTS=1`). When the font is not bundled, CPUI falls back to OS Japanese fonts (`FontStrategy::OsJapanese`). The CPUI executable (`astarot-app`) itself remains disconnected from release packaging per ADR-020 D5.

| Item | Details |
|---|---|
| Typeface | [Noto Sans JP](https://github.com/google/fonts/blob/66a36c8c94b1a5d992ee4e7f392fccfe4945767c/ofl/notosansjp/NotoSansJP%5Bwght%5D.ttf) (variable font, `wght` axis 100–900; upstream [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk) tag `Sans2.004`, commit `523d033d6cb47f4a80c58a35753646f5c3608a78`). SIL Open Font License 1.1, Copyright 2014-2021 Adobe (`http://www.adobe.com/`), with Reserved Font Name `'Source'` |
| File | `fonts/NotoSansJP[wght].ttf` (Version `2.004-H2`, 9,589,900 bytes / 9.15 MiB, SHA-256 `c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f`), unmodified |
| License texts | `licenses/noto-sans-jp/OFL.txt` (unmodified from Google Fonts commit `66a36c8c94b1a5d992ee4e7f392fccfe4945767c`) and `licenses/noto-sans-jp/NOTICE.md` |
| Packaged paths | Omitted from default Tauri releases. When `--include-cpui-fonts` (or `ASTAROT_INCLUDE_CPUI_FONTS=1`) is enabled, staged by `tools/app_resources.py` into `_internal/fonts/NotoSansJP[wght].ttf`, `_internal/licenses/noto-sans-jp/OFL.txt` and `_internal/licenses/noto-sans-jp/NOTICE.md` for Windows (ZIP and NSIS installer) and Linux (`tar.gz` and AppImage under `usr/lib/astarot/_internal/`), and verified by `tools/app_resources.py` and `tools/linux_package.py` (`CPUI_FONT_RUNTIME`) |
| Conditions | Under SIL OFL 1.1, the font file may be bundled and redistributed with software as long as it is not sold by itself, remains accompanied by its copyright notice and full `OFL.txt`, and is kept unmodified so the Reserved Font Name `'Source'` is preserved |

## The CPUI app in the release packages (2026-12-11, 0.9.0-beta.1)

From 0.9.0-beta.1 the release packages carry the CPUI app (`native/app`, the Cargo package `astarot-app`) as `astarot` (`astarot.exe` on Windows) in place of the Tauri app. The maintainers decided on 2026-12-11 to ship the beta with the CPUI app only. What changed for licenses:

- `tools/rust_licenses.py` lists `astarot-app` in `SHIPPED`, built with `--features pipewire` as `tools/build_linux.py` builds it. The Tauri app (`astarot`) stays in the list while `tools/build_linux.py --app tauri` can still build it, so a package carries the texts of both apps' crates. With the lock file of main `a17c96b4f` (2026-12-11), the list has 567 crates for Linux and 440 for Windows. `astarot-app` uses 366 and 272 of them. 81 crates on Linux and 36 on Windows come from outside the repository and are used by `astarot-app` alone (87 and 42 with the repository's own crates).
- Nine of those crates publish no license text in their package: the six AccessKit crates, `drm-fourcc`, `fluent-langneg` and `intl_pluralrules`. Their texts come from the repository at the commit each package was published from, recorded in `licenses/rust/supplements.json`. `drm-fourcc` is the exception: its repository had no license file at that commit, so its MIT text comes from the later commit that added one, and the record says so. AccessKit's folders also hold `LICENSE.chromium`, Chromium's BSD-style license for the parts derived from Chromium, and its `AUTHORS` list.
- The crates that only the CPUI app uses are under MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, Zlib and Unicode-3.0, alone or as choices. `self_cell` offers Apache-2.0 OR GPL-2.0-only and is used under Apache-2.0. The MPL-2.0 crates of the 2026-11-15 section are used only by the Tauri app.
- The Noto Sans JP font of the 2026-12-06 section is now bundled. The Windows build (`tools/build_windows.py`) and the Linux candidate build (`build-linux.yml`) pass `--include-cpui-fonts`, so `ASTAROT.zip`, the Linux `tar.gz`, the AppImage, the deb and the rpm carry `_internal/fonts/NotoSansJP[wght].ttf` and `_internal/licenses/noto-sans-jp/`. The NSIS installer downloads `ASTAROT.zip` and does not hold the font itself.
- `tools/nsis_installer.py` builds the Windows installer with NSIS 3.13 and `nsis_tauri_utils` 0.5.3, the versions that the Tauri CLI 2.12.6 in `package.json` downloads, pinned by size and SHA-256 in `tools/nsis/nsis-tools.json`. NSIS is under the zlib/libpng license. Its LZMA module, whose decompressor is in the setup executable and in the uninstaller, is under the Common Public License 1.0 with its authors' exception for linked code. `nsis_tauri_utils` is under MIT OR Apache-2.0. The installers that the Tauri CLI built up to 0.8.x held the same parts, and NOTICE named none of them until this change. NOTICE now offers the NSIS source on request, as the Common Public License asks of object code.
- The CPUI AppImage is built without linuxdeploy's GTK plugin and carries no GTK, WebKitGTK or GLib library. Besides the app's own `_internal`, the only library in it is the libpipewire fallback of the 2026-11-25 section (checked in the AppImage built locally on 2026-12-11). `licenses/appimage/NOTICE.md` says so.

## 2026-12-13 Segal for CPUI

The native app takes [segal-cpui](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f) from the Git revision in `Cargo.toml` and `Cargo.lock`. Its MIT license retains the original notices. The crate uses the same CPUI 0.2.0 as the app. The font stays in ASTAROT.

On 2026-12-15 ASTAROT copied that revision's source, test data and MIT license into `native/segal-cpui`. Its manifest inherits the workspace license and CPUI dependency. The license collector includes Segal's own license even though Cargo now resolves it by path. CPUI, cpui-icons and cpui-render 0.3.0 retain Apache-2.0.

## Rust licenses by app (2026-12-13)

`tools/rust_licenses.py` collects the license texts for the app the package carries and for both workers. The default is CPUI. When building the older Tauri app, `tools/build_linux.py --app tauri` and `tools/build.bat --tauri` pass `--app tauri` to the collector. This replaces the combined list described above. A missing license text still stops the build.

## TRIMASEL conversion client (2026-12-13)

The CPUI app uses `trimasel-conversion` and `trimasel-platform` on both platforms. On Windows it also uses `trimasel-mozc`. All three crates come from [TRIMASEL at 30fe6db](https://github.com/kein5/trimasel/tree/30fe6dbd95ee07f95f4dd1d0ffc88baac6366774) (MIT). The Rust license list takes the MIT text from the workspace root and the BSD-3-Clause notice for the generated Mozc bindings from `crates/trimasel-mozc/proto/LICENSE`. The copies and their sources are in `licenses/rust/`. The client includes no Mozkey server, dictionary or Zenz model.

## Desktop UI dependencies removed (2026-12-14)

PR #2220 removed the Tauri and React desktop UI, including the avatar window that used three.js and @pixiv/three-vrm. Its Playwright and Storybook projects also went away. The older entries about those dependencies and build commands document previous packages. CPUI credits VOICEVOX in `native/ui/src/about_page.rs`.

## CPUI desktop avatar (2026-12-15)

The desktop executable renders a local VRM in a child process with Bevy 0.20.0, bevy_vrm 0.5.0 and bevy_shader_mtoon 0.5.0 (MIT or Apache-2.0). It ships no model. The [license register](../../licenses/rust/supplements.json) records the upstream sources for crates whose packages omit the texts. For constgebra 0.1.4 we chose Apache-2.0 from the two licenses in its manifest. [NOTICE](../../NOTICE.md) includes the Zlib notice from the source of bevy_mikktspace 1.0.0.

---

# 配布境界と原典（日本語版）

2026-10-27に提供されたevidence mapと以下の一次資料を参照。
この冒頭表は初期調査時点の記録。後日、ユーザー承認済みの開発用モデル取得とSeed外部worker実装を行った。配布許可とは区別し、各PoC報告と下記追記を参照。

2026-10-31に`v0.1.0-beta.1`（プレリリース）を公開した。Linux配布物（tar.gz・AppImage）には固定speech.cpp 0.10.0の実行ファイルと通知を同梱した。Windows版にはこの時点で同梱していない（2026-11-07に同梱を追加。下記参照）。配布物のLGPL/GPL部品は[NOTICE](../../NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds)に記載。以下の各節は日付ごとの記録で、「未公開」「次工程」などはその時点の状態を表す。

| 対象 | 確認した根拠 | 今回の扱い |
|---|---|---|
| VRCTコード | [LICENSE](../../LICENSE), [NOTICE](../../NOTICE.md) | MIT帰属を維持 |
| upstream OCR検出重み | [モデルライセンス](https://github.com/kein5/astarot/blob/250cec9681752c2f897d9a15a38e647c38561842/src-python/models/ocr/onnx/LICENSE.txt) | fork成果物から除外。0.2.0でリポジトリからも削除（0.1.0までのコミットには残る） |
| speech.cpp | [検証済みv0.18.1のMIT](https://github.com/nyosegawa/speech.cpp/blob/v0.18.1/LICENSE) | 2026-10-29承認後、固定CPU/Vulkan実行ファイルと依存通知の配布部品を作成・検証。Linux配布物に同梱し、0.1.0-beta.1で公開。2026-11-15に0.11.0、2026-11-22に0.11.2へ、2026-12-03に0.11.4へ、2026-12-09に0.15.0へ、2026-12-11に0.16.0へ、2026-12-14に0.18.0へ、2026-12-15に0.18.1へ更新。下記追記参照 |
| Irodori-TTS v4.1 Small MF | [モデルカード](https://huggingface.co/Aratako/Irodori-TTS-v4.1-Small-MF) | 日本語のみ。MIT表示に加え、声の本人の明示同意・なりすまし/誤情報禁止の記載を確認。ユーザー管理のvoiceだけ利用 |
| Irodori-TTS Large | [モデル説明](https://github.com/nyosegawa/speech.cpp/blob/main/docs/models/irodori-tts.md) | Smallと条件を混同しない。今回は同梱・検証なし |
| Qwen3-TTS | [モデル説明](https://github.com/nyosegawa/speech.cpp/tree/main/docs/models) | ユーザーが選んだ重みの条件・hashを実機導入時に記録。モデル取得なし |
| Seed-VC Realtime | [GPL-3.0](https://github.com/jiaheguo521/seed-vc-realtime/blob/main/LICENSE) | 開発用外部workerを統合。`integrations/seed_vc`の派生コードはGPL-3.0-only表示。承認済みモデルでPoC実施、最終配布条件と対応ソースの整理は未完了 |
| Beatrice | [v1.1 JVS版条件](https://github.com/w-okada/voice-changer/blob/master/server/voice_changer/Beatrice/README.md) | 商用利用禁止・再配布時許諾の記載。これをv2全モデルへ一般化しない。版/モデル別条件はP2ゲート |

0.9.0からRustのCPUI版を配布します。#2220でデスクトップ版からTauriのWebViewとReactの同梱物を外しました。以下の日付付きの記録は各確認時点のものです。
配布物の検査では`chatbox_yolox_tiny.onnx`などのOCRの重みを除外します。
モデル不在時、既存のOCRチャット吹き出し検出は利用不可（他の音声・翻訳機能は独立）。
`tools/check_voice_distribution.py` は配布物のパスを受け取り、禁止モデルを見つけると失敗する。
2026-11-23 から、OCR の重みに限らず、モデルの形式のファイル（`.onnx`、`.pth`、`.gguf`、`.safetensors`、`.bin`、`.index` など。圧縮した `.onnx.zst` も含む）は、名前や置き場所にかかわらず拒否する（`tools/distribution_policy.py` の `MODEL_EXTENSIONS`）。どのモデルも同意を得てからデータのフォルダーに取得するので、配布物には入らない。同梱を認めるモデルがあれば、同じファイルの `ALLOWED_MODELS` に配布物の中の完全なパスを書き、値にライセンスと理由（`MIT; shipped for #000`）を書いて、コードオーナーが確かめる。ライセンスが同梱を許すものかは、`tests/voice/test_model_distribution.py` が確かめる。今は 1 つもない。

Forkの製品名/publisher/更新配布先はP5の未完了ゲート。現行公式リリース用workflowを
forkの公開に使える状態とは主張しない。この作業ではタグ・push・公開を行わない。
ライセンス台帳は同梱許可を与えるものではない。追加モデルは個別に確認する。

## 2026-10-29 fork配布境界の追加検証

冒頭の「P5未完了」記述のうちfork identity/公開先分離は今回実装。
CPU/CUDA specのOCR/rapidocr全体収集を廃止し、
OCR重みを展開済みdatas/binariesのsource/destination両方で除外する。
元LICENSE/NOTICE、OCRモデル通知を明示収集。ZIP/NSIS検査は失敗時に配布処理を止める。
Windows最終実物、Linux製品package、全同梱依存の最終ライセンス監査は未完了。
モデル取得承認を再配布承認へ読み替えない。speech.cpp GUI管理はP5-Bで実装済み、未公開。

## Windowsインストーラーの通知とzeroconfの版（2026-11-06）

NScurlと依存部品の通知7点は、`distribution/nsis/licenses/nscurl/`の原文を保持し、
NSISインストーラー内の`$PLUGINSDIR/licenses/nscurl/`へ同梱する。
アプリ本体の取得に失敗した場合も、setup.exeを7-Zipで展開して読める。
WindowsのZIP（`VRCT-VOX.zip`。0.5まではCUDA版のZIPも）にも`_internal/licenses/nscurl/`として収集し、
[NOTICE](../../NOTICE.md#windows-installer-download-component)に場所を記載する。
最終NSIS成果物の検査では、この7点のいずれかが欠けていれば失敗する。
Windows実物の展開結果と、同梱DLLの版に対応する通知一式かどうかの確認は別途必要。

zeroconfのNOTICEは、`uv.lock`に固定された0.152.0と、そのソース配布物のURLへ訂正した。
各specの`.py`収集設定は維持する。凍結後のファイル構成の確認や、配布条件全体の監査を
完了したという意味ではない。

配布物の検査では、ZIPとtar内のZIPを拡張子や先頭の署名だけでなく末尾の情報でも識別する。
ネストしたZIPは1個128 MiBまで、ZIP・tarそれぞれの検査全体は展開後16 GiB・10万エントリーまで、
ZIPの入れ子は4段までとし、上限を超えた場合は検査失敗とする。
OCRのディレクトリー情報は入れ子の中でも引き継ぎ、ホスト上の作業ディレクトリー名は判定に使わない。

## Managed route追加分（2026-10-27）

制御helper `native/voice-gate/main.c` はMITの新規コード。system `libpipewire-0.3` に動的リンクし、
音声推論コード・モデル・独自音声daemonを同梱しない。
PipeWireの [COPYING](https://github.com/PipeWire/pipewire/blob/master/COPYING) と
[公開header](https://github.com/PipeWire/pipewire/blob/master/src/pipewire/pipewire.h) のMIT表示を確認。
今回はソースcheckoutとsystemライブラリでの検証で、helperのバイナリ配布は未整備。
バイナリ配布時はPipeWire/SPA header由来のコードを含め、利用版の著作権・許諾表示を同梱する。
VCモデルの採用条件はこの追加によって変わらない。

## Realtime ASR用resampler（2026-10-28）

`soxr==1.1.0`を明示依存に追加。Python wrapper固定commit
`91479780e687fa994daabcff074e5960dc0bd4e2`、同梱modified libsoxr固定commit
`a66f3eeeeb62a32403ff143b756eed92b1ec6b62`。双方LGPL-2.1-or-later。
PFFFTは付属BSD系noticeを保持する。PyAV/FFmpegをこの変換処理に追加利用しない。

Python3.11実wheelのsha256:

- Linux x64 manylinux2.27/2.28: `3da87e3ffa3e41823d873b051c7ecb2acebd8d1b6b46b752f5facf10a0d84ab9`。
- Windows x64: `ae30c48ac795378cf23ba3c7c640b8ff794af714ac388b9fd6b31a40b39e6e86`。

Linux固定wheelはuvでhash照合して導入。両wheelに`COPYING.LGPL`、`LICENSE.txt`、
`LICENSE-libsoxr.txt`、`LICENSE-PFFFT.txt`が実在することを調査で確認した。
Windowsはartifact検査のみ、実行試験ではない。numpy1.26.4との実行はLinuxで確認。

[固定LICENSE](https://github.com/dofuuz/python-soxr/blob/91479780e687fa994daabcff074e5960dc0bd4e2/LICENSE.txt)、
[固定build](https://github.com/dofuuz/python-soxr/blob/91479780e687fa994daabcff074e5960dc0bd4e2/CMakeLists.txt)、
[PyPI固定配布](https://pypi.org/project/soxr/1.1.0/)。native libsoxrは拡張へ静的組込み。
2026-10-31（0.1.0前）: 配布物のLGPL/GPL部品を[NOTICE](../../NOTICE.md#lgpl-and-gpl-components-in-vrct-vox-builds)に列挙し、
対応ソースの入手先、差し替え方法、3年間のソース提供の申し出を記載した。libsoxrは拡張モジュール（別ファイル）として差し替え可能。
LGPLの純Pythonパッケージ`zeroconf`はPYZへ入れず`.py`のまま同梱する。PyAVの公式wheelは12〜18系のLinux/Windowsいずれも
GPLのx264/x265を同梱していたため配布せず、`packaging/pyinstaller-stubs/av`の代用モジュールを使う（0.5.0でPyInstallerの工程と一緒に削除。配布ポリシーの拒否は残す）
（faster-whisperはnumpy配列の入力ではデコードしない）。配布ポリシーがPyAVのネイティブライブラリとx264/x265を拒否する。
nanobind（BSD-3-Clause）の実ビルド版の特定は未了。

## RVC同梱ワーカー（2026-11-15、#275 Phase 3）

RVCの変換は、本家の推論を再実装した`native/rvc-runtime`（MIT、本家コードの複写・翻案なし）を
`astarot-rvc-worker`としてWindowsとLinuxの配布物に同梱して行う。これにより、下の「RVC追加分」以降に書いた
外部のPython実行環境（PyTorch、本家エンジン、`praat-parselmouth`などの依存）と、本家由来のMITコード
（`integrations/rvc/blocks.py`、`loader.py`、`LICENSE.upstream`）は使わなくなり、リポジトリと配布物から削除した。

ワーカーはONNX Runtimeを自分では持たず、実行時に読み込む。ONNX Runtime、CUDAとcuDNNのライブラリ、
基礎モデルは配布物に含めず、利用者の同意を得てから提供元から直接取得する（版・サイズ・SHA-256を
Rustの中核が使う`native/voice-conversion/src/runtime.rs`に固定する。0.4までの`src-python/models/voice_conversion/runtime_setup.py`は
ONNX RuntimeをGitHubから取得していたときの値のまま残す）。

| 取得物 | 取得元 | ライセンス |
|---|---|---|
| ONNX Runtime 1.31.0（NVIDIAのドライバーがあるPCはCUDA 13版、ないPCはCPU版） | NuGetのMicrosoft公式パッケージ（CPU版は`Microsoft.ML.OnnxRuntime`、CUDA 13版は`Microsoft.ML.OnnxRuntime.Gpu.Windows`と`Microsoft.ML.OnnxRuntime.Gpu.Linux`）。2026-11-18まではGitHubのMicrosoft公式リリース | MIT |
| CUDA runtime、cuBLAS、cuRAND、NVRTC（CUDA 13.4 Update 1）、cuDNN 9.26（GPU用だけ） | PyPIのNVIDIA公式wheel（`nvidia-cuda-runtime`、`nvidia-cublas`、`nvidia-curand`、`nvidia-cuda-nvrtc`、`nvidia-cudnn-cu13`）から必要なファイルだけ | NVIDIAのCUDA EULA、cuDNN SLA |
| HuBERT（`hubert_base`の`config.json`と`pytorch_model.bin`）、`rmvpe.onnx` | Hugging Faceの`lj1995/VoiceConversionWebUI`（以前と同じ固定revision） | モデルカードの表示はMIT（本文は空）。HuBERT/ContentVecの上流条件は未確認のまま（同梱しないので取得の形を保つ）。2026-11-15に確認した（下の「#322」の節） |

`rmvpe.onnx`はこの取得で新しく加わったファイルで、同じrevisionの`rmvpe.pt`の代わり。2026-11-15の追加の判断で、
CUDA 12（PyTorch実行環境と同じ12.8系）からCUDA 13へ移し（ドライバー580以降が必要）、NVIDIAのドライバーがないPC向けに
CPU版の実行環境を加えた。CPU版にはNVIDIAのファイルを含まない。新しい実行環境の取得が終わると、同じフォルダーにある
以前のPyTorch実行環境のファイル（venv、python、engine、固定の`rmvpe.pt`など）をアプリが削除する（`remove_earlier_rvc`）。HuBERTはONNXに
変換した物を配らず、取得した`pytorch_model.bin`からワーカーが読み込み時にグラフを組み立てる。

GitHubの`microsoft/onnxruntime`がリポジトリもリリースの資産も404を返すようになったので、2026-11-18にONNX Runtimeの
取得元をGitHubのリリースからNuGetのパッケージに移した。版は1.31.0のままで、ライセンス（MIT）も変わらない。
CPU版のパッケージに入っているライブラリは、GitHubのアーカイブのものとバイト単位で同じ。CUDA 13版のパッケージの
CUDAプロバイダも、GitHubの`gpu_cuda13`版と同じくcuBLAS 13とcudart 13にリンクしていて、固定したNVIDIAのwheelと合う。
同意画面のライセンスのリンクはNuGetのパッケージのLicenseのページにした。GitHubから準備した実行環境は、`lib/`の
ファイルが同じ名前なので導入済みのまま使える（`runtime.rs`の`OrtSource`）。DirectML版はNuGetに1.31.0がない
（最新は1.24.4）が、RVCの取得はDirectML版を使っていない。RVCのワーカーはDirectMLで変換するときに、ローカル翻訳と
共用のDirectML版（下の節）を自分のプロセスに読み込む。新しく取得するものはない。

ワーカーのRust依存（`ort`、`ort-sys`、`libloading`、`prost`、`rustfft`、`serde_json`、`thiserror`、`hound`など）は
MIT、Apache-2.0、ISCなどの許容型ライセンス。配布物へのライセンス文書の同梱方法は、Tauri本体のRust依存と同じく
未整理（残課題）。→ 下の「#322」の節で整備した。

### ローカル翻訳のGPU用のONNX Runtime（2026-11-19、core-integrationの判断2 (c)）

配布物にはONNX RuntimeのCPU版だけを入れる。ローカル翻訳をGPUで動かすためのONNX Runtimeは配布物に含めず、
上の実行環境と同じ仕組みで、利用者の同意を得てから提供元から取得する（`runtime.rs`の`onnx_cuda_runtime`と
`onnx_directml_runtime`。保存先は設定フォルダーの`vc_runtimes/onnxruntime-cuda`と`vc_runtimes/onnxruntime-directml`）。
アプリは、翻訳の処理デバイスにその版が選ばれているときだけ、起動時に同梱のCPU版の代わりに読み込む。チャット読み取りも
同じライブラリを使う。RVCのワーカーも、DirectMLで変換するときはDirectML版を使う（`native/rvc-runtime/README.md`）。

| 取得物 | 取得元 | ライセンス |
|---|---|---|
| CUDA版（NVIDIAのドライバーがあるとき）: ONNX Runtime 1.31.0（CUDA 13版）と、上の表と同じCUDAとcuDNNのライブラリ | RVCのGPU用と同じNuGetのパッケージとPyPIのwheel（同じ版・SHA-256）。基礎モデルは含まない | MIT、NVIDIAのCUDA EULA、cuDNN SLA |
| DirectML版（Windowsだけ）: ONNX Runtime 1.24.4（DirectML版）の`onnxruntime.dll`と`onnxruntime_providers_shared.dll`、DirectML 1.15.4の`DirectML.dll` | NuGetのMicrosoft公式パッケージ`Microsoft.ML.OnnxRuntime.DirectML` 1.24.4と`Microsoft.AI.DirectML` 1.15.4 | ONNX RuntimeはMIT。DirectMLはMicrosoft Software License Terms（DirectML） |

DirectMLのライセンス（2026-11-19にNuGetのLicenseのページで確認）は、アプリやサービスに入れて配布することを認め、
使えるのはWindowsとXboxだけとしている。2aに、ソフトウェアが利用者と使い方の情報を集めてMicrosoftに送ることがある、
という定めがある。オプトアウトできるのは一部だけとしている。取得の確認の画面にこのことを書いた。DirectML版を同梱しないので、
配布物の義務は生じない。ONNX RuntimeのDirectML版は1.24.4が最後（DirectMLは保守のみ）で、CPU版とCUDA版の1.31.0より古い。

CUDA版は#288の受け入れ条件（配布物にCUDAのライブラリを入れない）に合わせて同梱しない。RVCのGPU用の実行環境を
準備済みなら、同じファイルなので取得し直さずにそれを使う（`cuda_libraries`）。

## アプリ内の更新（2026-11-15、#330）

Tauri本体に`tauri-plugin-updater` 2.14.1を加えた。Windows（x86_64-pc-windows-msvc）とLinux（x86_64-unknown-linux-gnu）のビルドに
新しく入るRustクレートと、その`Cargo.toml`のライセンスは次のとおり（`cargo tree -e normal --target …`で確認）。

| ライセンス | クレート |
|---|---|
| Apache-2.0 OR MIT（いずれか） | `tauri-plugin-updater`、`rustls`、`rustls-pki-types`、`rustls-platform-verifier`、`rustls-native-certs`、`hyper-rustls`、`tokio-rustls`、`getrandom`、`zeroize`、`zeroize_derive`、`openssl-probe`、`filetime`、`tar`、`xattr`、`typed-path`、`windows-registry`、`constant_time_eq`（CC0-1.0／MIT-0／Apache-2.0） |
| MIT | `minisign-verify`、`zip` |
| ISC | `rustls-webpki`、`untrusted` |
| Apache-2.0 AND ISC | `ring` |
| BSD-3-Clause | `subtle` |

`webpki-root-certs`（CDLA-Permissive-2.0）はロックファイルに載るが、WindowsとLinuxのビルドには入らない。
同梱するのはプログラムだけで、証明書のデータやモデルは加えていない。配布物へのライセンス文書の同梱方法は、
Tauri本体の他のRust依存と同じく未整理（残課題）。→ 下の「#322」の節で整備した。
2026-11-16時点では、#344で`webpki-roots`の証明書データがTauri本体に入った（下の「#344」の節）。

## Rust依存のライセンス文と基礎モデルの記録（2026-11-15、#322）

### Rust依存のライセンス文

配布物に入るRust製の実行ファイルは、Tauri本体の`vrct-vox`とRVCワーカーの`astarot-rvc-worker`の2つ。
`native/`の他のクレートは2026-11-15のdevelopではまだどの実行ファイルにも組み込んでいない
（`asr-capture`など`main.c`だけのものはC）。→ #344で`native/core`などが`vrct-vox`に入った（下の「#344」の節）。

`tools/rust_licenses.py`がパッケージを作るときに2つの実行ファイルの依存をロックファイルから求める。
対象の環境（`x86_64-pc-windows-msvc`、`x86_64-unknown-linux-gnu`）で`cargo metadata --filter-platform`を使い、
通常の依存をたどる。手続きマクロは含め、ビルドスクリプトだけの依存と開発用の依存は含めない。
各クレートの公開パッケージの先頭にあるLICENSE・COPYING・NOTICEなどの文書を
`_internal/licenses/rust/<クレート>-<版>/`に写し、一覧を`README.md`と`crates.json`に書く。
写した文書と一覧は、WindowsではPyInstallerのデータとして（`bat/build.bat`、`bat/build_cuda.bat`、`tools/windows_voice_resources.py`）、
Linuxではリソースとして（`tools/build_linux.py`）、どちらもPyInstallerの`_internal`に入る。
→ 0.5.0からはPyInstallerを使わず、`tools/app_resources.py`が同じ`_internal/licenses/rust/`へ写す（下の「Pythonの同梱の終了」の節）。
どちらの検査も`crates.json`がないと失敗する。リポジトリ内のクレート（パス依存）はASTAROT自身のコードで、
`LICENSE`に従うので文書を写さない。

2026-11-15のロックファイルでは、Windowsが313クレート、Linuxが385クレート（リポジトリ内のクレートを含む）。
ライセンスはMIT、Apache-2.0、BSD、ISC、Zlib、Unicode-3.0、CC0-1.0、Unlicenseなどの許容型と、
MPL-2.0の数件（`cssparser`、`cssparser-macros`、`dtoa-short`、`option-ext`、`selectors`、Windowsだけ`dwrote`）。
GPLとLGPLのクレートはない。MPL-2.0のクレートは改変していない。ソースはcrates.ioの同じ版にあり、
そのことを一覧とNOTICEに書いた。

公開パッケージにライセンス文がないクレートが11件あった。上流の対応するコミットの文書か、ライセンスの公式の本文で補い、
出典を`licenses/rust/supplements.json`に記録した（文書は同じフォルダー）。
`pathfinder_geometry` 0.5.1は、パッケージが指すコミットが上流にないので、同じプロジェクトの文書を使った。
`dwrote`と`selectors`は上流にライセンス文のファイルがなく、ソースの各ファイルにMPL-2.0の表示があるので、
Mozillaが公開しているMPL-2.0の本文を使った。補いのないクレートでライセンス文がないものが加わると、ツールが失敗してビルドが止まる。
一覧に載るのはライセンスの表示で、各条件を満たしたことの監査の代わりではない。

### 1つのCargoのワークスペースからの一覧（2026-11-29、#1353）

#1353 から、Tauriのアプリとnativeのクレートは、ルートに `Cargo.lock` を1つ持つ1つのCargoのワークスペースになり、ツールはそのロックファイルを読む。
ワークスペースでは、`cargo metadata` はすべてのメンバーのフィーチャーをまとめて有効にする。開発用の依存が有効にするフィーチャーも、ワークスペースの前と同じく数える。そのため、`cargo metadata` のグラフは、どちらの実行ファイルもコンパイルしないクレートにまで届いていた。
ツールは、各実行ファイルについて `cargo tree --edges normal` が挙げるクレートだけを残すようになった。`cargo tree` は、ビルドと同じく、その実行ファイルのパッケージだけのフィーチャーで解く。
ワークスペースの前に同じ版から作った一覧と比べると（2026-11-29）、Windowsの `astarot` は399から380、Linuxの `astarot` は478から460、`astarot-rvc-worker` はどちらも40から33になった。
増えたクレートはない。一覧から外れたクレート（`chrono`、`ndarray`、`zlib-rs` など）は、どれもワークスペースの前から、その実行ファイルの `cargo tree` に出ていなかった。

### RVCの基礎モデル

承認記録の[rvc-base-artifacts.proposal.json](../records/rvc-base-artifacts.proposal.json)を今の取得に合わせた。
`files`は今アプリが取得する3つ（`hubert_base/config.json`、`hubert_base/pytorch_model.bin`、`rmvpe.onnx`）、
`earlier_files`は以前のPyTorch実行環境が取得し、今は削除のためだけに見分ける2つ（`rmvpe.pt`、
`hubert_base/preprocessor_config.json`）。`rmvpe.onnx`のサイズとSHA-256は、2026-11-15にHugging FaceのAPIで
固定revisionの値と一致することを確かめた。試験（`tests/voice/test_vc_runtime_setup.py`）は、取得の固定値と
記録が過不足なく一致することを確かめる。

上流の条件は次のとおり（2026-11-15確認）。

| モデル | 確認したこと | 残ること |
|---|---|---|
| HuBERT（`hubert_base`） | RVC本家のREADMEが[ContentVec](https://github.com/auspicious3000/contentvec)を参考に挙げる。ContentVecのリポジトリはMIT（Copyright (c) 2019、名義なし）で、fairseqのHuBERT（[MIT](https://github.com/facebookresearch/fairseq/blob/main/LICENSE)）をもとにする | lj1995にもRVC本家にも、`hubert_base`がどのContentVecの重みで、どう変換したかの記載がない。ContentVecのREADMEは重みの配布先を示すだけで、重みの条件を別に定めていない。学習データの条件は見ていない |
| RMVPE（`rmvpe.onnx`） | [RMVPE](https://github.com/Dream-High/RMVPE)のコードはApache-2.0。RVC本家のREADMEによると、学習済みの重みはyxlllcとRVC-Bossが学習した | 重みに別の条件は見つからない。`yxlllc/RMVPE`はもうない |

どちらも配布物に含めず、利用者の同意を得てから提供元から直接取得するので、取得の形は変えない。
NOTICEに「RVC base models」の節を足して、出所を示した。

## 中核統合（#344）後のRust依存の突き合わせ（2026-11-16）

#322の残課題へのオーナーの決定を受けて、台帳と#344で増えた依存を突き合わせた。#344をマージした後のdevelop（`6fe7bd36`）で`tools/rust_licenses.py`を実行し、マージ直前のdevelop（`131bbc3a`）の一覧と比べた。

配布物に入るRust製の実行ファイルは、引き続き`vrct-vox`と`astarot-rvc-worker`の2つ。#344で`vrct-vox`がバックエンドの中核（`native/core`）を取り込み、中核が使う`native/adapters`、`native/ops`、`native/speech-server`、`native/tts`も一緒に入った。どれもリポジトリ内のクレートで、一覧ではVRCT-VOXのコードとして扱う。アプリの依存は`src-tauri/Cargo.lock`で決まり、中核を単独で試験するための`native/core/Cargo.lock`は使わない（#1353と#1414以降はワークスペース全体でルートの`Cargo.lock`を1つ共有し、0.8.0からは3つ目のRust製実行ファイルとして`astarot-voicevox-worker`も配布物に入る。後述）。2つのロックファイルで同じクレートの版が食い違う例はなかった。中核のクレートは機能フラグを持たず、配布物に入る新しい実行ファイルもない（`fake-speech`などの`[[bin]]`は試験用）。

| 項目 | Windows | Linux |
|---|---|---|
| クレートの数（マージ前 → 後） | 313 → 335 | 385 → 407 |
| 新しく入ったクレート | 17（外部12、リポジトリ内5） | 同じ17 |
| なくなったクレート | 0 | 0 |
| ライセンス文が欠けたクレート | 0 | 0 |

新しく入った外部のクレートは`chacha20`、`const-oid`、`data-encoding`、`hybrid-array`、`if-addrs`、`rand`、`rand_core`、`sha1`、`tokio-macros`、`tokio-tungstenite`、`tungstenite`、`webpki-roots`。`if-addrs`はMIT OR BSD-3-Clause、`webpki-roots`はCDLA-Permissive-2.0で、ほかはMIT、またはMITとApache-2.0のいずれか。どれも公開パッケージにライセンス文があり、補い（`licenses/rust/supplements.json`）は要らなかった。`supplements.json`の11件は、すべて今もどちらかのビルドで使われている。

すでにあった`base64`、`block-buffer`、`cpufeatures`、`crypto-common`、`digest`には別の版が加わった。`tokio-rustls`は0.26.6から0.26.4へ、`uuid`は1.29.2から1.29.0へ下がった。`native/adapters`が`tokio-rustls = "=0.26.4"`、`native/ops`が`uuid = "=1.29.0"`と版を完全一致で指定していて、Cargoがアプリ全体をこの版にそろえた。ライセンスは変わらない。版の指定を直すかは未決。

#300の残課題に挙がった依存（tokio、rustls、ring、tokio-tungstenite、x11rb、windows-sys、if-addrs、socket2、serde_json、subtle、futures-util）は、対象の環境のものがすべて一覧に載る（`x11rb`はLinuxだけ、`windows-sys`はWindowsだけ）。

`webpki-roots`はMozillaのルート証明書のデータで、`native/ops`がTLSの証明書の検証に使う。そのため、上の#330の節の「証明書のデータは加えていない」は当てはまらなくなった（`webpki-root-certs`は今もビルドに入らない）。このデータはCCADB（Common CA Database）のデータの派生物で、[CCADBのデータ利用条件](https://www.ccadb.org/rootstores/usage#ccadb-data-usage-terms)に従う。条件はCDLA-Permissive-2.0で、データを配るときは契約の本文を添えることを求める。利用条件はさらに、再配布や派生物での利用のときにCCADBへの帰属を示すことを求める。本文は`_internal/licenses/rust/webpki-roots-1.0.11/LICENSE`として同梱されていたが、帰属の表示はどこにもなかった。そこでNOTICEの「Rust crates in VRCT-VOX builds」に表示を足し、`tools/rust_licenses.py`が書く一覧（`README.md`）にも、このクレートが入るビルドでは表示を書くようにした。ロックファイルに`webpki-roots`があるかぎりNOTICEに表示があることは、試験（`tests/devtools/test_rust_licenses.py`）で確かめる。

### 音声デバイスを中核につないだときの追加（2026-11-16）

中核が`native/audio-routing`（MIT、リポジトリ内）を使うようになり、`vrct-vox`に入るクレートが増えた。`tools/rust_licenses.py`の一覧は Windows が 335 から 336、Linux が 407 から 414 になった。Windows で増えたのは`vrct-audio-routing`だけで、`windows`などのクレートはすでに入っていた。Linux では`pipewire`、`pipewire-sys`、`libspa`、`libspa-sys`（どれも MIT）、`nom` 8.0.0（MIT）、`cookie-factory`（MIT）が加わった。`bindgen`（BSD-3-Clause）などはビルドのときだけ使い、配布物には入らない。`cookie-factory` 0.3.3 は公開パッケージにライセンス文がないので、公開した版の commit にある`LICENSES/MIT.txt`を補い（`licenses/rust/supplements.json`）に足した。`pipewire`のクレートは実行時に`libpipewire-0.3`（MIT）へ動的にリンクする。中核の`pipewire`機能はアプリだけが有効にし、中核の試験のビルドには入らない。

中核のクレートが`include_str!`で取り込むファイルは、OBSのブラウザーソースのページ（`native/adapters/src/obs/page.html`）と言語の表（`native/core/data/*.json`）だけ。どちらもリポジトリのコードとデータから作ったもので、第三者のデータではない。中核のクレートには`build.rs`もない。

### 翻訳のプロバイダと読み（#277）

中核が`native/translation`（翻訳のプロバイダ、プロンプト、読みの規則）を使うようになった。リポジトリ内のクレートで、VRCT-VOXのコードとして扱う。使う外部のクレート（`httparse`、`rustls`、`serde_json`、`webpki-roots`）と、中核に足した`chrono`は、どれもすでに`src-tauri/Cargo.lock`にあった版で、アプリのロックファイルに新しい外部のクレートは増えていない。プロンプトの文面はPythonの`translation_settings/prompt/*.yml`（VRCT-VOXのコード）を移したもの。

中核の機能フラグ`onnx-translation`は、2026-11-16から既定でオンで、アプリでも有効（ローカル翻訳のエンジンを`native/translate-onnx`に決めた。[core-integration.md](core-integration.md)の「決まったこと」）。`ort`はチャットの読み取りと同じ`load-dynamic`で、ONNX Runtimeをビルドで取得もリンクもしない。アプリのロックファイルに新しく入った外部のクレートは`tokenizers` 0.23.2（Apache-2.0）とその依存（`esaxx-rs`、`spm_precompiled`、`fancy-regex`、`rayon`、`derive_builder`、`monostate`、`daachorse`、`compact_str`など。どれもMITかApache-2.0、またはそのどちらかを選べる。`zerocopy`はBSD-2-Clause OR Apache-2.0 OR MIT、`macro_rules_attribute`はApache-2.0 OR MIT OR Zlib）。`tools/rust_licenses.py`をWindowsとLinuxの両方の対象で実行し、どれも公開パッケージにライセンス文があることを確かめた。`tokenizers`は`default-features = false`と`fancy-regex`で使うので、C++のコード（`esaxx_fast`、`onig`）はビルドに入らない。ONNX Runtimeのライブラリそのものをどこから配るかは未決（同じ文書の「判断が要ること」の2）。読みの辞書（同じく3）も、決まったら辞書のライセンスをここに足す。
## チャットの読み取りを中核に入れたときの依存（2026-11-16、#285）

中核（`native/core`）が`native/ocr-runtime`を使うようになり、`vrct-vox`に次の外部のクレートが加わった。`caseless`（MIT）、`libloading` 0.9.1（ISC）、`ort`と`ort-sys`（MIT OR Apache-2.0）、`ndarray`、`matrixmultiply`、`num-complex`、`num-integer`、`rawpointer`、`unicode-bidi`、`unicode-normalization`（MITとApache-2.0のいずれか）。`tools/rust_licenses.py`をWindowsとLinuxの両方で実行し、どれも公開パッケージにライセンス文があることを確かめた。`ndarray`などは`astarot-rvc-worker`がすでに使っていたもの。

`native/ocr-runtime`はVRCT-VOXのコードで、OpenCV 4.10.0（Apache-2.0）、RapidOCR 3.9.2（Apache-2.0）、pyclipperが同梱するClipper 6.4.2（Boost Software License 1.0）の処理を、結果が一致するように書き直したもの。ソースファイルの複写はない。表示は[NOTICE](../../NOTICE.md#rust-crates-in-vrct-vox-builds)に書いた。ONNX Runtimeはアプリに静的にリンクせず、実行時に読み込む（[core-integration.md](core-integration.md)の「判断が要ること」の13）。どのONNX Runtimeをどこから配るかは未決。OpenVRのクライアントライブラリも同じく未決（同じ節の16）。

## 音声認識を中核に入れたときの依存（2026-11-16、#278）

中核が`native/transcription`（音声認識）を使うようになった。リポジトリ内のクレートで、VRCT-VOXのコードとして扱う。使う外部のクレート（`tungstenite`、`serde_json`、`libc`）と`native/translation`のHTTPクライアントは、どれもすでに`src-tauri/Cargo.lock`にあった版で、アプリのロックファイルに新しい外部のクレートは増えていない。音量による発話の切り出しはSpeechRecognition 3.10.4（BSD-3-Clause）の処理を、`rms`と`ratecv`はCPythonの`audioop`（PSF-2.0）を、結果が同じになるように書き直したもの。ソースファイルの複写はない。表示は[NOTICE](../../NOTICE.md#rust-crates-in-vrct-vox-builds)に書いた。Googleの音声認識（SpeechRecognitionの既定のキーで送るもの）は移していない（[core-integration.md](core-integration.md)の「決まったこと」の「Google の Web 音声認識」）。Silero VADのモデルは中核では使わない（同じ節の20）。

音声認識のクラウドの通信がプロキシを使うようになった（2026-11-19、core-integration.md の 15 の (4)）。Windows のインターネットの設定を読むため、`native/translation`が Windows でだけ`windows-sys` 0.61.2（MIT OR Apache-2.0）の`Win32_System_Registry`を使う。この版はすでに`src-tauri/Cargo.lock`にあり、アプリのロックファイルに新しい外部のクレートは増えていない。プロキシの認証の Base64 は自前で書いた。

## rmvpe.onnxの承認（2026-11-16、#322）

#322の残課題へのオーナーの決定で、`rmvpe.onnx`は使い続けることになった。承認記録の[rvc-base-artifacts.proposal.json](../records/rvc-base-artifacts.proposal.json)では、`status`を`approved_for_app_fetch_after_user_consent`に変え、`consent`にこの決定を足した。取得の形は変わらない。固定revisionから利用者の同意を得てから取得し、配布物には含めない。再配布の承認ではない。

2026-11-16にHugging FaceのAPIで、記録の5ファイル（今取得する3つと以前の2つ）のサイズとblob IDが記録と一致することを確かめた。LFSのファイルはSHA-256も一致した。

取得するのは、既定の経路のPythonのサイドカー（`src-python/models/voice_conversion/runtime_setup.py`）と、Rustの中核（`native/voice-conversion/src/runtime.rs`、[core-integration.md](core-integration.md)の「判断が要ること」の6）。中核はPythonと同じ固定値で取得し、`receipt.json`の版も同じ文字列にする（`native/voice-conversion`の単体の試験が、Pythonで計算した4通りの版と一致することを確かめる）。Pythonの固定値と記録の一致は、試験（`tests/voice/test_vc_runtime_setup.py`）が確かめている。

## RVC追加分（2026-10-29、モデル未取得）

> 2026-11-15以降、この節とMia2026の節の外部Python実行環境は使っていない（上の節）。記録として残す。

RVC-Project/Retrieval-based-Voice-Conversion-WebUI固定commit
`81eed5e8f68b6bed1789f682fe78cdd324495afc`の推論APIを外部workerから利用する。
`integrations/rvc/blocks.py`のresampling/SOLAとloaderのsynthesizer構築は同commit由来のMITコード。
[MIT原典](https://github.com/RVC-Project/Retrieval-based-Voice-Conversion-WebUI/blob/81eed5e8f68b6bed1789f682fe78cdd324495afc/LICENSE)
と、RVCがSOLA出典として挙げる[DDSP-SVCのMIT](https://github.com/yxlllc/DDSP-SVC/blob/master/LICENSE)の通知を
[LICENSE.upstream](https://github.com/kein5/astarot/blob/a0ba2300c196016b046de5c59ad4c7cdabf145e2/integrations/rvc/LICENSE.upstream)（削除する前のコミット）に保持する。レビュー再現用の原典抜粋にも帰属を記載。

基礎モデル候補は公式READMEが指す `lj1995/VoiceConversionWebUI` のHuBERT/RMVPE。
[モデルカード](https://huggingface.co/lj1995/VoiceConversionWebUI)はMITを表示するが本文は空である。
固定版・サイズ・hashは[rvc-base-artifacts.proposal.json](../records/rvc-base-artifacts.proposal.json)に記録。
当初は未承認・未取得の候補。その後の承認・取得は下のMia2026追記を参照。
基礎モデルの情報だけで第三者の声の利用許諾を証明しない。
話者モデル・indexは別途利用条件を確認し、同意後に取得する。無断同梱しない。

独立したuv実行環境の依存lockはMia2026検証で作成。各wheelの最終再配布条件は未監査。RVCモデル・エンジンバイナリを
配布物へ同梱したとは主張しない。Seed workerのGPL-3.0-only境界はRVC追加で変わらない。

## Mia2026ローカル検証（2026-10-29）

ユーザー提供Mia2026のZIP同梱規約（RVC girls共通利用規約v1.0、2026-09-04）と、
ユーザーの明示指示により**モデル・index・同梱データを製品へバンドルしない**。
モデル等はGit管理外のprivate検証領域だけで使用。CPU/CUDAの両specと配布guardに
Mia2026.pth/.index/.zip/.pngの除外・拒否を追加した。試験は偽データで実施。

HuBERT/RMVPEの固定4ファイルは今回明示承認され、370,392,700 bytesを取得してhash照合した。
新しい録音・モデル/音声の公開は行っていない。

実際に導入した`praat-parselmouth==0.4.6`のwheel metadataはGPLv3。RVCソースのMITだけを
実行環境全体へ一般化しない。Torch/torchaudio、FAISS、Transformers、NumPy/SciPy、
librosa、libsndfile等を含む最終runtime配布条件の監査は引き続きP5で必要。

## speech.cpp配布部品（Windows、2026-11-07）

Windows版にも固定speech.cpp 0.10.0の公式Vulkan版`speech.exe`と通知を同梱する。元ZIPのサイズとSHA-256は[固定台帳](../../tools/speechcpp-bundle-artifacts.json)にある。ZIP内の`speech.dll`、`speech.h`、`speech.lib`は使わないので含めない。`speech.exe`はMSVCのビルド情報を持ち、Cランタイムの動的ライブラリを読み込まないので、GCCのランタイムは含まない。GCCの文書はLinux版のための通知で、同じ通知一式に残る。`vulkan-1.dll`とGPUドライバーは配布物に含まない。

RVCとSeed-VCの実行環境、基礎モデル、声のモデルは、WindowsでもLinuxでも配布物に含まない。アプリの準備機能は、利用者の同意を得て提供元からこのPCへ直接取得するだけで、再配布はしない。取得先はGitHub（uv、Python、エンジン本体、ONNX Runtime）、PyPI、PyTorch、Hugging Faceで、同意画面にライセンスのリンクとサイズを示す。2026-11-15からRVCの実行環境はONNX Runtime（GPU用はNVIDIAのライブラリも）だけになり、変換は同梱の`astarot-rvc-worker`が行う（上の「RVC同梱ワーカー」）。0.4.xまでのWindowsの配布物の`_internal/voice_worker/integrations/seed_vc/`にはGPL-3.0-onlyのアダプターを、`_internal/licenses/python/`には凍結したPythonパッケージのライセンス文書を含んでいた。0.5.0の中核はSeed-VCの実行環境を準備せず、RVCの実行環境だけをNuGet（ONNX Runtime。2026-11-18まではGitHub）、PyPI（NVIDIAのライブラリ）、Hugging Face（基礎モデル）から取得する（`native/voice-conversion/src/runtime.rs`）。0.5.0の配布物の中身は下の「Pythonの同梱の終了」の節にある。

Linuxの配布物も、2026-11-11から同じ準備機能を持つ（以下のuvとSeed-VCの記述は0.4.xまでのもの）。取得するuvはLinux用の公式リリース（x86-64、glibc版）で、版・サイズ・SHA-256を固定する。そのために`_internal/integrations/seed_vc/`へ（2026-11-15まではRVCの`_internal/integrations/rvc/`にも）、ハッシュを固定した依存の一覧（`requirements-cuda.lock`、`requirements.lock`）と、Seed-VCのパッチ（`offline-loader.patch`、GPL-3.0-only）を加えた。Linux用のPyTorch（CUDA版）は、NVIDIAのライブラリを別のパッケージ（`nvidia-*-cu12`など）として取得する。これらもNVIDIAのライセンスに従い、配布物には含まない。

## speech.cpp配布部品（2026-10-29）

固定0.9.0の公式Linux CPU/Vulkan ZIPをサイズ・SHA256で照合し、実行ファイルと通知のみを抽出。
[固定artifact台帳](../../tools/speechcpp-bundle-artifacts.json)と[実物検証結果](../records/speechcpp-bundle-report.md)。
[通知一式](../../licenses/speech.cpp/NOTICE.md)にspeech.cpp/GGML/cpp-httplibのMIT、
miniaudioの二重ライセンス、静的GCCランタイムのGPLv3＋Runtime Library Exception 3.1を保持する。
実行ファイル全体をspeech.cppのMITだけで説明しない。OSのlibc/Vulkan loader/driverは部品外。
モデル・参照音声・Mia2026・VC runtimeは含まない。ライセンス文の欠落/改ざんを自動検査する。
この部品の確認をアプリ全体・別VCランタイムの配布監査完了とは扱わない。未公開。

2026-10-31に固定版を0.10.0（commit 06590811a90041f935a470ba0e2b85346d2fc041）へ更新。speech.cpp/cpp-httplib/miniaudio/GGMLのライセンス文は0.9.0と同一で、vendorは無変更、GGMLはsubmodule 700c9d743ed7cc583c0f1b6507afebb6c0e88bc0へ更新。公式Vulkan実行ファイルのGCCは同じUbuntu 11.4.0-1ubuntu1~22.04.3。新規に同梱する第三者コードはない。

2026-11-15に固定版を0.11.0（commit 8d18924cd238b87c0297df112f7ff40783a6414f）へ更新。3種の公式ZIP（Linux CPU、Linux Vulkan、Windows Vulkan）は、リリースの`SHA256SUMS`とGitHubが示すダイジェストの両方と一致した。speech.cpp/cpp-httplib/miniaudioのライセンス文は0.10.0と同一で、vendorは無変更。GGMLはspeech.cppのfork（[nyosegawa/ggml](https://github.com/nyosegawa/ggml)）のsubmodule 79b50d239d0b88852814c873db0d85d43ed66d9bへ更新し、ライセンス文は同一。forkは0.10.0の時点から使われていたので、通知と台帳の原典URLもforkに直した。Linuxの実行ファイルのGCCは同じUbuntu 11.4.0-1ubuntu1~22.04.3で、必要なglibcは2.34のまま、動的に読むのはlibc・libm・（Vulkan版は）libvulkanだけ。Windowsの`speech.exe`はMSVCのビルド情報を持ち、読み込むDLLはWindows標準のものと`vulkan-1.dll`だけで、Cランタイムの動的ライブラリは読まない。新規に同梱する第三者コードはない。0.11.0で増えた音声強調（RE-USE）と対話（Haru-4B）のモデルはアプリから使わず、取得の候補にも入れない。

2026-11-22に固定版を0.11.2（commit cc16a71e46ee3324ca07f9df4d90ce43622ae598）へ更新。0.11.2は2026-11-21の公開で、公開から14日待つ決まり（`docs/development.md`）の例外として、2026-11-22の決定で取り込んだ（#556。0.6.0の正式版に、発話の確定を早める上流の変更を入れるため）。3種の公式ZIP（Linux CPU、Linux Vulkan、Windows Vulkan）は、リリースの`SHA256SUMS`とGitHubが示すダイジェストの両方と一致した。speech.cpp/cpp-httplib/miniaudioのライセンス文とvendorは0.11.0から変更がなく、GGMLのsubmoduleも79b50d239d0b88852814c873db0d85d43ed66d9bのまま。Linuxの実行ファイルのGCCは同じUbuntu 11.4.0-1ubuntu1~22.04.3で、必要なglibcは2.34のまま、動的に読むのはlibc・libm・（Vulkan版は）libvulkanだけ。Windowsの`speech.exe`が読み込むDLLは、Windows標準のものと`vulkan-1.dll`だけ。新規に同梱する第三者コードはない。モデルのカタログ（`speech models --json`）は、版の番号のほかは0.11.0と同じ。0.11.2で増えたWebAssembly版は同梱しない。

2026-12-03に固定版を0.11.4（commit 768c51a4787c5b398366973df6190906fdf5d079）へ更新。0.11.4は2026-12-02の公開で、#556の更新の対象を0.11.4にした2026-12-03の決定により、公開から14日待つ決まり（`docs/development.md`）の例外として取り込んだ（0.11.4は、#556が今の構成と比べて測るDeNAの日本語の対話向けの認識モデルを読める最初の版）。3種の公式ZIP（Linux CPU、Linux Vulkan、Windows Vulkan）は、リリースの`SHA256SUMS`とGitHubが示すダイジェストの両方と一致した。speech.cpp/cpp-httplib/miniaudioのライセンス文とvendorは0.11.2から変更がない。GGMLはforkのsubmodule 2e0321200c448d94b3528ff69e432125967a8430へ更新した。79b50d239d0b88852814c873db0d85d43ed66d9bの次の1コミットで、Metal、Vulkan、CPUで活性化の値をfloat32の範囲に保つ変更である。ライセンス文は同一で、第三者のコードは増えない。Linuxの実行ファイルのGCCは同じUbuntu 11.4.0-1ubuntu1~22.04.3で、必要なglibcは2.34のまま、動的に読むのはlibc・libm・（Vulkan版は）libvulkanだけ。Windowsの`speech.exe`が読み込むDLLは、Windows標準のものと`vulkan-1.dll`だけ。新規に同梱する第三者コードはない。モデルのカタログ（`speech models --json`）には、アプリが出さない認識モデルが4つ増えた（DeNAの`parakeet-tdt_ctc-0.6b-ja-dialogue`、`haas-ja-v1.0-dialogue`、`nemotron-3.5-asr-streaming-0.6b-ja-dialogue`と、NVIDIAの`nemotron-3.5-asr-streaming-0.6b`）。また、アプリが出す認識モデルのうち6つの版（revision）が、モデルカードだけを変えた版に移った。ファイル、大きさ、SHA-256は変わらないので、アプリは2026-11-16に審査した版を使い続ける（`tools/speechcpp_models.py`、[licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md)）。

2026-12-09に固定版を0.15.0（commit 13bb86b506776965308efc64808303d2fdc37cb7）へ更新。0.15.0は2026-12-09（UTCでは2026-12-08の16:29）の公開で、上流の作者本人のリリースであることを確かめたうえでの2026-12-09の決定により、公開から14日待つ決まり（`docs/development.md`）の例外として取り込んだ。版を上げるコミットはnyosegawaのもの（speech.cppのプルリクエスト#268）で、プロジェクトのリリースの工程が公開した。0.12.0、0.13.0、0.14.0は同梱していない。3種の公式ZIP（Linux CPU、Linux Vulkan、Windows Vulkan）は、リリースの`SHA256SUMS`とGitHubが示すダイジェストの両方と一致した。speech.cpp/cpp-httplib/miniaudioのライセンス文とvendorは0.11.4から変更がなく、GGMLはsubmodule 2e0321200c448d94b3528ff69e432125967a8430のままである。Linuxの実行ファイルのGCCは同じUbuntu 11.4.0-1ubuntu1~22.04.3で、必要なglibcは2.34のまま、動的に読むのはlibc・libm・（Vulkan版は）libvulkanだけ。Windowsの`speech.exe`が読み込むDLLは、Windows標準のものと`vulkan-1.dll`だけ。新規に同梱する第三者コードはない。モデルのカタログ（`speech models --json`）には、`haru-122b-preview`（0.12.0。アプリが出さない対話モデル。ADR-018）、`cohere-transcribe-2.0`と`cohere-transcribe-2.0-nano`（0.13.0）、`irodori-tts-v5`（0.15.0）が増えた。後の3つは審査して取得できるモデルに加えた（下の「Cohere Transcribe 2.0とIrodori-TTS v5」）。0.11.4がモデルカードだけを変えた版に移した6つの認識モデルは、ファイルが変わらないので、2026-11-16に審査した版を使い続ける。

2026-12-11に固定版を0.16.0（commit 3df264cca15af28d5e3b43556ceb96f75ab10f51）へ更新。0.16.0は2026-12-11（UTCでは2026-12-10の17:46）の公開で、0.15.0と同じく2026-12-11の決定により、公開から14日待つ決まり（`docs/development.md`）の例外として取り込んだ。版を上げるコミットはnyosegawaのもの（speech.cppのプルリクエスト#271）で、プロジェクトのリリースの工程が公開した。3種の公式ZIP（Linux CPU、Linux Vulkan、Windows Vulkan）は、リリースの`SHA256SUMS`とGitHubが示すダイジェストの両方と一致した。speech.cpp/cpp-httplib/miniaudioのライセンス文とvendorは0.15.0から変更がなく、GGMLはsubmodule 2e0321200c448d94b3528ff69e432125967a8430のままである。Linuxの実行ファイルのGCCは同じUbuntu 11.4.0-1ubuntu1~22.04.3で、必要なglibcは2.34のまま、動的に読むのはlibc・libm・（Vulkan版は）libvulkanだけ。Windowsの`speech.exe`が読み込むDLLは、Windows標準のものと`vulkan-1.dll`だけ。新規に同梱する第三者コードはない。モデルのカタログ（`speech models --json`）には`irodori-tts-v5-mf`が増え、審査して取得できるモデルに加えた（下の「Irodori-TTS v5 Small MF」）。ほかの名前のrevisionは変わらない。

## Linuxの2つのspeech.cpp（0.5.0、2026-11-16）

0.5.0から、Linuxの配布物（tar.gz、AppImage、deb、rpm）はアーキテクチャごとに1つになり、speech.cppのCPU版とVulkan版の両方を入れる。Vulkan版は`_internal/build/speechcpp/`、CPU版は`_internal/build/speechcpp-cpu/`にあり、それぞれが固定台帳のZIPから作った自分の`bundle.json`と通知一式を持つ。どちらを使うかは設定の推論デバイスで決まる（[中核の統合](core-integration.md)の「判断が要ること」の5）。2つの実行ファイルは同じリリース（0.11.0、commit 8d18924cd238b87c0297df112f7ff40783a6414f）の公式ZIPで、通知の文面は同じ。新規に同梱する第三者コードはない。CPU版が動的に読むのはlibcとlibmだけで、Vulkanローダーは読まない。Vulkan版はlibvulkanを読むが、ローダーとドライバーは今までどおり配布物に含めない。debとrpmではVulkanローダーを必須から推奨に移した（「判断が要ること」の48）。Windowsは公式のWindows版がVulkan版だけなので、今までどおりVulkan版だけを入れる。

## 内蔵CTranslate2の取得条件

> この節の最初の3つの段落は、0.5.0より前の記録である。0.5.0の中核は、内蔵CTranslate2のモデルの取得と、起動時の取得を引退させた。そのため、段落が書く同意、固定した一覧、文章分割ファイルは、いまのアプリの条件ではない。最後の段落は0.5.0で変わったことを書き、下の日付付きの小節は中核のローカル翻訳（エンジンとモデル）を扱う。ローカル翻訳のモデルは、いまはモデルのカタログから、ほかのモデルと同じ確認と同意を経て取得する（[モデル取得](model-downloads.md)）。

ローカルの Whisper（faster-whisper）は #288 で削除し、Whisper の重み（OpenAIのMITモデルを元にしたSystran・Zoont・deepdmlのCTranslate2変換版）の取得もやめた。以前の版が取得した重みは読まず、設定の「音声認識（ASR）」から利用者が削除できる。提供元は[NOTICE](../../NOTICE.md#whisper-weights-from-earlier-versions)に残す。faster-whisperは依存から外し（`pyproject.toml`、`uv.lock`。PyAVも一緒に外れた）、発話区間の検出（同梱のSilero VAD）とOCRが使う`onnxruntime`を直接の依存にした。PyAVを必要とする依存はなくなったが、`packaging/pyinstaller-stubs/av`の代用モジュールと配布ポリシーによるPyAV・x264/x265の拒否は、防御として残す（代用モジュールは0.5.0でPyInstallerの工程と一緒に削除した）。CTranslate2と、そのCUDA用の追加依存は、ローカルの翻訳が使うので残す。

CTranslate2翻訳はM2M100とその文章分割ファイルがMIT、NLLBとその文章分割ファイルがCC-BY-NC-4.0（非商用）。[NOTICEの一覧](../../NOTICE.md#downloadable-ctranslate2-translation-weights)を正本とする。非商用モデルは既定にしない。

内蔵モデルの取得は、選択済みのNLLBや同じ一式に含まれるtokenizerも含め、モデルと固定した一覧への明示的な同意を必要とする。起動時の取得は、その同意の記録がある版だけに限る。tokenizerはCTranslate2変換リポジトリ内の固定済みファイルを使い、容量・SHA-256を検証する。確認画面の合計容量に含め、取得元の変更によりmanifestの再同意が必要になる。ライセンスの条件は変えない。この追記で配布許可や完全性の検証完了を主張しない。取得画面と移行の詳細は[モデル取得](model-downloads.md#内蔵ctranslate2と文章分割ファイル)を参照する。

0.5.0でPythonを同梱しなくなったので、`ctranslate2`のホイール（Intel MKLとoneDNNを含む）も配布物から消えた。中核は以前の版が取得した重みを読まず、起動の後で消す（[core-integration.md](core-integration.md)の「決まったこと」）。

### ローカル翻訳のエンジンの候補（2026-11-16）

中核のローカル翻訳に使えるOSSを比べた（[core-integration.md](core-integration.md)の「判断が要ること」の1）。どれもアプリにはまだ入れていない。依存とライセンスの台帳、NOTICE、`tools/rust_licenses.py`の一覧は変わらない。

| 候補 | エンジンのライセンス | モデルのライセンス | 扱い |
|---|---|---|---|
| `native/translate-onnx`（`ort`、ONNX Runtime、`tokenizers`） | ASTAROTのコード（MIT）。`ort`はMIT OR Apache-2.0、ONNX RuntimeはMIT、`tokenizers`はApache-2.0 | M2M100はMIT、NLLB-200はCC-BY-NC-4.0（既定にしない） | **採用**（2026-11-16）。アプリに入れた。モデルは2026-11-19、2026-11-21、2026-12-03に公開した（下の「公開したモデル（2026-11-19、#687）」、「NLLB-200 distilled 1.3Bの公開（2026-11-21）」、「M2M100 1.2Bの公開（2026-12-02）」）。利用者が自分で置くモデルのライセンスは利用者が確かめる |
| `ct2rs` 0.11.2（CTranslate2 4.8.5を同梱して静的にビルド） | `ct2rs`・`ct2rs-sys`・CTranslate2はMIT。同梱のcpu_features・ruyはApache-2.0、spdlogはMIT。oneDNN（`onednn-src`）はApache-2.0、SentencePiece（`sentencepiece-sys`）はApache-2.0 | 既存のCTranslate2の重み（上の一覧と同じ） | 候補。入れるときは、C++のソースから作るライブラリのライセンス文を`tools/rust_licenses.py`の一覧の外で収める必要がある |
| `ct2rs`の機能`mkl`（Intel oneMKL） | IntelのEULA（再配布できるがOSSではない） | 同上 | 計っていない。入れるならEULAの条件を台帳に書く |
| `candle-transformers` 0.11.1 | MIT OR Apache-2.0 | M2M100とNLLBの実装がない。Opus-MTはCC-BY-4.0、MADLAD-400はApache-2.0 | モデルの取り直しと品質の確認が要るので候補から外した |
| `fxtranslate` 0.5.0 | MPL-2.0 | Firefoxの翻訳モデル（作者は自分で配り直すよう求めている） | 英語との組だけで、配り直しが要るので候補から外した |
| Bergamot（translateLocally、`marek_translate_locally` 1.0.1） | AGPL-3.0-or-later | ― | **除外**。AGPLはアプリ全体の配布の条件に及ぶため |

### ローカル翻訳のモデルの候補とNLLBの扱い（2026-11-18、#277）

NLLBを差し替えるかの検討（#288の未決事項）のために、ローカル翻訳のモデルの候補のライセンスを確かめた。ライセンスは2026-11-18にHugging FaceのAPI（`/api/models/<リポジトリ>`）が返したモデルカードの`license`の欄で、版はそのときの`sha`である。カードに欄がないものは、リポジトリのライセンスのファイルを読んだ。調べ方と技術の面の検討は[ローカル翻訳のGPUと公開の準備](../records/local-translation-gpu-2026-11-18.md)にある。

この作業では、モデルも依存も配布物に足していない。`NOTICE.md`とRustの依存の一覧は変わらない。

| モデル | リポジトリと版 | ライセンス | 商用の利用 | 今の`native/translate-onnx`で動くか | 扱い |
|---|---|---|---|---|---|
| M2M100 418M、1.2B | `facebook/m2m100_418M`@`55c2e61b`、`facebook/m2m100_1.2B`@`7b361841` | MIT | できる | 動く | 採用済み。既定は418M。418Mのint8を2026-11-19に、1.2Bのint8を2026-12-03に公開した |
| NLLB-200 distilled 600M、1.3B、3.3B | `facebook/nllb-200-distilled-600M`@`f8d333a0`、`-1.3B`@`7be3e246`、`facebook/nllb-200-3.3B`@`1a07f7d1` | CC-BY-NC-4.0 | できない | 動く | 採用済み。既定にせず、選ぶときに非商用のライセンスを示して同意を得る。distilled 600Mのint8を2026-11-19に（判断78）、1.3Bのint8を2026-11-21に公開した。3.3Bは公開しない（2026-11-20に決まった） |
| MADLAD-400 3B MT、7B MT | `google/madlad400-3b-mt`@`fa184c67`、`google/madlad400-7b-mt`@`1ff63ce7` | Apache-2.0 | できる | 動かない（T5の形） | 候補。T5の形とSentencePieceのunigramを足す必要がある。3Bは約29億のパラメータ |
| SMaLL-100 | `alirezamsh/small100`@`8ab680e2` | MIT | できる | 一部だけ（訳先の言語のトークンを原文の側に付ける） | 候補。約3.3億のパラメータ |
| mBART-50 many-to-many | `facebook/mbart-large-50-many-to-many-mmt`@`e30b6cb8` | モデルカードにライセンスの記載がない | 確かめられない | 動かない（MBartの形） | 対象外。ライセンスを確かめられないため |
| Opus-MT（`ja-en`など） | `Helsinki-NLP/opus-mt-ja-en`@`0770961a` | Apache-2.0（このカード。Tatoebaの新しいモデルにはCC-BY-4.0のものがある） | できる | 動かない（Marianの形） | 対象外。言語の組ごとにモデルが要る |
| SeamlessM4T v2 | `facebook/seamless-m4t-v2-large`@`5f8cc790` | CC-BY-NC-4.0 | できない | 動かない | 対象外 |
| TranslateGemma 4B | `google/translategemma-4b-it`@`10042cb0` | Gemmaの利用規約（取得に利用規約への同意が要る） | 規約の範囲でできる（規約の本文は今回読んでいない） | 動かない（デコーダだけのLLM） | 今のプロバイダ（Ollama、LM Studio、OpenAI互換）で使える。組み込むなら#413の翻訳カタログのランタイムとして別に審査する。規約と取り込み方は下の「TranslateGemma（2026-11-18、#412）」 |
| Hunyuan-MT 7B | `tencent/Hunyuan-MT-7B`@`9305c783` | Tencent Hunyuan Community License。欧州連合、英国、韓国では効力がない（`License.txt`の冒頭） | 地域の制限がある | 動かない | 同上。地域の制限があるのでカタログには向かない |
| PLaMo 2 translate | `pfnet/plamo-2-translate`@`7546b474` | PLaMo Community License | 条件がある（本文は今回読んでいない） | 動かない | 同上 |
| Aya Expanse 8B | `CohereLabs/aya-expanse-8b`@`5062468b` | CC-BY-NC-4.0 | できない | 動かない | 対象外 |

NLLBのCC-BY-NC-4.0について確かめたこと:

- 作者、ライセンス、変更したことを示せば、写しと改変したものを配れる。営利を主な目的とする使い方には使えない（NonCommercial）。
- ASTAROTは、NLLBを既定にせず、選ぶときに非商用のライセンスを示して同意を得ている（2026-11-14からの方針）。公開するなら、モデルカードに元のモデルと版、CC-BY-NC-4.0、変えたこと（ONNXへの書き出しと量子化）を書く。`tools/translation_onnx/publish.py stage`がこれを書く。
- 利用者の使い方が非商用の範囲かどうかは、アプリからは判断できない。

#### NLLB-200をカタログに載せるときの決まり（2026-11-18、#411）

公開して`publish.py catalog --write`で`native/ops/data/translation_models.json`に載せると、idは次のようになる（`<モデル>-onnx-<形>`を小文字にし、`_`と`.`を`-`にする）。大きさは`tools/translation_onnx/README.md`の「モデルの大きさ」のint8の値で、公開したファイルの値ではない。

| 予定のid | 元のモデル | 大きさ（int8） |
|---|---|---|
| `nllb-200-distilled-600m-onnx-int8` | `facebook/nllb-200-distilled-600M` | 643 MB |
| `nllb-200-distilled-1-3b-onnx-int8` | `facebook/nllb-200-distilled-1.3B` | 1,402 MB |
| `nllb-200-3-3b-onnx-int8` | `facebook/nllb-200-3.3B` | 3,380 MB |

3.3Bは公開しないと決まり（2026-11-20、#803）、アプリの組み込みのモデルの一覧からも外した（2026-11-21、#565）。上の予定のidは使わない。

- 非商用のライセンスなので、既定のモデルにしない。
- 取得にはふつうの同意とは別に、非商用に限ることの確認が要る。カタログの行の`restrictions`はライセンスの文字列から決まり、CC-BY-NC-4.0なら`non_commercial`になる。確認の画面はライセンスの名前を示して2つ目のチェックを求め、開始の要求にその確認（`acknowledged`）がなければ何も書かずに断る（`model_download_restriction_unacknowledged`）。仕組みは[モデル取得](model-downloads.md#非商用のライセンスの確認)にある。
- 選ぶときの確認（翻訳の設定のNLLBの確認と、中核の`WEIGHT_CTRANSLATE2_LICENSE_CONSENT_REQUIRED`）は残す。取得のときの確認とは別にもう一度求める。

上の表のMADLAD-400 3B MTの元の重み（`model.safetensors`）は11,761,587,872 bytesである。ライセンスはApache-2.0なので、載せるときに追加の確認は要らない。

公開するモデルの記録は、公開した版とファイルのSHA-256を`native/ops/data/translation_models.json`に固定したときに、この節に足す。

#### 公開したモデル（2026-11-19、#687）

判断78の決定（2026-11-19）で、NLLB-200 distilled 600Mと既定のM2M100 418Mのint8を公開し、カタログに載せた。どちらも`tools/translation_onnx/export.py`で書き出し、`publish.py stage`のモデルカード（元のモデルと版、作者、ライセンス、変えたこと、各ファイルのSHA-256）を添えた。ファイルごとの大きさとSHA-256は`native/ops/data/translation_models.json`に固定した。

| カタログのid | 公開先と版 | 元のモデル | ライセンス | 大きさ（全ファイル） | 扱い |
|---|---|---|---|---|---|
| `m2m100-418m-onnx-int8` | `kein5/m2m100_418M-onnx-int8`@`edfdb3e670e257cee60858861031fe40e2e17934` | `facebook/m2m100_418M`@`55c2e61b` | MIT（`LICENSE`にfairseqのMITの文を添えた） | 505,722,914 bytes | 既定のモデル |
| `nllb-200-distilled-600m-onnx-int8` | `kein5/nllb-200-distilled-600M-onnx-int8`@`3c6d40d6ebd424d17d69f0e3236a8a7f8be9a170` | `facebook/nllb-200-distilled-600M`@`f8d333a0` | CC-BY-NC-4.0（非商用） | 642,621,286 bytes | 既定にしない。取得の前に非商用の確認を求める。取得の画面の注記（`translation_nllb_600m`）で、容量と翻訳の間のメモリー（約1.4 GiB）を示す |

3.3Bは公開しない（2026-11-20に決まった。判断78のまま）。

#### NLLB-200 distilled 1.3Bの公開（2026-11-21）

2026-11-21に、NLLB-200 distilled 1.3Bのint8を公開すると決まった。判断の材料は`tools/translation_onnx/README.md`の「英語と日本語の確認（2026-11-20）」にある。公開の前に、ほかのモデルと同じ3つの観点でライセンスを確かめた。無料で使えるか、非商用などの制限があるか、同意を得てカタログから取得する配り方に合うか、である。

- 元のモデル`facebook/nllb-200-distilled-1.3B`@`7be3e24664b38ce1cac29b8aeed6911aa0cf0576`のモデルカードの`license`の欄は`cc-by-nc-4.0`だった。Hugging FaceのAPIが2026-11-21に返した値で、カードの本文にも「License: CC-BY-NC」とある。アクセス制限（gated）はなく、取得にログインや利用規約への同意は要らない。
- 無料で使えるか：CC-BY-NC-4.0は使用料のかからないライセンスで、無料で使える。
- 制限：非商用（NonCommercial）に限る。600Mと同じライセンスなので、上の「NLLB-200をカタログに載せるときの決まり」がそのまま当てはまる。既定にせず、取得の前に非商用の確認を求め、選ぶときの確認も残す。
- 配り方：変換したもの（ONNXへの書き出しとint8の量子化）を、作者、ライセンス、変えたことを示して、同じライセンスで配る。`publish.py stage`のモデルカードがこれを書く。カードは600Mのものと、改行の形を除いて同じ文面になった。Hugging Faceの固定した版から1ファイルずつ取得する今のカタログの形に合う。
- 元のモデルのカードの「Intended Use」は、研究用のモデルで本番の運用向けには公開していない、と書いている。ライセンスの条件ではない。600Mのカードにも同じ文があり、2つのカードの違いは版のタグと指標へのリンクだけだった。この文の扱いは、公開のPRの判断に残した。
- 以上から、公開を止める問題はないと判断した。

確かめたあと、`export.py`で書き出し、`publish.py stage`のモデルカードを添えて公開し、カタログに載せた。公開した版のファイルをトークンなしで取り直し、大きさとSHA-256がカタログと一致することを確かめた。

| カタログのid | 公開先と版 | 元のモデル | ライセンス | 大きさ（全ファイル） | 扱い |
|---|---|---|---|---|---|
| `nllb-200-distilled-1-3b-onnx-int8` | `kein5/nllb-200-distilled-1.3B-onnx-int8`@`12e90eb5cf137f1312d3b57037f6d904c43102f7` | `facebook/nllb-200-distilled-1.3B`@`7be3e246` | CC-BY-NC-4.0（非商用） | 1,401,617,741 bytes | 既定にしない。取得の前に非商用の確認を求める。取得の画面の注記（`translation_nllb_1_3b`）で、容量と翻訳の間のメモリー（約2.6 GiB）を示す |

#### M2M100 1.2Bの公開（2026-12-02）

2026-12-02に、M2M100 1.2Bのint8を公開すると決まった（#565の決まったこと4）。判断の材料は、#565に記録した2026-11-21の計測（WMT20の英日と日英の全文、速さ、メモリ）である。公開の前に、ほかのモデルと同じ3つの観点でライセンスを確かめた。

- 元のモデル`facebook/m2m100_1.2B`@`7b36184180524c1a1bbfa37f120a608046250b98`のモデルカードの`license`の欄は`mit`だった。Hugging FaceのAPIが2026-12-02に返した値である。アクセス制限はなく（`gated: false`）、取得にログインや利用規約への同意は要らない。カードには用途についての節がなく、ほかの条件も定めていない。
- 無料で使えるか：MITは使用料のかからないライセンスで、無料で使える。
- 制限：ない。商用でも使えるので、418Mと同じく非商用の確認は求めない。既定にはせず、既定は418Mのままにする。
- 配り方：MITは、写しのすべてに著作権表示と許諾の表示を添えることを求める。元のモデルのリポジトリにはライセンスのファイルがない。このモデルが最初に公開されたfairseqの`LICENSE`は、「Copyright (c) Facebook, Inc. and its affiliates.」のMITの文である（最後の変更はコミット`e75cff5f`、2019-07-30）。418Mと同じく、この文を公開するリポジトリに`LICENSE`として置く。`kein5/m2m100_418M-onnx-int8`の`LICENSE`とバイト単位で同じファイルである。`publish.py stage`のモデルカードが、元のモデルと版、作者（Meta AI (FAIR)）、ライセンス、変えたことを書く。カードは、モデルごとの値（版、最大の差、ファイル）を除いて418Mのものと同じ文面になった。
- 以上から、公開を止める問題はないと判断した。

2026-11-21の計測に使ったのは2026-11-15の書き出しで、`Reshape`が`allowzero=1`のままだった。公開したファイルは今の`export.py`で書き出し直した。確かめ方は`tools/translation_onnx/README.md`の「M2M100 1.2B の書き出し直し（2026-12-02）」にある。確かめたあと、2026-12-03に`publish.py stage`のモデルカードを添えて公開し、カタログに載せた。公開した版のファイルをトークンなしで取り直し、大きさとSHA-256がカタログと一致することを確かめた。

| カタログのid | 公開先と版 | 元のモデル | ライセンス | 大きさ（全ファイル） | 扱い |
|---|---|---|---|---|---|
| `m2m100-1-2b-onnx-int8` | `kein5/m2m100_1.2B-onnx-int8`@`2206a31b009dbda3572ec85e44b49ebd6f5b50e1` | `facebook/m2m100_1.2B`@`7b361841` | MIT（`LICENSE`にfairseqのMITの文を添えた） | 1,264,390,816 bytes | 既定にしない。取得の画面の注記（`translation_m2m100_1_2b`）で、翻訳の間のメモリ（約2.2 GiB）を示す |

### TranslateGemma（2026-11-18、#412）

翻訳のカタログに載せる候補として、上の表の行より詳しく調べた。**載せていない**。カタログ（`native/ops/data/translation_models.json`）、NOTICE、`tools/rust_licenses.py`の一覧は変わらない。重みは取得しておらず、大きさはHugging FaceとOllamaのレジストリのAPIが2026-11-18に返した値である。経路と重みの入手の比較は[TranslateGemmaを翻訳に使う道筋](../records/translategemma.md)にある。

| 項目 | 内容 |
|---|---|
| モデル | Googleの翻訳用のLLM。Gemma 3をもとにしたdecoder-onlyで、4B、12B、27Bがある。モデルカードは55言語を対象とする |
| ライセンス | Gemma Terms of Use（2026-04-01の版。付録にTranslateGemmaがある）と、3.2節で規約に組み込まれたGemma Prohibited Use Policy（2024-02-21の版）。OSIのライセンスではない。禁止用途の制限は使う人にも及ぶ |
| 公式の重み | [google/translategemma-4b-it](https://huggingface.co/google/translategemma-4b-it/tree/10042cb0e6e7fdce748996a71dc3dc432a4e0c89) @ `10042cb0e6e7fdce748996a71dc3dc432a4e0c89`、12b @ `d1b225e1caa17f1ddc7e62065d8637d0923f34e2`、27b @ `7d10f0b72f89a2d0f268cea30727d8b77c0d25c2`。3つともゲート付き（`gated: manual`）で、取得にはHugging Faceのアカウントと規約への同意が要る。中身は16ビットのsafetensorsだけで、重みは4Bが8,600,277,880 bytes、12Bが24,374,793,024 bytes、27Bが54,864,980,440 bytes。ログインしないとSHA-256を読めない |
| 第三者の変換 | [onnx-community/translategemma-text-4b-it-ONNX](https://huggingface.co/onnx-community/translategemma-text-4b-it-ONNX/tree/f7874a1ac60758872a4f78aac0df95b17b776994) @ `f7874a1ac60758872a4f78aac0df95b17b776994`はゲートがなく、q4が3,091,548,551 bytes。ライセンスの表示も規約の写しもない。ゲートのないGGUFの変換も多いが、規約の写しを添えたものは少ない。Ollamaの`translategemma:4b`は3,298,866,368 bytesで、Gemma Terms of Useをライセンスの層に持つ |
| 再配布の条件 | 3.1節。利用の制限を強制できる条項として課すこと、規約の写しを渡すこと、変更したファイルにその旨を示すこと、決まった一文の`Notice`ファイルを添えること |
| 扱い | 候補。カタログには載せていない。載せるなら既定にはしない。アプリの中で動かすには`native/translate-onnx`にdecoder-onlyの生成を足す必要があり、重みはプロジェクトが変換して規約を添えて公開する形を推奨した（公開は保守担当者が決める）。規約の写しを添えていない第三者の変換からは取得しない |

2026-11-19の追記：保守担当者はLLM用の実行基盤で動かすと決めた（ADR-015）。段階3では、利用者が自分のGGUFのファイルを翻訳のカタログに追加し、llama.cppのサーバー（下の節）で動かせるようにした。組み込みの項目はまだ載せていない。カタログの取得でGemmaの利用規約に従う翻訳のモデルは、同意とは別に規約の確認（`gemma_terms`）を求める。Irodori-TTS v4 Largeにはこの確認を付けない（翻訳のモデルだけに限ると2026-11-19に決めた）。同意画面のライセンスと規約のリンクは今までどおり示す。

### llama.cppのサーバー（2026-11-19、ADR-015の段階3）

翻訳のLLMを動かす`llama-server`。同梱しない。利用者が同意したときだけ、固定のリリースのアーカイブを取得して`vc_runtimes/llamacpp-vulkan/`の`lib/`に必要なファイルだけを取り出す。出すのはVulkan版だけである。版、大きさ、SHA-256は[モデルの取得](model-downloads.md#llamacppのサーバーの取得)の表にある。

| 項目 | 内容 |
|---|---|
| 取得元 | GitHubの`ggml-org/llama.cpp`のリリース b12125（2026-11-04）。`github.com`から`release-assets.githubusercontent.com`へ転送される |
| llama.cppとggml | MIT（Copyright (c) 2023-2026 The ggml authors）。Linuxのアーカイブは`LICENSE`として持つ。Windowsのアーカイブにはこの文がないので、確認の画面はタグの`LICENSE`へリンクする |
| `libomp.dll`（Windowsだけ） | LLVMのOpenMPのランタイム。Apache-2.0 WITH LLVM-exception（古いコードはNCSAとMITの二重）。アーカイブの`LICENSE-LLVM-OpenMP`を`lib/`に取り出す |
| サーバーのライブラリに含まれるもの | 2026-11-19にバイナリの文字列で確かめた。cpp-httplib（MIT）、nlohmann/json（MIT）、WindowsではBoringSSL（Apache-2.0と、OpenSSLとISCのライセンス）。これらのライセンスの文はアーカイブにない |
| Linuxで使うシステムのライブラリ | `libssl.so.3`と`libcrypto.so.3`（OpenSSL 3、Apache-2.0）、`libgomp.so.1`（GCCの実行時ライブラリの例外付きGPL-3.0）、Vulkan版は`libvulkan.so.1`。アプリは取得も同梱もしない |
| 取り出さないもの | CLI、量子化やベンチマークの道具、RPCのサーバー（`ggml-rpc`）、マルチモーダルの道具 |
| 扱い | アプリの配布物には入らない。利用者が提供元から直接取得する。確認の画面にライセンスと「ASTAROTの配布物ではない」ことを書いた |

## Silero VADの同梱（2026-11-15）

マイクとスピーカーの文字起こしで発話区間を見つけるSilero VADのモデルは、これまでfaster-whisper 1.1.1のパッケージに入っていたものを読み込んでいた。faster-whisperをやめる前提作業として（#288）、同じ2ファイルをアプリの一部として同梱する。確率の計算は変わらない。

| 項目 | 内容 |
|---|---|
| モデル | [Silero VAD](https://github.com/snakers4/silero-vad) v5。MIT、Copyright (c) 2020-present Silero Team。ライセンス文はタグv5.1.2のもの |
| 2グラフへの分割 | [faster-whisper](https://github.com/SYSTRAN/faster-whisper)。MIT、Copyright (c) 2023 SYSTRAN。v1.1.1（commit `9e657b47cb71ed7aa32ce115ef0dca953ca39ae5`）のファイルを無加工で使う。PyPIのwheel（SHA-256 `5808dc33…`）と照合した |
| ファイル | `silero_encoder_v5.onnx` 713,415 bytes、`silero_decoder_v5.onnx` 532,505 bytes。SHA-256は[通知](https://github.com/kein5/astarot/blob/v0.5.2/licenses/silero-vad/NOTICE.md)にあり、読み込むたびに照合する |
| 置き場所 | リポジトリは`src-python/models/transcription/silero_vad/`、配布物は`_internal/models/transcription/silero_vad/`。ライセンス文と通知は`licenses/silero-vad/` |

## Outfit（ASTAROTのブランド書体、2026-11-16）

ASTAROTのブランド書体をSpace GroteskからOutfitに変えた。ワードマークはOutfit Boldの字形の輪郭で、ロゴのサブタイトルもOutfitで組む。サブタイトルなどの表示のため、Outfitのフォントファイルをアプリに同梱する（ADR-011の3.2節）。同梱の実装はP1のUIの作業で行い、この時点では配布物にもリポジトリにもフォントファイルはない。

| 項目 | 内容 |
|---|---|
| 書体 | [Outfit](https://github.com/Outfitio/Outfit-Fonts)。SIL Open Font License 1.1、Copyright 2021 The Outfit Project Authors。Reserved Font Nameはない |
| ライセンス文 | 上流のcommit `902773808eb372f70fb34e8946dd1ffe604efc79`の`OFL.txt`を無加工で`licenses/outfit/OFL.txt`に置いた。Google Fontsもこのcommitを取り込んでいる |
| ワードマークに使ったフォント | Google Fontsが配る静的なOutfit Bold（Version 1.100）。SHA-256 `cc3235ab6d698be85a2735d1fd59ba8f73b144cb763c00aaf173b68f0471a9c7`。上流の静的な`Outfit-Bold.ttf`とは輪郭が少し違う |
| 同梱するとき | フォントファイルに`OFL.txt`を添え、`licenses/outfit/NOTICE.md`にファイル名、版、サイズ、SHA-256を足す。OFLはフォント単体での販売を認めないが、ソフトウェアに同梱して再配布することは認める。同梱するときは、著作権表示とライセンス文を添える |

## 音の出来事の検出モデルの候補（2026-11-17、#386）

字幕に`[拍手]`のような注記を付けるために、音の分類モデルの候補を比べた（#386）。どれもアプリにはまだ入れていない。重みは取得しておらず、ライセンスは提供元のリポジトリとモデルカードで確かめた。依存とライセンスの台帳、NOTICE、カタログは変わらない。

| 候補 | 重みの取得元 | 重みのライセンス | 確かめたこと | 扱い |
|---|---|---|---|---|
| CED-Tiny、CED-Mini | [mispeech/ced-tiny](https://huggingface.co/mispeech/ced-tiny/tree/ace276d29dd0bb3f3517b0fa8cf300738c409019) @ `ace276d29dd0bb3f3517b0fa8cf300738c409019`、[mispeech/ced-mini](https://huggingface.co/mispeech/ced-mini/tree/26c3ebcae85d4330f4fc26763f029539a3afcda0) @ `26c3ebcae85d4330f4fc26763f029539a3afcda0` | Apache-2.0（モデルカードの表示） | `model.onnx`はTinyが6,681,767 bytes（SHA-256 `3890f227660be71886ff48633d11a731993e0206db8a486781412c28a0873435`）、Miniが10,890,069 bytes（SHA-256 `2a86374dbe1fa03e96b0acf6a02618ac71852d12aa3d72a030b062ff1e5c5434`）。リポジトリにLICENSEファイルはなく、同じリポジトリの`modeling_ced.py`は「Copyright 2023 Xiaomi Corporation and The HuggingFace Inc. team」のApache-2.0。ログインは要らない（`gated: false`）。学習用のコード（[RicherMans/CED](https://github.com/RicherMans/CED)）はGPL-3.0なので、そこからコードを写さない | **推奨**。Tinyを同梱の第一候補にする。同梱するときは、Apache-2.0の全文と上の著作権表示を`licenses/`に置き、NOTICEにファイル名、revision、サイズ、SHA-256を足す |
| EfficientAT（`mn10_as`など） | [fschmid56/EfficientAT](https://github.com/fschmid56/EfficientAT)のGitHub Release `v0.0.1` | MIT（リポジトリ） | 重みに別の条件の記載はない。ONNXは公開されておらず、自分で変換する | 予備の候補 |
| PANNs（CNN14、MobileNetV1） | [Zenodo 3987831](https://zenodo.org/records/3987831) | CC-BY-4.0（重み）。コードはMIT | 帰属表示があれば同梱できる。ONNXは自分で変換する | 精度とサイズで劣るので採らない |
| YAMNet | `storage.googleapis.com/audioset/yamnet.h5`（[tensorflow/models](https://github.com/tensorflow/models/tree/master/research/audioset/yamnet)） | Apache-2.0（リポジトリ） | 取得元に版の固定がなく、Keras 2でしか読めない。ONNXは自分で変換する | 精度が低いので採らない |
| BEATs | [microsoft/unilm](https://github.com/microsoft/unilm/tree/master/beats)のREADMEにあるOneDriveのリンク | MIT（リポジトリ）。重みに別の条件の記載はない | OneDriveのリンクは版とハッシュを固定できず、カタログの条件に合わない | 採らない |
| AST | [MIT/ast-finetuned-audioset-10-10-0.4593](https://huggingface.co/MIT/ast-finetuned-audioset-10-10-0.4593) | BSD-3-Clause | 330 MB。常に動かすには重い | 採らない |
| d1-omni-600M、d1-Omni-2B | [LiquidAI/d1-omni-600M](https://huggingface.co/LiquidAI/d1-omni-600M/tree/02b55d7076f15129e59ab3f94783f32c4b088674) @ `02b55d7076f15129e59ab3f94783f32c4b088674`、[LiquidAI/d1-Omni-2B](https://huggingface.co/LiquidAI/d1-Omni-2B/tree/51918b53052eacfd24062f99f13556c3c56fcf63) @ `51918b53052eacfd24062f99f13556c3c56fcf63`。公式のGGUF版とONNX版（2Bだけ）もある | LFM Open License v1.0 | 下の「d1の条件」を参照 | 既定にも同梱にもしない。カタログに載せるかは保守担当者が決める |

**d1の条件**：2026-11-17に両リポジトリの`LICENSE`を読んだ。600Mと2Bの文面は空白を除いて同じだった（600M 10,572 bytes、2B 10,574 bytes）。Apache-2.0をもとにした許諾で、再配布の条件はライセンスの写しを渡すこと、変更したファイルに変更の旨を示すこと、`NOTICE`ファイルがあればその表示を残すことである（4節）。5節で、年間売上が1000万米ドル以上の法人による商用の利用は許諾の外になる。この条件は配布する側だけでなく、使う側の一人ひとりに及ぶ。VRCT-VOXが同梱すると、該当する法人の利用者は許諾なしで使うことになる。同じ形の売上の条件を持つdrama-3も、載せるかどうかを保守担当者の判断にした（上の「speech.cppの読み上げモデルの追加」）。OSIのライセンスではないので、既定にはしない。

**AudioSetのラベル**：CED、EfficientAT、PANNs、YAMNet、BEATs、ASTは、どれもAudioSetで学習した527種（YAMNetは521種）の分類を返す。AudioSetのデータはCC BY 4.0、ラベルの体系（ontology）はCC BY-SA 4.0で配られている（[AudioSetのダウンロードの頁](https://research.google.com/audioset/download.html)）。CEDの`config.json`にはラベルの名前が入っている。ラベルの一覧をファイルとして同梱するときは、ontologyの帰属とCC BY-SA 4.0をNOTICEに書く。学習に使われたYouTubeの音声そのものの権利は、どのモデルの提供元も扱っていない。

**実測（2026-11-17）**：取得の承認を受けて、CED-Tiny、CED-Mini、d1-omni-600M（公式のGGUF Q8_0、llama.cpp b12445）をESC-50で比べた。結果は#386のコメントにある。CEDの2つの`model.onnx`は、上の表のサイズとSHA-256に一致した。ESC-50（[karolpiczak/ESC-50](https://github.com/karolpiczak/ESC-50) @ `33c8ce9eb2cf0b1c2f8bcf322eb349b6be34dbb6`）は全体がCC BY-NC 3.0で、クリップごとに別の条件もある。評価にだけ使い、リポジトリにも配布物にも入れない。測定のあとで、ESC-50とd1のファイルは消した。

## speech.cppの読み上げモデルの追加（2026-11-16）

speech.cppの読み上げで選べるモデルを増やした。どれも配布物には含めない。利用者が同意画面でライセンスとサイズを確認してから、Hugging Faceの固定revisionからこのPCへ取得する。取得するファイルは、speech.cppがそのモデル名で取得するもの（`speech models --json`の既定の型）と同じで、サイズとSHA-256もそれと一致させた。revision、サイズ、SHA-256は0.10.0と同梱の0.11.0で変わらない。

| speech.cppの名前 | カタログのID | 取得元とrevision | ファイル | ライセンス | 扱い |
|---|---|---|---|---|---|
| `irodori-tts-mf` | `irodori-v41-f16`、`irodori-v41-q8` | 既存 | 既存 | MIT + Apache-2.0 | 変更なし |
| `qwen3-tts-0.6b` | `qwen3-06b-q8`、`qwen3-06b-q5` | 既存 | 既存 | Apache-2.0 | 変更なし |
| `irodori-tts` | `irodori-v41-small-f16` | [sakasegawa/Irodori-TTS-v4.1-Small-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4.1-Small-GGUF/tree/66fe2cde1973fd44e7202fbe36df722103958188) @ `66fe2cde1973fd44e7202fbe36df722103958188` | `Irodori-TTS-859M-v4.1-F16.gguf`、1,905,903,936 bytes、SHA-256 `f334932bdf166579bada0a3c8bdabb7199af85682fdcefb6f1cb7e444f5c75b3` | MIT（モデル、codec）+ Apache-2.0（codecの基盤） | 追加 |
| `irodori-tts-large` | `irodori-v4-large-q8` | [sakasegawa/Irodori-TTS-v4-Large-GGUF](https://huggingface.co/sakasegawa/Irodori-TTS-v4-Large-GGUF/tree/79cae5947a97e941c62912749e1387c8b35ec16b) @ `79cae5947a97e941c62912749e1387c8b35ec16b` | `Irodori-TTS-3.4B-v4-Q8_0.gguf`、3,875,154,272 bytes、SHA-256 `836a2deda5115e4400d25674612ff30d704a358d0b16cf96a3eb510dc416bc4e` | Gemma Terms of Use（禁止用途のポリシーを含む）+ MIT + Apache-2.0 | 追加。既定にしない |
| `qwen3-tts-1.7b` | `qwen3-17b-q8` | [sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF](https://huggingface.co/sakasegawa/Qwen3-TTS-12Hz-1.7B-CustomVoice-GGUF/tree/a72e6c6575d67652488cdffc1c863215a9899978) @ `a72e6c6575d67652488cdffc1c863215a9899978` | `Qwen3-TTS-12Hz-1.7B-CustomVoice-Q8_0.gguf`、2,287,780,352 bytes、SHA-256 `1bc0ef69547c003507b6536639a6080c8856382f4d0963b15d4475528330592d` | Apache-2.0 | 追加 |
| `drama-3` | なし | [sakasegawa/drama-3-GGUF](https://huggingface.co/sakasegawa/drama-3-GGUF/tree/9a01354d04ab6eb521bc9cdfc56ab6824c474af2) @ `9a01354d04ab6eb521bc9cdfc56ab6824c474af2` | 既定の`Drama-35B-A3B-v3-Q4_K.gguf`で20,787,264,352 bytes | Fish Audio Community License 1.0 | 対象外 |

どのリポジトリも取得にログインは要らない（2026-11-16にHugging FaceのAPIで`gated: false`を確認）。

**Irodori-TTS v4 Large**：文章と説明を読むエンコーダーがGoogleの`google/t5gemma-2-1b-1b`に由来するので、モデルとGGUFはGemma Terms of Useに従って配布されている。2026-11-16にリポジトリ内の`GEMMA_TERMS_OF_USE.md`と`NOTICE`を確認した。この規約は利用を商用と非商用で分けておらず、再配布も認める。再配布するときは、規約の写しを渡し、禁止用途の制限を受け手にも拘束力のある条件として課し、変更したファイルにその旨を示し、`NOTICE`の表示を添える条件がある（3.1節）。Googleは規約違反と考える利用を制限できる（3.2節）。ASTAROTはファイルを再配布せず、利用者が提供元から直接取得するので、再配布の条件は当てはまらない。ただし禁止用途のポリシーは利用者の使い方に及ぶ。そこで同意画面に、Gemmaの規約と禁止用途のポリシーに従うことを書き、`GEMMA_TERMS_OF_USE.md`、`GEMMA_PROHIBITED_USE_POLICY.md`、`LICENSE-MIT`、`LICENSE-APACHE-2.0`へのリンクを個別に示す。OSIのライセンスではないので既定にはせず、一覧の最後に置いた。モデルカードには、無断の声の模倣やなりすまし、誤情報の生成の禁止も書かれている。公式の実行環境は聞こえない透かし（SilentCipher）を入れるが、speech.cppは入れない、とモデルカードにある。

**drama-3を対象外にした理由**：Fish Audio Community License 1.0（2026-10-13版）を2026-11-16に読んだ。研究と非商用の利用は無料だが、商用の利用は年間売上が50万米ドル未満の間だけ認められる。さらに、音声合成を第三者に使わせる場合は、規約と同等以上の制限を拘束力のある条件で相手に課す義務があり、製品や説明に「Built with Fish Audio」を目立つように示す義務もある。ASTAROTが取得を案内すると、この義務を誰が負うのかを判断する必要がある。その判断は独断でしない。既定の型でも20.79 GB、上流の測定でGPUメモリを約21 GiB使い、VRChatと並べて動かす前提にも合わない。条件を確認したうえで載せるかどうかは、保守担当者が決める。

同意画面で、Hugging Face上のライセンスファイルへのリンクをファイル名で示すようにした。1つのモデルに複数の条件があっても、どれがどの文書か区別できる。

## RVCの声のモデルの候補（2026-11-17、#383）

カタログに足すRVCの声のモデルの候補を調べた。調べただけで、カタログ（`catalog.py`、`native/ops/src/downloads/catalog.rs`）は変えていない。確認した点は次の3つ。

- ライセンス：無料で使えるか。非商用などの制限があるか。
- 配り方：利用者の同意を得て提供元から取得する形と合うか。今のカタログはHugging Faceの固定revisionから1ファイルずつ取得し、ZIPは展開しない（`native/ops/src/downloads/transport.rs`の`HOSTS`）。
- 声の権利：誰の声を学習したか。その人の許諾があるか。人物やキャラクターの声を無許諾で学習したモデルは対象外にする。

Hugging Faceのファイルの大きさとSHA-256はAPIが示すLFSの値を2026-11-17に読んだもの。作者のサーバーのZIPの大きさはHEADの応答の`Content-Length`。どちらもファイルは取得していない。

### カタログの形に合い、判断を待つもの

| モデル | 取得元とrevision | ファイル | ライセンス | 声の出どころ | 扱い |
|---|---|---|---|---|---|
| Saisho Utane · RVC v2（既存の`rvc-saisho`） | [Saisho-Utane/Saisho-Model-RVC](https://huggingface.co/Saisho-Utane/Saisho-Model-RVC/tree/7a61b17e4f014fc5013a489f2b5cd3a7ee9e2b1a) @ `7a61b17e4f014fc5013a489f2b5cd3a7ee9e2b1a` | 変わらない（[モデル取得](model-downloads.md#固定カタログ)） | CC BY 4.0 | 作者本人の声と自前のデータセット（作者のカード） | 載せたまま。2026-11-17もリポジトリの最新revisionはこの値 |
| 愛想良い系少女の声 5種風味パック（ちはや神社、製作：鶴乃） | [aa444rt/RVC_V2_models_5_japanese_womens](https://huggingface.co/aa444rt/RVC_V2_models_5_japanese_womens/tree/944f947d44a77b7f67509cd4f8f30333a1009548) @ `944f947d44a77b7f67509cd4f8f30333a1009548`。第三者による転載 | `V2-AISO-HOWATTO.pth` 55,074,309 bytes `8fc32652b8ec472615af3f6661a50a195dd54990e0f517bd0dbd66db59813146`、`V2-AISO-KAKKOII.pth` 55,074,309 bytes `ae33b60655a59ecb37135892ed4a95ba326b412d6589dea251fced95e18aef31`、`V2-AISO-SARASARA.pth` 55,074,757 bytes `ff8c3058dc6ef17f46bd178190cd38fdf46fc06f1d47c12fae55a0cc54398a4e`、`V2-AISO-SITTORI.pth` 55,074,309 bytes `7696d020ced92d9d5502ca40943ee7d35120988a92b70909fa099fc4e24a8477`、`V2-AISO-SYAKITTO.pth` 55,074,757 bytes `569257d45848dada4ba604dfb9a60496d3043eb112e82c81d71eb37be942be50`。共用の`.index`はダミー（2,556,043 bytes、検索の割合を0にする前提） | MIT（モデル、index、アイコン、サンプル音声） | 同梱の`説明書.txt`に、10人の女性の会話の録音をマージした実在しない人物の声で、全員が「AI化、NSFW、R18Gを含めた著作権関係の放棄」をしたとある | 判断待ち（下の1） |
| Nepali RVC Voices v1（4声） | [ampixa/nepali-rvc-voices-v1](https://huggingface.co/ampixa/nepali-rvc-voices-v1/tree/f9b58227fcb9e85b2435b514947d8c672e40dee1) @ `f9b58227fcb9e85b2435b514947d8c672e40dee1` | `voices/ne_rvc_{f01,f02,m01,m02}/*_v1.pth` 各57,584,861 bytes と`.index` 200,923,939〜274,905,539 bytes。SHA-256はリポジトリの`voices.json`と一致 | CC BY 4.0（モデル）。学習データの[IndicVoices-R](https://huggingface.co/datasets/ai4bharat/indicvoices_r)もCC BY 4.0 | IndicVoices-Rの匿名の話者。[論文](https://proceedings.neurips.cc/paper_files/paper/2024/file/7dfcaf4512bbf2a807a783b90afb6c09-Paper-Datasets_and_Benchmarks_Track.pdf)は元のIndicVoicesで話者から明示の同意を得たと書く。カードは実在の人物として示すことや、聞き手をだますことを禁じる | 判断待ち（下の2） |

### 配り方が今のカタログに合わないもの

| モデル | 取得元 | ライセンスと配り方の条件 | 声の出どころ | 扱い |
|---|---|---|---|---|
| [つくよみちゃん公式RVCモデル](https://tyc.rei-yumesaki.net/work/software/rvc/) 1.0.0 | 作者のサーバーのZIP（`tyc-rvc.zip`、255,700,053 bytes。HEADで確認） | [独自の規約](https://tyc.rei-yumesaki.net/work/software/rvc/terms/)。個人・法人、営利・非営利を問わず無料。クレジットが要る。単品・無改変の再配布は原則禁止。自作のソフトへの同梱は、配布ページへのリンク、規約の同梱、無料のおまけとして扱うこと、使う前に説明とクレジットを示すことを条件に認める。政治・宗教の活動や実在の人物への攻撃などには使えない | 作者の夢前黎さんが自分の声だけを学習させた（規約のページ） | 取得元がHugging Faceでなく、ZIPなので、今の仕組みでは取得できない（下の3）。用途の制限があるので既定にはしない |
| [あみたろの声素材工房のRVCモデル](https://amitaro.net/synth/rvc/)（はきはき、るんるん、よふかし、ささやき） | 作者のサーバーのZIP（はきはきは421,620,163 bytes。HEADで確認） | 商用も含めて無料、クレジットが要る。転売・再配布と、第三者のサービスへの登録を禁じる。自作のソフトへの組み込みは事前に相談するよう求める。性的な表現などに使えない | あみたろさん本人が自分のコーパスの読み上げで学習した | 権利者への相談がないので入れない（下の4） |
| [RVC_v2_Rio](https://huggingface.co/Alpha-Humana/RVC_v2_Rio/tree/ffcb30eb5994e5d8162abb59887d94ff08dc8b60) 1.1 | Hugging FaceのZIP（`RVC_v2_Rio_1.1.zip`、85,711,967 bytes、`57a904d565ee3520a81f872f4d7e59d6916fb9f6b4fdedc907e65dad370f577f`） | CC BY 4.0 | カードに「my own voice」とあるだけ（男性、20代半ば） | ZIPなので今の仕組みでは取得できない（下の3）。カードが短く、声の出どころは作者の一文だけ |
| [黄琴まひろ RVC学習済モデル](https://booth.pm/ja/items/5014978) 4.0.0 | BOOTHのZIP（取得にログインが要る） | [れぷりかどーるの個別利用規約](https://replicadoll.studio.site/terms-of-service/rvc)。ページがスクリプトで描画され、本文を読めなかった。検索の抜粋では商用利用とソフトウェアに組み込んでの再配布を認める | キャラクターの声の担当は作者。学習データの内訳と提供者の許諾は確かめられなかった | 保留。規約の本文と学習データを確かめるまで入れない |
| [VCTK話者のモデル](https://huggingface.co/Nekochu/RVC-VCTK_Voice-sample)（Nekochu） | Hugging Faceの単体の`.pth`と`.index`。形は合う | カードはApache-2.0。学習データの[VCTK 0.92](https://datashare.ed.ac.uk/handle/10283/3443)はCC BY 4.0だが、カードにVCTKへの帰属の表示がない | VCTKの話者。コーパスは声の複製の研究用に作られたが、話者の同意の範囲を示す一次資料は見つからなかった | 保留（下の5） |

### 対象外にしたもの

| モデル | 理由 |
|---|---|
| VCClientのサンプル（[wok000/vcclient_model](https://huggingface.co/wok000/vcclient_model)のつくよみちゃん、あみたろ、黄琴まひろ、黄琴海月、刻鳴時雨） | どの`terms_of_use.txt`も「本モデルは、VCClient上でのみ使用可能です。」とする |
| [RinneVoiceSet](https://huggingface.co/RinneAi/RinneVoiceSet) | 音声モデルの二次配布を禁じる。声の主と同意について書いていない。ZIPだけ |
| [刻鳴時雨のRVCモデル](https://huggingface.co/yasyune/Shigure_Tokina_RVC)（yasyune） | モデルのライセンスがない。作ったのは権利者でない第三者。コーパスの追記が配布を認めるのは、声の高さを変えて学習したモデルと、マージしたモデルだけ |
| [RVCgirls/RVC-japanese](https://huggingface.co/RVCgirls/RVC-japanese) | 中身は実行環境のパッケージ（4〜18 GBのZIP）で、声のモデルではない |
| [kuwacom/RVC-Models](https://huggingface.co/kuwacom/RVC-Models) | カードが私用に限るとする |
| Hugging Faceの検索でライセンスの表示がCC0、CC BY、MIT、Apache-2.0の残り（2026-11-17に460件） | ほとんどがアニメやゲームのキャラクター、歌手、配信者などの名前で、本人や権利者の許諾を示していない。ライセンスの表示は、学習した声の権利を示さない |

### 判断が要ること

1. AISOの5種を載せるか。ライセンスと声の提供者の権利放棄は同梱の`説明書.txt`にある。ただし元の[BOOTHのページ](https://chihaya369.booth.pm/items/4701666)は2026-11-17に非公開で、Hugging Faceの転載が元の配布物と同じかを確かめられない。権利放棄は配布者の記載だけである。F0を使わない40 kHzのv2モデルで、`native/rvc-runtime`は乱数の重みでしか試していない形なので、載せるなら実物で聞いて確かめる。
2. Nepali RVC Voices v1を載せるか。ライセンスと同意の記録はそろっている。ただし同意は元のIndicVoices（音声認識のデータ）で取ったもので、声の複製を明示した同意かは論文から読み取れない。80エポックの試作と作者が書いていて、日本語の入力での品質は未確認。載せるなら、ampixaとIndicVoices-Rへの帰属を同意画面と[NOTICE](../../NOTICE.md)に書く。
3. ZIPと作者のサーバーからの取得を足すか。つくよみちゃんとRioはこれがないと載せられない。足すなら、取得先の追加、ZIPの固定の大きさとSHA-256、展開するファイルの一覧と検査を、`transport.rs`とカタログの両方で設計する。つくよみちゃんは、規約が求める説明とクレジットを使う前に示す必要もある。
4. 権利者に相談するか（あみたろなど）。権利者への連絡は、指示があるまで行わない。
5. VCTKの話者のモデルをどう扱うか。話者の同意の範囲を示す資料が見つかるまで保留する。

## 話者分離モデル（2026-11-13）

ゲーム音声の字幕で話者を区別するために、取得できるモデルへNemotron 3 Diarization（Q8_0）を足した。配布物には含めない。利用者が同意画面で確認してから、Hugging Faceの固定revisionからこのPCへ取得する。

| 項目 | 内容 |
|---|---|
| 提供元 | NVIDIA（[nvidia/Nemotron-3-Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)）。GGUFへの変換はsakasegawa |
| 取得元 | [sakasegawa/Nemotron-3-Diarization-GGUF](https://huggingface.co/sakasegawa/Nemotron-3-Diarization-GGUF/tree/9096d41cb78bba7ac882b96d453e25239eac692b) @ `9096d41cb78bba7ac882b96d453e25239eac692b` |
| ファイル | `Nemotron-3-Diarization-99M-Q8_0.gguf`、106,179,488 bytes、SHA-256 `336df6350dce2ea5ff06aa6e2b249d331a859ced13305fbb45c44bdb3c0abe20` |
| ライセンス | [OpenMDW-1.1](https://openmdw.ai/license/1-1/)。リポジトリに`LICENSE.OpenMDW-1.1`がある。取得にログインは要らない |

2026-11-13にOpenMDW-1.1の本文を読んだ。モデルと関連物を制限なく扱える許諾で、配布するときは契約の写しと著作権表示・出所の表示を残す条件である。特許や著作権の侵害を主張する訴訟を起こすと許諾が終わる。出力の利用には制限も義務も課さない。ASTAROTはこのモデルを再配布しないので、配布時の条件は当てはまらない。同意画面ではモデルカードとリポジトリ内のライセンス文へのリンクを示す。

元のモデルカードは学習データに日本語を挙げていない。日本語での精度は提供元も変換者も公表していない。この条件と手元での試験の結果は[話者分離の選定と試験](../records/speaker-diarization-2026-11-13.md)に記録した。

候補のうち、Streaming Sortformer v2.1（NVIDIA Open Model License）とMultitalker Parakeet（同）は採用していない。Sortformer v1（CC-BY-NC-4.0）は非商用なので候補から外した。pyannoteのモデルは取得にログインと利用規約への同意が要るので、カタログに載せられない。

## speech.cppの音声認識モデル（2026-11-16）

同梱のspeech.cpp 0.11.0が扱う認識モデル7種を、取得できるモデルに加えた（量子化の種類ごとに31件）。配布物には含めない。利用者が同意画面で確認してから、Hugging Faceの固定revisionからこのPCへ取得する。revision・容量・SHA-256はspeech.cppのカタログの値で、モデルごとの表は[licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md)にある。

| モデル | ライセンス | 確認したこと |
|---|---|---|
| Qwen3-ASR 0.6B / 1.7B | Apache-2.0 | GGUF版と元のモデル（Qwen）のカードが一致 |
| ReazonSpeech v2 | Apache-2.0 | 元のモデル（reazon-research）と一致。学習に使ったコーパスには別の条件があるが、取得も提供もしない |
| Parakeet TDT-CTC 0.6B ja | CC BY 4.0 | 元のモデル（NVIDIA）と一致。モデルを共有するときはクレジットとライセンスへのリンクが要る。同意画面の注意書きで伝える |
| Parakeet TDT 0.6B v3 | CC BY 4.0 | 同上 |
| Haas-ja v1.0 | Apache-2.0 | 以前から取得できたQ8_0と同じrevision。ほかの種類も同じリポジトリ |
| Nemotron 3.5 Transcribe 30B-A4B | OpenMDW-1.1 | 話者分離モデルと同じ契約（上の節）。リポジトリの`LICENSE`がNVIDIAの著作権表示を含む |

2026-11-16に、固定revisionのモデルカードと元のモデルのカードで確かめた。どれもHugging Faceのアクセス制限（gated）がなく、ログインや利用規約への同意は要らない。非商用の制限もない。ライセンスを理由に外したモデルはない。Nemotron 3.5 Transcribeはいちばん小さいファイルでも約19 GBある。同意画面の注意書きで容量とメモリーの大きさを示し、既定では選ばない。

## Parakeet TDT-CTC 0.6B ja dialogue（2026-12-04）

2026-12-04の決定（PR #1800の判断4と5）で、speech.cpp 0.11.4がカタログに足した`parakeet-tdt_ctc-0.6b-ja-dialogue`を、取得できる認識モデルに加えた（量子化の種類ごとに5件）。上のモデルと同じく配布物には含めず、利用者が同意画面で確認してから、Hugging Faceの固定revisionから取得する。行は[licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md)にある。

| モデル | ライセンス | 確認したこと |
|---|---|---|
| Parakeet TDT-CTC 0.6B ja dialogue | CC BY 4.0 | GGUF版（`sakasegawa/parakeet-tdt_ctc-0.6b-ja-dialogue-GGUF`の`e61a8410`）、変換元のDeNAのモデル（`dena-ai/parakeet-tdt_ctc-0.6b-ja-dialogue`の`839ce250`）、NVIDIAの元のモデル（`nvidia/parakeet-tdt_ctc-0.6b-ja`）が一致。モデルを共有するときは、DeNAとNVIDIAのクレジットとライセンスへのリンクが要る。同意画面の注意書きで伝える |

2026-12-04に、固定revisionのモデルカードとHugging FaceのAPIで確かめた。2つのリポジトリはどちらもアクセス制限（gated）がなく、`license:cc-by-4.0`が付いていて、ログインや利用規約への同意は要らない。非商用の制限もない。DeNAのカードは学習のデータ（CC0 1.0のCommon Voice v27、CC BY 4.0のFLEURS、DEMAND、MUSAN、MITのIrodori-TTS v4.1 Smallで作った音声）を挙げ、法令や他人の権利を侵す使い方をしないよう求めている。アプリは学習のデータを提供も取得もしない。名前が取得するQ8_0のファイルは661,012,608バイト、SHA-256は`d0239343…`で、speech.cpp 0.11.4のカタログとモデルカードの値と同じである。同じカタログにある`haas-ja-v1.0-dialogue`と、Nemotron 3.5 ASR Streamingの2つは加えなかった。決定は精度で選んだもので、ライセンスで外したものではなく、ここでは審査していない。

## Cohere Transcribe 2.0とIrodori-TTS v5（2026-12-09）

speech.cpp 0.15.0への更新にあわせて、そのカタログに増えたモデルのうち3つを審査し、取得できるモデルに加えた。上のモデルと同じく配布物には含めず、利用者が同意画面で確認してから、Hugging Faceの固定revisionから取得する。行は[licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md)にある。

| モデル | カタログID | ライセンス | 確認したこと |
|---|---|---|---|
| Cohere Transcribe 2.0（`cohere-transcribe-2.0`） | `cohere-transcribe-20-q8`とほかの4種類 | Apache-2.0 | GGUF版（`sakasegawa/cohere-transcribe-2.0-GGUF`の`2216e3e0`）はApache License 2.0を`LICENSE`として置き、変換元のCohere Labsのモデル（`CohereLabs/cohere-transcribe-2.0`の`48365bd7`）はメタデータと「Terms of Use」でApache-2.0と示す |
| Cohere Transcribe 2.0 Nano（`cohere-transcribe-2.0-nano`） | `cohere-transcribe-20-nano-q8`とほかの4種類 | Apache-2.0 | `sakasegawa/cohere-transcribe-2.0-nano-GGUF`の`4155e4a6`と`CohereLabs/cohere-transcribe-2.0-nano`の`5c711e69`で同じ |
| Irodori-TTS v5 Small（`irodori-tts-v5`） | `irodori-v5-q8` | MIT（モデル、codec）+ Apache-2.0（codecの基盤） | GGUF版（`sakasegawa/Irodori-TTS-v5-Small-GGUF`の`2ee8d8a2`）は`LICENSE-MIT`と`LICENSE-APACHE-2.0`を置く。変換元はAratakoの`Aratako/Irodori-TTS-v5-Small`（MIT）とSemantic-DACVAE-Japanese-32dim（MIT）で、codecの基盤の`facebook/dacvae-watermarked`はApache-2.0である |

2026-12-09に、固定revisionのモデルカードとHugging FaceのAPIで確かめた。どのリポジトリもアクセス制限（gated）がなく、ログインや利用規約への同意は要らず、商用の利用を制限しない。CohereのカードはApache-2.0に利用の方針を足していない。Irodori-TTS v5 Smallのカードには、v4.1と同じ倫理上の制限がある。本人の同意のない声の模倣をしない、誤解を招く合成音声を作らない、文章だけから作った声が偶然実在の人に似ることがある、誤用に責任を負わない、の4つである。同意画面の注意書きで、v4.1と同じように伝える。文章と説明文のエンコーダーは`sbintuitions/modernbert-ja-310m`（MIT）から始めている。学習のデータの説明文は`Qwen/Qwen3.6-35B-A3B`と`google/gemma-4-26B-A4B-it`で書き直していて、このGemma 4のモデルはHugging FaceのメタデータでApache-2.0なので、Irodori-TTS v4 Largeと違ってGemmaの利用規約はかからない。Aratakoのカードによると、公式の実行環境は聞こえない透かし（SilentCipher）を入れるが、speech.cppは入れない。

Cohereの2つは、speech.cppのカタログの種類ごとに5件ずつ置き、大きさとSHA-256はspeech.cpp 0.15.0の示す値である。Irodori-TTS v5は、ほかのIrodoriの項目が1〜2種類であるのに合わせて、名前が取得するQ8_0のファイル（1,658,369,632バイト、SHA-256は`b7e32a22…`）だけを置き、v4.1の項目は残す。Aratakoがv5を公開しているのはv5-Smallだけで、Hugging Faceに`Aratako/Irodori-TTS-v5`はないので、大きいv5は審査の対象がなかった。3つとも既定にはせず、ほかのモデルの代わりにも勧めない。それはこの更新のプルリクエストで判断を待つ。`haru-122b-preview`は、ADR-018にあるとおり審査していない。

## speech.cpp 0.18.1（2026-12-15）

2026-12-15の決定により、公開から14日を待たずにこの版（コミット`ba2ccb8b096f244771fa3777b868911f595cb5ee`）を採用した。3種類のZIPは公式のチェックサムと一致した。Windowsでは`speech.exe`と同じ場所にGGMLのDLLを12個入れる。[ハッシュの一覧](../../native/speech-server/windows-dlls.json)にはローダー、基本ライブラリ、CPU用の9種類とVulkan用の1種類を載せた。GGMLのリビジョンとMITライセンスに変更はない。`speech.dll`、Vulkanのローダーとドライバーは同梱しない。

## speech.cpp 0.18.0とKanaria v1.0（2026-12-14）

2026-12-14の決定により、speech.cpp 0.18.0（コミット`88790e3c3e4b7879bbc090d9d524b5a499ddf9a3`）は例外として公開から14日を待たずに採用した。3つのZIPのハッシュは公式の一覧と一致した。ライセンス、同梱する依存ライブラリ、ggmlのリビジョンは0.16.0から変わっていない。

Kanariaの出典と帰属は[審査記録](../../licenses/speechcpp-models/NOTICE.md)にある。5形式とも容量とSHA-256が固定した版の値と一致した。利用者が同意すると取得できる。[KLab-ASRのモデルカード](https://huggingface.co/TUT-SLP-lab/KLab-ASR-v1.0/blob/6091f0c81019a09062e80c9940a5fc718e31b4df/README.md)には非商用の研究目的に限るとある。一般の会話に使えるか確認できるまで取得一覧には載せない。

## Irodori-TTS v5 Small MF（2026-12-11）

speech.cpp 0.16.0への更新にあわせて、そのカタログに増えたモデルを審査し、取得できるモデルに加えた。上のモデルと同じく配布物には含めず、利用者が同意画面で確認してから、Hugging Faceの固定revisionから取得する。行は[licenses/speechcpp-models/NOTICE.md](../../licenses/speechcpp-models/NOTICE.md)にある。

| モデル | カタログID | ライセンス | 確認したこと |
|---|---|---|---|
| Irodori-TTS v5 Small MF（`irodori-tts-v5-mf`） | `irodori-v5-mf-q8` | MIT（モデル、codec）+ Apache-2.0（codecの基盤） | GGUF版（`sakasegawa/Irodori-TTS-v5-Small-MF-GGUF`の`6b7f6db8`）は`LICENSE-MIT`と`LICENSE-APACHE-2.0`を置き、文面はv5 SmallのGGUF版と同じである。変換元はAratakoの`Aratako/Irodori-TTS-v5-Small-MF`（MIT、`add78d86`）とSemantic-DACVAE-Japanese-32dim（MIT）で、codecの基盤の`facebook/dacvae-watermarked`はApache-2.0である |

2026-12-11に、固定revisionのモデルカードとHugging FaceのAPIで確かめた。どちらのリポジトリもアクセス制限（gated）がなく、ログインや利用規約への同意は要らず、商用の利用を制限しない。このモデルは、v5 SmallをMeanFlowで蒸留して4ステップで読めるようにしたものである。学習では2026-12-09に審査したv5 Smallを教師にし、条件のエンコーダーは変えておらず、カードは新しい学習データを挙げていない。カードにはv5 Smallと同じ倫理上の制限（本人の同意のない声の模倣をしない、誤解を招く合成音声を作らない、文章だけから作った声が偶然実在の人に似ることがある、誤用に責任を負わない）があり、同意画面の注意書きで伝える。カードは、MeanFlowのコードの参考としてdots.ttsに、公式の実行環境の透かしとしてSilentCipherに謝辞を述べている。どちらもファイルには含まれず、speech.cppは透かしを入れない。このモデルは声の説明（`voice_caption`）を受け付けない。speech.cpp 0.16.0はどの声でも断り、注意書きでもそう伝える。

v5 Smallと同じく、名前が取得するQ8_0のファイル（1,647,491,296バイト、SHA-256は`4f490910…`）だけを置く。ファイルはlayout 5で、speech.cpp 0.15.0は読まない。既定にはせず、v4.1 MFの代わりにも勧めない。それはこの更新のプルリクエストで判断を待つ。

## Pythonの同梱の終了（0.5.0、2026-11-16）

0.5.0から、バックエンドはアプリ（`vrct-vox`）の中で動くRustの中核になり（[中核の統合](core-integration.md)）、配布物にPythonを入れない。PyInstallerの工程（`spec/*.spec`）もやめた。配布物の`_internal`は`tools/app_resources.py`が作り、中身は次のものだけになる。

| パス | 内容 | ライセンス |
|---|---|---|
| `_internal/build/speechcpp/` | 固定版のspeech.cpp（Vulkan版）と依存の通知 | MITと通知の各ライセンス（上の各節） |
| Linuxの`_internal/build/speechcpp-cpu/` | 固定版のspeech.cpp（CPU版）と依存の通知 | 同上（下の「Linuxの2つのspeech.cpp」） |
| `_internal/build/sudachi/` | 読みの辞書SudachiDict fullと`LEGAL`、`LICENSE-2.0.txt` | Apache-2.0（下の「読みの解析器と辞書」） |
| `_internal/build/astarot-rvc-worker(.exe)` | RVCの同梱ワーカー | MIT（ASTAROT自身のコード）。Rustの依存は`licenses/rust` |
| Linuxの`_internal/build/astarot-*` | 音声の補助プログラム（`astarot-voice-gate`など） | ASTAROT自身のコード |
| `_internal/licenses/VRCT/` | `LICENSE`と`NOTICE.md` | |
| `_internal/licenses/rust/` | アプリとワーカーのRustのクレートのライセンス文 | 一覧のとおり |
| `_internal/licenses/nscurl/`（Windows） | インストーラーのNScurlの通知 | 上の節のとおり |
| Linuxの`_internal/config/pipewire/` | PipeWireの設定の例 | ASTAROT自身のファイル |

配布物から消えるもの:

- Pythonの実行環境とPythonのパッケージ（`_internal/licenses/python/`のライセンス文も）。NOTICEの「LGPL and GPL components」の表の部品（libsoxr、OpenCVのFFmpegとGCCのランタイム、zeroconf、Seed-VCのアダプター、PyInstallerのブートローダー）は0.4.xまでの配布物にだけ入る。ソースの提供の約束は、その版の公開から3年間続く。
- Silero VADの同梱（上の節の`_internal/models/transcription/silero_vad/`）。Rustの音声認識がSilero VADを使うことになったら、`tools/app_resources.py`に足し、`licenses/silero-vad/`の通知も同梱する。
- RapidOCRの設定ファイル（`rapidocr/*.yaml`）。Rustの`ocr-runtime`は読まない。
- フォント（`*.ttf`）。0.4.xまではVRの字幕のためにNoto SansのJP・KR・SC・TC（SIL Open Font License 1.1）を`_internal`に入れていた。Rustの中核は書体を同梱せず、利用者のPCの書体を使う（[中核の統合](core-integration.md)の「決まったこと」の「字幕の書体」）。そのため書体のライセンスは配布物に関係しない。Outfitの節はブランドの文字のためのもので、これとは別。
- Sudachiの辞書（SudachiPyの`sudachidict_core`と`sudachidict_full`）。Rustの中核は同じ辞書をsudachi.rsで読む。入れる版は下の「読みの解析器と辞書」の節。

- ONNX Runtime（2026-11-17に決定、#509）。翻訳（`translate-onnx`）とOCR（`ocr-runtime`）は`ort`の`load-dynamic`でONNX Runtimeを実行時に読み込み、プロセスで1つの環境を共有する。配布物には公式のCPU版1.31.0（MIT、Microsoft）を`_internal/onnxruntime`に入れ、ライセンスと`ThirdPartyNotices.txt`を`_internal/licenses/onnxruntime`に置く（`tools/runtime_libraries.py`）。取得元はNuGetの`Microsoft.ML.OnnxRuntime`で、声質変換の実行環境の準備がCPU用に取得するものと同じパッケージ。2026-11-18まではGitHubのリリースのアーカイブから取っていた。取り出すライブラリはそのときとバイト単位で同じ。Linuxの配布物のライセンスの文書だけは、改行がCRLFになった（本文は同じ）。DirectML、CUDA、OpenVINOなどの実行プロバイダの入った版は入れない。0.5.0-beta.4までは何も入れておらず、WindowsではSystem32の古いONNX Runtime（1.17）が読み込まれてOCRのモデル（IR 10）を読めなかった。
- OpenVRのクライアントライブラリ（2026-11-17に決定、#509）。VRのオーバーレイとOCRのVRの映像が実行時に読み込む。0.4.xと同じpyopenvr 2.12.1401のwheel（BSD-3-Clause、Christopher Bruns）から、OpenVR SDK 2.12.14の`libopenvr_api_64`（BSD-3-Clause、Valve Corporation）を`_internal/openvr`に入れる。ライセンスは、Valveの同じ版のもの（`LICENSE`）とpyopenvrのもの（`pyopenvr-LICENSE`）を`_internal/licenses/openvr`に置く。

まだ決まっていないもの（[中核の統合](core-integration.md)の「判断が要ること」）:

- CUDA版（20）。中身は標準版と同じになった。NVIDIAのライブラリは入らない。

Rustのクレートの一覧から`tauri-plugin-shell`とその依存（`os_pipe`、`shared_child`、`encoding_rs`など）が消えた。UIがプログラムを起動しなくなったため。

## 開発に使うPythonを3.14にした（2026-11-18）

開発の道具と試験に使うPythonを3.14にした（`mise.toml`）。配布物にPythonは入らないので（上の節）、配布物とNOTICEの記載は変わらない。`uv.lock`には次のパッケージが増えた。

| パッケージ | 版 | ライセンス | 入れた理由 |
|---|---|---|---|
| `audioop-lts` | 0.2.2 | PSF-2.0 | 3.13で標準ライブラリから外れた`audioop`の代わり。VAD（`src-python/models/transcription/audio_vad.py`）、SpeechRecognitionのフォーク、speech.cppの実時間の試験が使う |
| `standard-aifc` | 3.13.0 | PSF-2.0 | 3.13で外れた`aifc`の代わり。SpeechRecognitionのフォークが使う |
| `standard-chunk` | 3.13.0 | PSF-2.0 | `standard-aifc`の依存（3.13で外れた`chunk`） |

3.14用のwheelがある版にするため、次の3つを上げた。ライセンスは前の版と同じ。

- PyAudioWPatch: 0.2.12.6から0.2.12.8へ（Apache-2.0）
- PyYAML: 6.0.2から6.0.3へ（MIT）
- SudachiPy: 0.6.10から0.6.11へ（Apache-2.0）

### 別のロックを持つ環境（2026-11-19）

自分のロックを持つ環境も3.14にそろえた。どれも配布物には入らない。

- Seed-VCの実行環境（`integrations/seed_vc/`）: Pythonのバックエンド（`src-python/`）が利用者の同意のあとで提供元から取得する環境。0.5.0からの中核は提供していない。3.14のwheelがある版にするため、numpy（1.26.4から2.4.6）、scipy（1.13.1から1.16.3、BSD-3-Clause）、librosa（0.10.2から0.10.2.post1、ISC）、PyYAML（6.0.2から6.0.3、MIT）を上げた。PyTorchのCUDA版は2.10.0のままで、cp314のwheelにした。audioreadが3.13から求める`audioop-lts`、`standard-aifc`、`standard-chunk`、`standard-sunau`（どれもPSF-2.0）が増えた。funasr 1.2.7が挙げる`editdistance`（MIT）は3.14のwheelがなく、funasrは精度の計算でしか使わないので、ロックから外した。
- RVCの参照環境（`native/rvc-runtime/reference/`）: 以前の`integrations/rvc/requirements.in`と同じ依存を`native/rvc-runtime/reference/requirements.in`に移した。numpy、scipy、praat-parselmouth（0.4.6から0.4.7、GPL-3.0-or-later）を上げた。適合の試験の参照を作るためだけの環境で、配布物とアプリの実行には使わない。
- 翻訳モデルを書き出す環境（`tools/translation_onnx/`）: 固定した版のままで、どの依存にも3.14のwheelがある。
- チャットボックスの学習環境（`tools/chatbox_lab/`）: PyTorch 2.9（CUDA 12.6）とtorchvision 0.24（どちらもBSD-3-Clause）にした。どちらも3.14のwheelがある最初の版。

## Pythonのバックエンドを消した（2026-11-20、#285）

Pythonのバックエンド（`src-python/`）と、それだけが使っていたものを消した。配布物には0.5.0からPythonが入っていないので、配布物とNOTICEの部品の表は変わらない。

- `uv.lock`から、アプリの依存とその間接の依存の102のパッケージが外れた（ctranslate2、transformers、rapidocr、SpeechRecognitionのフォーク、PyAudioWPatch、pyinstallerなど）。残ったのは開発の道具と試験の依存で、版は変わっていない。`pyproject.toml`の`cuda`のextraと`linux-build`のグループもなくした。
- `voice-test`のグループに2つ足した。`python-osc` 1.10.2（Unlicense。実機の試験のチャットボックスの補助の試験が使う）と、pyopenvr（`openvr` 2.12.1401、BSD-3-Clause。中核のOpenVRの関数表の写しを照らす試験が使う。配布物の`libopenvr_api_64`はこのwheelから取り出す）。どちらも前はアプリの依存として`uv.lock`にあった。
- Silero VADのONNXのモデル（`src-python/models/transcription/silero_vad/`）とライセンス文（`licenses/silero-vad/`）を消した。0.4.xの配布物の分は、そのタグに残る。
- Seed-VCの統合（`integrations/seed_vc/`、GPL-3.0-onlyの表示のあるファイルを含む）を消した。0.4.xまでの配布物に入っていた分のソースの提供の約束は、上の節のとおり続く。
- 翻訳の比較の道具（`tools/translation_onnx/compare.py`）が照らすCTranslate2のモデルの固定値は、`tools/translation_onnx/ctranslate2_pins.py`に移した。

## 使われていない試験の依存を外した（2026-11-20、#810）

`pyproject.toml`の`voice-test`のグループから、`tests/`、`tools/`、`utils/`のどこからもimportされていなかった4つを外した。開発の試験の依存で、配布物には入らないので、配布物とNOTICEは変わらない。

- `audioop-lts` 0.2.2（PSF-2.0）。上の「開発に使うPythonを3.14にした」の節で足したもの。使っていたVADとSpeechRecognitionのフォークは、Pythonのバックエンドと一緒に消えた。
- `soxr` 1.1.0（LGPL-2.1-or-later）、`websockets` 17.4（BSD-3-Clause）、`requests` 2.34.2（Apache-2.0）。
- `requests`の間接の依存の`certifi`、`charset-normalizer`、`idna`、`urllib3`も`uv.lock`から外れた。
- `tools/dev.py`の`doctor`が確かめるパッケージの一覧からも外した。

## 結合テストの道具（2026-11-20、#821）

画面から中核まで通す結合テスト（ADR-017）のために、開発の依存を足した。どれも配布物には入らないので、配布物とNOTICEは変わらない。

- npmの開発の依存：`@playwright/test` 1.65.0と、その依存の`playwright`と`playwright-core`（どれもApache-2.0）。
- Playwrightのブラウザ（ChromiumとWebKit）は、`python tools/dev.py setup --scope integration`が開発のPCとCIのキャッシュに取得する。リポジトリと配布物には入れない。
- 中核のホスト`native/browser-core-bridge`は試験の道具のクレートで、アプリのビルドに含めない。使う外部のクレート（`tungstenite`、`serde_json`）は、すでに中核が使っている版と同じ。

## 部品のカタログ（2026-11-25）

UIの部品のカタログ（Storybook、`src-ui/views/kit_catalog/`）のために、開発の依存を足した。カタログは開発の道具で、どの依存も配布物には入らないので、配布物とNOTICEは変わらない。

- npmの開発の依存：`storybook` 10.6.7と`@storybook/react-vite` 10.6.7（どちらもMIT）。10.6.7は、2026-11-25の時点で公開から14日たった最新の版（[開発の手引き](../development.md)）。10.6.8は2026-11-20に出た。
- `package-lock.json`に間接の依存が147増えた。137はMITで、ほかはApache-2.0（`aria-query`、`doctrine`）、BSD-2-Clause（`esprima`、`esutils`）、BSD-3-Clause（`source-map` 0.6.1）、BlueOak-1.0.0（`glob`、`minimatch`、`minipass`、`path-scurry`、`lru-cache`）。
- 間接の依存の`glob` 13.0.7と`minimatch` 10.2.6に、osv-scannerが中程度の勧告を2件出す。`osv-scanner.toml`に、例外として理由と見直す日を書いた。

## 部品のカタログのglob 14（2026-12-01）

2026-12-01に、osv.devが`glob`の13.0.5から14.0.6の前までにGHSA-qxr8-q827-836cを公開した（14.0.6で直っている）。これで、部品のカタログの間接の依存の`glob` 13.0.7が、既知の脆弱性の検査で落ちるようになった。下の依存はどれもカタログの開発の依存だけなので、配布物とNOTICEは変わらない。

- `package.json`の`overrides`で、`@joshwooding/vite-plugin-react-docgen-typescript` 0.7.0の`glob`を14.0.6にした。このプラグインは`@storybook/react-vite` 10.6.7が求めるもので、プラグインは`glob` ^13を求める。glob 13には直った版がない。glob 14.0.6は2026-11-12に出ていて、2026-12-01の時点で公開から19日たっている（[開発の手引き](../development.md)）。14.0.7は2026-11-29に出た。
- これにともない、`minimatch`が10.2.6から11.0.9（2026-11-16）に、`path-scurry`が2.0.2から3.0.0（2026-10-27）に変わり、minimatch 11の依存の`@isaacs/nonrecursive-glob-match` 1.1.0（2026-11-05）が増えた。4つともBlueOak-1.0.0で、置き換える前のglob、minimatch、path-scurryと同じ。
- 上の節の例外2件を`osv-scanner.toml`から外した。glob 14.0.6とminimatch 11.0.9は、どちらも直っている。なお、osv.devはGHSA-3g3m-2fjr-6pw4の範囲を2026-11-25より後に狭めていて（記録の最後の更新は2026-11-30）、glob 13.0.7はもう対象でない。

## cross-spawn 7.1.2（2026-12-01）

2026-12-01に、osv.devが`cross-spawn`の7.1.0の前までにGHSA-ghv9-86vm-4v8m（Critical）を公開した。Windowsで、バッチファイルに渡す引数がほかのコマンドを動かせる、というもの。これで、2つのlockファイルの間接の依存の`cross-spawn` 7.0.6が、既知の脆弱性の検査で落ちるようになった。`package-lock.json`では`npm-run-all2` 9.0.4から、`site/motion/package-lock.json`では`@remotion/renderer`が求める`execa` 5.1.1から入っている。どちらも開発の依存なので、配布物とNOTICEは変わらない。

- `package.json`の`overrides`で`npm-run-all2`の`cross-spawn`を7.1.2にし、`site/motion/package.json`でも`execa`の`cross-spawn`を同じく7.1.2にした。7.1.2は7.0.6と同じMITで、求める`which`、`path-key`、`shebang-command`も同じなので、ほかの依存は変わらない。
- 7.1.2は2026-11-29に出ていて、2026-12-01の時点で公開から2日。直った版で公開から14日たったものはなく（[開発の手引き](../development.md)）、最初の7.1.0も2026-11-28に出た。この決まりの例外として取り込む。
- 7.1.2は7.xでいちばん新しい版。2026-12-01の時点でosv.devにまだ載っていないGHSA-w3gc-668g-rf8f（7.1.1で直った）の修正と、`PATH`で見つかるバッチファイルについての7.1.1の不具合の修正も入っている。npmのパッケージのファイルは、試験を除いて、ソースの`v7.1.2`のタグと同じ。

## 手引きのアニメーションのterser 5.51.3（2026-12-02）

2026-12-01に、osv.devが`terser`の5.51.3の前までにGHSA-6jpm-p5cq-9q44（Medium）を公開した。入力のソースマップを渡すと、`includeSources: false`でも、terserがマップの元のソースを出力に写してしまう、というもの。これで、`site/motion/package-lock.json`（手引きのアニメーションをRemotionで作るプロジェクト）の間接の依存の`terser` 5.51.2が、既知の脆弱性の検査で落ちるようになった。開発の依存なので、配布物とNOTICEは変わらない。

- `terser`は`terser-webpack-plugin` 5.6.1から入っている（`@remotion/bundler`が求める`webpack`の依存）。プラグインは^5.31.1を求めるので、lockファイルだけでterserを5.51.3にでき、ほかの依存は変わらない。
- 5.51.3は2026-11-20に出ていて、2026-12-02の時点で公開から12日。14日の決まり（[開発の手引き](../development.md)）の例外として、2026-12-02の決定で取り込む。同じ日の5.51.4は、5.51.3が誤って含めたソースマップを外しただけ。ライセンス（BSD-2-Clause）と依存は変わらない。

## 手引きのアニメーションのRemotion 4.0.544（2026-12-02）

2026-12-01に、osv.devは`ws`の8.xの8.23.0の前までにもGHSA-37g9-w4hg-h9qr（High）を公開した。相手がpingを送り続けて読み取りを止めると、こちらがpongを溜め続けてメモリが尽きる、というもの。`site/motion/package-lock.json`の`ws` 8.21.0は`@remotion/renderer`から入っていて、rendererはちょうどこの版を求める。2026-12-02に、`ws`をoverrideで上げず、Remotionのパッケージを上げることに決まった。この方針は2026-12-07に変わった（次の節）。

- `remotion`、`@remotion/bundler`、`@remotion/cli`、`@remotion/renderer`を、揃えて4.0.543から4.0.544にした。lockファイルにあるほかの26の`@remotion/`のパッケージも合わせて上がる。4.0.544は2026-11-16に出ていて、2026-12-02の時点で公開から16日（[開発の手引き](../development.md)）。4.0.545より新しい版は、公開から14日たっていなかった。
- Remotion 4.0.544はちょうど`mediabunny` 1.66.0を求めるので、`mediabunny`と3つのエンコーダー（`@mediabunny/aac-encoder`、`@mediabunny/flac-encoder`、`@mediabunny/mp3-encoder`）が1.64.0から1.66.0（2026-11-13）に上がる。どれも前と同じMPL-2.0。npmは`@babel/`の16の項目も範囲の中で上げようとしたが、Remotionが求めるものではないので、版はそのままにした。
- Remotion Licenseは変わらない。lockファイルでは、前はライセンスがないか`Remotion License`と書いてあった10の`@remotion/`のパッケージに、`SEE LICENSE IN LICENSE.md`と書かれるようになった。`@remotion/effects`は`UNLICENSED`のまま。どれも開発の依存なので、配布物とNOTICEは変わらない。
- この更新では、GHSA-37g9-w4hg-h9qrは直らない。`@remotion/renderer`は4.0.548までのどの版も、2026-12-02の時点のmainブランチも、ちょうど`ws` 8.21.0を求める。既知の脆弱性の検査は、2026-12-07のoverride（次の節）まで`ws`で落ち続けた。

## 手引きのアニメーションのws 8.23.0（2026-12-07）

2026-12-07に、`ws`をoverrideで上げないという2026-12-02の方針が変わった。Remotionは最新の4.0.548でもちょうど`ws` 8.21.0を求めたままで、Remotionの更新を待ってもGHSA-37g9-w4hg-h9qrは直らなかった。それまで既知の脆弱性の検査はmainでも、lockファイルや依存のマニフェストを変えるPRでも落ちていた。`ws`は手引きのアニメーションを作るプロジェクトの開発の依存なので、配布物とNOTICEは変わらない。

- `site/motion/package.json`の`overrides`で、`@remotion/renderer`の`ws`を8.23.0にした。`site/motion/package-lock.json`で`ws`を求めるのはこのパッケージだけ。Remotionのパッケージは4.0.544のままで、ほかの依存は変わらない。
- 8.23.0は直った最初の版。2026-11-12に出ていて、2026-12-07の時点で公開から25日たっている（[開発の手引き](../development.md)）。8.23.1は2026-11-27に出ていて、公開から14日たっていなかった。
- 8.23.0は8.21.0と同じMIT。依存はなく、任意の`bufferutil`と`utf-8-validate`、求めるNode.jsも同じ。
- Remotionの版が`ws` 8.23.0以上を求めるようになったら、このoverrideを外し、`ws`をRemotionの更新に任せる形に戻す。そうなると試験が失敗して知らせる（`tests/devtools/test_lockfile_exceptions.py`）。

## AppImageのlibpipewire（2026-11-25、#1205）

PipeWireのないシステムでも起動するように、AppImageにPipeWireのクライアントのライブラリ`libpipewire-0.3.so.0`を入れた。起動の処理がこの写しを使うのは、ホストに自分のlibpipewireがないときだけ（[AppImageの説明](appimage.md#実行)）。ほかの配布形式は変わらない。

- どのファイルか：ビルドのホストでGUIがリンクしているファイルで、`usr/lib/fallback/libpipewire-0.3.so.0/`に置く。LinuxのCIでは、隔離した場所に組むPipeWire 1.6.10（`tools/ci/setup_pipewire.sh`）になる。Cライブラリより先に何も要らないことを、ビルドで確かめる。
- ライセンス：MIT。PipeWireの`LICENSE`は例外を2つ挙げる。`libspa-alsa`のプラグイン（LGPL）と`libjackserver`（GPL-2）で、どちらもイメージには入らない。ライセンス文は`licenses/appimage/PipeWire-pipewire-COPYING`で、`licenses/appimage/NOTICE.md`に載せ、`usr/share/licenses/astarot-appimage/`に入れる。
- NOTICEは、linuxdeployがイメージに写すライブラリ（GTK、WebKit、GLibとその依存）を載せておらず、これも載せない。記録は`licenses/appimage/NOTICE.md`にある。

## 読みの解析器と辞書（2026-11-16）

メッセージの読み（ひらがな・ローマ字）は、Pythonと同じくSudachiで解析する。中核は解析器にsudachi.rsを使い、辞書は`_internal/build/sudachi/system.dic`を読む。候補の比較は[中核の統合](core-integration.md)の「判断が要ること」の3にある。

| 部品 | 入れ方 | ライセンス | 確認したこと |
|---|---|---|---|
| sudachi.rs 0.6.11（クレート`sudachi`） | アプリに組み込む。crates.ioにないので、GitHubのタグv0.6.11のコミット（`90fd6068`）をgitの依存で固定 | Apache-2.0（Works Applications） | パッケージのフォルダにライセンス文がないので、リポジトリの`LICENSE`を`licenses/rust/sudachi-0.6.11/`に置いた（`supplements.json`）。NOTICEファイルはない。組み込む設定と文字の定義（`resources/`）も同じライセンス |
| sudachi.rsの依存（`fancy-regex`、`nom`、`yada`、`csv`、`memmap2`など） | アプリに組み込む | MIT、Apache-2.0、Unlicense/MITなど | `tools/rust_licenses.py`がWindowsとLinuxの両方で、ライセンス文の欠けなしに集められた |
| SudachiDict 20250825（full、core、small） | 公式の配布（`d2ej7fkh96fzlu.cloudfront.net/sudachidict/`）から`tools/sudachi_dictionary.py`が固定の大きさとSHA-256で取得し、`_internal/build/sudachi/`に置く。配布物に入れるのはfull（2026-11-21に決定、#924） | Apache-2.0。語彙の一部はUniDic（BSD-3-Clause、UniDic Consortium）とmecab-unidic-NEologd（Apache-2.0）に由来し、配布の`LEGAL`がその表示を持つ | 配布の`LEGAL`と`LICENSE-2.0.txt`を辞書と一緒に置く。辞書はSudachiPyの`sudachidict_*` 20250825と同じバイト列 |

比べた候補のライセンス:

- lindera（MIT）とvibrato（MITかApache-2.0）は問題ない。読みの質で外した。
- IPADIC（mecab-ipadic 2.7.0）は独自の許諾で、再配布できるが著作権の表示が要る。NAIST-JDICはBSD-3-Clause。どちらも読みの質で外した。
- UniDic（unidic-mecab 2.1.2、UniDic-cwj 3.1.1）はBSD・GPL・LGPLの三つから選ぶ形で、BSDを選べば配布できる。読みの質で外した。
- linderaのSudachiDictの埋め込み（`lindera-sudachidict`）は、ビルドのたびに配布元ではないlindera.devから辞書を取得する。ライセンスはSudachiDictと同じ。読みの質と実行ファイルの大きさ（+593 MB）で外した。

ライセンスを理由に外した候補はない。

## shadcn/ui（部品の設計、2026-11-19）

部品の設計、見た目、構造を shadcn/ui の部品に寄せる方針にした（DESIGN.md「Components」）。最初に寄せたのは設定画面の部品の実験の kit（`src-ui/views/kit/`。#1431で`packages/segal/`へ移動）で、パーツの `data-slot` の名前、選択欄のシェブロンの大きさと位置、ボタンの文字の太さ、使えない状態の不透明度を shadcn/ui に合わせた。コードはそのまま写さず、Tailwind のクラスを vanilla-extract に読み替え、色は ASTAROT のトークンにした。読み替えた部品も MIT の著作権表示の対象とみなし、`NOTICE.md` に表示とライセンス文を載せた。依存は増えていない。

| 項目 | 内容 |
|---|---|
| 参照元 | [shadcn-ui/ui](https://github.com/shadcn-ui/ui) の `apps/v4/registry/new-york-v4/ui/`（`main` のコミット `968d8cb9dc`）。MIT、Copyright (c) 2023 shadcn |
| 参照しなかったもの | shadcn.io。shadcn/ui の上に作られた別のサイトで、無料の部品にライセンスの名前がない |
| 配布物 | kit はまだ画面で使っておらず、見本のページ（`kit-lab.html`）もビルドに入らない。配布物には `NOTICE.md` が `licenses/VRCT/NOTICE.md` として入る（`tools/app_resources.py`）ので、画面の部品を寄せるときも、表示は `NOTICE.md` のこの節で足りる |

## おしゃべりAIの画面のJPEG変換（#388）

中核は画面をJPEGに変換するため、`image` 0.25.10（MITまたはApache-2.0）のJPEG機能を使う。`tools/rust_licenses.py` が、WindowsとLinuxの配布物用に `image` とその依存クレートのライセンス文を集める。

## アプリ内のVOICEVOX（2026-11-30、ADR-019）

VOICEVOX COREは、アプリのワーカー`astarot-voicevox-worker`（`native/voicevox`、MIT）で動かし、ワーカーはWindowsとLinuxの配布物に入る。そのRustの依存のライセンスの文は、`tools/rust_licenses.py`がアプリのものと一緒に集める（Linuxで8クレート。どれもアプリの一覧にもある）。残りは同意を得てからだけ取得する。実行環境は実行環境の準備で`vc_runtimes/voicevox/lib/`に、声のモデルはモデルのカタログで取る。版、大きさ、SHA-256は[モデルの取得](model-downloads.md#アプリ内のvoicevoxの取得adr-019)の表にある。

| 項目 | 内容 |
|---|---|
| 取得元 | GitHubのリリース。`VOICEVOX/voicevox_core` 0.17.1（2026-10-22）、`VOICEVOX/onnxruntime-builder`の`voicevox_onnxruntime-1.17.3`（2025-03-29、最新の正式版）、`r9y9/open_jtalk` v1.11.1、`VOICEVOX/voicevox_vvm` 0.17.1（2026-10-31）。どれも公開から14日を過ぎている。`github.com`から`release-assets.githubusercontent.com`へ転送される |
| `voicevox_core`のC API | MIT（0.16から。0.16より前のビルド済みのライブラリは別の規約）。`LICENSE`を`voicevox_core-LICENSE`として取り出す。中に組み込まれる295クレートはどれも寛容なライセンスで、GPL、LGPL、MPLはない（`crates/voicevox_core_c_api`の`cargo metadata --locked`、Linux x64、2026-11-29に読んだ） |
| `voicevox_onnxruntime` | 「VOICEVOX ONNX Runtime 利用規約」（アーカイブの`TERMS.txt`。`third-party-notices.html`と一緒に`voicevox_onnxruntime-TERMS.txt`として取り出す）。アプリに組み込んで使うことと再配布はできる。VOICEVOXを使ったことが分かるクレジットが要る。音声は各音声ライブラリの規約に従い、利用者が音声の利用を許諾した相手にも3と4を守らせる。逆コンパイルとリバースエンジニアリングは禁止。リポジトリのビルドの手順はMIT |
| Open JTalkの辞書 | BSD-3-Clause（NAIST-jdicと、Open JTalkの中のMeCab）。`COPYING`を`open_jtalk_dic-COPYING`として取り出す |
| 声のモデル（VVM） | 「VOICEVOX 音声モデル 利用規約」（リリースの`TERMS.txt`）と、人物ごとの規約。0.16.1〜0.17.1の`TERMS.txt`には雨晴はうの項目がなく、本人の規約がR18の利用と、VOICEVOXで直接生成していない音声を禁じている。アプリはこの人物の読み上げを声質変換に通さない（カタログの制限`no_voice_conversion`）。`TERMS.txt`は7人の使い方を制限していて、カタログは2026-12-03からその声のモデルも載せる（Issue #1747）。No.7（`6.vvm`）とユーレイちゃん（`20.vvm`）は、個人が非商用で使う場合に限る（`personal_non_commercial`）。青山龍星ともち子さん（`15.vvm`）、後鬼（`7.vvm`、`16.vvm`）、Voidoll（`17.vvm`）は、企業が関わる形で使う前に権利者の確認が要る（`company_use_needs_permission`）。ぞん子（`18.vvm`）は、商用で使う前に問い合わせが要る（`commercial_use_needs_permission`）。もち子さんの認められる使い方には、音声作品、音声素材、ゲームが含まれない（`no_audio_works`）。取得では種類ごとに別のチェックボックスで確認を求める。これらの人物の規約に、声質変換を禁じるものはない。後鬼、青山龍星、もち子さん、Voidollの規約は、音声から新しい音声のモデルやボイスチェンジャーを作ることや、音声での学習を禁じている。声の選択は、後鬼（別のキャラクターへの声当ての禁止）ともち子さん（クレジットを書かずにほかのキャラクターの声として使うことの禁止）の本人の規約にだけある条項も示す（PR #1778の判断★4 (b)）。残りの18本の読み上げのモデルには`TERMS.txt`の標準の規約の人物だけが入っていて、カタログはこれも載せる（PR #1778の判断★1 (a)）。その人物の規約のうち、ナースロボ＿タイプＴの規約は音声をAIのボイスチェンジャーでほかの声にすることを禁じているので、アプリはこの人物の読み上げを声質変換に通さない（`no_voice_conversion`）。里石ユカの規約は、ほかのキャラクターの声として使うことを禁じ、制作費を大きく上回る利益を得る頒布と企業としての利用は先に相談するよう求めている（個人の動画の収益化は相談不要）。声の選択はどちらも示す。WhiteCULの規約は、サイトが今は別のページを出しているので、Internet Archiveにある2025-01-16の写しで読んだ。アプリもその写しにリンクし、写しの日付を示す。琴詠ニアの規約のページは、2026-12-03には読めなかった | <!-- writing-exempt: the character's name as its terms write it -->
| クレジット | 声の選択のすぐ下に選んだ人物の正確なクレジット、取得の同意の画面に規約とクレジット、「ASTAROTについて」（`AboutVrct.tsx`）に帰属の文、`NOTICE.md`。声の選択の近くに、VRChatのプロフィールなどにクレジットを書く案内（2026-11-29の判断★4 (a)） |
| 使わないもの | VOICEVOX ENGINEとVOICEVOXのエディター（LGPL v3か別のライセンス）。LGPLの義務は生じない。`voicevox_onnxruntime`のCUDA版とNVIDIAのライブラリ。`DirectML.dll`はOSのものを使い、取得しない |
| 扱い | アプリの配布物には入らない。`voicevox_onnxruntime`とVVMは独自の部品で、SignPath Foundationの条件は、署名するパッケージに独自の部品を入れることを認めない。配布物の検査は`.vvm`とVOICEVOX COREのライブラリを止める（`tools/distribution_policy.py`）。Microsoft Store版は、扱いが決まるまでアプリ内のVOICEVOXを外す |
| 更新 | 版が変わったら、大きさ、SHA-256、`TERMS.txt`と人物の規約の差分を確かめ、カタログ、`NOTICE.md`、この台帳を一緒に直す（ADR-019、Decision、項目8）。`0.vvm`の4人の規約のページは2026-11-29に、ほかは2026-12-03に読んだ（青山龍星のページはその日は保守中で、Internet Archiveにある2026-10-08の写しで読んだ） |

## チャットの読み取りの試験の参照データ（2026-12-02）

`native/ocr-runtime`の試験が、参照データの一部をリポジトリに置くようになった。CIでも試験が流れるようにするためである。試験のデータは配布物に入らないので、配布物とNOTICEは変わらない。

- `native/ocr-runtime/tests/data/cv/`には、`v0.5.2`のタグの`reference/dump_cv_cases.py`が記録した2,962件の場合のうち、180件を置いた。どの場合も、決まった種から作った乱数の画像、マスク、点の集まりか箱と、それに対してOpenCV 4.10.0.84（Apache-2.0）、pyclipper 1.4.0（MIT。中のClipper 6.4.2はBoost Software License 1.0）、Shapely 2.1.2（BSD-3-Clause）が返した結果からなる。ファイルにあるのは入力と結果だけで、画面の取り込み、フォントで描いた文字、モデルの出力、これらのプロジェクトのファイルはない。
- 検出と認識の段の新しい試験（`tests/det.rs`、`tests/rec.rs`、`tests/cv.rs`、`tests/chatbox.rs`）は、小さな入力をコードに書く。その入力に対してRapidOCR 3.9.2（Apache-2.0）、NumPy 1.26.4（BSD-3-Clause）、python-bidi 0.6.11（LGPL-3.0-or-later）、OpenCV、pyclipper、0.5.2の吹き出しの検出器が返した値と比べる。試験に入るのは結果の数だけである。
- ほかの参照データは、これまでどおりリポジトリに置かない。エンジンの適合試験の画像と読み取りの結果、公開できないチャットボックスの実験の取り込みである（`native/ocr-runtime/README.md`）。

## チャットの読み取りの右から左の行の表示順（2026-12-02）

`native/ocr-runtime/src/rec.rs`が、右から左の行を、RapidOCR 3.9.2がpython-bidi 0.6.11の`bidi.algorithm`を通して並べていた表示順にするようになった。括弧も鏡像に入れ替える。依存は変わらないので、配布物と部品の一覧は変わらない。

- 並べ替えは、Unicodeの双方向のアルゴリズム（UAX #9）のUnicode 6.3より前の規則を、仕様から書いたもの。python-bidi（LGPL-3.0-or-later）は、乱数の行で結果を照らすためだけに使い、そのコードとファイルはリポジトリに入れていない。
- 鏡像の表は、Unicode 6.0.0の`BidiMirroring.txt`の362件の対応（© Unicode, Inc.、Unicodeの利用条件）で、python-bidiの表と一致する版である。ソースのファイルに、そのデータのファイルと著作権者を書いた。文字の双方向の種類は引き続き`unicode-bidi` 0.3.18から取る。このクレートも、自身のUnicodeのデータの表をMITかApache-2.0で持つ。`NOTICE.md`は変わらない。

## おしゃべりAIのローカルのモデルとサーバー（2026-12-03、#388）

おしゃべりAIのローカル系は、利用者が立てるvLLM-Omniのサーバーにつなぐ。そのカードは、推奨のモデルにQwen3-Omniを挙げ、GPUのメモリは24 GB以上（快適に動かすには32 GB以上）と案内する（ADR-018）。アプリはサーバーもモデルも同梱せず、取得もしないので、配布物、`NOTICE.md`、部品の一覧は変わらない。ライセンスは2026-12-03にHugging FaceとGitHubで読んだ。重みは取得していない。大きさは、Hugging FaceのAPIが返した合計である。

| 項目 | 内容 |
|---|---|
| Qwen3-Omni | [Qwen/Qwen3-Omni-30B-A3B-Instruct](https://huggingface.co/Qwen/Qwen3-Omni-30B-A3B-Instruct/tree/26291f793822fb6be9555850f06dfe95f2d7e695)@`26291f793822fb6be9555850f06dfe95f2d7e695`。16ビットのsafetensorsが15個で、合わせて70,530,595,574バイト。文字、画像、音声、動画を受ける。公開された3つの版のうち、声で答えるtalkerを持つのはInstructだけで、Thinking（`2f443cfc4c54b14a815c0e2bb9a9d6cbcd9a748b`）とCaptioner（`a2bd106cbf527db5676e79662674da22b0545ec0`）は文字だけで答える |
| Qwen3-Omniのライセンス | Apache-2.0。3つの版のモデルカードは、どれもメタデータに`license: other`と`license_name: apache-2.0`と書いている。3つのリポジトリのどれにも、ライセンスの文もライセンスの節もない。発行元のGitHubのリポジトリ[QwenLM/Qwen3-Omni](https://github.com/QwenLM/Qwen3-Omni/blob/e4235853125589c789f06a2dd83e9f4126df5e9d/LICENSE)に、「Copyright 2025 Alibaba Cloud」を付けたApache-2.0の全文がある（SHA-256 `8d5eb5f806d01e8f5ea2c5a52f7d68ebc54b196b1cfbe1cd5dfa4b94e482a9c6`）。Hugging Faceのライセンスでの絞り込みでは、このモデルはApache-2.0ではなく「other」に出る |
| Qwen3-Omniを再配布するときの条件 | Apache-2.0は再配布と商用の利用を認め、モデルを使う人に利用の制限を課さない。再配布する人は、ライセンスの写しを渡し（モデルのリポジトリにはないので、GitHubのリポジトリから取る）、変更したファイルに変更したことを示し（量子化した変換も変更に当たる）、`NOTICE`ファイルの告知を残し（そのファイルはない）、Qwenの名前を商標として使わない |
| MiniCPM-o 4.5 | [openbmb/MiniCPM-o-4_5](https://huggingface.co/openbmb/MiniCPM-o-4_5/tree/fb09628e98b1f55d8d5b863e0eccfcdd11bff499)@`fb09628e98b1f55d8d5b863e0eccfcdd11bff499`、合わせて20,048,635,820バイト。モデルカードは、重みとコードがApache-2.0だと書き（「Model License」の節）、メタデータも`apache-2.0`である。リポジトリにライセンスのファイルはない。以前のMiniCPMのモデルには独自のモデルのライセンスがあったので、後の版はライセンスを読み直す。#388では全二重の候補の記録に留める。声の対話が英語と中国語だけなので、カタログには載せない |
| vLLM-Omni | [vllm-project/vllm-omni](https://github.com/vllm-project/vllm-omni)のv0.34.0（コミット`06a28821a7f72bdb436c3df656b10f67fded0846`、2026-11-21）、Apache-2.0。利用者が、その依存（vLLM、PyTorch、GPUのライブラリ）と一緒に入れるPythonのサーバーである。アプリは、その`/v1/realtime`とWebSocketで話すだけである |
| 扱い | モデルもサーバーも、同梱せず取得もしない。モデルは16ビットで約70 GBあり、サーバーにはPythonの実行環境が要る（ADR-018）。カードは推奨のモデルとGPUのメモリを示し、利用者はどちらもそれぞれの提供元から取る。Apache-2.0には、モデルを推奨することへの条件はない。プロジェクトがQwen3-Omniの変換を公開するときは、上の条件に従う。#388の視覚のない候補のMoshiとShizuku-Duplexは、カタログに載せない（PR #969の判断7）。そのライセンスは読み直していない |

## AIの姿（2026-12-04、#977）

姿のウィンドウは、利用者が選んだVRMのファイルをthree.jsとpixivのthree-vrmで描く。どちらもウィンドウ専用のページ（`avatar-overlay.html`）に同梱するので、配布物に入る。NOTICEにそのことを書いた。

- npmの依存：`three` 0.187.0（MIT）と、`@pixiv/three-vrm` 3.5.5とそのパッケージ（`@pixiv/three-vrm-core`、`-springbone`、`-materials-mtoon`、`-materials-v0compat`、`-materials-hdr-emissive-multiplier`、`-node-constraint`、型だけの`@pixiv/types-*`。どれもMIT）。0.187.0は2026-10-30に、3.5.5は2026-07-09に出ていて、2026-12-04の時点でどちらも公開から14日を過ぎている（[開発の手引き](../development.md)）。three-vrmの3.6.0（2026-11-24）と3.6.1（2026-12-01）はまだ過ぎていない。
- npmの開発の依存：`@types/three` 0.187.0（MIT）と、型だけに使う依存の`@tweenjs/tween.js`、`@types/stats.js`、`@types/webxr`、`fflate`、`meshoptimizer`（MIT）、`@dimforge/rapier3d-compat`（Apache-2.0）。どれも同梱しない。
- VRMのモデルは同梱も取得もしない。利用者のファイルはPCの上で姿のウィンドウだけが読む。既定のモデルは、権利のはっきりしたモデルを用意できるまで入れない（#977）。
- Live2D（Cubism SDK）は使わない。対応するかの判断のため、条件は#977のPRに挙げた。

## 同梱フォント Noto Sans JP（2026-12-06、ADR-020）

CPUIのデスクトップ画面と字幕オーバーレイでWindowsとLinuxのどちらでも同じ日本語書体を使えるように、実行ファイルへ埋め込まず外部ファイルの可変フォントNoto Sans JP（`fonts/NotoSansJP[wght].ttf`）を無改変のまま`fonts/`に、ライセンス文書を`licenses/noto-sans-jp/`に置く。CPUI切り替え前の既定のTauri配布物（`ASTAROT.zip`・NSISインストーラー・Linuxの`tar.gz`・AppImage）にはこの9.15 MiBのフォントとライセンス文書を同梱せず、`--include-cpui-fonts`（または環境変数`ASTAROT_INCLUDE_CPUI_FONTS=1`）を指定した場合にだけ同梱する。フォントが同梱されていない環境では、CPUIはOSの日本語フォント（`FontStrategy::OsJapanese`）へフォールバックする。CPUIの実行ファイル（`astarot-app`）自体は、ADR-020 D5のとおりリリース配布へまだ組み込まない。

| 項目 | 内容 |
|---|---|
| 書体 | [Noto Sans JP](https://github.com/google/fonts/blob/66a36c8c94b1a5d992ee4e7f392fccfe4945767c/ofl/notosansjp/NotoSansJP%5Bwght%5D.ttf)（可変フォント、`wght`軸100–900。上流[notofonts/noto-cjk](https://github.com/notofonts/noto-cjk)タグ`Sans2.004`、コミット`523d033d6cb47f4a80c58a35753646f5c3608a78`）。SIL Open Font License 1.1、Copyright 2014-2021 Adobe（`http://www.adobe.com/`）、予約フォント名`'Source'` |
| ファイル | `fonts/NotoSansJP[wght].ttf`（版`2.004-H2`、9,589,900バイト / 9.15 MiB、SHA-256 `c2f3b4d463500a2ddcd3849cded1fceeb9fd6d1c32e6cbecd568453ba50fc68f`）、無改変 |
| ライセンス文書 | `licenses/noto-sans-jp/OFL.txt`（Google Fontsのコミット`66a36c8c94b1a5d992ee4e7f392fccfe4945767c`から無改変）と`licenses/noto-sans-jp/NOTICE.md` |
| 配布物での配置 | 既定のTauri配布物には含めない。`--include-cpui-fonts`（または`ASTAROT_INCLUDE_CPUI_FONTS=1`）を有効にしたとき、`tools/app_resources.py`がWindows配布物（ZIP・NSISインストーラー）とLinux配布物（`tar.gz`・AppImageの`usr/lib/astarot/_internal/`）の`_internal/fonts/NotoSansJP[wght].ttf`、`_internal/licenses/noto-sans-jp/OFL.txt`、`_internal/licenses/noto-sans-jp/NOTICE.md`へ配置し、`tools/app_resources.py`と`tools/linux_package.py`（`CPUI_FONT_RUNTIME`）で欠落を検査する |
| 条件 | SIL OFL 1.1では、フォント単体での販売はできないが、ソフトウェアに同梱して再配布できる。再配布時は著作権表示と`OFL.txt`の全文を添え、予約フォント名`'Source'`を守るため無改変のまま配置する |

## 配布物のCPUIのアプリ（2026-12-11、0.9.0-beta.1）

0.9.0-beta.1から、配布物にはTauriのアプリの代わりにCPUIのアプリ（`native/app`、Cargoのパッケージ`astarot-app`）が`astarot`（Windowsでは`astarot.exe`）として入る。ベータはCPUIのアプリだけで出すと、保守担当者が2026-12-11に決めた。ライセンスについて変わったこと:

- `tools/rust_licenses.py`の`SHIPPED`に`astarot-app`を足した。`tools/build_linux.py`と同じく`--features pipewire`で組む。Tauriのアプリ（`astarot`）は、`tools/build_linux.py --app tauri`で組める間は一覧に残す。そのため配布物には両方のアプリのクレートの本文が入る。main `a17c96b4f`（2026-12-11）のロックファイルで、一覧はLinuxで567、Windowsで440のクレートになった。そのうち`astarot-app`が使うのは366と272。リポジトリの外のクレートで`astarot-app`だけが使うものは、Linuxで81、Windowsで36（リポジトリの中のクレートを含めると87と42）。
- そのうち9つは、公開されたパッケージにライセンスの本文がない。AccessKitの6つのクレート、`drm-fourcc`、`fluent-langneg`、`intl_pluralrules`で、各パッケージが公開されたコミットのリポジトリから本文を取り、`licenses/rust/supplements.json`に記録した。ただし`drm-fourcc`は、公開されたコミットのリポジトリにライセンスのファイルがなかったので、あとでファイルを足したコミットからMITの本文を取った。記録にもそう書いた。AccessKitのフォルダーには、Chromiumから派生した部分のためのChromiumのBSD形式のライセンス（`LICENSE.chromium`）と、`AUTHORS`の一覧も入れた。
- CPUIのアプリだけが使うクレートのライセンスは、MIT、Apache-2.0、BSD-2-Clause、BSD-3-Clause、Zlib、Unicode-3.0（単独か選択肢として）。`self_cell`はApache-2.0 OR GPL-2.0-onlyで、Apache-2.0で使う。2026-11-15の節のMPL-2.0のクレートを使うのは、Tauriのアプリだけ。
- 2026-12-06の節のNoto Sans JPを同梱するようになった。Windowsのビルド（`tools/build_windows.py`）とLinuxの候補のビルド（`build-linux.yml`）が`--include-cpui-fonts`を渡すので、`ASTAROT.zip`、Linuxの`tar.gz`、AppImage、deb、rpmに`_internal/fonts/NotoSansJP[wght].ttf`と`_internal/licenses/noto-sans-jp/`が入る。NSISのインストーラーは`ASTAROT.zip`を取得するもので、フォントそのものは持たない。
- Windowsのインストーラーは、`tools/nsis_installer.py`がNSIS 3.13と`nsis_tauri_utils` 0.5.3で組む。`package.json`のTauri CLI 2.12.6が取得するものと同じ版で、`tools/nsis/nsis-tools.json`にサイズとSHA-256を固定した。NSISはzlib/libpngライセンス。セットアップの実行ファイルとアンインストーラーに入るLZMAの展開部は、NSISのLZMAモジュールのもので、Common Public License 1.0（リンクするコードについての作者の例外付き）。`nsis_tauri_utils`はMIT OR Apache-2.0。0.8.xまでTauri CLIが組んだインストーラーにも同じ部品が入っていたが、この変更までNOTICEはどれも挙げていなかった。Common Public Licenseがオブジェクトコードの配布に求めるとおり、NOTICEに、求めに応じてNSISのソースを渡すことを書いた。
- CPUIのAppImageは、linuxdeployのGTKのプラグインを使わずに組み、GTK、WebKitGTK、GLibのライブラリを入れない。アプリ自身の`_internal`のほかに入るライブラリは、2026-11-25の節のlibpipewireの予備だけ（2026-12-11に手元で組んだAppImageで確かめた）。`licenses/appimage/NOTICE.md`にもそう書いた。

## 2026-12-13 CPUI版Segal

ネイティブ版は`Cargo.toml`と`Cargo.lock`に記したGitのコミットから[segal-cpui](https://github.com/kein5/segal/tree/0ad916d69937f0c2c7a8d56dc9629dc8cf12629f)を取得します。MITライセンスには元の著作権表示を残しています。アプリと同じCPUI 0.2.0を使います。フォントはASTAROTに残ります。

2026-12-15に同じ版のソース、テストデータ、MITライセンスを`native/segal-cpui`に取り込みました。ライセンスとCPUIの依存指定はワークスペースから引き継ぎます。パスで参照するようになっても配布物にSegalのライセンスを同梱します。CPUI、cpui-icons、cpui-renderの0.3.0は引き続きApache-2.0です。

## アプリごとのRustのライセンス（2026-12-13）

`tools/rust_licenses.py` は、配布物に入れるアプリと両方のワーカーのライセンス文を集めます。既定は CPUI です。旧版の Tauri アプリをビルドするときは、`tools/build_linux.py --app tauri` と `tools/build.bat --tauri` が集計時に `--app tauri` を渡します。上に記録した両アプリ共通の一覧を、この方式に切り替えました。ライセンス文が欠けていれば、引き続きビルドを止めます。

## TRIMASELの変換クライアント（2026-12-13）

CPUIのアプリは両OSで`trimasel-conversion`と`trimasel-platform`を使う。Windowsでは`trimasel-mozc`も使う。3つのクレートはすべて[TRIMASELの30fe6db](https://github.com/kein5/trimasel/tree/30fe6dbd95ee07f95f4dd1d0ffc88baac6366774)（MIT）から取った。Rustのライセンス一覧には、ワークスペース直下のMITの本文を載せる。Mozcのプロトコル定義から生成したコードには、`crates/trimasel-mozc/proto/LICENSE`のBSD-3-Clauseの表示も付ける。本文の写しと出典は`licenses/rust/`にある。クライアントにはMozkeyのサーバー、辞書、Zenzのモデルを含めない。

## デスクトップ画面の依存関係の削除（2026-12-14）

PR #2220でTauriとReactのデスクトップ画面を削除しました。three.jsと@pixiv/three-vrmを使うアバター画面も対象です。旧画面のPlaywrightとStorybookのプロジェクトも削除しました。これらの依存関係とビルドコマンドに関する以前の記録は旧版のものです。CPUI版でVOICEVOXのクレジットを表示する箇所は`native/ui/src/about_page.rs`です。

## CPUI版のAIの姿（2026-12-15）

デスクトップアプリは子プロセスで手元のVRMを描画します。Bevy 0.20.0、bevy_vrm 0.5.0、bevy_shader_mtoon 0.5.0を使います（MITまたはApache-2.0）。モデルは同梱しません。クレートにライセンス本文がない場合は[台帳](../../licenses/rust/supplements.json)に本文の入手先を記録しました。constgebra 0.1.4はマニフェストに記載された2つのライセンスからApache-2.0を選びました。bevy_mikktspace 1.0.0のソースにあるZlibの表示は[NOTICE](../../NOTICE.md)に収録しました。
