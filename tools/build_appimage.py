"""Create an inspected AppImage from the Linux candidate; never publish or fetch models.

The candidate's build-manifest.json names the app it carries (tools/build_linux.py). The Tauri app
shows its screens in WebKitGTK, so its image carries GTK 3, WebKitGTK and their helpers
(linuxdeploy's gtk plugin). The CPUI app draws its windows itself and links only the C library,
the compiler's runtime and libpipewire, so its image carries neither.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import tarfile
import tempfile
from urllib.request import Request, urlopen

try:
    from .build_linux import prepare_work, run
    from .linux_package import (INCLUDE_CPUI_FONTS_ENV, check_tree, inventory,
                                normalize_modes, resolve_include_cpui_fonts, runtime_files, sha256,
                                unexpected_cpui_font_files)
    from .speechcpp_bundle import verify_bundle
except ImportError:
    from build_linux import prepare_work, run
    from linux_package import (INCLUDE_CPUI_FONTS_ENV, check_tree, inventory,
                               normalize_modes, resolve_include_cpui_fonts, runtime_files, sha256,
                               unexpected_cpui_font_files)
    from speechcpp_bundle import verify_bundle
try:
    from .download_retry import retrying
except ImportError:
    from download_retry import retrying

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / 'tools/appimage/appimage-tools.json'


def store_tool(directory, row, data):
    if len(data) != row['size'] or hashlib.sha256(data).hexdigest() != row['sha256']:
        raise ValueError(f'AppImage tool content mismatch: {row["name"]}')
    with tempfile.NamedTemporaryFile(dir=directory, delete=False) as output:
        partial = Path(output.name)
        output.write(data)
    try:
        os.link(partial, directory / row['name'])  # never replace a concurrent file
    finally:
        partial.unlink()


def check_tool(target, row):
    if (not target.exists() or not stat.S_ISREG(target.lstat().st_mode)
            or target.stat().st_size != row['size'] or sha256(target) != row['sha256']):
        raise ValueError(f'AppImage tool missing or hash mismatch: {target}')


def verify_tools(directory, *, download=False):
    directory = Path(directory)
    if directory.is_symlink():
        raise ValueError('tool directory must not be a symlink')
    directory.mkdir(parents=True, exist_ok=True)
    result = {}
    for row in json.loads(MANIFEST.read_text(encoding='utf-8'))['tools']:
        target = directory / row['name']
        if not os.path.lexists(target) and download:
            request = Request(row['url'], headers={'User-Agent': 'ASTAROT-AppImage-build'})

            def attempt(request=request, row=row):
                with urlopen(request, timeout=60) as response:
                    return response.read(row['size'] + 1)

            store_tool(directory, row, retrying(attempt, row['name']))
        check_tool(target, row)
        if 'extract' in row:
            extracted = row['extract']
            binary = directory / extracted['name']
            if not os.path.lexists(binary):
                with tarfile.open(target, 'r:gz') as archive:
                    members = [m for m in archive if m.name == extracted['member']]
                    if len(members) != 1 or not members[0].isfile() or members[0].size != extracted['size']:
                        raise ValueError('AppImage tool archive member invalid')
                    with archive.extractfile(members[0]) as source:
                        store_tool(directory, extracted, source.read(extracted['size'] + 1))
            check_tool(binary, extracted)
            target, row = binary, extracted
        target.chmod(0o755)
        result[row['name']] = target.resolve()
    return result


def verify_runtime(image, runtime, *, digest_offset=None):
    expected = bytearray(Path(runtime).read_bytes())
    offset = json.loads(MANIFEST.read_text(encoding='utf-8'))['runtime_digest_md5']['offset'] if digest_offset is None else digest_offset
    if offset < 0 or offset + 16 > len(expected):
        raise ValueError('invalid runtime digest section')
    with Path(image).open('rb') as source:
        actual = bytearray(source.read(len(expected)))
        squashfs = source.read(4)
    if len(actual) != len(expected) or squashfs != b'hsqs':
        raise ValueError('AppImage runtime/SquashFS boundary invalid')
    expected[offset:offset + 16] = actual[offset:offset + 16] = bytes(16)
    if actual != expected:
        raise ValueError('AppImage runtime prefix mismatch')


def install_payload(candidate, appdir):
    target = Path(appdir) / 'usr/lib/astarot'
    target.mkdir(parents=True)
    for source in Path(candidate).iterdir():
        if source.name == 'astarot':
            continue  # GUI already deployed/patched separately by linuxdeploy
        if source.is_dir():
            shutil.copytree(source, target / source.name, symlinks=True)
        else:
            shutil.copy2(source, target / source.name, follow_symlinks=False)


def install_launchers(appdir):
    appdir = Path(appdir)
    (appdir / 'AppRun').rename(appdir / 'AppRun.gui')
    if not os.path.lexists(appdir / '.DirIcon'):
        (appdir / '.DirIcon').symlink_to('astarot.png')
    target = appdir / 'AppRun'
    shutil.copyfile(ROOT / 'tools/appimage/AppRun', target)
    target.chmod(0o755)
    # First in the GUI's PATH: the URL opener starts it, and it gives the host's environment back
    # before it runs the host's xdg-open (#1016).
    opener = appdir / 'usr/bin/xdg-open'
    shutil.copyfile(ROOT / 'tools/appimage/xdg-open', opener)
    opener.chmod(0o755)


# Libraries that linuxdeploy's exclusion list leaves to the host, kept in the image only so that
# the GUI starts on a system without them (#1205). The host's copy is used whenever there is one:
# libpipewire loads the host's PipeWire modules and must match them. AppRun adds a library's own
# folder, usr/lib/fallback/<name>, to the GUI's library path only when the host has no copy.
FALLBACK_LIBRARIES = ('libpipewire-0.3.so.0',)
FALLBACK_DIR = 'usr/lib/fallback'
# What a fallback library may need in turn: the C library and the compiler's runtime, which an
# AppImage always takes from the host.
BASE_LIBRARIES = frozenset({'libc.so.6', 'libm.so.6', 'libgcc_s.so.1', 'ld-linux-x86-64.so.2',
                            'libdl.so.2', 'libpthread.so.0', 'librt.so.1'})


def linked_library(binary, name):
    """The file the build host's loader gives `binary` for `name` (ldd)."""
    listing = subprocess.run(['ldd', str(binary)], capture_output=True, text=True, check=True,
                             timeout=60).stdout
    for line in listing.splitlines():
        soname, arrow, rest = line.strip().partition(' => ')
        if soname == name and arrow:
            path = rest.rsplit(' (', 1)[0].strip()
            if path and path != 'not found':
                return Path(path)
    raise ValueError(f'{binary} does not resolve {name} on the build host')


def needed_libraries(library):
    """The DT_NEEDED names of an ELF file (readelf -d)."""
    dynamic = subprocess.run(['readelf', '-d', str(library)], capture_output=True, text=True,
                             check=True, timeout=60).stdout
    return [line.split('[', 1)[1].split(']', 1)[0] for line in dynamic.splitlines() if '(NEEDED)' in line]


def install_fallback_libraries(appdir, gui):
    """Copies each fallback library the GUI links on the build host into its own folder."""
    for name in FALLBACK_LIBRARIES:
        source = linked_library(gui, name).resolve()
        extra = sorted(set(needed_libraries(source)) - BASE_LIBRARIES)
        if extra:
            raise ValueError(f'{name} needs more than the base system: {", ".join(extra)}')
        target = Path(appdir) / FALLBACK_DIR / name
        target.mkdir(parents=True)
        shutil.copyfile(source, target / name)


def check_fallback_libraries(appdir):
    appdir = Path(appdir)
    for name in FALLBACK_LIBRARIES:
        if not (appdir / FALLBACK_DIR / name / name).is_file():
            raise ValueError(f'missing fallback library: {name}')
        # On the GUI's library path (RUNPATH $ORIGIN/../lib) it would hide the host's copy.
        if os.path.lexists(appdir / 'usr/lib' / name):
            raise ValueError(f'{name} is in usr/lib, where it hides the host copy')


def check_appdir(appdir, *, include_cpui_fonts=False):
    appdir = Path(appdir)
    check_tree(appdir, allow_directory_links=True)
    for name in ('AppRun', 'AppRun.gui', 'astarot.desktop', 'astarot.png', '.DirIcon',
                 'usr/bin/astarot', 'usr/bin/xdg-open'):
        if not (appdir / name).is_file():
            raise ValueError(f'missing AppDir component: {name}')
    for name in runtime_files(include_cpui_fonts=include_cpui_fonts):
        if name != 'astarot' and not (appdir / 'usr/lib/astarot' / name).is_file():
            raise ValueError(f'missing AppDir runtime file: {name}')
    extras = unexpected_cpui_font_files(appdir / 'usr/lib/astarot', include_cpui_fonts=include_cpui_fonts)
    if extras:
        reason = 'undeclared' if include_cpui_fonts else '--include-cpui-fonts is off'
        raise ValueError(f'unexpected AppDir CPUI font file ({reason}): {", ".join(extras)}')
    check_fallback_libraries(appdir)
    verify_bundle(appdir / 'usr/lib/astarot/_internal/build/speechcpp')


def inspect_image(image, runtime, work, *, include_cpui_fonts=False):
    """The exact approved runtime may extract its filesystem; never invoke AppRun here."""
    verify_runtime(image, runtime)
    with tempfile.TemporaryDirectory(dir=work, prefix='inspect-') as directory:
        env = dict(os.environ)
        env.pop('APPIMAGE_EXTRACT_AND_RUN', None)
        with (Path(work) / 'extract.log').open('w', encoding='utf-8') as log:
            subprocess.run([str(Path(image).resolve()), '--appimage-extract'], cwd=directory,
                           env=env, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=180)
        root = Path(directory) / 'squashfs-root'
        check_appdir(root, include_cpui_fonts=include_cpui_fonts)
        return inventory(root)


def webkit_helpers(appdir):
    bases = [Path(p) / 'webkit2gtk-4.1' for p in
             ('/usr/lib/x86_64-linux-gnu', '/usr/libexec', '/usr/lib', '/usr/lib64')]
    for name in ('WebKitWebProcess', 'WebKitNetworkProcess', 'injected-bundle/libwebkit2gtkinjectedbundle.so'):
        source = next((p / name for p in bases if (p / name).is_file()), None)
        if source is None:
            raise ValueError(f'WebKitGTK 4.1 helper missing: {name}')
        target = Path(appdir) / source.relative_to('/')
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, target)


def uses_webkit(manifest):
    """Whether the candidate's app shows its screens in WebKitGTK: the Tauri app's does. A
    candidate from before build_linux.py recorded the app carries the Tauri app."""
    app = manifest.get('app', 'tauri')
    if app not in ('cpui', 'tauri'):
        raise ValueError(f'unknown app in the candidate: {app}')
    return app == 'tauri'


# What linuxdeploy's gtk plugin and webkit_helpers put into an image, which the CPUI app's must
# not carry: it would only make the image larger, and a stale copy would hide the host's.
WEBKIT_PARTS = ('libwebkit2gtk', 'libjavascriptcoregtk', 'libgtk-3', 'libgdk-3', 'webkit2gtk-4.1')


def check_no_webkit(appdir):
    """Refuses GTK and WebKit in an image, outside the payload (usr/lib/astarot), whose license
    texts name the Tauri app's crates too (tools/rust_licenses.py)."""
    appdir = Path(appdir)
    payload = appdir / 'usr/lib/astarot'
    found = sorted(str(path.relative_to(appdir)) for path in appdir.rglob('*')
                   if not path.is_relative_to(payload) and any(path.name.startswith(part) for part in WEBKIT_PARTS))
    if found:
        raise ValueError(f'GTK or WebKit in the CPUI app\'s image: {", ".join(found[:5])}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--candidate', type=Path, default=ROOT / 'build/linux/candidate/ASTAROT')
    parser.add_argument('--work-dir', type=Path, default=ROOT / 'build/appimage')
    parser.add_argument('--tools-dir', type=Path, default=ROOT / 'build/appimage-tools')
    parser.add_argument('--output-dir', type=Path, default=ROOT / 'build/linux/artifacts')
    parser.add_argument('--download-tools', action='store_true')
    parser.add_argument('--include-cpui-fonts', action=argparse.BooleanOptionalAction, default=None,
                        help=f'require the CPUI bundled Noto Sans JP font and OFL notices (or set {INCLUDE_CPUI_FONTS_ENV}=1)')
    args = parser.parse_args()
    include_cpui_fonts = resolve_include_cpui_fonts(args.include_cpui_fonts)
    candidate = args.candidate.resolve()
    check_tree(candidate, require_runtime=True, include_cpui_fonts=include_cpui_fonts)
    # Both speech.cpp builds: the Vulkan build and the CPU build (tools/build_linux.py).
    for folder in ('speechcpp', 'speechcpp-cpu'):
        verify_bundle(candidate / '_internal/build' / folder)
    tools = verify_tools(args.tools_dir, download=args.download_tools)
    work = prepare_work(args.work_dir)
    appdir = work / 'ASTAROT.AppDir'
    if appdir.exists():
        shutil.rmtree(appdir)
    (appdir / 'usr/bin').mkdir(parents=True)
    # The desktop file's Exec names this file: linuxdeploy starts it from AppRun, and the window
    # class follows its name (StartupWMClass).
    gui = appdir / 'usr/bin/astarot'
    shutil.copy2(candidate / 'astarot', gui)
    icon = appdir / 'usr/share/icons/hicolor/256x256/apps/astarot.png'
    icon.parent.mkdir(parents=True)
    shutil.copyfile(ROOT / 'distribution/icons/128x128@2x.png', icon)
    desktop = ROOT / 'tools/appimage/astarot.desktop'
    run(['desktop-file-validate', desktop])
    source = json.loads((candidate / 'build-manifest.json').read_text(encoding='utf-8'))
    webkit = uses_webkit(source)
    env = dict(os.environ, APPIMAGE_EXTRACT_AND_RUN='1',
               NO_STRIP='1', ARCH='x86_64', PATCHELF=str(tools['patchelf']),
               PATH=str(args.tools_dir.resolve()) + os.pathsep + os.environ['PATH'])
    plugins = []
    if webkit:
        webkit_helpers(appdir)
        env['DEPLOY_GTK_VERSION'] = '3'
        plugins = ['--plugin', 'gtk']
    run([tools['linuxdeploy-x86_64.AppImage'], '--appdir', appdir, '--executable', gui,
         '--desktop-file', desktop, '--icon-file', icon, *plugins], env=env)
    # After linuxdeploy, which would otherwise rewrite it; never in usr/lib (check_appdir).
    install_fallback_libraries(appdir, candidate / 'astarot')
    # Nothing that rewrites ELF bytes may run over the pinned engine and the helpers in _internal.
    install_payload(candidate, appdir)
    install_launchers(appdir)
    shutil.copytree(ROOT / 'licenses/appimage', appdir / 'usr/share/licenses/astarot-appimage')
    normalize_modes(appdir)
    check_appdir(appdir, include_cpui_fonts=include_cpui_fonts)
    if not webkit:
        check_no_webkit(appdir)
    before = inventory(appdir)
    name = f'ASTAROT-{source["version"]}-{source["variant"]}-{source["profile"]}.AppImage'
    output = work / name
    output.unlink(missing_ok=True)
    run([tools['appimagetool-x86_64.AppImage'], '--runtime-file', tools['runtime-x86_64'],
         '--no-appstream', '--comp', 'zstd', '--mksquashfs-opt', '-processors', '--mksquashfs-opt', '4',
         appdir, output], env=env)
    after = inspect_image(output, tools['runtime-x86_64'], work, include_cpui_fonts=include_cpui_fonts)
    if before != after:
        raise ValueError('AppImage extraction differs from inspected AppDir')
    args.output_dir.mkdir(parents=True, exist_ok=True)
    destination = args.output_dir / name
    shutil.copy2(output, destination)
    destination.chmod(0o755)
    digest = sha256(destination)
    destination.with_name(name + '.sha256').write_text(f'{digest}  {name}\n', encoding='utf-8')
    report = {'schema': 1, 'sha256': digest, 'bytes': destination.stat().st_size,
              'source_candidate': source, 'tools': json.loads(MANIFEST.read_text(encoding='utf-8')), 'files': after,
              'limits': ['Host glibc/kernel/GPU drivers remain requirements; audio needs the host PipeWire '
                         '(the bundled libpipewire is used only where the host has none, so that the app starts).',
                         'Not a final dependency license/SBOM/security clearance.']}
    destination.with_name(name + '.manifest.json').write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    print(f'Unpublished inspected AppImage: {destination.resolve()}')


if __name__ == '__main__':
    main()
