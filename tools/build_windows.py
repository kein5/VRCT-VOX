"""Build the Windows package, ASTAROT.zip, with the CPUI app (native/app) in it.

From 0.9.0 the packages carry the CPUI app, which draws its windows itself, in place of the
Tauri app (src-tauri), which shows its screens in WebView2. The package keeps its layout, so the
installer and the in-app update of either app read it the same way:

    ASTAROT.zip
      astarot.exe          the CPUI app (Cargo's astarot-app.exe, under the packages' name)
      astarot.vrmanifest   the SteamVR application manifest that names it (#1384)
      _internal/           tools/build.bat's resources, with the CPUI app's bundled font

    python tools/build_windows.py --package ASTAROT.zip

tools/build.bat stages `_internal` in build/windows/_internal, and the
bundled font comes in through ASTAROT_INCLUDE_CPUI_FONTS. tools/nsis_installer.py builds the
installer from the executable and that folder. `npm run release` still builds the Tauri app's
package.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

try:
    from .app_resources import INCLUDE_CPUI_FONTS_ENV
except ImportError:
    from app_resources import INCLUDE_CPUI_FONTS_ENV

ROOT = Path(__file__).resolve().parents[1]
INTERNAL = ROOT / 'build/windows/_internal'
STEAMVR_MANIFEST = ROOT / 'distribution/steamvr/astarot.vrmanifest'
# The executable as the package carries it: the installer, the shortcuts, the SteamVR manifest
# and the in-app update all name astarot.exe (ADR-014, 2.5).
EXECUTABLE = 'astarot.exe'
PACKAGE_DIR = ROOT / 'build/windows/package'


def run(argv, *, env=None):
    print('+ ' + ' '.join(map(str, argv)), flush=True)
    subprocess.run(list(map(str, argv)), cwd=ROOT, env=env, check=True)


def stage_resources():
    """tools/build.bat with the CPUI app's bundled font."""
    env = dict(os.environ, **{INCLUDE_CPUI_FONTS_ENV: '1'})
    run(['cmd', '/d', '/c', r'tools\build.bat'], env=env)


def build_app(profile):
    """Builds the CPUI app and returns its executable, wherever Cargo's target folder is."""
    command = ['cargo', 'build', '--locked', '--profile', 'release' if profile == 'release' else 'dev',
               '-p', 'astarot-app', '--bin', 'astarot-app', '--message-format', 'json-render-diagnostics']
    print('+ ' + ' '.join(command), flush=True)
    result = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True, encoding='utf-8')
    return executable_from(result.stdout)


def executable_from(messages):
    """The astarot-app executable that Cargo's JSON messages name."""
    found = [message['executable'] for message in map(json.loads, filter(None, messages.splitlines()))
             if message.get('reason') == 'compiler-artifact' and message.get('executable')
             and message['target']['name'] == 'astarot-app']
    if len(found) != 1:
        raise ValueError(f'expected one astarot-app executable from cargo, got {len(found)}')
    return Path(found[0])


def package(executable, output, *, internal=INTERNAL):
    """Writes `output` from the executable, the SteamVR manifest and `internal`."""
    # tools/zip.py needs tqdm, which the build environment has (pyproject.toml) and the
    # developer CLI tests do not: they import this module without it.
    try:
        from .zip import ONNX_RUNTIME_LIBRARIES, zip_files_and_directory
    except ImportError:
        from zip import ONNX_RUNTIME_LIBRARIES, zip_files_and_directory
    PACKAGE_DIR.mkdir(parents=True, exist_ok=True)
    staged = PACKAGE_DIR / EXECUTABLE
    shutil.copy2(executable, staged)
    # ONNX Runtime and DirectML, when a crate links them dynamically and Cargo put them beside
    # the executable (tools/zip.py): Windows loads them from there.
    beside = [path for path in (Path(executable).parent / name for name in ONNX_RUNTIME_LIBRARIES) if path.is_file()]
    files = [staged, STEAMVR_MANIFEST]
    for library in beside:
        files.append(shutil.copy2(library, PACKAGE_DIR / library.name))
    zip_files_and_directory(str(output), [str(path) for path in files], [str(internal)])
    return staged


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n', 1)[0])
    parser.add_argument('--package', type=Path, default=ROOT / 'ASTAROT.zip', help='the ZIP to write')
    parser.add_argument('--profile', choices=('release', 'debug'), default='release')
    parser.add_argument('--skip-resources', action='store_true',
                        help='use the _internal folder tools/build.bat staged before')
    args = parser.parse_args(argv)
    if sys.platform != 'win32':
        parser.error('the Windows package is built on Windows')
    if not args.skip_resources:
        stage_resources()
    executable = build_app(args.profile)
    staged = package(executable, args.package)
    print(f'Executable for the installer: {staged}')


if __name__ == '__main__':
    main()
