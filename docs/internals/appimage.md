# Linux AppImage candidate

[日本語版](#linuxのappimageの候補日本語版)

The Linux builder can also produce an x86_64 AppImage containing the release GUI, which
runs the Rust backend core in its own process, and the `_internal` folder of the
[Linux candidate](linux-build-pipeline.md): both pinned speech.cpp builds (CPU and Vulkan), the RVC worker (`astarot-rvc-worker`), the in-app VOICEVOX worker (`astarot-voicevox-worker`), the
audio and capture helpers, SudachiDict, ONNX Runtime and OpenVR. Since 0.5.0 no Python runtime is shipped. The
releases published since the
[`v0.1.0-beta.1` prerelease](https://github.com/kein5/astarot/releases/tag/v0.1.0-beta.1)
ship an AppImage built by the hosted Linux candidate workflow; an image you
build locally is an unpublished candidate.
For Tauri, the builder deploys GTK/WebKit dependencies before adding `_internal` under `usr/lib/astarot/` (`usr/lib/vrct-vox/`
up to 0.6.x), so
GUI library rewriting never changes the engine or helper bytes. The core finds them there
(`native/core/src/resources.rs`).

For the 0.9.0 release, the GUI is the CPUI app (`tools/build_linux.py --app cpui`, the default). Its image is
built without the GTK plugin or WebKitGTK helpers. Outside `usr/lib/astarot`, `check_no_webkit` in `tools/build_appimage.py` rejects names starting with `libgtk-3`, `libgdk-3`, `libwebkit2gtk`, `libjavascriptcoregtk` or `webkit2gtk-4.1`. It does not check for `libglib`.

What this page says about GTK, WebKit and their input method modules applies
to images of the Tauri app, as the releases up to 0.8.x shipped them.

## Build

Use the prerequisites in [the Linux build guide](linux-build-pipeline.md), plus
`desktop-file-utils`, `libgtk-3-dev`, `libgdk-pixbuf-2.0-dev` and `glib-networking`
on Ubuntu. Build both formats:

```sh
python tools/build_linux.py --download-speech \
  --appimage --download-appimage-tools
```

For an existing inspected Linux candidate:

```sh
python tools/build_appimage.py --download-tools
```

The second command uses `build/linux/candidate/ASTAROT`, `build/appimage` and
`build/appimage-tools`. The full builder instead keeps its AppImage staging and
tools inside `build/linux`. The download flag fetches only the five build tools
listed in [appimage-tools.json](../../tools/appimage/appimage-tools.json), with fixed sizes and SHA-256.
Prepopulate the corresponding tool directory to build without that flag. A
changed or missing pinned asset fails closed. The patchelf archive is verified
before its one named executable is read and checked; other members are not extracted.
The runtime's `continuous` download URL can change upstream; a future mismatch
requires deliberate review and repinning, never a hash bypass.

Default outputs alongside tar.gz:

```text
build/linux/artifacts/ASTAROT-<version>-linux-x64-release.AppImage
build/linux/artifacts/ASTAROT-<version>-linux-x64-release.AppImage.sha256
build/linux/artifacts/ASTAROT-<version>-linux-x64-release.AppImage.manifest.json
```

The builder checks the fixed runtime prefix, allowing only appimagetool's 16-byte
MD5 metadata field, before executing extraction. The extracted tree must pass
distribution policy and match the pre-packaging file/hash/mode/link inventory.
This is an integrity check of a locally built candidate, not a signature or a
sandbox for arbitrary downloaded executables.

## Run

```sh
cd build/linux/artifacts
sha256sum -c ./*.AppImage.sha256
chmod +x ASTAROT-<version>-linux-x64-release.AppImage
./ASTAROT-<version>-linux-x64-release.AppImage
```

FUSE must be available to the desktop user. For machines without FUSE:

```sh
APPIMAGE_EXTRACT_AND_RUN=1 ./ASTAROT-<version>-linux-x64-release.AppImage
```

Extraction needs temporary disk space for the uncompressed payload, in addition to the
image. A noexec temporary
filesystem cannot run the extracted program. Both modes preserve settings/data
in the [XDG locations](linux-build-pipeline.md#run-and-inspect); the image is not
the writable model directory. The bundled PipeWire template is under
`usr/lib/astarot/_internal/config/pipewire/`; managed routing still requires
the explicit [host setup](local-setup-linux.md). No host audio service is restarted.

linuxdeploy leaves `libpipewire-0.3.so.0` to the host: its exclusion list keeps audio libraries
that must match the host's services out of an image. The GUI links it, so on a system without
PipeWire the image did not start (#1205). The image keeps a copy in
`usr/lib/fallback/libpipewire-0.3.so.0/`, the file the GUI links on the build host, checked to
need nothing beyond the C library. The launcher adds that folder to the GUI's library path, last,
only when the host's loader does not find libpipewire (in the `ldconfig` cache, or in the usual
library folders when there is no `ldconfig`). Where the host has PipeWire, its own libpipewire is
used as before, and it loads the host's PipeWire modules. Without PipeWire the app starts, but
nothing plays through PipeWire. The programs the app starts get the host's library path back, so
the audio helpers that link libpipewire do not start there either.

The pinned GTK plugin uses X11, including XWayland on a Wayland desktop. On hosts
with the NVIDIA kernel module loaded, the launcher defaults
`WEBKIT_DISABLE_DMABUF_RENDERER=1` unless the user already set it. This resolves
the locally reproduced GBM allocation failure at the cost of WebKit's faster
rendering path; it is scoped to the GUI (see below for programs the app starts).
Other GPUs retain their default. An explicit `WEBKIT_DISABLE_DMABUF_RENDERER=0`
requests the original path. This is unrelated to the earlier DPMS-off failure.
See [Tauri's graphics guidance](https://v2.tauri.app/develop/debug/linux-graphics/).

The image loads only its bundled GTK input method modules, which have no fcitx
or ibus module. When `XMODIFIERS` is unset and fcitx/fcitx5 or ibus-daemon is
running, the launcher sets `XMODIFIERS` to that input method and selects GTK's
XIM module, so Mozc and other host input methods can type into the window.
A user-set `XMODIFIERS` is kept.

The launcher records the host's values of these variables, `LD_LIBRARY_PATH`, `PATH` and the
GTK/GIO settings as `ASTAROT_APPIMAGE_HOST_<NAME>` and `ASTAROT_APPIMAGE_HOST_<NAME>_SET` before it
changes them. Up to 0.4 a separate launcher gave them back to the Python backend. Now the
backend runs inside the GUI process, so every program it starts gets the host values back
through one function, `astarot_app_identity::appimage::restore_host_environment` (#924, item
22): speech.cpp (`native/speech-server`) and the translation LLM's `llama-server` (`native/llama-server`, both through `native/server-runner`), the GPU listing of the
model downloads (`native/ops`), the RVC worker (`native/voice-conversion`), the in-app VOICEVOX worker (`native/tts`), the audio helpers
(`native/audio-routing`'s `ProcessEnv`), the clipboard tools, `xdg-open`, `nvidia-smi` and the
screen capture helper. A variable the code that starts a program sets itself is left as it
sets it. The Tauri plugins start programs that function does not reach (#1016). The URL
opener runs `xdg-open`, and the image's own `usr/bin/xdg-open` (`tools/appimage/xdg-open`),
first in the GUI's `PATH`, gives the host values back from the record before it runs the host's
`xdg-open`. Without it a browser the opener starts loads the image's GTK and GLib. The updater
starts no program on Linux: after it replaces the image, the app starts the image again with its
own environment, and the launcher keeps the record it is given instead of recording the GUI's
values as the host's.

With the NVIDIA fallback active, the main window is also made opaque. The
original transparent window lost its contents during ordinary startup/hover on
this host, despite passing the initial WebDriver screenshot tests. Disabling
transparency alone restored the display in a controlled comparison. Desktop
transparency/transparent rounded corners are therefore unavailable in this mode;
the opacity preference may fade content against the window background instead.
Windows and other rendering paths retain their configured transparency.

The tray companion's hexagram, the desktop captions and Talk AI's avatar have windows of their
own, and these stay transparent in this mode. While WebKit draws without the GPU
(`WEBKIT_DISABLE_DMABUF_RENDERER` set to anything but `0`, as the launcher sets it on NVIDIA
systems), WebKitGTK 2.54 clears the whole frame to the page's background and then draws only the
parts that changed. On a transparent page the clear wipes everything else, so the window keeps only
its last change: the hexagram showed a rectangle of its card and lost its disc. WebKitGTK 2.52 does
not do this, and an opaque page hides it. In that case the hexagram's page changes a layer as large
as the window on every frame while the hexagram is out, so that every frame draws the whole page.
The layer shows nothing (`src-tauri/src/whole_repaint.rs`, `src-ui/logics/common/wholeRepaint.ts`),
and the startup log has the line `Tray companion hexagram repaints whole: WebKitGTK draws without
the GPU`. On 2026-12-11, on CachyOS with an NVIDIA GPU and WebKitGTK 2.54.4 in a nested KWin, the
app used about 10% of one CPU core while the hexagram was out, against about 1% while it was in.
The desktop captions are not covered yet and lose their lines in the same way on 2.54. The avatar
draws its whole canvas on every frame, and a test page drawn that way kept its picture; the avatar
itself was not checked.

The image carries the WebKitGTK of the machine that builds it. Release images from the Ubuntu
24.04 workflow carry 2.52 (2.52.6 in 0.8.0), so the fault above does not reach them; a local build
on CachyOS carried 2.54.4 on 2026-12-11.

## Acceptance and limits

```sh
ASTAROT_TEST_APPIMAGE=/absolute/path/candidate.AppImage \
ASTAROT_TEST_APPIMAGE_FUSE=1 ASTAROT_TEST_CPUI_GUI=1 \
uv run --no-project --python /usr/bin/python3 tools/display_power_guard.py -- \
build/dev/headless-venv/bin/python -m pytest \
  -c tests/voice/pytest.ini tests/platform/test_appimage.py -q
```

For an image of the CPUI app, set `ASTAROT_TEST_CPUI_GUI=1` in place of
`ASTAROT_TEST_NATIVE_GUI=1`; it needs no tauri-driver. Its test starts the app through the image,
waits for the startup log to say that the main window is ready, and checks that the X11 window is
drawn (xdotool and ImageMagick; on a Wayland desktop it runs through XWayland). The rest of this
paragraph is about the Tauri app's image.

Supply `ASTAROT_TEST_DRIVER` for a different tauri-driver 2.1.0 location. The system
Python running the display guard needs Gio. Tests copy the actual image to a
path with spaces and cover native drawing/shutdown and the settings screen, for
both FUSE and extraction. The
normal-launch test additionally needs ImageMagick and xdotool. It starts the app
without WebDriver, idles for five seconds, then captures the actual X11 window
before and after pointer movement. It checks painted interior coverage and puts
the pointer back if its last position check still finds it where the test left it. A movement
between that check and the restore can be overwritten; no inference
control is clicked. It records
no physical microphone and uses no inference models. The CI uses Xvfb and tests
extraction; it does not claim FUSE or physical audio acceptance on Ubuntu 24.04.

The hexagram test needs ImageMagick, xdotool and GTK 3's GDK bindings for the system Python
(`/usr/bin/python3`). GDK supplies the primary monitor's work area in the X11 session. It turns the hexagram on at the middle of the right edge, starts the app with
`WEBKIT_DISABLE_DMABUF_RENDERER=1`, rests the pointer on that edge so that the hexagram comes out
and opens its card, and captures the hexagram's X11 window 16 times over four seconds. In each
capture at least 15% of the window's part on the screen must be
painted; drawn whole it is 28 to 31%. The test finds the fault described above only in an image
that carries WebKitGTK 2.54 or later. The current AppImage CI job selects CPUI and skips this Tauri test.
For the historical Tauri workaround, the test required WebKitGTK 2.54 or later. On Xvfb on
2026-12-11, a local build with the workaround held 31.0% in every capture, a local build without it
fell from 26.6% to 2.4%, and the 0.8.0 release image held 28.1%. The normal-launch and hexagram
tests move the real pointer: run them one at a time on a display, and leave the pointer alone
while they run.

The WebDriver, normal-launch and hexagram tests pass `VRCT_CONFIG_DIR`, so they remain
independent of an installed app. For manual AppImage tests with isolated `XDG_*`
directories, also set `ASTAROT_CONFIG_DIR` to `$XDG_CONFIG_HOME/astarot`, preserving
the same state location. See the [Linux acceptance guide](linux-build-pipeline.md#acceptance-and-exclusions)
for testing the single-instance guard itself and its D-Bus requirement.

A local build on CachyOS/glibc 2.44 includes GLIBC_2.44 references and does not
run on older distributions. Release images come from the hosted Ubuntu 24.04
workflow; other target machines must be tested separately. Host kernel/glibc and GPU drivers remain
requirements, and audio needs the host's PipeWire and command-line audio tools; without PipeWire the
app starts but plays no audio through it. Owned audio helpers currently need
Linux >=6.9. AppImage does not remove these requirements.

OCR weights and Mia2026 are rejected by the package policy. No speech.cpp or RVC model
is acquired or bundled by this builder. User models stay external. Original licenses are retained;
Static runtime dependencies and the complete native and Rust
license/SBOM review remain a check before each release ([release candidates](release-candidates.md)). A build-tool license does not cover
all libraries copied into the image. patchelf is a build tool only and is not
shipped in the runtime tree.

The workflow uploads a candidate only after its build and acceptance steps pass.
It has no release publisher or AUR submission; release drafts are made separately
as described in [release candidates](release-candidates.md).

## Investigation evidence

> GTK and WebKit evidence below concerns 0.8.x only.

- [AppImageKit AppRun source](https://github.com/AppImage/AppImageKit/blob/master/src/AppRun.c):
  working directory is `APPDIR/usr`; this matches the GTK plugin's relocated WebKit paths.
- [Pinned GTK plugin](https://github.com/tauri-apps/linuxdeploy-plugin-gtk/blob/dda522bce37387f1b853d9095713bfaa924c8423/linuxdeploy-plugin-gtk.sh):
  generated environment hook and WebKit path rewriting.
- [patchelf relocation fixes](https://github.com/NixOS/patchelf/pull/652): upstream
  fixes support pinning the newer tool; they do not by themselves prove the exact
  cause of the earlier local loader crash. Updating patchelf and correcting the
  launcher are recorded separately from that unproven causal attribution.
- [Tauri AppImage baseline guidance](https://v2.tauri.app/distribute/appimage/):
  build on the oldest intended target; bundling does not guarantee old glibc support.

---

# LinuxのAppImageの候補（日本語版）

Linuxのビルダーはx86_64のAppImageも作れます。AppImageにはリリースビルドのGUIと、[Linuxの候補](linux-build-pipeline.md)の`_internal`フォルダーが入ります。GUIはRustのバックエンドの中核を自分のプロセスの中で動かします。`_internal`には固定したspeech.cppの2つのビルド（CPU版とVulkan版）、RVCのワーカー（`astarot-rvc-worker`）、アプリ内VOICEVOXのワーカー（`astarot-voicevox-worker`）、音声と取り込みのヘルパー、SudachiDict、ONNX Runtime、OpenVRが入っています。0.5.0からはPythonの実行環境を同梱しません。[`v0.1.0-beta.1`のプレリリース](https://github.com/kein5/astarot/releases/tag/v0.1.0-beta.1)から後に公開したリリースには、GitHubがホストするLinuxの候補のワークフローでビルドしたAppImageが入っています。手元でビルドしたイメージは公開していない候補です。Tauri版ではビルダーがGTKとWebKitの依存を配置してから、`_internal`を`usr/lib/astarot/`（0.6.xまでは`usr/lib/vrct-vox/`）の下に足します。そのため、GUIのライブラリを書き換える処理がエンジンやヘルパーのバイト列を変えることはありません。中核はエンジンとヘルパーをそこから探します（`native/core/src/resources.rs`）。

0.9.0のGUIはCPUI版です（既定の`tools/build_linux.py --app cpui`）。GTKのプラグインとWebKitGTKの補助プログラムを使わずに組みます。`tools/build_appimage.py`の`check_no_webkit`は`usr/lib/astarot`の外に`libgtk-3`、`libgdk-3`、`libwebkit2gtk`、`libjavascriptcoregtk`、`webkit2gtk-4.1`で始まる名前があれば拒みます。`libglib`は検査しません。

このページのGTK、WebKit、その入力メソッドのモジュールについての説明は、0.8.xまでのリリースが配ったTauriのアプリのイメージのことです。

## ビルド

[Linuxのビルドの手順](linux-build-pipeline.md)の前提に加えて、Ubuntuでは`desktop-file-utils`、`libgtk-3-dev`、`libgdk-pixbuf-2.0-dev`、`glib-networking`を入れます。両方の形式をビルドするコマンドは次のとおりです。

```sh
python tools/build_linux.py --download-speech \
  --appimage --download-appimage-tools
```

検査済みのLinuxの候補がすでにあるときは、次のコマンドを使います。

```sh
python tools/build_appimage.py --download-tools
```

2つ目のコマンドは`build/linux/candidate/ASTAROT`、`build/appimage`、`build/appimage-tools`を使います。一方、全体をビルドする側はAppImageを組み立てる場所とツールを`build/linux`の中に置きます。ダウンロードのフラグで取得するのは[appimage-tools.json](../../tools/appimage/appimage-tools.json)に載せた5つのビルドツールだけで、サイズとSHA-256は固定してあります。このフラグなしでビルドするときは、対応するツールのフォルダーにあらかじめツールを置いておきます。固定したファイルが変わっていたりなかったりすると、先へ進まずに失敗します。patchelfのアーカイブは名前を決めた1つの実行ファイルを読み出して確かめる前に検証します。ほかの中身は展開しません。ランタイムの`continuous`のダウンロードのURLは、上流で指す先が変わることがあります。将来食い違ったときは、意図して確認してから固定し直す必要があり、ハッシュの検査を飛ばすことはしません。

tar.gzのほかに出る既定の出力は次のとおりです。

```text
build/linux/artifacts/ASTAROT-<version>-linux-x64-release.AppImage
build/linux/artifacts/ASTAROT-<version>-linux-x64-release.AppImage.sha256
build/linux/artifacts/ASTAROT-<version>-linux-x64-release.AppImage.manifest.json
```

ビルダーは展開を実行する前に、イメージの先頭にある固定したランタイムの部分を確かめます。違ってよいのはappimagetoolの16バイトのMD5のメタデータの欄だけです。展開したツリーは配布の方針の検査に通り、パッケージにする前のファイル、ハッシュ、モード、リンクの一覧と一致しなければなりません。これは手元でビルドした候補の完全性の検査です。署名でも、ダウンロードした任意の実行ファイルを閉じ込めるサンドボックスでもありません。

## 実行

```sh
cd build/linux/artifacts
sha256sum -c ./*.AppImage.sha256
chmod +x ASTAROT-<version>-linux-x64-release.AppImage
./ASTAROT-<version>-linux-x64-release.AppImage
```

デスクトップの利用者がFUSEを使える必要があります。FUSEのないPCでは次のように起動します。

```sh
APPIMAGE_EXTRACT_AND_RUN=1 ./ASTAROT-<version>-linux-x64-release.AppImage
```

展開して起動するには、イメージのほかに圧縮を解いた中身を置く一時的なディスクの空きが要ります。一時ファイルシステムがnoexecだと、展開したプログラムを実行できません。どちらの方式でも設定とデータは[XDGの保存先](linux-build-pipeline.md#実行と検査)に残ります。イメージはモデルを書き込むフォルダーにはなりません。同梱したPipeWireのテンプレートは`usr/lib/astarot/_internal/config/pipewire/`の下にあります。管理対象の音声経路には引き続き明示の[ホストでの準備](local-setup-linux.md)が要ります。ホストの音声のサービスは再起動しません。

linuxdeployは`libpipewire-0.3.so.0`をホストに任せます。除外の一覧が、ホストのサービスと合わせる必要のある音声のライブラリをイメージに入れないためです。GUIはこれにリンクしているので、PipeWireのないシステムではイメージが起動しませんでした（#1205）。イメージは、ビルドのホストでGUIがリンクしているファイルの写しを`usr/lib/fallback/libpipewire-0.3.so.0/`に持ちます。Cライブラリより先に何も要らないことは、ビルドで確かめます。起動の処理は、ホストのローダーがlibpipewireを見つけられないとき（`ldconfig`のキャッシュにないとき。`ldconfig`がなければ、よく使うライブラリのフォルダーにないとき）だけ、このフォルダーをGUIのライブラリの検索先の最後に足します。PipeWireのあるホストでは今までどおりホストのlibpipewireを使い、それがホストのPipeWireのモジュールを読み込みます。PipeWireがなければアプリは起動しますが、PipeWireを通しては何も鳴りません。アプリが起動するプログラムはホストのライブラリの検索先に戻るので、libpipewireにリンクしている音声の補助も、その環境では起動しません。

固定したGTKのプラグインはX11を使い、WaylandのデスクトップではXWaylandを通します。NVIDIAのカーネルモジュールが読み込まれているホストでは、利用者がまだ設定していなければ、起動スクリプトが`WEBKIT_DISABLE_DMABUF_RENDERER=1`を既定にします。これで手元で再現したGBMの割り当ての失敗は解消しますが、代わりにWebKitの速い描画の経路を使わなくなります。この設定の対象はGUIだけです（アプリが起動するプログラムについては下を見てください）。ほかのGPUは既定のままです。`WEBKIT_DISABLE_DMABUF_RENDERER=0`を明示すると、元の経路を選びます。これはDPMSで画面が消えたときに以前起きた失敗とは関係ありません。[Tauriのグラフィックスの案内](https://v2.tauri.app/develop/debug/linux-graphics/)を参照してください。

イメージが読み込むのは同梱したGTKの入力メソッドのモジュールだけで、その中にfcitxとibusのモジュールはありません。`XMODIFIERS`が設定されておらず、fcitxかfcitx5かibus-daemonが動いているときは、起動スクリプトが`XMODIFIERS`をその入力メソッドに設定し、GTKのXIMのモジュールを選びます。これでMozcなどホストの入力メソッドからウィンドウに文字を入力できます。利用者が設定した`XMODIFIERS`はそのまま残します。

起動スクリプトはこれらの変数と`LD_LIBRARY_PATH`、`PATH`、GTKとGIOの設定を変える前に、ホストでの値を`ASTAROT_APPIMAGE_HOST_<NAME>`と`ASTAROT_APPIMAGE_HOST_<NAME>_SET`に記録します。0.4までは、別の起動処理がこれらの値をPythonのバックエンドに戻していました。今はバックエンドがGUIのプロセスの中で動くので、バックエンドが起動するプログラムにはすべて、1つの関数`astarot_app_identity::appimage::restore_host_environment`を通してホストの値を戻します（#924の項目22）。対象はspeech.cpp（`native/speech-server`）と翻訳のLLMの`llama-server`（`native/llama-server`、どちらも`native/server-runner`経由）、モデルの取得でGPUを一覧にする処理（`native/ops`）、RVCのワーカー（`native/voice-conversion`）、アプリ内VOICEVOXのワーカー（`native/tts`）、音声のヘルパー（`native/audio-routing`の`ProcessEnv`）、クリップボードのツール、`xdg-open`、`nvidia-smi`、画面の取り込みのヘルパーです。プログラムを起動するコードが自分で設定する変数はその値のまま残します。Tauriのプラグインが起動するプログラムには、この関数が届きません（#1016）。URLを開く処理は`xdg-open`を起動します。GUIの`PATH`の先頭にあるイメージの`usr/bin/xdg-open`（`tools/appimage/xdg-open`）が、記録からホストの値を戻してから、ホストの`xdg-open`を起動します。これがないと、URLを開く処理が起動したブラウザーはイメージのGTKとGLibを読み込みます。updaterはLinuxではプログラムを起動しません。イメージを置き換えたあと、アプリは自分の環境のままイメージを起動し直します。そのとき起動スクリプトは、受け取った記録をそのまま使い、GUIの値をホストの値として記録し直しません。

NVIDIA向けのフォールバックが有効なときは、メインのウィンドウも不透明にします。元の透明なウィンドウは最初のWebDriverの撮影の試験には通っていましたが、このホストでは通常の起動とホバーのときに中身が消えました。条件をそろえて比べると、透明をやめるだけで表示が戻りました。そのため、このモードではデスクトップが透けて見える表示と透明な角丸を使えません。代わりに「透明度」の設定がウィンドウの背景に対して中身を薄くすることがあります。Windowsとほかの描画の経路では設定した透明度を保ちます。

トレイのコンパニオンの六芒星、デスクトップの字幕、おしゃべりAIのアバターは、それぞれ自分のウィンドウを持ち、このモードでも透明のままです。WebKitがGPUを使わずに描く間（`WEBKIT_DISABLE_DMABUF_RENDERER`が`0`以外。NVIDIAのシステムでは起動スクリプトがそう設定します）、WebKitGTK 2.54はフレーム全体をページの背景で消してから、変わった部分だけを描きます。透明なページでは、この消去でほかの部分がすべて消えるので、ウィンドウには最後の変化だけが残ります。六芒星ではカードの四角だけが見え、円が消えました。WebKitGTK 2.52はこうならず、不透明なページではこれが見えません。この場合、六芒星が出ている間、六芒星のページはウィンドウと同じ大きさの層を毎フレーム変え、毎フレームでページ全体を描かせます。層は何も見せません（`src-tauri/src/whole_repaint.rs`、`src-ui/logics/common/wholeRepaint.ts`）。起動の記録には`Tray companion hexagram repaints whole: WebKitGTK draws without the GPU`の行が出ます。2026-12-11に、NVIDIAのGPUを積んだCachyOSで、入れ子のKWinの中でWebKitGTK 2.54.4を使ったとき、アプリは六芒星が出ている間はCPUの1コアの約10%を使い、引っ込んでいる間は約1%でした。デスクトップの字幕はまだ対象外で、2.54では同じように行が消えます。アバターは毎フレームでキャンバス全体を描きます。そう描く試験用のページは絵を保ちましたが、アバターそのものは確かめていません。

イメージには、ビルドしたPCのWebKitGTKが入ります。Ubuntu 24.04のワークフローで作るリリースのイメージには2.52が入る（0.8.0では2.52.6）ので、上の不具合は起きません。CachyOSで手元でビルドしたものには、2026-12-11の時点で2.54.4が入っていました。

## 受け入れ試験と制限

```sh
ASTAROT_TEST_APPIMAGE=/absolute/path/candidate.AppImage \
ASTAROT_TEST_APPIMAGE_FUSE=1 ASTAROT_TEST_CPUI_GUI=1 \
uv run --no-project --python /usr/bin/python3 tools/display_power_guard.py -- \
build/dev/headless-venv/bin/python -m pytest \
  -c tests/voice/pytest.ini tests/platform/test_appimage.py -q
```

CPUIのアプリのイメージでは、`ASTAROT_TEST_NATIVE_GUI=1`の代わりに`ASTAROT_TEST_CPUI_GUI=1`を設定します。tauri-driverは要りません。その試験はイメージを通してアプリを起動し、起動の記録がメインウィンドウの準備ができたと書くのを待って、X11のウィンドウが描かれていることを確かめます（xdotoolとImageMagick。WaylandのデスクトップではXWaylandを通します）。この段落の残りは、Tauriのアプリのイメージのことです。

tauri-driver 2.1.0が別の場所にあるときは、`ASTAROT_TEST_DRIVER`で指定します。`tools/display_power_guard.py`を動かすシステムのPythonにはGioが要ります。試験は実際のイメージを空白を含むパスにコピーし、FUSEと展開の両方の方式でネイティブの描画と終了、設定画面の操作を確かめます。通常起動の試験にはほかにImageMagickとxdotoolも要ります。この試験はWebDriverを使わずにアプリを起動し、5秒待ってから、ポインターを動かす前とあとに実際のX11のウィンドウを撮影します。ウィンドウの内側がどれだけ描画で埋まっているかを確かめ、終了時にポインターが試験で置いた位置にあれば、元に戻します。位置の確認から復元までの間に動かした場合は、その動きが上書きされることがあります。推論に関わる部品は押しません。実際のマイクは録音せず、推論のモデルも使いません。CIはXvfbを使って展開の方式を試験します。Ubuntu 24.04でのFUSEと実際の音声の受け入れは、CIで確かめたことにしていません。

旧版の試験記録。六芒星の試験にはImageMagick、xdotool、システムのPython（`/usr/bin/python3`）で使えるGTK 3のGDKバインディングが要ります。X11で主モニターの作業領域をGDKから取得します。この試験は六芒星を右の辺の中央に置いて有効にし、`WEBKIT_DISABLE_DMABUF_RENDERER=1`でアプリを起動して、ポインターをその辺に置きます。六芒星が出てカードを開いたら、六芒星のX11のウィンドウを4秒の間に16回撮影します。どの撮影でも、ウィンドウの画面に出ている部分の15%以上が描かれている必要があります。全体が描かれていれば28〜31%です。この試験が上の不具合を見つけるのは、WebKitGTK 2.54以降を含むイメージだけです。現在のAppImageのCIはCPUIを選ぶため、Tauri用の六芒星試験をスキップします。回避策の動作は、WebKitGTK 2.54以降を含むTauriのイメージで別途確かめます。2026-12-11にXvfbで試すと、回避策を入れた手元のビルドはどの撮影でも31.0%を保ち、回避策のない手元のビルドは26.6%から2.4%に落ち、0.8.0のリリースのイメージは28.1%を保ちました。通常起動の試験と六芒星の試験は、実際のポインターを動かします。1つの画面では1つずつ流し、流している間はポインターを動かさないでください。

WebDriverの試験、通常起動の試験、六芒星の試験は、どれも`VRCT_CONFIG_DIR`を渡すので、インストール済みのアプリとは関係なく動きます。`XDG_*`のフォルダーを分けて手でAppImageを試験するときは、`ASTAROT_CONFIG_DIR`も`$XDG_CONFIG_HOME/astarot`に設定し、状態の保存先を同じに保ちます。二重起動の防止そのものの試験とそれに要るD-Busについては、[Linuxの受け入れ試験の案内](linux-build-pipeline.md#受け入れ試験と除外)を参照してください。

手元のCachyOS（glibc 2.44）でビルドしたものはGLIBC_2.44への参照を含み、古いディストリビューションでは動きません。リリースのイメージは、GitHubがホストするUbuntu 24.04のワークフローで作ります。ほかの対象のPCでは別に試験する必要があります。ホストのカーネルとglibc、GPUのドライバーは、引き続き必要です。音声にはホストのPipeWireと音声のコマンドラインツールが要ります。PipeWireがなくてもアプリは起動しますが、PipeWireを通しては何も鳴りません。アプリが所有する音声のヘルパーには今のところLinux 6.9以降が必要です。AppImageにしても、これらの条件はなくなりません。

OCRの重みとMia2026はパッケージの方針で拒否します。このビルダーはspeech.cppとRVCのモデルを取得も同梱もしません。利用者のモデルは外に置いたままです。元のライセンスは残します。実行時に静的に入る依存のライセンスの確認と、ネイティブとRustのライセンスと部品表（SBOM）全体の確認は、引き続き毎回のリリースの前の確認として残ります（[配布候補](release-candidates.md)）。ビルドツールのライセンスがイメージにコピーしたすべてのライブラリに及ぶわけではありません。patchelfはビルドにだけ使うツールで、実行時のツリーには入れません。

ワークフローが候補をアップロードするのはビルドと受け入れ試験のステップが通ったあとだけです。ワークフローにはリリースを公開する処理もAURへ提出する処理もありません。リリースの下書きは[配布候補](release-candidates.md)にあるとおり別に作ります。

## 調査の裏付け

> 以下のGTKとWebKitの資料は0.8.xだけに当てはまります。

- [AppImageKitのAppRunのソース](https://github.com/AppImage/AppImageKit/blob/master/src/AppRun.c)：作業フォルダーは`APPDIR/usr`です。これはGTKのプラグインが再配置したWebKitのパスと合います。
- [固定したGTKのプラグイン](https://github.com/tauri-apps/linuxdeploy-plugin-gtk/blob/dda522bce37387f1b853d9095713bfaa924c8423/linuxdeploy-plugin-gtk.sh)：生成する環境のフックと、WebKitのパスの書き換え。
- [patchelfの再配置の修正](https://github.com/NixOS/patchelf/pull/652)：上流の修正は新しい版のpatchelfに固定する根拠になります。ただし、それだけで以前に手元で起きたローダーの異常終了の正確な原因を証明するものではありません。patchelfの更新と起動スクリプトの修正は、証明されていないこの原因の推定とは分けて記録しています。
- [TauriのAppImageの基準の案内](https://v2.tauri.app/distribute/appimage/)：対象にする中でいちばん古い環境でビルドします。バンドルしても、古いglibcで動くことは保証されません。
