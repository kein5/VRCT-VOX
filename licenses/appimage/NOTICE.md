# AppImage packaging components

These notices cover selected packaging/runtime components, not the complete
GUI/native library license audit. Packages since 0.5.0 omit Python.

From 0.9.0-beta.1 the release AppImage holds the CPUI app, and its build runs
linuxdeploy without the GTK plugin. That AppImage carries no GTK, WebKitGTK or
GLib library: besides the app's own `_internal`, the only library it bundles is
the libpipewire fallback below. The GTK plugin's license stays here for
AppImages of the Tauri app through 0.8.x.

- Type2 runtime: AppImage/type2-runtime, commit
  `fedfad51acc2860b2916a1eef32ba4a500ff31ef`, MIT source license reproduced here.
  https://github.com/AppImage/type2-runtime/tree/fedfad51acc2860b2916a1eef32ba4a500ff31ef
  Its statically linked dependencies retain their own conditions; the top-level
  MIT file does not relicense them.
- linuxdeploy: `1-alpha-20251107-1`, MIT license reproduced here.
  https://github.com/linuxdeploy/linuxdeploy/tree/1-alpha-20251107-1
- GTK plugin: tauri-apps/linuxdeploy-plugin-gtk commit
  `dda522bce37387f1b853d9095713bfaa924c8423`, MIT license reproduced here.
  https://github.com/tauri-apps/linuxdeploy-plugin-gtk/tree/dda522bce37387f1b853d9095713bfaa924c8423
- AppImageKit: top-level MIT license and its file/subdirectory exceptions
  reproduced here. https://github.com/AppImage/AppImageKit
- libpipewire (`libpipewire-0.3.so.0`, PipeWire): the file the GUI links on the build host, in
  `usr/lib/fallback/libpipewire-0.3.so.0/`. The launcher uses it only on a host without its own
  libpipewire (#1205). MIT license reproduced here (`PipeWire-pipewire-COPYING`, from the 1.6.10
  tag that the Linux CI builds). https://gitlab.freedesktop.org/pipewire/pipewire
- appimagetool 1.9.1 is a build tool, not shipped as a tool in this candidate.
  https://github.com/AppImage/appimagetool/tree/1.9.1

Exact downloaded build-tool hashes, asset IDs and URLs are recorded in
`tools/appimage/appimage-tools.json` and the external AppImage manifest.
The project supplies its own AppRun/sidecar scripts. No update information,
signing credential or automatic publisher is embedded by this build.
